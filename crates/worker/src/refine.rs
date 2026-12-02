use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use hydrokz_common::{db, Config};

use crate::raster::{self, Bbox, Grid};

const RESERVOIR_HEIGHTS: [f64; 4] = [5.0, 10.0, 20.0, 40.0];
const CF: f64 = 0.45;

#[derive(sqlx::FromRow)]
struct RefineTarget {
    id: i64,
    lon: f64,
    lat: f64,
    q_mean: Option<f64>,
    q90: Option<f64>,
    head15: Option<f64>,
    wkt: String,
    score_economic: Option<f64>,
    score_ecological: Option<f64>,
    score_social: Option<f64>,
}

struct Reservoir {
    height: f64,
    area_ha: f64,
    volume_m3: f64,
    wkt: String,
}

/// Refine top candidates on Copernicus GLO-30 and estimate reservoirs.
pub async fn run(cfg: &Config, top: usize) -> Result<()> {
    let pool = db::connect(&cfg.database_url).await?;
    let tile_dir = Path::new(&cfg.data_dir).join("raw").join("glo30");

    let targets: Vec<RefineTarget> = sqlx::query_as(
        "SELECT c.id, ST_X(c.geom) AS lon, ST_Y(c.geom) AS lat,
                s.q_mean, COALESCE(s.q90, 0.15 * s.q_mean) AS q90,
                COALESCE(c.h_net_m, s.head_5km_m) AS head15, ST_AsText(s.geom) AS wkt,
                c.score_economic, c.score_ecological, c.score_social
         FROM sites.candidates c
         JOIN hydro.streams s ON s.id = c.stream_id
         ORDER BY c.score_total DESC NULLS LAST
         LIMIT $1",
    )
    .bind(top as i64)
    .fetch_all(&pool)
    .await
    .context("load candidates for refinement")?;

    tracing::info!(targets = targets.len(), "refining candidates on GLO-30");

    let mut downloaded: Vec<PathBuf> = Vec::new();
    let mut refined = 0u64;
    let mut failed = 0u64;

    for (index, target) in targets.iter().enumerate() {
        match refine_one(&pool, target, &tile_dir, &mut downloaded).await {
            Ok(true) => refined += 1,
            Ok(false) => failed += 1,
            Err(error) => {
                failed += 1;
                tracing::warn!(candidate = target.id, ?error, "refinement failed");
            }
        }

        if (index + 1) % 10 == 0 {
            tracing::info!(done = index + 1, refined, failed, "refining");
        }
    }

    let stats = serde_json::json!({
        "targets": targets.len(),
        "refined": refined,
        "failed": failed,
        "tiles": downloaded.iter().collect::<std::collections::HashSet<_>>().len(),
    });
    sqlx::query(
        "INSERT INTO etl.runs (stage, status, finished_at, stats) VALUES ($1, 'ok', now(), $2::jsonb)",
    )
    .bind("refine")
    .bind(serde_json::to_string(&stats)?)
    .execute(&pool)
    .await?;

    println!(
        "refine: уточнено {refined} из {}, ошибок {}, тайлов {}",
        targets.len(),
        failed,
        downloaded.len()
    );
    Ok(())
}

