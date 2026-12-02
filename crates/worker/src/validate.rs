use std::fmt::Write as _;
use std::io::Write as _;

use anyhow::Result;
use hydrokz_common::{db, Config};

const MATCH_RADIUS_KM: f64 = 15.0;

/// Compare generated candidates with known hydropower plants.
pub async fn run(cfg: &Config) -> Result<()> {
    let pool = db::connect(&cfg.database_url).await?;

    let plants: Vec<(i64, String, Option<f64>, f64, f64)> = sqlx::query_as(
        "SELECT id, name, capacity_mw, ST_X(geom), ST_Y(geom)
         FROM ref.hydro_plants
         WHERE source = 'manual'
         ORDER BY capacity_mw DESC NULLS LAST",
    )
    .fetch_all(&pool)
    .await?;

    let mut report = String::new();
    writeln!(report, "# Валидация\n")?;
    writeln!(
        report,
        "Сгенерировано: проверка попадания кандидатов в 15 км от известных ГЭС.\n"
    )?;
    writeln!(
        report,
        "| ГЭС | Мощность, МВт | Ближайший кандидат, км | Найдена |"
    )?;
    writeln!(report, "|---|---:|---:|---|")?;

    let mut found = 0u64;
    for (_, name, capacity, lon, lat) in &plants {
        let distance: Option<f64> = sqlx::query_scalar(
            "SELECT min(ST_Distance(geom::geography, ST_SetSRID(ST_MakePoint($1, $2), 4326)::geography)) / 1000.0
             FROM sites.candidates
             WHERE ST_DWithin(geom, ST_SetSRID(ST_MakePoint($1, $2), 4326), 0.5)",
        )
        .bind(lon)
        .bind(lat)
        .fetch_one(&pool)
        .await?;

        let hit = distance.is_some_and(|d| d <= MATCH_RADIUS_KM);
        if hit {
            found += 1;
        }
        writeln!(
            report,
            "| {} | {} | {} | {} |",
            name,
            capacity
                .map(|c| format!("{c:.0}"))
                .unwrap_or_else(|| "—".into()),
            distance
                .map(|d| format!("{d:.1}"))
                .unwrap_or_else(|| ">50".into()),
            if hit { "да" } else { "нет" }
        )?;
    }

    writeln!(report)?;
    writeln!(report, "## Recall@N\n")?;
    writeln!(report, "| N | Найдено из эталона | Recall |")?;
    writeln!(report, "|---:|---:|---:|")?;

    for n in [50usize, 200, 500] {
        let hits: Vec<(String, Option<f64>)> = sqlx::query_as(
            "WITH top AS (
                 SELECT geom FROM sites.candidates
                 ORDER BY score_total DESC NULLS LAST
                 LIMIT $1
             )
             SELECT h.name,
                    min(ST_Distance(h.geom::geography, t.geom::geography)) / 1000.0 AS km
             FROM ref.hydro_plants h
             CROSS JOIN top t
             WHERE h.source = 'manual'
             GROUP BY h.id, h.name
             ORDER BY 1",
        )
        .bind(n as i64)
        .fetch_all(&pool)
        .await?;

        let hit_count = hits
            .iter()
            .filter(|(_, km)| km.is_some_and(|d| d <= MATCH_RADIUS_KM))
            .count();
        writeln!(
            report,
            "| {} | {} | {:.0}% |",
            n,
            hit_count,
            if plants.is_empty() {
                0.0
            } else {
                100.0 * hit_count as f64 / plants.len() as f64
            }
        )?;
        println!("recall@{n}: {hit_count}/{}", plants.len());
    }

    let protected_top: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (
             SELECT protected_overlap FROM sites.candidates
             ORDER BY score_total DESC NULLS LAST
             LIMIT 50
         ) t WHERE protected_overlap",
    )
    .fetch_one(&pool)
    .await?;
    writeln!(
        report,
        "\nВ топ-50 кандидатов внутри ООПТ: {protected_top}.\n"
    )?;

    std::fs::create_dir_all("docs")?;
    let mut file = std::fs::File::create("docs/validation-report.md")?;
    file.write_all(report.as_bytes())?;

    println!("validation: найдено {found}/{} эталонных ГЭС", plants.len());
    Ok(())
}
