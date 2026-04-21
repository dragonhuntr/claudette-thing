#[cfg(target_os = "linux")]
mod bridge;
#[cfg(target_os = "linux")]
mod input;
mod protocol;
mod state;
#[cfg(target_os = "linux")]
mod webui;

fn main() -> anyhow::Result<()> {
    init_tracing();
    tracing::info!("clawd v{} - starting", env!("CARGO_PKG_VERSION"));

    #[cfg(target_os = "linux")]
    {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        rt.block_on(run())
    }

    #[cfg(not(target_os = "linux"))]
    {
        tracing::info!("non-linux build: nothing to run");
        Ok(())
    }
}

#[cfg(target_os = "linux")]
async fn run() -> anyhow::Result<()> {
    use tokio::sync::mpsc;

    let (state_tx, state_rx) = state::channel();
    let (cmd_tx, cmd_rx) = mpsc::channel::<bridge::BridgeCommand>(64);

    {
        let state_tx = state_tx.clone();
        tokio::spawn(async move {
            if let Err(err) = bridge::run(state_tx, cmd_rx).await {
                tracing::error!("bridge task exited: {err:#}");
            }
        });
    }

    let input_rx = input::spawn_all().await?;
    webui::run(state_rx, input_rx, cmd_tx).await
}

fn init_tracing() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();
}
