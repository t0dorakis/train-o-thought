use tot_engine::{Config, State, router};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("stats") => return tot_engine::stats::run(args),
        Some(arg) => return Err(format!("unknown command: {arg}").into()),
        None => {}
    }
    let config = Config::from_env()?;
    let listener = tokio::net::TcpListener::bind(config.listen).await?;
    let state = State::new(config)?;
    let app = router(state.clone());
    eprintln!("Train of Thought engine on {}", listener.local_addr()?);
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await;
    state.shutdown_words().await;
    state.shutdown_inkling().await;
    Ok(result?)
}
