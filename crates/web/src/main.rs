use std::{convert::Infallible, fmt::Write as _, net::SocketAddr, time::Instant};

use anyhow::Context;
use axum::{
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::{
        sse::{Event, Sse},
        Html, IntoResponse, Response,
    },
    routing::get,
    Json, Router,
};
use datastar::{axum::ReadSignals, prelude::*};
use hydrokz_common::{db, Config};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tower_http::{services::ServeDir, trace::TraceLayer};

const INDEX_HTML: &str = include_str!("../../../templates/index.html");

const CANDIDATE_SELECT: &str = "SELECT id, ST_X(geom) AS lon, ST_Y(geom) AS lat,
        p_inst_mw, p_firm_mw, h_net_m, q_design, q90, e_gwh, reservoir_ha,
        dist_grid_km, dist_road_km, dist_settlement_km, dist_protected_km,
        protected_overlap, score_technical, score_economic, score_ecological,
        score_social, status, confidence
     FROM sites.candidates";

#[derive(Clone)]
struct AppState {
    db: Option<sqlx::PgPool>,
    started: Instant,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
struct Filters {
    min_power: Option<f64>,
    max_grid: Option<f64>,
    include_protected: Option<bool>,
    preset: Option<String>,
    limit: Option<usize>,
}

#[derive(Clone, sqlx::FromRow)]
struct Candidate {
    id: i64,
    lon: f64,
    lat: f64,
    p_inst_mw: Option<f64>,
    p_firm_mw: Option<f64>,
    h_net_m: Option<f64>,
    q_design: Option<f64>,
    q90: Option<f64>,
    e_gwh: Option<f64>,
    reservoir_ha: Option<f64>,
    dist_grid_km: Option<f64>,
    dist_road_km: Option<f64>,
    dist_settlement_km: Option<f64>,
    dist_protected_km: Option<f64>,
    protected_overlap: bool,
    score_technical: Option<f64>,
    score_economic: Option<f64>,
    score_ecological: Option<f64>,
    score_social: Option<f64>,
    status: String,
    confidence: Option<String>,
}

#[derive(sqlx::FromRow)]
struct ReservoirRow {
    dam_h_m: f64,
    area_ha: Option<f64>,
    volume_m3: Option<f64>,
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

    if let Some(pool) = &state.db {
        match db::migrate(pool).await {
            Ok(()) => tracing::info!("database schema is up to date"),
            Err(error) => tracing::error!(%error, "database migration failed"),
        }
    }