async fn refine_one(
    pool: &sqlx::PgPool,
    target: &RefineTarget,
    tile_dir: &Path,
    downloaded: &mut Vec<PathBuf>,
) -> Result<bool> {
    let points = parse_points(&target.wkt);
    if points.is_empty() {
        return Ok(false);
    }

    let (min_lon, max_lon, min_lat, max_lat) = bbox_of(&points);
    let bbox = Bbox {
        min_lon: min_lon - 0.05,
        min_lat: min_lat - 0.05,
        max_lon: max_lon + 0.05,
        max_lat: max_lat + 0.05,
    };

    let tiles = tiles_for_bbox(bbox);
    let mut paths = Vec::new();
    for (lat, lon) in tiles {
        let path = ensure_tile(tile_dir, lat, lon)?;
        if !paths.contains(&path) {
            downloaded.push(path.clone());
            paths.push(path);
        }
    }

    let anchor = ensure_tile(
        tile_dir,
        target.lat.floor() as i32,
        target.lon.floor() as i32,
    )?;
    let anchor_geo = raster::read_geotransform(&anchor)?;
    let mut grid = raster::grid_for_bbox_xy(bbox, anchor_geo.sx, anchor_geo.sy, -9999.0);
    for path in &paths {
        let geo = raster::read_geotransform(path)?;
        if (geo.sx - anchor_geo.sx).abs() > 1e-9 || (geo.sy - anchor_geo.sy).abs() > 1e-9 {
            tracing::debug!(path = %path.display(), "skipping tile with different pixel size");
            continue;
        }
        raster::paint_geotiff(&mut grid, path, &|v| v <= -1000.0 || v.is_nan())
            .with_context(|| format!("paint {}", path.display()))?;
    }

    let Some(dam_z) = grid.sample(target.lon, target.lat).map(f64::from) else {
        return Ok(false);
    };

    let head = refined_head(&grid, &points, target.lon, target.lat)
        .filter(|head| *head > 5.0 && *head < 2500.0)
        .or(target.head15)
        .unwrap_or(0.0);

    let Some(q_mean) = target.q_mean else {
        return Ok(false);
    };

    let p_inst = 8.3 * q_mean * head / 1000.0;
    let p_firm = 8.3 * target.q90.unwrap_or(0.0) * head / 1000.0;
    let e_gwh = p_inst * 8760.0 * CF / 1000.0;

    let p = p_inst.max(0.001);
    let power_part = ((p.log10() + 1.0) / 3.0).clamp(0.0, 1.0) * 100.0;
    let head_part = (head / 200.0).clamp(0.0, 1.0) * 100.0;
    let flow_part = (q_mean / 50.0).clamp(0.0, 1.0) * 100.0;
    let technical = 0.55 * power_part + 0.25 * head_part + 0.20 * flow_part;
    let economic = target.score_economic.unwrap_or(0.0);
    let ecological = target.score_ecological.unwrap_or(70.0);
    let social = target.score_social.unwrap_or(80.0);
    let total = 0.35 * technical + 0.30 * economic + 0.20 * ecological + 0.15 * social;

    let reservoirs = estimate_reservoirs(&grid, target.lon, target.lat, dam_z);
    let area_10 = reservoirs
        .iter()
        .find(|r| (r.height - 10.0).abs() < f64::EPSILON)
        .map(|r| r.area_ha)
        .unwrap_or(0.0);

    sqlx::query("DELETE FROM sites.reservoirs WHERE candidate_id = $1")
        .bind(target.id)
        .execute(pool)
        .await?;

    for reservoir in &reservoirs {
        sqlx::query(
            "INSERT INTO sites.reservoirs (candidate_id, dam_h_m, area_ha, volume_m3, geom)
             VALUES ($1, $2, $3, $4, ST_GeomFromText($5, 4326))",
        )
        .bind(target.id)
        .bind(reservoir.height)
        .bind(reservoir.area_ha)
        .bind(reservoir.volume_m3)
        .bind(&reservoir.wkt)
        .execute(pool)
        .await?;
    }

    sqlx::query(
        "UPDATE sites.candidates
         SET h_net_m = $2, p_inst_mw = $3, p_firm_mw = $4, e_gwh = $5,
             reservoir_ha = $6, confidence = 'medium',
             score_technical = $7, score_total = $8
         WHERE id = $1",
    )
    .bind(target.id)
    .bind(head)
    .bind(p_inst)
    .bind(p_firm)
    .bind(e_gwh)
    .bind(area_10)
    .bind(technical)
    .bind(total)
    .execute(pool)
    .await?;

    Ok(true)
}

fn parse_points(wkt: &str) -> Vec<(f64, f64)> {
    let cleaned = wkt.replace(['(', ')'], ",");
    cleaned
        .split(',')
        .filter_map(|token| {
            let mut parts = token.split_whitespace();
            let lon: f64 = parts.next()?.parse().ok()?;
            let lat: f64 = parts.next()?.parse().ok()?;
            Some((lon, lat))
        })
        .collect()
}

fn bbox_of(points: &[(f64, f64)]) -> (f64, f64, f64, f64) {
    let mut min_lon = f64::INFINITY;
    let mut max_lon = f64::NEG_INFINITY;
    let mut min_lat = f64::INFINITY;
    let mut max_lat = f64::NEG_INFINITY;
    for (lon, lat) in points {
        min_lon = min_lon.min(*lon);
        max_lon = max_lon.max(*lon);
        min_lat = min_lat.min(*lat);
        max_lat = max_lat.max(*lat);
    }
    (min_lon, max_lon, min_lat, max_lat)
}

