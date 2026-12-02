use std::{convert::Infallible, net::SocketAddr, time::Instant};

use anyhow::Context;
use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::{
        sse::{Event, Sse},
        Html, IntoResponse, Response,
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
        .route("/api/stats", get(stats))
        .route("/tiles/streams/{z}/{x}/{y}", get(streams_tile))
        .route("/tiles/powerlines/{z}/{x}/{y}", get(powerlines_tile))
        .route("/tiles/roads/{z}/{x}/{y}", get(roads_tile))
        .route("/tiles/settlements/{z}/{x}/{y}", get(settlements_tile))
        .route("/tiles/candidates/{z}/{x}/{y}", get(candidates_tile))
        .route("/tiles/reservoirs/{z}/{x}/{y}", get(reservoirs_tile))
        .route("/tiles/protected/{z}/{x}/{y}", get(protected_tile))
        .route("/tiles/plants/{z}/{x}/{y}", get(plants_tile))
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

async fn stats(State(state): State<AppState>) -> impl IntoResponse {
    let Some(pool) = state.db else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "db": "down" })),
        );
    };

    let row = sqlx::query_as::<_, (i64, i64, i64, i64, i64, i64, i64)>(
        "SELECT
            (SELECT count(*) FROM hydro.streams) AS streams,
            (SELECT count(*) FROM sites.candidates) AS candidates,
            (SELECT count(*) FROM ref.powerlines) AS powerlines,
            (SELECT count(*) FROM ref.roads) AS roads,
            (SELECT count(*) FROM ref.settlements) AS settlements,
            (SELECT count(*) FROM ref.protected_areas) AS protected_areas,
            (SELECT count(*) FROM ref.hydro_plants) AS hydro_plants",
    )
    .fetch_one(&pool)
    .await;

    match row {
        Ok((
            streams,
            candidates,
            powerlines,
            roads,
            settlements,
            protected_areas,
            hydro_plants,
        )) => (
            StatusCode::OK,
            Json(json!({
                "db": "up",
                "streams": streams,
                "candidates": candidates,
                "powerlines": powerlines,
                "roads": roads,
                "settlements": settlements,
                "protected_areas": protected_areas,
                "hydro_plants": hydro_plants,
            })),
        ),
        Err(error) => {
            tracing::error!(%error, "stats query failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "db": "error" })),
            )
        }
    }
}

async fn streams_tile(
    State(state): State<AppState>,
    Path((z, x, y)): Path<(i32, i32, i32)>,
) -> Response {
    let Some(pool) = state.db else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    render_tile(
        &pool,
        "WITH bounds AS (
            SELECT ST_TileEnvelope($1, $2, $3) AS geom
        ), mvt AS (
            SELECT ST_AsMVTGeom(ST_Transform(s.geom, 3857), b.geom, 4096, 64, true) AS geom,
                   s.id, s.strahler, s.q_mean, s.area_km2
            FROM hydro.streams s, bounds b
            WHERE s.geom && ST_Transform(b.geom, 4326)
              AND s.area_km2 >= CASE
                    WHEN $1 <= 4 THEN 5000
                    WHEN $1 <= 5 THEN 2000
                    WHEN $1 <= 6 THEN 800
                    WHEN $1 <= 7 THEN 200
                    WHEN $1 <= 8 THEN 50
                    WHEN $1 <= 9 THEN 10
                    ELSE 0
                  END
        )
        SELECT COALESCE(ST_AsMVT(mvt.*, 'streams', 4096, 'geom'), ''::bytea)
        FROM mvt
        WHERE geom IS NOT NULL",
        z,
        x,
        y,
    )
    .await
}

async fn powerlines_tile(
    State(state): State<AppState>,
    Path((z, x, y)): Path<(i32, i32, i32)>,
) -> Response {
    let Some(pool) = state.db else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    render_tile(
        &pool,
        "WITH bounds AS (
            SELECT ST_TileEnvelope($1, $2, $3) AS geom
        ), mvt AS (
            SELECT ST_AsMVTGeom(ST_Transform(p.geom, 3857), b.geom, 4096, 64, true) AS geom,
                   p.voltage_kv
            FROM ref.powerlines p, bounds b
            WHERE p.geom && ST_Transform(b.geom, 4326)
        )
        SELECT COALESCE(ST_AsMVT(mvt.*, 'powerlines', 4096, 'geom'), ''::bytea)
        FROM mvt
        WHERE geom IS NOT NULL",
        z,
        x,
        y,
    )
    .await
}

async fn roads_tile(
    State(state): State<AppState>,
    Path((z, x, y)): Path<(i32, i32, i32)>,
) -> Response {
    let Some(pool) = state.db else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    render_tile(
        &pool,
        "WITH bounds AS (
            SELECT ST_TileEnvelope($1, $2, $3) AS geom
        ), mvt AS (
            SELECT ST_AsMVTGeom(ST_Transform(r.geom, 3857), b.geom, 4096, 64, true) AS geom,
                   r.highway
            FROM ref.roads r, bounds b
            WHERE r.geom && ST_Transform(b.geom, 4326)
        )
        SELECT COALESCE(ST_AsMVT(mvt.*, 'roads', 4096, 'geom'), ''::bytea)
        FROM mvt
        WHERE geom IS NOT NULL",
        z,
        x,
        y,
    )
    .await
}

