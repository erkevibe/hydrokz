use std::collections::BTreeMap;

use anyhow::{Context, Result};
use hydrokz_common::{db, Config};
use osmpbfreader::{OsmId, OsmObj, OsmPbfReader, Tags, Way};
use sqlx::PgPool;

const PROTECTED_BOUNDARIES: &[&str] = &["protected_area", "national_park", "nature_reserve"];

/// Load protected areas, dams and hydro plants from the OSM extract.
pub async fn run(cfg: &Config) -> Result<()> {
    let path = std::path::Path::new(&cfg.data_dir)
        .join("raw")
        .join("kazakhstan-latest.osm.pbf");
    if !path.exists() {
        anyhow::bail!("missing OSM extract: {}", path.display());
    }

    let file = std::fs::File::open(&path)?;
    let mut pbf = OsmPbfReader::new(file);
    tracing::info!("scanning OSM for protected areas, dams and plants");

    let objects = pbf
        .get_objs_and_deps(|object| match object {
            OsmObj::Way(way) => {
                is_protected(&way.tags) || is_dam(&way.tags) || is_hydro_plant(&way.tags)
            }
            OsmObj::Relation(relation) => {
                is_protected(&relation.tags) || is_hydro_plant(&relation.tags)
            }
            OsmObj::Node(node) => is_dam(&node.tags) || is_hydro_plant(&node.tags),
        })
        .context("scan OSM PBF")?;

    tracing::info!(objects = objects.len(), "OSM constraints loaded");

    let pool = db::connect(&cfg.database_url).await?;
    sqlx::query("DELETE FROM ref.protected_areas")
        .execute(&pool)
        .await?;
    sqlx::query("DELETE FROM ref.dams_existing WHERE source = 'OSM'")
        .execute(&pool)
        .await?;
    sqlx::query("DELETE FROM ref.hydro_plants WHERE source = 'OSM'")
        .execute(&pool)
        .await?;

    let mut protected_ways = 0u64;
    let mut protected_relations = 0u64;
    let mut dams = 0u64;
    let mut plants = 0u64;

    for object in objects.values() {
        match object {
            OsmObj::Way(way) => {
                if is_protected(&way.tags) && way.is_closed() {
                    if let Some(wkt) = closed_way_polygon(way, &objects) {
                        insert_protected(&pool, &way.tags, &wkt).await?;
                        protected_ways += 1;
                    }
                }
                if is_dam(&way.tags) {
                    if let Some((lon, lat)) = centroid_of_way(way, &objects) {
                        insert_dam(&pool, &way.tags, lon, lat).await?;
                        dams += 1;
                    }
                }
                if is_hydro_plant(&way.tags) {
                    if let Some((lon, lat)) = centroid_of_way(way, &objects) {
                        insert_plant(&pool, &way.tags, lon, lat).await?;
                        plants += 1;
                    }
                }
            }
            OsmObj::Node(node) => {
                if is_dam(&node.tags) {
                    insert_dam(&pool, &node.tags, node.lon(), node.lat()).await?;
                    dams += 1;
                }
                if is_hydro_plant(&node.tags) {
                    insert_plant(&pool, &node.tags, node.lon(), node.lat()).await?;
                    plants += 1;
                }
            }
            OsmObj::Relation(relation) => {
                if is_protected(&relation.tags) {
                    if let Some(wkt) = relation_lines(relation, &objects) {
                        if insert_protected_relation(&pool, &relation.tags, &wkt).await? {
                            protected_relations += 1;
                        }
                    }
                }
                if is_hydro_plant(&relation.tags) {
                    if let Some((lon, lat)) = centroid_of_relation(relation, &objects) {
                        insert_plant(&pool, &relation.tags, lon, lat).await?;
                        plants += 1;
                    }
                }
            }
        }
    }

    let stats = serde_json::json!({
        "protected_ways": protected_ways,
        "protected_relations": protected_relations,
        "dams": dams,
        "plants": plants,
    });
    sqlx::query(
        "INSERT INTO etl.runs (stage, status, finished_at, stats) VALUES ($1, 'ok', now(), $2::jsonb)",
    )
    .bind("ingest_protected")
    .bind(serde_json::to_string(&stats)?)
    .execute(&pool)
    .await?;

    println!(
        "protected: {} полигонов-ways, {} отношений, {} плотин, {} ГЭС",
        protected_ways, protected_relations, dams, plants
    );
    Ok(())
}

fn tag<'a>(tags: &'a Tags, key: &str) -> Option<&'a str> {
    tags.get(key).map(|value| value.as_str())
}

fn is_protected(tags: &Tags) -> bool {
    tag(tags, "boundary").is_some_and(|value| PROTECTED_BOUNDARIES.contains(&value))
        || tag(tags, "leisure") == Some("nature_reserve")
        || tag(tags, "protect_class").is_some()
}

fn is_dam(tags: &Tags) -> bool {
    matches!(tag(tags, "waterway"), Some("dam")) || matches!(tag(tags, "man_made"), Some("dam"))
}

fn is_hydro_plant(tags: &Tags) -> bool {
    tag(tags, "power") == Some("plant") && tag(tags, "plant:source") == Some("hydro")
}

fn name_of(tags: &Tags) -> Option<String> {
    tag(tags, "name:ru")
        .or_else(|| tag(tags, "name"))
        .map(str::to_string)
}

fn protected_class(tags: &Tags) -> Option<String> {
    tag(tags, "protect_class")
        .or_else(|| tag(tags, "iucn_level"))
        .map(str::to_string)
}

