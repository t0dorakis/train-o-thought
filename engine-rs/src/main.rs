use std::io::{self, Write};
use tokio::signal::unix::{SignalKind, signal};
use tot_engine::{Config, State, router};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut sidecar = false;
    if std::env::args_os().next().as_deref().is_some_and(|arg| {
        std::path::Path::new(arg)
            .file_name()
            .is_some_and(|name| name == "tot")
    }) {
        return tot_engine::agent::cli(args.collect()).await;
    }
    match args.next().as_deref() {
        Some("--app-sidecar") => sidecar = true,
        Some("agent") => return tot_engine::agent::cli(args.collect()).await,
        Some("compare") => {
            let text = args
                .next()
                .filter(|_| args.next().is_none())
                .ok_or("usage: tot-engine compare \"<text>\"")?;
            return tot_engine::compare::run(text).await;
        }
        Some("stats") => return tot_engine::stats::run(args),
        Some("voice") => return tot_engine::voice_build::run(args),
        Some("bench") => return tot_engine::bench::run(args).await,
        Some("--help" | "-h") => {
            println!(
                "Usage: tot-engine [voice | bench | stats | compare \"<text>\" | agent]
With no subcommand, start the loopback engine."
            );
            return Ok(());
        }
        Some(arg) => return Err(format!("unknown command: {arg}").into()),
        None => {}
    }
    let config = Config::from_env()?;
    let listener = tokio::net::TcpListener::bind(config.listen).await?;
    // Plain --app-sidecar is also used by source proofs; only the installed
    // app provides its active document and receives the authenticated API.
    let draft = sidecar
        .then(|| std::env::var_os("TOT_ACTIVE_DRAFT"))
        .flatten();
    let token = draft
        .as_ref()
        .map(|_| uuid::Uuid::new_v4().simple().to_string());
    let state = match draft {
        Some(draft) => State::for_app(config, draft.into())?,
        None => State::new(config)?,
    };
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let parent_closed = async move {
        if !sidecar {
            return std::future::pending::<()>().await;
        }
        let (closed, wait) = tokio::sync::oneshot::channel();
        // A plain thread: a borrowed stdin may remain open during SIGTERM.
        std::thread::spawn(move || {
            let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
            let _ = closed.send(());
        });
        let _ = wait.await;
    };
    if sidecar {
        let mut ready = io::stdout().lock();
        let port = listener.local_addr()?.port();
        match &token {
            Some(token) => writeln!(ready, "ready {port} {token}")?,
            None => writeln!(ready, "ready {port}")?,
        }
        ready.flush()?;
    }
    let startup = tokio::spawn({
        let state = state.clone();
        async move { state.start_fast().await }
    });
    let app = match token {
        Some(token) => tot_engine::app_router(state.clone(), &token),
        None => router(state.clone()),
    };
    eprintln!("Train of Thought engine on {}", listener.local_addr()?);
    let shutdown = state.clone();
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = interrupt.recv() => {},
                _ = terminate.recv() => {},
                () = parent_closed => {},
            }
            shutdown.shutdown_fast().await;
        })
        .await;
    state.shutdown_fast().await;
    startup.await?;
    state.shutdown_words().await;
    Ok(result?)
}
