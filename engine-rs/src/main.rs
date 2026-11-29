use tokio::signal::unix::{SignalKind, signal};
use tot_engine::{Config, State, router};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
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
                "Usage: tot-engine [voice | bench | stats | compare \"<text>\"]
With no subcommand, start the loopback engine."
            );
            return Ok(());
        }
        Some(arg) => return Err(format!("unknown command: {arg}").into()),
        None => {}
    }
    let config = Config::from_env()?;
    let listener = tokio::net::TcpListener::bind(config.listen).await?;
    let state = State::new(config)?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let startup = tokio::spawn({
        let state = state.clone();
        async move { state.start_fast().await }
    });
    let app = router(state.clone());
    eprintln!("Train of Thought engine on {}", listener.local_addr()?);
    let shutdown = state.clone();
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = interrupt.recv() => {},
                _ = terminate.recv() => {},
            }
            shutdown.shutdown_fast().await;
        })
        .await;
    state.shutdown_fast().await;
    startup.await?;
    state.shutdown_words().await;
    Ok(result?)
}