fn tiles_for_bbox(bbox: Bbox) -> Vec<(i32, i32)> {
    let mut tiles = Vec::new();
    let lat0 = bbox.min_lat.floor() as i32;
    let lat1 = bbox.max_lat.floor() as i32;
    let lon0 = bbox.min_lon.floor() as i32;
    let lon1 = bbox.max_lon.floor() as i32;
    for lat in lat0..=lat1 {
        for lon in lon0..=lon1 {
            tiles.push((lat, lon));
        }
    }
    tiles
}

fn tile_name(lat: i32, lon: i32) -> String {
    let ns = if lat >= 0 { 'N' } else { 'S' };
    let ew = if lon >= 0 { 'E' } else { 'W' };
    format!(
        "Copernicus_DSM_COG_10_{ns}{:02}_00_{ew}{:03}_00_DEM",
        lat.abs(),
        lon.abs()
    )
}

fn ensure_tile(dir: &Path, lat: i32, lon: i32) -> Result<PathBuf> {
    let name = tile_name(lat, lon);
    let path = dir.join(&name).join(format!("{name}.tif"));
    if path.exists() && std::fs::metadata(&path)?.len() > 1_000_000 {
        return Ok(path);
    }

    let url = format!("https://copernicus-dem-30m.s3.eu-central-1.amazonaws.com/{name}/{name}.tif");
    tracing::info!(%url, "downloading GLO-30 tile");

    let response = ureq::get(&url)
        .call()
        .with_context(|| format!("download {url}"))?;
    std::fs::create_dir_all(path.parent().unwrap_or(dir))?;

    let tmp = path.with_extension("part");
    let mut reader = response.into_reader();
    let mut file = std::fs::File::create(&tmp)?;
    std::io::copy(&mut reader, &mut file)?;
    drop(file);
    std::fs::rename(&tmp, &path)?;

    Ok(path)
}

fn refined_head(grid: &Grid, points: &[(f64, f64)], dam_lon: f64, dam_lat: f64) -> Option<f64> {
    let start = points
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let da = (a.0 - dam_lon).powi(2) + (a.1 - dam_lat).powi(2);
            let db = (b.0 - dam_lon).powi(2) + (b.1 - dam_lat).powi(2);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })?
        .0;

    let target = point_at_distance(points, start, 5000.0)?;
    let z_dam = grid.sample(dam_lon, dam_lat)?;
    let z_target = grid.sample(target.0, target.1)?;

    Some((f64::from(z_dam) - f64::from(z_target)).max(0.0))
}

fn point_at_distance(points: &[(f64, f64)], start: usize, distance_m: f64) -> Option<(f64, f64)> {
    let mut remaining = distance_m;
    for index in start..points.len().saturating_sub(1) {
        let (lon1, lat1) = points[index];
        let (lon2, lat2) = points[index + 1];
        let segment = haversine_m(lon1, lat1, lon2, lat2);
        if segment <= 0.0 {
            continue;
        }
        if segment >= remaining {
            let t = remaining / segment;
            return Some((lon1 + (lon2 - lon1) * t, lat1 + (lat2 - lat1) * t));
        }
        remaining -= segment;
    }
    None
}

fn haversine_m(lon1: f64, lat1: f64, lon2: f64, lat2: f64) -> f64 {
    const R: f64 = 6_371_000.0;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon / 2.0).sin().powi(2);
    2.0 * R * a.sqrt().asin()
}

fn estimate_reservoirs(grid: &Grid, lon: f64, lat: f64, dam_z: f64) -> Vec<Reservoir> {
    RESERVOIR_HEIGHTS
        .iter()
        .filter_map(|height| flood(grid, lon, lat, dam_z, *height))
        .collect()
}

