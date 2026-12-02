use std::{convert::Infallible, net::SocketAddr, time::Instant};

use anyhow::Context;
use axum::{
    extract::State,
    http::StatusCode,
    response::{
        sse::{Event, Sse},
        Html, IntoResponse,
    },
    routing::get,
    Json, Router,
};
use datastar::prelude::*;
use hydrokz_common::{db, Config};
use serde_json::json;
use tower_http::{services::ServeDir, trace::TraceLayer};

const INDEX_HTML: &str = include_str!("../../../templates/index.html");

#[derive(Clone)]
struct AppState {
    db: Option<sqlx::PgPool>,
    started: Instant,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_tracing();

    let cfg = Config::from_env()?;
    let db = db::try_connect(&cfg.database_url).await;
    let state = AppState {
        db,
        started: Instant::now(),
    };

    let app = Router::new()
        .route("/", get(index))
        .route("/health", get(health))
        .route("/sse/results", get(sse_results))
        .nest_service("/static", ServeDir::new(cfg.static_dir.clone()))
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let addr: SocketAddr = cfg
        .bind_addr
        .parse()
        .with_context(|| format!("invalid BIND_ADDR: {}", cfg.bind_addr))?;
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("failed to bind {addr}"))?;

    tracing::info!(%addr, "HydroKZ web is listening");
    axum::serve(listener, app)
        .await
        .context("http server failed")?;

    Ok(())
}

async fn index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn health(State(state): State<AppState>) -> impl IntoResponse {
    let db_up = match &state.db {
        Some(pool) => sqlx::query_scalar::<_, i32>("SELECT 1")
            .fetch_one(pool)
            .await
            .is_ok(),
        None => false,
    };

    let payload = json!({
        "status": if db_up { "ok" } else { "degraded" },
        "db": if db_up { "up" } else { "down" },
        "uptime_s": state.started.elapsed().as_secs(),
        "version": env!("CARGO_PKG_VERSION"),
    });

    (StatusCode::OK, Json(payload))
}

/// M0 demo endpoint: proves the Datastar SSE loop is wired end to end.
async fn sse_results() -> impl IntoResponse {
    let results = r#"
<div id="results" class="results">
  <h2>Пайплайн</h2>
  <ul class="stages">
    <li class="done"><span>M0</span> каркас, БД, SSE <em>готово</em></li>
    <li><span>M1</span> загрузка данных <em>ожидает</em></li>
    <li><span>M2</span> гидрология <em>ожидает</em></li>
    <li><span>M3</span> кандидаты <em>ожидает</em></li>
    <li><span>M4</span> уточнение GLO-30 <em>ожидает</em></li>
    <li><span>M5</span> скоринг и валидация <em>ожидает</em></li>
    <li><span>M6</span> карта и фильтры <em>ожидает</em></li>
  </ul>
</div>
"#;

    let status = r#"<span id="status-text">бэкенд на связи · Datastar SSE</span>"#;
    let signals = json!({ "backend": true, "stage": "M0" }).to_string();

    let events: Vec<Result<Event, Infallible>> = vec![
        Ok(PatchSignals::new(signals).write_as_axum_sse_event()),
        Ok(PatchElements::new(status).write_as_axum_sse_event()),
        Ok(PatchElements::new(results).write_as_axum_sse_event()),
    ];

    Sse::new(tokio_stream::iter(events))
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}
