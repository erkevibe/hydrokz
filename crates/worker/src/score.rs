use anyhow::{Context, Result};
use hydrokz_common::{db, Config};

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    technical: f64,
    economic: f64,
    social: f64,
    dist_dam_km: Option<f64>,
    protected_overlap: bool,
}

const ECO_PROTECTED: f64 = 25.0;
const ECO_DEFAULT: f64 = 70.0;
const DAM_BUFFER_KM: f64 = 1.0;

/// Apply constraints (protected areas, existing dams) and recompute final scores.
pub async fn run(cfg: &Config) -> Result<()> {
    let pool = db::connect(&cfg.database_url).await?;

    sqlx::query(
        "UPDATE sites.candidates c
         SET protected_overlap = EXISTS (
             SELECT 1 FROM ref.protected_areas p WHERE ST_Contains(p.geom, c.geom)
         )",
    )
    .execute(&pool)
    .await
    .context("protected overlap")?;

    sqlx::query(
        "UPDATE sites.candidates c
         SET dist_protected_km = (
             SELECT min(ST_Distance(c.geom::geography, p.geom::geography)) / 1000.0
             FROM ref.protected_areas p
             WHERE ST_DWithin(c.geom, p.geom, 0.5)
         )",
    )
    .execute(&pool)
    .await
    .context("distance to protected areas")?;

    sqlx::query(
        "UPDATE sites.candidates c
         SET dist_dam_km = LEAST(
             (
                 SELECT min(ST_Distance(c.geom::geography, d.geom::geography)) / 1000.0
                 FROM ref.dams_existing d
                 WHERE ST_DWithin(c.geom, d.geom, 0.5)
             ),
             (
                 SELECT min(ST_Distance(c.geom::geography, h.geom::geography)) / 1000.0
                 FROM ref.hydro_plants h
                 WHERE ST_DWithin(c.geom, h.geom, 0.5)
             )
         )",
    )
    .execute(&pool)
    .await
    .context("distance to existing dams/plants")?;

    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id,
                COALESCE(score_technical, 0) AS technical,
                COALESCE(score_economic, 0) AS economic,
                COALESCE(score_social, 80) AS social,
                dist_dam_km,
                protected_overlap
         FROM sites.candidates",
    )
    .fetch_all(&pool)
    .await?;

    let mut ids = Vec::with_capacity(rows.len());
    let mut ecological = Vec::with_capacity(rows.len());
    let mut totals = Vec::with_capacity(rows.len());
    let mut statuses: Vec<String> = Vec::with_capacity(rows.len());
    let mut excluded = 0u64;
    let mut overlap = 0u64;

    for row in &rows {
        let eco = if row.protected_overlap {
            overlap += 1;
            ECO_PROTECTED
        } else {
            ECO_DEFAULT
        };
        let total = 0.35 * row.technical + 0.30 * row.economic + 0.20 * eco + 0.15 * row.social;
        let status = match row.dist_dam_km {
            Some(distance) if distance < DAM_BUFFER_KM => {
                excluded += 1;
                "excluded"
            }
            _ => "candidate",
        };

        ids.push(row.id);
        ecological.push(eco);
        totals.push(total);
        statuses.push(status.to_string());
    }

    for chunk in 0..ids.len().max(1).div_ceil(20_000) {
        let start = chunk * 20_000;
        let end = (start + 20_000).min(ids.len());
        if start >= end {
            break;
        }
        sqlx::query(
            "UPDATE sites.candidates AS c
             SET score_ecological = v.ecological,
                 score_total = v.total,
                 status = v.status
             FROM (
                 SELECT unnest($1::bigint[]) AS id,
                        unnest($2::double precision[]) AS ecological,
                        unnest($3::double precision[]) AS total,
                        unnest($4::text[]) AS status
             ) AS v
             WHERE c.id = v.id",
        )
        .bind(&ids[start..end])
        .bind(&ecological[start..end])
        .bind(&totals[start..end])
        .bind(&statuses[start..end])
        .execute(&pool)
        .await?;
    }

    let stats = serde_json::json!({
        "candidates": rows.len(),
        "protected_overlap": overlap,
        "excluded_near_dam": excluded,
    });
    sqlx::query(
        "INSERT INTO etl.runs (stage, status, finished_at, stats) VALUES ($1, 'ok', now(), $2::jsonb)",
    )
    .bind("score_constraints")
    .bind(serde_json::to_string(&stats)?)
    .execute(&pool)
    .await?;

    println!(
        "score: {} кандидатов, в ООПТ {}, исключено у существующих плотин {}",
        rows.len(),
        overlap,
        excluded
    );
    Ok(())
}
