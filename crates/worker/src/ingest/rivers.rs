use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use dbase::FieldValue;
use hydrokz_common::{db, Config};
use shapefile::Shape;
use sqlx::{PgPool, Postgres, QueryBuilder};

struct StreamRow {
    wkt: String,
    hydriv_id: Option<i64>,
    next_down: Option<i64>,
    dist_dn_km: Option<f64>,
    main_riv: Option<i64>,
    strahler: Option<i16>,
    area_km2: Option<f64>,
    q_mean: Option<f64>,
    length_m: Option<f64>,
}

/// Load HydroRIVERS reaches from the EU, AS and AR regions into PostGIS.
pub async fn run(cfg: &Config) -> Result<()> {
    let base = Path::new(&cfg.data_dir).join("extracted");
    let mut paths: Vec<PathBuf> = Vec::new();

    for region in ["eu", "as", "si"] {
        let stem = format!("HydroRIVERS_v10_{region}");
        let path = base
            .join(format!("{stem}_shp"))
            .join(format!("{stem}_shp"))
            .join(format!("{stem}.shp"));
        if path.exists() {
            paths.push(path);
        } else {
            tracing::warn!(region, "HydroRIVERS region missing, skipping");
        }
    }

    if paths.is_empty() {
        anyhow::bail!("no HydroRIVERS shapefiles found in {}", base.display());
    }

    let pool = db::connect(&cfg.database_url).await?;
    sqlx::query("TRUNCATE hydro.streams RESTART IDENTITY CASCADE")
        .execute(&pool)
        .await?;

    let mut rows: Vec<StreamRow> = Vec::with_capacity(400);
    let mut seen: HashSet<i64> = HashSet::new();
    let mut read = 0u64;
    let mut kept = 0u64;
    let mut sample_logged = false;

    for path in &paths {
        tracing::info!(path = %path.display(), "reading HydroRIVERS region");
        let mut reader = shapefile::Reader::from_path(path)
            .with_context(|| format!("open {}", path.display()))?;

        for item in reader.iter_shapes_and_records() {
            let (shape, record) = item.context("read shapefile record")?;
            read += 1;

            if read.is_multiple_of(100_000) {
                tracing::info!(read, kept, "scanning HydroRIVERS");
            }

            let Shape::Polyline(polyline) = shape else {
                continue;
            };

            let bbox = polyline.bbox();
            let x = bbox.x_range();
            let y = bbox.y_range();
            if x[1] < 46.0 || x[0] > 88.0 || y[1] < 40.0 || y[0] > 56.0 {
                continue;
            }
            if polyline.parts().iter().all(|part| part.len() < 2) {
                continue;
            }

            let hydriv_id = number(&record, "HYRIV_ID").map(|v| v as i64);
            if let Some(id) = hydriv_id {
                if !seen.insert(id) {
                    continue;
                }
            }

            if !sample_logged {
                sample_logged = true;
                tracing::info!(
                    q_mean = ?number(&record, "DIS_AV_CMS"),
                    area_km2 = ?number(&record, "UPLAND_SKM"),
                    strahler = ?number(&record, "ORD_STRA"),
                    "sample HydroRIVERS record"
                );
            }

            rows.push(StreamRow {
                wkt: polyline_wkt(&polyline),
                hydriv_id,
                next_down: number(&record, "NEXT_DOWN").map(|v| v as i64),
                dist_dn_km: number(&record, "DIST_DN_KM"),
                main_riv: number(&record, "MAIN_RIV").map(|v| v as i64),
                strahler: number(&record, "ORD_STRA").map(|v| v as i16),
                area_km2: number(&record, "UPLAND_SKM"),
                q_mean: number(&record, "DIS_AV_CMS"),
                length_m: number(&record, "LENGTH_KM").map(|v| v * 1000.0),
            });

            if rows.len() >= 400 {
                let n = rows.len();
                insert_batch(&pool, &rows).await?;
                kept += n as u64;
                rows.clear();
            }
        }
    }

    if !rows.is_empty() {
        let n = rows.len();
        insert_batch(&pool, &rows).await?;
        kept += n as u64;
    }

    if kept == 0 {
        anyhow::bail!("no HydroRIVERS reaches fell inside the KZ bounding box");
    }

    let stats = serde_json::json!({ "read": read, "inserted": kept, "regions": paths.len() });
    sqlx::query(
        "INSERT INTO etl.runs (stage, status, finished_at, stats) VALUES ($1, 'ok', now(), $2::jsonb)",
    )
    .bind("ingest_rivers")
    .bind(serde_json::to_string(&stats)?)
    .execute(&pool)
    .await?;

    println!("HydroRIVERS: scanned {read}, inserted {kept} reaches");
    Ok(())
}

async fn insert_batch(pool: &PgPool, rows: &[StreamRow]) -> Result<()> {
    let mut builder = QueryBuilder::<Postgres>::new(
        "INSERT INTO hydro.streams \
         (geom, hydriv_id, next_down, dist_dn_km, main_riv, strahler, area_km2, q_mean, q90, slope, length_m, transboundary) ",
    );

    builder.push_values(rows, |mut b, row| {
        b.push("ST_GeomFromText(");
        b.push_bind_unseparated(row.wkt.clone());
        b.push_unseparated(", 4326)");
        b.push_bind(row.hydriv_id);
        b.push_bind(row.next_down);
        b.push_bind(row.dist_dn_km);
        b.push_bind(row.main_riv);
        b.push_bind(row.strahler);
        b.push_bind(row.area_km2);
        b.push_bind(row.q_mean);
        b.push("NULL::double precision");
        b.push("NULL::double precision");
        b.push_bind(row.length_m);
        b.push_bind(false);
    });

    builder.build().execute(pool).await?;
    Ok(())
}

fn number(record: &dbase::Record, field: &str) -> Option<f64> {
    match record.get(field)? {
        FieldValue::Numeric(value) => *value,
        FieldValue::Double(value) => Some(*value),
        FieldValue::Float(value) => value.map(f64::from),
        FieldValue::Integer(value) => Some(f64::from(*value)),
        FieldValue::Currency(value) => Some(*value),
        _ => None,
    }
}

fn polyline_wkt(polyline: &shapefile::Polyline) -> String {
    let mut wkt = String::with_capacity(polyline.total_point_count() * 22 + 24);
    wkt.push_str("MULTILINESTRING(");

    for (part_index, part) in polyline.parts().iter().enumerate() {
        if part_index > 0 {
            wkt.push(',');
        }
        wkt.push('(');
        for (point_index, point) in part.iter().enumerate() {
            if point_index > 0 {
                wkt.push(',');
            }
            wkt.push_str(&format!("{:.5} {:.5}", point.x, point.y));
        }
        wkt.push(')');
    }

    wkt.push(')');
    wkt
}
