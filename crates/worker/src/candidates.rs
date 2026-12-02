use anyhow::{Context, Result};
use hydrokz_common::{db, Config};

struct Scored {
    id: i64,
    technical: f64,
    economic: f64,
    ecological: f64,
    social: f64,
    total: f64,
}

#[derive(sqlx::FromRow)]
struct Candidate {
    id: i64,
    p_inst_mw: f64,
    h_net_m: f64,
    q_design: f64,
    dist_grid_km: Option<f64>,
    dist_road_km: Option<f64>,
    dist_settlement_km: Option<f64>,
}

const CF: f64 = 0.45;
const ECOLOGICAL_DEFAULT: f64 = 70.0;
const SOCIAL_DEFAULT: f64 = 80.0;

/// Generate ranked candidate sites from the enriched stream network.
pub async fn run(cfg: &Config, limit: usize) -> Result<()> {
    let pool = db::connect(&cfg.database_url).await?;
    sqlx::query("DELETE FROM sites.candidates")
        .execute(&pool)
        .await?;

    let inserted = sqlx::query(
        "INSERT INTO sites.candidates
            (geom, stream_id, h_net_m, q_design, q90, p_inst_mw, p_firm_mw, e_gwh,
             protected_overlap, transboundary, confidence, status)
         SELECT
            ST_StartPoint(ST_GeometryN(ST_Multi(s.geom), 1)),
            s.id,
            s.head_5km_m,
            s.q_mean,
            COALESCE(s.q90, 0.15 * s.q_mean),
            8.3 * s.q_mean * s.head_5km_m / 1000.0,
            8.3 * COALESCE(s.q90, 0.15 * s.q_mean) * s.head_5km_m / 1000.0,            8.3 * s.q_mean * s.head_5km_m / 1000.0 * 8760.0 * $2 / 1000.0,
            false,
            s.transboundary,
            'low',
            'raw'
         FROM hydro.streams s
         WHERE s.head_5km_m >= 30
           AND s.q_mean >= 1.0
           AND s.area_km2 >= 50
           AND ST_NPoints(s.geom) >= 2
         ORDER BY 8.3 * s.q_mean * s.head_5km_m DESC
         LIMIT $1",
    )
    .bind(limit as i64)
    .bind(CF)
    .execute(&pool)
    .await?
    .rows_affected();

    // Low-head class for large rivers: natural head over 5 km is often near
    // zero on reservoirs and big plains rivers, so assume a 10 m dam.
    // Pick the best reach per 0.25° cell to keep spatial coverage instead of
    // letting the downstream Irtysh/Ob reaches fill the whole quota.
    let lowhead = sqlx::query(
        "WITH picked AS (
             SELECT DISTINCT ON (cell)
                    s.id, s.head_5km_m, s.q_mean,
                    COALESCE(s.q90, 0.15 * s.q_mean) AS q90,
                    s.transboundary,
                    8.3 * s.q_mean * GREATEST(COALESCE(s.head_5km_m, 0.0), 10.0) / 1000.0 AS p_inst
             FROM (
                 SELECT *,
                        ST_SnapToGrid(
                            ST_Centroid(ST_GeometryN(ST_Multi(geom), 1)),
                            0.25
                        ) AS cell
                 FROM hydro.streams
                 WHERE q_mean >= 50
                   AND area_km2 >= 1000
                   AND (head_5km_m IS NULL OR head_5km_m < 30)
                   AND ST_NPoints(geom) >= 2
             ) s
             ORDER BY cell, p_inst DESC
         )
         INSERT INTO sites.candidates
            (geom, stream_id, h_net_m, q_design, q90, p_inst_mw, p_firm_mw, e_gwh,
             protected_overlap, transboundary, confidence, status)
         SELECT
            ST_StartPoint(ST_GeometryN(ST_Multi(g.geom), 1)),
            g.id,
            GREATEST(COALESCE(p.head_5km_m, 0.0), 10.0),
            p.q_mean,
            p.q90,
            p.p_inst,
            8.3 * p.q90 * GREATEST(COALESCE(p.head_5km_m, 0.0), 10.0) / 1000.0,
            p.p_inst * 8760.0 * $1 / 1000.0,
            false,
            p.transboundary,
            'low',
            'raw'
         FROM picked p
         JOIN hydro.streams g ON g.id = p.id
         ORDER BY p.p_inst DESC
         LIMIT 500",
    )
    .bind(CF)
    .execute(&pool)
    .await?
    .rows_affected();

    let inserted = inserted + lowhead;

    let deduped = sqlx::query(
        "WITH clustered AS (
            SELECT id, ST_ClusterDBSCAN(geom, eps := 0.02, minpoints := 1) OVER () AS cluster
            FROM sites.candidates
            WHERE status = 'raw'
         ), ranked AS (
            SELECT c.id,
                   row_number() OVER (PARTITION BY cl.cluster ORDER BY c.p_inst_mw DESC) AS rn
            FROM clustered cl
            JOIN sites.candidates c ON c.id = cl.id
         )
         DELETE FROM sites.candidates
         WHERE id IN (SELECT id FROM ranked WHERE rn > 1)",
    )
    .execute(&pool)
    .await?
    .rows_affected();

    // Distance proxies for the economic score.
    for (column, table, radius_deg) in [
        ("dist_grid_km", "ref.powerlines", 0.6),
        ("dist_road_km", "ref.roads", 0.6),
        ("dist_settlement_km", "ref.settlements", 0.5),
    ] {
        let sql = format!(
            "UPDATE sites.candidates c
             SET {column} = (
                 SELECT min(ST_Distance(c.geom::geography, r.geom::geography)) / 1000.0
                 FROM {table} r
                 WHERE ST_DWithin(c.geom, r.geom, $1)
             )"
        );
        sqlx::query(&sql)
            .bind(radius_deg)
            .execute(&pool)
            .await
            .with_context(|| format!("distance to {table}"))?;
    }

    let rows: Vec<Candidate> = sqlx::query_as(
        "SELECT id, p_inst_mw, h_net_m, q_design,
                dist_grid_km, dist_road_km, dist_settlement_km
         FROM sites.candidates
         WHERE status = 'raw'",
    )
    .fetch_all(&pool)
    .await?;

    let mut scored = Vec::with_capacity(rows.len());
    for row in &rows {
        let p = row.p_inst_mw.max(0.001);
        let power_part = ((p.log10() + 1.0) / 3.0).clamp(0.0, 1.0) * 100.0;
        let head_part = (row.h_net_m / 200.0).clamp(0.0, 1.0) * 100.0;
        let flow_part = (row.q_design / 50.0).clamp(0.0, 1.0) * 100.0;
        let technical = 0.55 * power_part + 0.25 * head_part + 0.20 * flow_part;

        let grid = row.dist_grid_km.unwrap_or(100.0);
        let road = row.dist_road_km.unwrap_or(50.0);
        let settlement = row.dist_settlement_km.unwrap_or(50.0);
        let economic = 100.0
            * (0.5 * (-grid / 20.0).exp()
                + 0.3 * (-road / 30.0).exp()
                + 0.2 * (-settlement / 30.0).exp());

        let total =
            0.35 * technical + 0.30 * economic + 0.20 * ECOLOGICAL_DEFAULT + 0.15 * SOCIAL_DEFAULT;

        scored.push(Scored {
            id: row.id,
            technical,
            economic,
            ecological: ECOLOGICAL_DEFAULT,
            social: SOCIAL_DEFAULT,
            total,
        });
    }

    for chunk in scored.chunks(20_000) {
        let ids: Vec<i64> = chunk.iter().map(|s| s.id).collect();
        let technical: Vec<f64> = chunk.iter().map(|s| s.technical).collect();
        let economic: Vec<f64> = chunk.iter().map(|s| s.economic).collect();
        let ecological: Vec<f64> = chunk.iter().map(|s| s.ecological).collect();
        let social: Vec<f64> = chunk.iter().map(|s| s.social).collect();
        let total: Vec<f64> = chunk.iter().map(|s| s.total).collect();

        sqlx::query(
            "UPDATE sites.candidates AS c
             SET score_technical = v.technical,
                 score_economic = v.economic,
                 score_ecological = v.ecological,
                 score_social = v.social,
                 score_total = v.total,
                 status = 'candidate'
             FROM (
                 SELECT unnest($1::bigint[]) AS id,
                        unnest($2::double precision[]) AS technical,
                        unnest($3::double precision[]) AS economic,
                        unnest($4::double precision[]) AS ecological,
                        unnest($5::double precision[]) AS social,
                        unnest($6::double precision[]) AS total
             ) AS v
             WHERE c.id = v.id",
        )
        .bind(ids)
        .bind(technical)
        .bind(economic)
        .bind(ecological)
        .bind(social)
        .bind(total)
        .execute(&pool)
        .await?;
    }

    let top: Vec<(i64, f64, f64, f64, f64)> = sqlx::query_as(
        "SELECT id, p_inst_mw, h_net_m, q_design, score_total
         FROM sites.candidates
         ORDER BY score_total DESC
         LIMIT 5",
    )
    .fetch_all(&pool)
    .await?;

    let stats = serde_json::json!({
        "inserted": inserted,
        "deduped": deduped,
        "scored": scored.len(),
        "cf": CF,
    });
    sqlx::query(
        "INSERT INTO etl.runs (stage, status, finished_at, stats) VALUES ($1, 'ok', now(), $2::jsonb)",
    )
    .bind("candidates")
    .bind(serde_json::to_string(&stats)?)
    .execute(&pool)
    .await?;

    println!(
        "candidates: вставлено {inserted}, удалено дублей {deduped}, оценено {}",
        scored.len()
    );
    for (id, p, head, q, score) in top {
        println!("  id={id} P={p:.1} МВт H={head:.0} м Q={q:.1} м³/с score={score:.1}");
    }

    Ok(())
}