fn parse_capacity(tags: &Tags) -> Option<f64> {
    let raw = tag(tags, "plant:output:electricity")?;
    let number: String = raw
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    number.parse().ok()
}

fn parse_height(tags: &Tags) -> Option<f64> {
    let raw = tag(tags, "height")?;
    let number: String = raw
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    number.parse().ok()
}

fn way_coords(way: &Way, objects: &BTreeMap<OsmId, OsmObj>) -> Vec<(f64, f64)> {
    way.nodes
        .iter()
        .filter_map(|node_id| {
            objects
                .get(&OsmId::Node(*node_id))
                .and_then(OsmObj::node)
                .map(|node| (node.lon(), node.lat()))
        })
        .collect()
}

fn centroid_of_way(way: &Way, objects: &BTreeMap<OsmId, OsmObj>) -> Option<(f64, f64)> {
    let coords = way_coords(way, objects);
    if coords.is_empty() {
        return None;
    }
    let lon = coords.iter().map(|c| c.0).sum::<f64>() / coords.len() as f64;
    let lat = coords.iter().map(|c| c.1).sum::<f64>() / coords.len() as f64;
    Some((lon, lat))
}

fn centroid_of_relation(
    relation: &osmpbfreader::Relation,
    objects: &BTreeMap<OsmId, OsmObj>,
) -> Option<(f64, f64)> {
    let mut lon = 0.0;
    let mut lat = 0.0;
    let mut count = 0.0;
    for member in &relation.refs {
        if let Some(way) = objects.get(&member.member).and_then(OsmObj::way) {
            for (x, y) in way_coords(way, objects) {
                lon += x;
                lat += y;
                count += 1.0;
            }
        }
    }
    (count > 0.0).then_some((lon / count, lat / count))
}

fn closed_way_polygon(way: &Way, objects: &BTreeMap<OsmId, OsmObj>) -> Option<String> {
    let coords = way_coords(way, objects);
    if coords.len() < 4 || coords.first() != coords.last() {
        return None;
    }
    Some(format!("POLYGON(({}))", coords_to_wkt(&coords)))
}

fn relation_lines(
    relation: &osmpbfreader::Relation,
    objects: &BTreeMap<OsmId, OsmObj>,
) -> Option<String> {
    let mut parts = Vec::new();
    for member in &relation.refs {
        if !member.role.is_empty() && member.role != "outer" {
            continue;
        }
        let Some(way) = objects.get(&member.member).and_then(OsmObj::way) else {
            continue;
        };
        let coords = way_coords(way, objects);
        if coords.len() < 2 {
            continue;
        }
        parts.push(format!("({})", coords_to_wkt(&coords)));
    }
    if parts.is_empty() {
        return None;
    }
    Some(format!("MULTILINESTRING({})", parts.join(",")))
}

fn coords_to_wkt(coords: &[(f64, f64)]) -> String {
    coords
        .iter()
        .map(|(lon, lat)| format!("{lon:.6} {lat:.6}"))
        .collect::<Vec<_>>()
        .join(",")
}

async fn insert_protected(pool: &PgPool, tags: &Tags, wkt: &str) -> Result<()> {
    sqlx::query(
        "INSERT INTO ref.protected_areas (name, iucn_cat, is_core, source, geom)
         VALUES ($1, $2, true, 'OSM', ST_Multi(ST_MakeValid(ST_GeomFromText($3, 4326))))",
    )
    .bind(name_of(tags).unwrap_or_else(|| "ООПТ (OSM)".to_string()))
    .bind(protected_class(tags))
    .bind(wkt)
    .execute(pool)
    .await?;
    Ok(())
}

async fn insert_protected_relation(pool: &PgPool, tags: &Tags, wkt: &str) -> Result<bool> {
    let inserted = sqlx::query(
        "WITH g AS (
            SELECT ST_CollectionExtract(
                       ST_MakeValid(ST_Polygonize(ST_GeomFromText($3, 4326))),
                       3
                   ) AS geom
         )
         INSERT INTO ref.protected_areas (name, iucn_cat, is_core, source, geom)
         SELECT $1, $2, true, 'OSM', ST_Multi(geom)
         FROM g
         WHERE NOT ST_IsEmpty(geom)",
    )
    .bind(name_of(tags).unwrap_or_else(|| "ООПТ (OSM)".to_string()))
    .bind(protected_class(tags))
    .bind(wkt)
    .execute(pool)
    .await?
    .rows_affected();

    Ok(inserted > 0)
}

async fn insert_dam(pool: &PgPool, tags: &Tags, lon: f64, lat: f64) -> Result<()> {
    sqlx::query(
        "INSERT INTO ref.dams_existing (name, capacity_mw, dam_height_m, source, geom)
         VALUES ($1, $2, $3, 'OSM', ST_SetSRID(ST_MakePoint($4, $5), 4326))",
    )
    .bind(name_of(tags))
    .bind(parse_capacity(tags))
    .bind(parse_height(tags))
    .bind(lon)
    .bind(lat)
    .execute(pool)
    .await?;
    Ok(())
}

async fn insert_plant(pool: &PgPool, tags: &Tags, lon: f64, lat: f64) -> Result<()> {
    sqlx::query(
        "INSERT INTO ref.hydro_plants (name, capacity_mw, source, geom)
         VALUES ($1, $2, 'OSM', ST_SetSRID(ST_MakePoint($3, $4), 4326))",
    )
    .bind(name_of(tags).unwrap_or_else(|| "ГЭС (OSM)".to_string()))
    .bind(parse_capacity(tags))
    .bind(lon)
    .bind(lat)
    .execute(pool)
    .await?;
    Ok(())
}