async fn settlements_tile(
    State(state): State<AppState>,
    Path((z, x, y)): Path<(i32, i32, i32)>,
) -> Response {
    let Some(pool) = state.db else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    render_tile(
        &pool,
        "WITH bounds AS (
            SELECT ST_TileEnvelope($1, $2, $3) AS geom
        ), mvt AS (
            SELECT ST_AsMVTGeom(ST_Transform(s.geom, 3857), b.geom, 4096, 64, true) AS geom,
                   s.name, s.population, s.place
            FROM ref.settlements s, bounds b
            WHERE s.geom && ST_Transform(b.geom, 4326)
              AND ($1 > 5 OR s.place IN ('city', 'town'))
        )
        SELECT COALESCE(ST_AsMVT(mvt.*, 'settlements', 4096, 'geom'), ''::bytea)
        FROM mvt
        WHERE geom IS NOT NULL",
        z,
        x,
        y,
    )
    .await
}

async fn candidates_tile(
    State(state): State<AppState>,
    Path((z, x, y)): Path<(i32, i32, i32)>,
) -> Response {
    let Some(pool) = state.db else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    render_tile(
        &pool,
        "WITH bounds AS (
            SELECT ST_TileEnvelope($1, $2, $3) AS geom
        ), mvt AS (
            SELECT ST_AsMVTGeom(ST_Transform(c.geom, 3857), b.geom, 4096, 64, true) AS geom,
                   c.id, c.p_inst_mw, c.p_firm_mw, c.h_net_m, c.q_design,
                   c.score_total, c.dist_grid_km, c.reservoir_ha,
                   c.dist_protected_km, c.protected_overlap
            FROM sites.candidates c, bounds b
            WHERE c.geom && ST_Transform(b.geom, 4326)
              AND c.status IN ('raw', 'candidate')
        )
        SELECT COALESCE(ST_AsMVT(mvt.*, 'candidates', 4096, 'geom'), ''::bytea)
        FROM mvt
        WHERE geom IS NOT NULL",
        z,
        x,
        y,
    )
    .await
}

async fn reservoirs_tile(
    State(state): State<AppState>,
    Path((z, x, y)): Path<(i32, i32, i32)>,
) -> Response {
    let Some(pool) = state.db else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    render_tile(
        &pool,
        "WITH bounds AS (
            SELECT ST_TileEnvelope($1, $2, $3) AS geom
        ), mvt AS (
            SELECT ST_AsMVTGeom(ST_Transform(r.geom, 3857), b.geom, 4096, 64, true) AS geom,
                   r.candidate_id, r.dam_h_m, r.area_ha, r.volume_m3
            FROM sites.reservoirs r, bounds b
            WHERE r.geom && ST_Transform(b.geom, 4326)
              AND r.dam_h_m = 10
        )
        SELECT COALESCE(ST_AsMVT(mvt.*, 'reservoirs', 4096, 'geom'), ''::bytea)
        FROM mvt
        WHERE geom IS NOT NULL",
        z,
        x,
        y,
    )
    .await
}

async fn protected_tile(
    State(state): State<AppState>,
    Path((z, x, y)): Path<(i32, i32, i32)>,
) -> Response {
    let Some(pool) = state.db else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    render_tile(
        &pool,
        "WITH bounds AS (
            SELECT ST_TileEnvelope($1, $2, $3) AS geom
        ), mvt AS (
            SELECT ST_AsMVTGeom(ST_Transform(p.geom, 3857), b.geom, 4096, 64, true) AS geom,
                   p.name, p.iucn_cat
            FROM ref.protected_areas p, bounds b
            WHERE p.geom && ST_Transform(b.geom, 4326)
        )
        SELECT COALESCE(ST_AsMVT(mvt.*, 'protected', 4096, 'geom'), ''::bytea)
        FROM mvt
        WHERE geom IS NOT NULL",
        z,
        x,
        y,
    )
    .await
}

async fn plants_tile(
    State(state): State<AppState>,
    Path((z, x, y)): Path<(i32, i32, i32)>,
) -> Response {
    let Some(pool) = state.db else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    render_tile(
        &pool,
        "WITH bounds AS (
            SELECT ST_TileEnvelope($1, $2, $3) AS geom
        ), mvt AS (
            SELECT ST_AsMVTGeom(ST_Transform(h.geom, 3857), b.geom, 4096, 64, true) AS geom,
                   h.name, h.capacity_mw, h.source
            FROM ref.hydro_plants h, bounds b
            WHERE h.geom && ST_Transform(b.geom, 4326)
        )
        SELECT COALESCE(ST_AsMVT(mvt.*, 'plants', 4096, 'geom'), ''::bytea)
        FROM mvt
        WHERE geom IS NOT NULL",
        z,
        x,
        y,
    )
    .await
}

async fn render_tile(pool: &sqlx::PgPool, sql: &str, z: i32, x: i32, y: i32) -> Response {
    let result = sqlx::query_scalar::<_, Vec<u8>>(sql)
        .bind(z)
        .bind(x)
        .bind(y)
        .fetch_one(pool)
        .await;

    match result {
        Ok(bytes) => (
            [(header::CONTENT_TYPE, "application/vnd.mapbox-vector-tile")],
            bytes,
        )
            .into_response(),
        Err(error) => {
            tracing::error!(%error, z, x, y, "tile query failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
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