fn flood(grid: &Grid, lon: f64, lat: f64, dam_z: f64, height: f64) -> Option<Reservoir> {
    let start_col = ((lon - grid.geo.x0) / grid.geo.sx).floor() as i64;
    let start_row = ((grid.geo.y0 - lat) / grid.geo.sy).floor() as i64;
    if start_col < 0
        || start_row < 0
        || start_col >= grid.width as i64
        || start_row >= grid.height as i64
    {
        return None;
    }

    let spill = dam_z + height;
    let min_z = dam_z - 0.5;
    let start = (start_col as usize, start_row as usize);
    let mut visited = vec![false; grid.width as usize * grid.height as usize];
    let mut queue = VecDeque::new();
    let mut cells: Vec<(f64, f64, f64)> = Vec::new();

    visited[start_row as usize * grid.width as usize + start_col as usize] = true;
    queue.push_back(start);

    let dx_m = 111_320.0 * lat.to_radians().cos() * grid.geo.sx;
    let dy_m = 110_540.0 * grid.geo.sy;
    let max_cells = (5_000.0 / dx_m.max(1.0)).ceil() as i64;

    while let Some((col, row)) = queue.pop_front() {
        if (col as i64 - start_col).abs() > max_cells || (row as i64 - start_row).abs() > max_cells
        {
            continue;
        }

        let z = grid.data[row * grid.width as usize + col];
        if z == grid.nodata || z.is_nan() {
            continue;
        }
        let z = f64::from(z);
        if z < min_z || z > spill {
            continue;
        }

        let cell_lon = grid.geo.x0 + (col as f64 + 0.5) * grid.geo.sx;
        let cell_lat = grid.geo.y0 - (row as f64 + 0.5) * grid.geo.sy;
        let cell_area = (111_320.0 * cell_lat.to_radians().cos() * grid.geo.sx) * dy_m;

        cells.push((cell_lon, cell_lat, cell_area));

        for (dc, dr) in [
            (-1i64, -1i64),
            (0, -1),
            (1, -1),
            (-1, 0),
            (1, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
        ] {
            let nc = col as i64 + dc;
            let nr = row as i64 + dr;
            if nc < 0 || nr < 0 || nc >= grid.width as i64 || nr >= grid.height as i64 {
                continue;
            }
            let index = nr as usize * grid.width as usize + nc as usize;
            if !visited[index] {
                visited[index] = true;
                queue.push_back((nc as usize, nr as usize));
            }
        }
    }

    if cells.is_empty() {
        return None;
    }

    let area_m2: f64 = cells.iter().map(|(_, _, area)| area).sum();
    let volume_m3: f64 = cells
        .iter()
        .map(|(cell_lon, cell_lat, area)| {
            let col = ((cell_lon - grid.geo.x0) / grid.geo.sx).floor() as usize;
            let row = ((grid.geo.y0 - *cell_lat) / grid.geo.sy).floor() as usize;
            let z = f64::from(grid.data[row * grid.width as usize + col]);
            (spill - z).max(0.0) * area
        })
        .sum();

    let hull = convex_hull(cells.iter().map(|(lon, lat, _)| (*lon, *lat)).collect());
    let wkt = polygon_wkt(&hull)?;

    Some(Reservoir {
        height,
        area_ha: area_m2 / 10_000.0,
        volume_m3,
        wkt,
    })
}

fn convex_hull(mut points: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    points.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    points.dedup();
    if points.len() < 3 {
        return points;
    }

    let mut lower: Vec<(f64, f64)> = Vec::new();
    for point in &points {
        while lower.len() >= 2
            && cross(lower[lower.len() - 2], lower[lower.len() - 1], *point) <= 0.0
        {
            lower.pop();
        }
        lower.push(*point);
    }

    let mut upper: Vec<(f64, f64)> = Vec::new();
    for point in points.iter().rev() {
        while upper.len() >= 2
            && cross(upper[upper.len() - 2], upper[upper.len() - 1], *point) <= 0.0
        {
            upper.pop();
        }
        upper.push(*point);
    }

    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn cross(o: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

fn polygon_wkt(hull: &[(f64, f64)]) -> Option<String> {
    if hull.len() < 3 {
        return None;
    }
    let mut wkt = String::from("MULTIPOLYGON(((");
    for (index, (lon, lat)) in hull.iter().enumerate() {
        if index > 0 {
            wkt.push(',');
        }
        wkt.push_str(&format!("{lon:.6} {lat:.6}"));
    }
    if let Some((lon, lat)) = hull.first() {
        wkt.push_str(&format!(",{lon:.6} {lat:.6}"));
    }
    wkt.push_str(")))");
    Some(wkt)
}
