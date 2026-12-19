mod advanced_routes;
mod pipeline;
#[cfg(not(feature = "python-strategies"))]
mod py_bridge;
mod routes;
mod store;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use quant_broker::BrokerConfig;
use quant_data::ensure_default_dataset;
use quant_engine::StrategyRegistry;
use quant_live::PaperTradingGateway;
use tower_http::services::{ServeDir, ServeFile};
use tracing_subscriber::EnvFilter;

use crate::pipeline::PipelineManager;
use crate::routes::{build_router, AppState};
use crate::store::ExperimentStore;

fn resolve_root_dir() -> PathBuf {
    if let Ok(env_root) = std::env::var("QUANT_RS_ROOT") {
        return PathBuf::from(env_root);
    }
    // For portable Windows .exe double-click launches, prefer the directory beside the executable
    // whenever `web/dist` or `data` exists there.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("web/dist/index.html").exists() || dir.join("data").exists() {
                return dir.to_path_buf();
            }
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

async fn bind_with_fallback(preferred_port: u16) -> (tokio::net::TcpListener, u16) {
    for offset in 0..=20u16 {
        let candidate = preferred_port.saturating_add(offset);
        let addr = SocketAddr::from(([0, 0, 0, 0], candidate));
        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => {
                if offset > 0 {
                    tracing::warn!(
                        "port {preferred_port} is already in use; automatically switched to port {candidate}"
                    );
                }
                return (listener, candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => continue,
            Err(e) => panic!("failed to bind quant-server port {candidate}: {e}"),
        }
    }

    // Final fallback: let the OS pick any available ephemeral port.
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], 0)))
        .await
        .expect("failed to bind quant-server on ephemeral port");
    let actual_port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    tracing::warn!(
        "ports {preferred_port}..={} are all in use; automatically switched to OS-assigned port {actual_port}",
        preferred_port.saturating_add(20)
    );
    (listener, actual_port)
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let root_dir = resolve_root_dir();
    let data_dir = root_dir.join("data");
    let python_strategies_dir = root_dir.join("python/strategies");
    let web_dist_dir = root_dir.join("web/dist");

    let instruments = match ensure_default_dataset(&data_dir) {
        Ok(list) => list,
        Err(e) => {
            tracing::error!("failed to ensure default dataset: {e}");
            Vec::new()
        }
    };

    let db_path = data_dir.join("experiments.db");
    let store = ExperimentStore::open(&db_path).expect("failed to open experiments SQLite store");
    let pipeline = Arc::new(
        PipelineManager::open(&db_path).expect("failed to open pipeline SQLite manager"),
    );
    let registry = Arc::new(StrategyRegistry::with_builtins());
    let paper_gateway = PaperTradingGateway::new(BrokerConfig::default(), instruments);

    // Spawn lightweight daily post-close signal scheduler in background.
    pipeline
        .clone()
        .spawn_scheduler(data_dir.clone(), registry.clone());

    let state = AppState {
        data_dir,
        python_strategies_dir,
        registry,
        store: Arc::new(store),
        paper_gateway: Arc::new(paper_gateway),
        pipeline,
    };

    let mut app = build_router(state);
    let serving_ui = web_dist_dir.join("index.html").exists();
    if serving_ui {
        let static_service = ServeDir::new(&web_dist_dir)
            .not_found_service(ServeFile::new(web_dist_dir.join("index.html")));
        app = app.fallback_service(static_service);
    }

    let preferred_port: u16 = std::env::var("QUANT_SERVER_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);
    let (listener, port) = bind_with_fallback(preferred_port).await;

    let url = format!("http://127.0.0.1:{port}");
    if serving_ui {
        tracing::info!(
            "quant-rs all-in-one server listening on {url} (API + Web Terminal + SQLite + Paper/Live + Pipeline)"
        );
    } else {
        tracing::info!("quant-server API listening on {url}");
    }

    #[cfg(target_os = "windows")]
    if serving_ui && std::env::var("QUANT_NO_BROWSER").is_err() {
        let open_url = url.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", &open_url])
                .spawn();
        });
    }

    axum::serve(listener, app).await.expect("server error");
}
