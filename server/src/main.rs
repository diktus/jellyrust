use jellyrust_server::{build_app, config::ServerConfig};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "jellyrust_server=info,tower_http=warn".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let config = ServerConfig::from_env();

    // Custom lean Tokio runtime tailored for 1GB RAM Armbian STBs:
    // - Bounded worker threads (default 2)
    // - Small 1 MiB thread stacks
    // - Capped blocking threadpool (8 instead of 512)
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(config.worker_threads)
        .max_blocking_threads(8)
        .thread_stack_size(1024 * 1024)
        .enable_all()
        .build()?;

    runtime.block_on(async move {
        let bind_addr = config.bind_addr.clone();
        let worker_threads = config.worker_threads;
        let db_conns = config.db_max_connections;
        let (app, state) = build_app(config).await?;
        if let Err(err) = jellyrust_server::iptv::ensure_default_iptv_library(&state.pool).await {
            tracing::warn!(error = %err, "Failed to seed default IPTV-Org library");
        }
        let sched_status = state.scheduler.status().await;
        jellyrust_server::scheduler::ScanScheduler::spawn_background_loop(state.clone());

        tracing::info!(
            server_id = %state.server_id,
            bind = %bind_addr,
            transcoding_enabled = state.config.transcoding_enabled,
            worker_threads,
            db_conns,
            ffprobe = state.ffprobe_available,
            auto_scan_enabled = sched_status.enabled,
            auto_scan_interval_secs = sched_status.interval_secs,
            "Starting JellyRust Media Server (Armbian 1GB RAM Direct-Play optimized)"
        );

        jellyrust_server::debug_log::push(
            "server",
            "INFO",
            format!(
                "Server JellyRust v{} aktif di {bind_addr} (transcoding={}, auto_scan={} tiap {}s)",
                env!("CARGO_PKG_VERSION"),
                state.config.transcoding_enabled,
                sched_status.enabled,
                sched_status.interval_secs
            ),
        );

        let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
        let pool_for_shutdown = state.pool.clone();

        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown_signal())
            .await?;

        // Checkpoint SQLite WAL cleanly before shutdown to protect STB eMMC/SD card.
        let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE);")
            .execute(&pool_for_shutdown)
            .await;
        pool_for_shutdown.close().await;
        tracing::info!("JellyRust server shut down cleanly");
        Ok(())
    })
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
