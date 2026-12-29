use rust_axum_realtime_chat::app::{build_router, AppState};
use rust_axum_realtime_chat::auth::JwtService;
use rust_axum_realtime_chat::config::AppConfig;
use rust_axum_realtime_chat::hub::ChatHub;
use rust_axum_realtime_chat::repository::{ChatRepository, InMemoryRepository, PostgresRepository};
use sqlx::postgres::PgPoolOptions;
use std::sync::Arc;
use tokio::net::TcpListener;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = AppConfig::from_env();

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let sub = tracing_subscriber::fmt().with_env_filter(filter);
    if config.log_json {
        sub.json().init();
    } else {
        sub.compact().init();
    }

    let repo: Arc<dyn ChatRepository> = if let Some(ref db_url) = config.database_url {
        info!("connecting to PostgreSQL");
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .connect(db_url)
            .await?;
        let pg = PostgresRepository::new(pool);
        pg.run_migrations().await?;
        info!("PostgreSQL migrations applied");
        Arc::new(pg)
    } else {
        warn!("DATABASE_URL not set; running with ephemeral InMemoryRepository");
        Arc::new(InMemoryRepository::new())
    };

    let state = Arc::new(AppState {
        repo,
        hub: Arc::new(ChatHub::new()),
        jwt: JwtService::new(&config.jwt_secret, config.jwt_expiry_secs),
        max_message_len: config.max_message_len,
    });

    let app = build_router(state);
    let addr = config.bind_addr();
    let listener = TcpListener::bind(&addr).await?;
    info!(%addr, "chat server listening");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    info!("shutdown signal received, draining connections");
}
