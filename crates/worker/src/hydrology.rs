use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use hydrokz_common::{db, Config};

use crate::raster;

#[derive(sqlx::FromRow)]
struct Segment {
    id: i64,
    hydriv_id: Option<i64>,
    next_down: Option<i64>,
    dist_dn_km: Option<f64>,
    q_mean: Option<f64>,
    area_km2: Option<f64>,
    length_m: Option<f64>,
    lon1: Option<f64>,
    lat1: Option<f64>,
    lon2: Option<f64>,
    lat2: Option<f64>,
}

struct Metric {
    id: i64,
    q90: f64,
    slope: f64,
    head_5km: f64,
    slope_5km: f64,
    runoff: f64,
    regime: &'static str,
}

const HEAD_WINDOW_KM: f64 = 5.0;
const Q90_RATIO: f64 = 0.15;

/// Drop over `take_km` of a reach, assuming a linear elevation profile.
fn drop_fraction(z_from: f64, z_to: f64, length_km: f64, take_km: f64) -> f64 {
    if length_km <= 0.0 || take_km <= 0.0 {
        return 0.0;
    }
    (z_from - z_to).max(0.0) * (take_km / length_km).min(1.0)
}

/// Enrich the stream network with DEM-derived slope/head and low-flow estimates.
pub async fn run(cfg: &Config) -> Result<()> {
    let processed = Path::new(&cfg.data_dir).join("processed");
    let dem = raster::load_grid(&processed, "kz_dem_15s").context("load KZ DEM")?;
    tracing::info!(width = dem.width, height = dem.height, "DEM loaded");

    let pool = db::connect(&cfg.database_url).await?;
    let segments: Vec<Segment> = sqlx::query_as(
        "SELECT id, hydriv_id, next_down, dist_dn_km, q_mean, area_km2, length_m,
                ST_X(ST_StartPoint(ST_GeometryN(ST_Multi(geom), 1))) AS lon1,
                ST_Y(ST_StartPoint(ST_GeometryN(ST_Multi(geom), 1))) AS lat1,
                ST_X(ST_EndPoint(ST_GeometryN(ST_Multi(geom), ST_NumGeometries(ST_Multi(geom))))) AS lon2,
                ST_Y(ST_EndPoint(ST_GeometryN(ST_Multi(geom), ST_NumGeometries(ST_Multi(geom))))) AS lat2
         FROM hydro.streams",
    )
    .fetch_all(&pool)
    .await
    .context("load stream network")?;

    let mut by_hydriv: HashMap<i64, usize> = HashMap::with_capacity(segments.len());
    for (index, segment) in segments.iter().enumerate() {
        if let Some(id) = segment.hydriv_id {
            by_hydriv.insert(id, index);
        }
    }

    let mut elev_start: Vec<Option<f64>> = vec![None; segments.len()];
    let mut elev_end: Vec<Option<f64>> = vec![None; segments.len()];
    for (index, segment) in segments.iter().enumerate() {
        if let (Some(lon), Some(lat)) = (segment.lon1, segment.lat1) {
            elev_start[index] = dem.sample(lon, lat).map(f64::from);
        }
        if let (Some(lon), Some(lat)) = (segment.lon2, segment.lat2) {
            elev_end[index] = dem.sample(lon, lat).map(f64::from);
        }
    }

    let mut metrics = Vec::with_capacity(segments.len());
    let mut without_dem = 0u64;
    let mut head_gt_10 = 0u64;
    let mut head_gt_30 = 0u64;
    let mut head_gt_100 = 0u64;
    let mut max_head = 0.0f64;

    for (index, segment) in segments.iter().enumerate() {
        let Some(q_mean) = segment.q_mean else {
            continue;
        };
        let (Some(z_start), Some(z_end)) = (elev_start[index], elev_end[index]) else {
            without_dem += 1;
            continue;
        };

        let length_km = (segment.length_m.unwrap_or(0.0) / 1000.0).max(0.001);
        let own_drop = (z_start - z_end).max(0.0);
        let slope = own_drop / (length_km * 1000.0);

        // Head over the first 5 km of channel, interpolating within reaches so
        // long reaches are not credited with their entire drop.
        let mut remaining = HEAD_WINDOW_KM;
        let own_take = remaining.min(length_km);
        let mut head = drop_fraction(z_start, z_end, length_km, own_take);
        remaining -= own_take;

        let mut current = index;
        let mut guard = 0;
        while remaining > 1e-6 && guard < 128 {
            guard += 1;
            let reach = &segments[current];
            let Some(&next) = reach.next_down.and_then(|id| by_hydriv.get(&id)) else {
                break;
            };

            let gap = reach.dist_dn_km.unwrap_or(0.0).max(0.0);
            let take_gap = remaining.min(gap);
            remaining -= take_gap;
            if remaining <= 1e-6 {
                break;
            }

            let next_km = (segments[next].length_m.unwrap_or(0.0) / 1000.0).max(0.001);
            let take = remaining.min(next_km);
            if let (Some(from), Some(to)) = (elev_start[next], elev_end[next]) {
                head += drop_fraction(from, to, next_km, take);
            }
            remaining -= take;
            current = next;
        }

        max_head = max_head.max(head);
        if head >= 10.0 {
            head_gt_10 += 1;
        }
        if head >= 30.0 {
            head_gt_30 += 1;
        }
        if head >= 100.0 {
            head_gt_100 += 1;
        }

        let area_km2 = segment.area_km2.unwrap_or(0.0);
        let runoff = if area_km2 > 0.0 {
            q_mean * 1000.0 / area_km2
        } else {
            0.0
        };
        let regime = if q_mean >= 50.0 {
            "large"
        } else if q_mean >= 5.0 {
            "medium"
        } else {
            "small"
        };

        metrics.push(Metric {
            id: segment.id,
            q90: q_mean * Q90_RATIO,
            slope,
            head_5km: head,
            slope_5km: head / (HEAD_WINDOW_KM * 1000.0),
            runoff,
            regime,
        });
    }

    for chunk in metrics.chunks(20_000) {
        let ids: Vec<i64> = chunk.iter().map(|m| m.id).collect();
        let q90: Vec<f64> = chunk.iter().map(|m| m.q90).collect();
        let slopes: Vec<f64> = chunk.iter().map(|m| m.slope).collect();
        let heads: Vec<f64> = chunk.iter().map(|m| m.head_5km).collect();
        let slopes_5: Vec<f64> = chunk.iter().map(|m| m.slope_5km).collect();
        let runoffs: Vec<f64> = chunk.iter().map(|m| m.runoff).collect();
        let regimes: Vec<String> = chunk.iter().map(|m| m.regime.to_string()).collect();

        sqlx::query(
            "UPDATE hydro.streams AS s
             SET q90 = v.q90,
                 slope = v.slope,
                 head_5km_m = v.head_5km,
                 slope_5km = v.slope_5km,
                 specific_runoff = v.runoff,
                 regime = v.regime
             FROM (
                 SELECT unnest($1::bigint[]) AS id,
                        unnest($2::double precision[]) AS q90,
                        unnest($3::double precision[]) AS slope,
                        unnest($4::double precision[]) AS head_5km,
                        unnest($5::double precision[]) AS slope_5km,
                        unnest($6::double precision[]) AS runoff,
                        unnest($7::text[]) AS regime
             ) AS v
             WHERE s.id = v.id",
        )
        .bind(ids)
        .bind(q90)
        .bind(slopes)
        .bind(heads)
        .bind(slopes_5)
        .bind(runoffs)
        .bind(regimes)
        .execute(&pool)
        .await
        .context("update stream metrics")?;
    }

    let stats = serde_json::json!({
        "segments": segments.len(),
        "updated": metrics.len(),
        "without_dem": without_dem,
        "head_gt_10m": head_gt_10,
        "head_gt_30m": head_gt_30,
        "head_gt_100m": head_gt_100,
        "max_head_5km_m": max_head,
    });

    sqlx::query(
        "INSERT INTO etl.runs (stage, status, finished_at, stats) VALUES ($1, 'ok', now(), $2::jsonb)",
    )
    .bind("hydrology")
    .bind(serde_json::to_string(&stats)?)
    .execute(&pool)
    .await?;

    println!(
        "hydrology: обновлено {} из {} сегментов, без DEM {}, напор >10 м: {}, >30 м: {}, >100 м: {}, max {:.0} м",
        metrics.len(),
        segments.len(),
        without_dem,
        head_gt_10,
        head_gt_30,
        head_gt_100,
        max_head
    );

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::drop_fraction;

    #[test]
    fn drop_fraction_interpolates_and_clamps() {
        assert!((drop_fraction(100.0, 50.0, 10.0, 5.0) - 25.0).abs() < 1e-9);
        assert!((drop_fraction(100.0, 50.0, 10.0, 20.0) - 50.0).abs() < 1e-9);
        assert!(drop_fraction(100.0, 50.0, 0.0, 5.0).abs() < 1e-9);
        assert!(drop_fraction(100.0, 150.0, 10.0, 5.0).abs() < 1e-9);
    }
}
