use clap::Parser;
use mmo_server::{run_server, ChannelStore, ServerConfig};
use std::path::PathBuf;
use tokio::sync::watch;

#[derive(Parser, Debug)]
#[command(name = "mmo-server", about = "MikuMikuOnline Cross-Platform Server")]
struct Args {
    /// Path to server config.json
    #[arg(long, default_value = "./config.json")]
    config: PathBuf,
    /// Path to channels directory
    #[arg(long, default_value = "./channels")]
    channels: PathBuf,
    /// Override WebSocket port (0 to disable)
    #[arg(long)]
    ws_port: Option<u16>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();
    let mut cfg = ServerConfig::load_from(&args.config);
    if let Some(ws) = args.ws_port {
        cfg.ws_port = Some(ws);
    }
    let enable_ws = cfg.effective_ws_port().is_some();
    let channels = ChannelStore::load_from_dir(&args.channels);

    tracing::info!(
        "Miku Miku Online Server (Rust) v0.3.0 starting on port {}",
        cfg.port
    );

    let (sd_tx, sd_rx) = watch::channel(false);
    let (_ports, handle) = run_server(cfg, channels, enable_ws, None, true, sd_rx).await?;

    tokio::signal::ctrl_c().await?;
    tracing::info!("Shutting down server...");
    let _ = sd_tx.send(true);
    let _ = handle.await;
    Ok(())
}
