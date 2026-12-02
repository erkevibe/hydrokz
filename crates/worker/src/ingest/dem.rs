use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use hydrokz_common::{db, Config};

use crate::raster::{self, KAZAKHSTAN_BBOX};

const STEP_DEG: f64 = 1.0 / 240.0; // 15 arc-seconds

struct Product {
    name: &'static str,
    nodata: f32,
    is_nodata: fn(f32) -> bool,
}

pub async fn run(cfg: &Config) -> Result<()> {
    let extracted = Path::new(&cfg.data_dir).join("extracted");
    let out_dir = Path::new(&cfg.data_dir).join("processed");

    let products = [
        Product {
            name: "dem",
            nodata: -32768.0,
            is_nodata: |v| v <= -32000.0 || v >= 32000.0,
        },
        Product {
            name: "dir",
            nodata: 0.0,
            is_nodata: |v| v == 0.0 || v == 255.0,
        },
        Product {
            name: "acc",
            nodata: 0.0,
            is_nodata: |v| v == 0.0 || v > 4.0e9,
        },
    ];

    let mut summaries = Vec::new();

    for product in products {
        let Product {
            name: product_name,
            nodata,
            is_nodata,
        } = product;
        let mut grid = raster::grid_for_bbox(KAZAKHSTAN_BBOX, STEP_DEG, nodata);
        let mut sources: Vec<PathBuf> = Vec::new();
        let mut failed_tiles = 0u64;

        for region in ["eu", "as"] {
            let stem = format!("hyd_{region}_{product_name}_15s");
            let path = extracted.join(&stem).join(format!("{stem}.tif"));
            if !path.exists() {
                tracing::warn!(path = %path.display(), "raster tile missing, skipping");
                continue;
            }

            let (written, failed) = raster::paint_geotiff(&mut grid, &path, &is_nodata)
                .with_context(|| format!("paint {} into KZ grid", path.display()))?;
            tracing::info!(
                product = product_name,
                region,
                written,
                failed,
                "painted raster tile"
            );
            failed_tiles += failed;
            sources.push(path);
        }

        if sources.is_empty() {
            anyhow::bail!("no source rasters found for {product_name}");
        }

        let name = format!("kz_{product_name}_15s");
        let meta = raster::write_grid(&grid, &out_dir, &name, &sources)?;

        println!(
            "{name}: {}x{} px, valid={}, min={:?}, max={:?}",
            meta.width, meta.height, meta.valid_cells, meta.min_value, meta.max_value
        );

        summaries.push(serde_json::json!({
            "product": product_name,
            "width": meta.width,
            "height": meta.height,
            "valid_cells": meta.valid_cells,
            "min": meta.min_value,
            "max": meta.max_value,
            "failed_tiles": failed_tiles,
        }));
    }

    let pool = db::connect(&cfg.database_url).await?;
    let stats = serde_json::json!({ "products": summaries });
    sqlx::query(
        "INSERT INTO etl.runs (stage, status, finished_at, stats) VALUES ($1, 'ok', now(), $2::jsonb)",
    )
    .bind("ingest_dem")
    .bind(serde_json::to_string(&stats)?)
    .execute(&pool)
    .await?;

    Ok(())
}