    let app = Router::new()
        .route("/", get(index))
        .route("/health", get(health))
        .route("/api/stats", get(stats))
        .route("/api/candidates", get(api_candidates))
        .route("/api/site/{id}", get(api_site))
        .route("/sse/results", get(sse_results))
        .route("/sse/site/{id}", get(sse_site))
        .route("/export.csv", get(export_csv))
        .route("/export.geojson", get(export_geojson))
        .route("/tiles/streams/{z}/{x}/{y}", get(streams_tile))
        .route("/tiles/powerlines/{z}/{x}/{y}", get(powerlines_tile))
        .route("/tiles/roads/{z}/{x}/{y}", get(roads_tile))
        .route("/tiles/settlements/{z}/{x}/{y}", get(settlements_tile))
        .route("/tiles/candidates/{z}/{x}/{y}", get(candidates_tile))
        .route("/tiles/reservoirs/{z}/{x}/{y}", get(reservoirs_tile))
        .route("/tiles/protected/{z}/{x}/{y}", get(protected_tile))
        .route("/tiles/plants/{z}/{x}/{y}", get(plants_tile))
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

async fn index(State(state): State<AppState>) -> Html<String> {
    let list = match &state.db {
        Some(pool) => match load_candidates(pool).await {
            Ok(rows) => {
                let filtered = filter_candidates(rows, &Filters::default());
                render_list(&filtered, "balanced")
            }
            Err(error) => {
                tracing::error!(%error, "initial candidate query failed");
                "<p class=\"muted\">Не удалось загрузить кандидатов.</p>".to_string()
            }
        },
        None => "<p class=\"muted\">БД недоступна.</p>".to_string(),
    };

    Html(INDEX_HTML.replace("<!--RESULTS-->", &list))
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

async fn api_candidates(State(state): State<AppState>, Query(filters): Query<Filters>) -> Response {
    let Some(pool) = state.db else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    match load_candidates(&pool).await {
        Ok(rows) => {
            let filtered = filter_candidates(rows, &filters);
            let preset = filters.preset.as_deref().unwrap_or("balanced");
            let limit = filters.limit.unwrap_or(500).min(5000);
            Json(to_geojson(&filtered, preset, limit)).into_response()
        }
        Err(error) => {
            tracing::error!(%error, "candidate query failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn api_site(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let Some(pool) = state.db else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    match candidate_by_id(&pool, id).await {
        Ok(Some(candidate)) => Json(json!({
            "id": candidate.id,
            "lon": candidate.lon,
            "lat": candidate.lat,
            "p_inst_mw": candidate.p_inst_mw,
            "h_net_m": candidate.h_net_m,
            "q_design": candidate.q_design,
            "score_total": total(&candidate, &weights("balanced")),
            "status": candidate.status,
        }))
        .into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!(%error, id, "site query failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn sse_results(
    State(state): State<AppState>,
    signals: Option<ReadSignals<Filters>>,
) -> impl IntoResponse {
    let filters = signals.map(|signals| signals.0).unwrap_or_default();
    let preset = filters.preset.clone().unwrap_or_else(|| "balanced".into());

    let events: Vec<Result<Event, Infallible>> = match &state.db {
        Some(pool) => match load_candidates(pool).await {
            Ok(rows) => {
                let filtered = filter_candidates(rows, &filters);
                let list = render_list(&filtered, &preset);
                let html = format!("<section id=\"results\" class=\"results\">{list}</section>");
                let script = format!(
                    "window.hydrokzApplyFilters({});",
                    serde_json::to_string(&filters).unwrap_or_else(|_| "{}".into())
                );
                vec![
                    Ok(PatchElements::new(html).write_as_axum_sse_event()),
                    Ok(ExecuteScript::new(script).write_as_axum_sse_event()),
                ]
            }
            Err(error) => {
                tracing::error!(%error, "candidate query failed");
                error_events("Не удалось загрузить кандидатов.")
            }
        },
        None => error_events("БД недоступна."),
    };

    Sse::new(tokio_stream::iter(events))
}

async fn sse_site(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    signals: Option<ReadSignals<Filters>>,
) -> impl IntoResponse {
    let filters = signals.map(|signals| signals.0).unwrap_or_default();
    let preset = filters.preset.clone().unwrap_or_else(|| "balanced".into());

    let events: Vec<Result<Event, Infallible>> = match &state.db {
        Some(pool) => match candidate_by_id(pool, id).await {
            Ok(Some(candidate)) => match reservoirs(pool, id).await {
                Ok(rows) => {
                    let card = render_card(&candidate, &rows, &preset);
                    let script =
                        format!("window.hydrokzFocus({}, {});", candidate.lon, candidate.lat);
                    vec![
                        Ok(PatchElements::new(card).write_as_axum_sse_event()),
                        Ok(ExecuteScript::new(script).write_as_axum_sse_event()),
                    ]
                }
                Err(error) => {
                    tracing::error!(%error, id, "reservoir query failed");
                    error_events("Не удалось загрузить водохранилища.")
                }
            },
            Ok(None) => error_events("Кандидат не найден."),
            Err(error) => {
                tracing::error!(%error, id, "site query failed");
                error_events("Не удалось загрузить карточку.")
            }
        },
        None => error_events("БД недоступна."),
    };

    Sse::new(tokio_stream::iter(events))
}

async fn export_csv(State(state): State<AppState>, Query(filters): Query<Filters>) -> Response {
    let Some(pool) = state.db else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    match load_candidates(&pool).await {
        Ok(rows) => {
            let filtered = filter_candidates(rows, &filters);
            let preset = filters.preset.as_deref().unwrap_or("balanced");
            let body = to_csv(&filtered, preset, 5000);
            (
                [
                    (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                    (
                        header::CONTENT_DISPOSITION,
                        "attachment; filename=\"hydrokz-candidates.csv\"",
                    ),
                ],
                body,
            )
                .into_response()
        }
        Err(error) => {
            tracing::error!(%error, "export query failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn export_geojson(State(state): State<AppState>, Query(filters): Query<Filters>) -> Response {
    let Some(pool) = state.db else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    match load_candidates(&pool).await {
        Ok(rows) => {
            let filtered = filter_candidates(rows, &filters);
            let preset = filters.preset.as_deref().unwrap_or("balanced");
            let body = to_geojson(&filtered, preset, 5000).to_string();
            (
                [
                    (header::CONTENT_TYPE, "application/geo+json; charset=utf-8"),
                    (
                        header::CONTENT_DISPOSITION,
                        "attachment; filename=\"hydrokz-candidates.geojson\"",
                    ),
                ],
                body,
            )
                .into_response()
        }
        Err(error) => {
            tracing::error!(%error, "export query failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn load_candidates(pool: &sqlx::PgPool) -> Result<Vec<Candidate>, sqlx::Error> {
    let sql = format!("{CANDIDATE_SELECT} WHERE status <> 'excluded'");
    sqlx::query_as::<_, Candidate>(&sql).fetch_all(pool).await
}

async fn candidate_by_id(pool: &sqlx::PgPool, id: i64) -> Result<Option<Candidate>, sqlx::Error> {
    let sql = format!("{CANDIDATE_SELECT} WHERE id = $1");
    sqlx::query_as::<_, Candidate>(&sql)
        .bind(id)
        .fetch_optional(pool)
        .await
}

async fn reservoirs(pool: &sqlx::PgPool, id: i64) -> Result<Vec<ReservoirRow>, sqlx::Error> {
    sqlx::query_as::<_, ReservoirRow>(
        "SELECT dam_h_m, area_ha, volume_m3
         FROM sites.reservoirs
         WHERE candidate_id = $1
         ORDER BY dam_h_m",
    )
    .bind(id)
    .fetch_all(pool)
    .await
}

fn weights(preset: &str) -> [f64; 4] {
    match preset {
        "maxPower" => [0.55, 0.25, 0.10, 0.10],
        "minImpact" => [0.20, 0.15, 0.40, 0.25],
        "grid" => [0.30, 0.50, 0.10, 0.10],
        _ => [0.35, 0.30, 0.20, 0.15],
    }
}

fn total(candidate: &Candidate, weights: &[f64; 4]) -> f64 {
    let parts = [
        candidate.score_technical.unwrap_or(0.0),
        candidate.score_economic.unwrap_or(0.0),
        candidate.score_ecological.unwrap_or(0.0),
        candidate.score_social.unwrap_or(0.0),
    ];
    weights
        .iter()
        .zip(parts.iter())
        .map(|(weight, part)| weight * part)
        .sum::<f64>()
}

fn filter_candidates(rows: Vec<Candidate>, filters: &Filters) -> Vec<Candidate> {
    let min_power = filters.min_power.unwrap_or(0.0);
    let max_grid = filters.max_grid;
    let include_protected = filters.include_protected.unwrap_or(true);

    let mut filtered: Vec<Candidate> = rows
        .into_iter()
        .filter(|candidate| {
            candidate.p_inst_mw.unwrap_or(0.0) >= min_power
                && (include_protected || !candidate.protected_overlap)
                && max_grid.is_none_or(|limit| {
                    candidate
                        .dist_grid_km
                        .is_some_and(|distance| distance <= limit)
                })
        })
        .collect();

    let preset_weights = weights(filters.preset.as_deref().unwrap_or("balanced"));
    filtered.sort_by(|a, b| {
        total(b, &preset_weights)
            .partial_cmp(&total(a, &preset_weights))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    filtered
}

fn render_list(rows: &[Candidate], preset: &str) -> String {
    let preset_weights = weights(preset);
    let mut html = String::new();
    let _ = write!(
        html,
        "<h2>Кандидаты <span class=\"count\">{}</span></h2>",
        rows.len()
    );

    if rows.is_empty() {
        html.push_str("<p class=\"muted\">Нет кандидатов под эти фильтры.</p>");
        return html;
    }

    html.push_str("<ol class=\"candidate-list\">");
    for candidate in rows.iter().take(40) {
        let power = candidate.p_inst_mw.unwrap_or(0.0);
        let head = candidate.h_net_m.unwrap_or(0.0);
        let flow = candidate.q_design.unwrap_or(0.0);
        let grid = candidate
            .dist_grid_km
            .map(|value| format!("{value:.1}"))
            .unwrap_or_else(|| "—".into());
        let score = total(candidate, &preset_weights);
        let protected = if candidate.protected_overlap {
            " · ООПТ"
        } else {
            ""
        };

        let _ = write!(
            html,
            "<li data-on:click=\"@get('/sse/site/{}')\">\
             <div class=\"cand-top\"><b>{power:.1} МВт</b><span class=\"cand-score\">{score:.0}</span></div>\
             <div class=\"cand-meta\">H {head:.0} м · Q {flow:.0} м³/с · ЛЭП {grid} км{protected}</div>\
             </li>",
            candidate.id
        );
    }
    html.push_str("</ol>");
    html
}

fn render_card(candidate: &Candidate, reservoirs: &[ReservoirRow], preset: &str) -> String {
    let preset_weights = weights(preset);
    let score = total(candidate, &preset_weights);
    let power = candidate.p_inst_mw.unwrap_or(0.0);
    let firm = candidate.p_firm_mw.unwrap_or(0.0);
    let head = candidate.h_net_m.unwrap_or(0.0);
    let flow = candidate.q_design.unwrap_or(0.0);
    let q90 = candidate.q90.unwrap_or(0.0);
    let energy = candidate.e_gwh.unwrap_or(0.0);
    let grid = candidate
        .dist_grid_km
        .map(|v| format!("{v:.1}"))
        .unwrap_or_else(|| "—".into());
    let road = candidate
        .dist_road_km
        .map(|v| format!("{v:.1}"))
        .unwrap_or_else(|| "—".into());
    let town = candidate
        .dist_settlement_km
        .map(|v| format!("{v:.1}"))
        .unwrap_or_else(|| "—".into());
    let protected = candidate
        .dist_protected_km
        .map(|v| format!("{v:.1} км"))
        .unwrap_or_else(|| "—".into());

    let mut html = String::new();
    let _ = write!(
        html,
        "<h2>Кандидат #{} <span class=\"badge\">{}</span></h2>\
         <div class=\"metrics\">\
           <div><span>Мощность</span><b>{power:.1} МВт</b></div>\
           <div><span>Гарантированная</span><b>{firm:.1} МВт</b></div>\
           <div><span>Напор</span><b>{head:.1} м</b></div>\
           <div><span>Расход</span><b>{flow:.1} м³/с</b></div>\
           <div><span>Q90</span><b>{q90:.1} м³/с</b></div>\
           <div><span>Выработка</span><b>{energy:.0} ГВт·ч</b></div>\
           <div><span>До ЛЭП</span><b>{grid} км</b></div>\
           <div><span>До дороги</span><b>{road} км</b></div>\
           <div><span>До НП</span><b>{town} км</b></div>\
           <div><span>До ООПТ</span><b>{protected}</b></div>\
         </div>\
         <div class=\"score-line\">Скор: <b>{score:.1}</b> · пресет {preset}</div>",
        candidate.id,
        candidate.confidence.as_deref().unwrap_or("—")
    );

    if !reservoirs.is_empty() {
        html.push_str("<h3>Водохранилище</h3><table class=\"res\"><thead><tr><th>Плотина, м</th><th>Площадь, га</th><th>Объём, млн м³</th></tr></thead><tbody>");
        for reservoir in reservoirs {
            let _ = write!(
                html,
                "<tr><td>{:.0}</td><td>{:.1}</td><td>{:.1}</td></tr>",
                reservoir.dam_h_m,
                reservoir.area_ha.unwrap_or(0.0),
                reservoir.volume_m3.unwrap_or(0.0) / 1_000_000.0
            );
        }
        html.push_str("</tbody></table>");
    }

    let _ = write!(
        html,
        "<a class=\"osm-link\" target=\"_blank\" rel=\"noopener\" href=\"https://www.openstreetmap.org/?mlat={}&mlon={}#map=12/{}/{}\">Открыть в OSM</a>",
        candidate.lat, candidate.lon, candidate.lat, candidate.lon
    );

    html
}

fn to_geojson(rows: &[Candidate], preset: &str, limit: usize) -> Value {
    let preset_weights = weights(preset);
    let features: Vec<Value> = rows
        .iter()
        .take(limit)
        .map(|candidate| {
            json!({
                "type": "Feature",
                "geometry": { "type": "Point", "coordinates": [candidate.lon, candidate.lat] },
                "properties": {
                    "id": candidate.id,
                    "p_inst_mw": candidate.p_inst_mw,
                    "p_firm_mw": candidate.p_firm_mw,
                    "h_net_m": candidate.h_net_m,
                    "q_design": candidate.q_design,
                    "q90": candidate.q90,
                    "e_gwh": candidate.e_gwh,
                    "reservoir_ha": candidate.reservoir_ha,
                    "dist_grid_km": candidate.dist_grid_km,
                    "dist_road_km": candidate.dist_road_km,
                    "dist_settlement_km": candidate.dist_settlement_km,
                    "dist_protected_km": candidate.dist_protected_km,
                    "protected_overlap": candidate.protected_overlap,
                    "score_total": total(candidate, &preset_weights),
                    "status": candidate.status,
                    "confidence": candidate.confidence,
                }
            })
        })
        .collect();

    json!({ "type": "FeatureCollection", "features": features })
}

fn to_csv(rows: &[Candidate], preset: &str, limit: usize) -> String {
    let preset_weights = weights(preset);
    let mut csv = String::from(
        "id,lon,lat,p_inst_mw,p_firm_mw,h_net_m,q_design,q90,e_gwh,reservoir_ha,\
         dist_grid_km,dist_road_km,dist_settlement_km,dist_protected_km,protected_overlap,\
         score_total,status,confidence\n",
    );

    for candidate in rows.iter().take(limit) {
        let _ = writeln!(
            csv,
            "{},{:.6},{:.6},{:.3},{:.3},{:.2},{:.3},{:.3},{:.2},{:.2},{},{},{},{},{},{:.2},{},{}",
            candidate.id,
            candidate.lon,
            candidate.lat,
            candidate.p_inst_mw.unwrap_or(0.0),
            candidate.p_firm_mw.unwrap_or(0.0),
            candidate.h_net_m.unwrap_or(0.0),
            candidate.q_design.unwrap_or(0.0),
            candidate.q90.unwrap_or(0.0),
            candidate.e_gwh.unwrap_or(0.0),
            candidate.reservoir_ha.unwrap_or(0.0),
            candidate
                .dist_grid_km
                .map(|v| format!("{v:.2}"))
                .unwrap_or_default(),
            candidate
                .dist_road_km
                .map(|v| format!("{v:.2}"))
                .unwrap_or_default(),
            candidate
                .dist_settlement_km
                .map(|v| format!("{v:.2}"))
                .unwrap_or_default(),
            candidate
                .dist_protected_km
                .map(|v| format!("{v:.2}"))
                .unwrap_or_default(),
            i32::from(candidate.protected_overlap),
            total(candidate, &preset_weights),
            candidate.status,
            candidate.confidence.as_deref().unwrap_or("")
        );
    }

    csv
}

fn error_events(message: &str) -> Vec<Result<Event, Infallible>> {
    let html = format!(
        "<section id=\"results\" class=\"results\"><p class=\"muted\">{message}</p></section>"
    );
    vec![Ok(PatchElements::new(html).write_as_axum_sse_event())]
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

fn init_tracing() {
    use tracing_subscriber::EnvFilter;

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: i64, power: f64, grid: Option<f64>, protected: bool) -> Candidate {
        Candidate {
            id,
            lon: 70.0,
            lat: 48.0,
            p_inst_mw: Some(power),
            p_firm_mw: Some(power * 0.2),
            h_net_m: Some(10.0),
            q_design: Some(100.0),
            q90: Some(15.0),
            e_gwh: Some(100.0),
            reservoir_ha: Some(10.0),
            dist_grid_km: grid,
            dist_road_km: Some(2.0),
            dist_settlement_km: Some(5.0),
            dist_protected_km: Some(3.0),
            protected_overlap: protected,
            score_technical: Some(80.0),
            score_economic: Some(70.0),
            score_ecological: Some(60.0),
            score_social: Some(50.0),
            status: "candidate".to_string(),
            confidence: Some("medium".to_string()),
        }
    }

    #[test]
    fn preset_weights_are_normalized() {
        for preset in ["balanced", "maxPower", "minImpact", "grid"] {
            let sum: f64 = weights(preset).iter().sum();
            assert!((sum - 1.0).abs() < 1e-9, "{preset} sums to {sum}");
        }
    }

    #[test]
    fn total_is_weighted_sum() {
        let candidate = sample(1, 10.0, Some(2.0), false);
        let expected = 0.35 * 80.0 + 0.30 * 70.0 + 0.20 * 60.0 + 0.15 * 50.0;
        let actual = total(&candidate, &weights("balanced"));
        assert!((actual - expected).abs() < 1e-9);
    }

    #[test]
    fn filters_apply_power_grid_and_protection() {
        let rows = vec![
            sample(1, 50.0, Some(3.0), false),
            sample(2, 50.0, Some(20.0), false),
            sample(3, 50.0, Some(3.0), true),
            sample(4, 5.0, Some(3.0), false),
        ];
        let filters = Filters {
            min_power: Some(10.0),
            max_grid: Some(10.0),
            include_protected: Some(false),
            preset: Some("balanced".to_string()),
            limit: None,
        };

        let filtered = filter_candidates(rows, &filters);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, 1);
    }
}
