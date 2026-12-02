use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use hydrokz_common::{db, Config};
use osmpbfreader::{OsmId, OsmObj, OsmPbfReader, Tags, Way};
use sqlx::{PgPool, Postgres, QueryBuilder};

const ROAD_CLASSES: &[&str] = &[
    "motorway",
    "trunk",
    "primary",
    "secondary",
    "tertiary",
    "motorway_link",
    "trunk_link",
    "primary_link",
    "secondary_link",
    "tertiary_link",
];

const PLACE_CLASSES: &[&str] = &["city", "town", "village", "hamlet"];

struct PowerRow {
    wkt: String,
    voltage_kv: Option<i32>,
}

struct RoadRow {
    wkt: String,
    highway: String,
    surface: Option<String>,
}

struct SettlementRow {
    lon: f64,
    lat: f64,
    name: Option<String>,
    population: Option<i32>,
    place: String,
}

/// Load OSM power lines, major roads and settlements for Kazakhstan.
pub async fn run(cfg: &Config) -> Result<()> {
    let path = Path::new(&cfg.data_dir)
        .join("raw")
        .join("kazakhstan-latest.osm.pbf");
    if !path.exists() {
        anyhow::bail!("missing OSM extract: {}", path.display());
    }

    tracing::info!(path = %path.display(), "reading OSM extract");
    let file = std::fs::File::open(&path).with_context(|| format!("open {}", path.display()))?;
    let mut pbf = OsmPbfReader::new(file);

    let objects = pbf
        .get_objs_and_deps(|object| match object {
            OsmObj::Way(way) => is_power(&way.tags) || is_road(&way.tags),
            OsmObj::Node(node) => tag(&node.tags, "place").is_some(),
            _ => false,
        })
        .context("scan OSM PBF")?;

    tracing::info!(
        objects = objects.len(),
        "OSM objects loaded with dependencies"
    );

    let mut power = Vec::new();
    let mut roads = Vec::new();
    let mut settlements = Vec::new();

    for object in objects.values() {
        match object {
            OsmObj::Node(node) => {
                if let Some(place) = tag(&node.tags, "place") {
                    if PLACE_CLASSES.contains(&place) {
                        settlements.push(SettlementRow {
                            lon: node.lon(),
                            lat: node.lat(),
                            name: tag(&node.tags, "name").map(str::to_string),
                            population: tag(&node.tags, "population").and_then(parse_population),
                            place: place.to_string(),
                        });
                    }
                }
            }
            OsmObj::Way(way) => {
                if is_power(&way.tags) {
                    if let Some(wkt) = way_wkt(way, &objects) {
                        power.push(PowerRow {
                            wkt,
                            voltage_kv: tag(&way.tags, "voltage").and_then(parse_voltage_kv),
                        });
                    }
                } else if is_road(&way.tags) {
                    if let Some(wkt) = way_wkt(way, &objects) {
                        roads.push(RoadRow {
                            wkt,
                            highway: tag(&way.tags, "highway").unwrap_or_default().to_string(),
                            surface: tag(&way.tags, "surface").map(str::to_string),
                        });
                    }
                }
            }
            OsmObj::Relation(_) => {}
        }
    }

    let pool = db::connect(&cfg.database_url).await?;
    sqlx::query("TRUNCATE ref.powerlines, ref.roads, ref.settlements RESTART IDENTITY")
        .execute(&pool)
        .await?;

    insert_power(&pool, &power).await?;
    insert_roads(&pool, &roads).await?;
    insert_settlements(&pool, &settlements).await?;

    let stats = serde_json::json!({
        "powerlines": power.len(),
        "roads": roads.len(),
        "settlements": settlements.len(),
    });
    sqlx::query(
        "INSERT INTO etl.runs (stage, status, finished_at, stats) VALUES ($1, 'ok', now(), $2::jsonb)",
    )
    .bind("ingest_osm")
    .bind(serde_json::to_string(&stats)?)
    .execute(&pool)
    .await?;

    println!(
        "OSM: {} ЛЭП, {} дорог, {} населённых пунктов",
        power.len(),
        roads.len(),
        settlements.len()
    );
    Ok(())
}

fn tag<'a>(tags: &'a Tags, key: &str) -> Option<&'a str> {
    tags.get(key).map(|value| value.as_str())
}

fn is_power(tags: &Tags) -> bool {
    matches!(tag(tags, "power"), Some("line") | Some("minor_line"))
}

fn is_road(tags: &Tags) -> bool {
    tag(tags, "highway").is_some_and(|value| ROAD_CLASSES.contains(&value))
}

fn parse_voltage_kv(value: &str) -> Option<i32> {
    let first = value.split(';').next()?.trim();
    let volts: i32 = first.parse().ok()?;
    (volts > 0).then_some(volts / 1000)
}

fn parse_population(value: &str) -> Option<i32> {
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn way_wkt(way: &Way, objects: &BTreeMap<OsmId, OsmObj>) -> Option<String> {
    let mut coords = Vec::with_capacity(way.nodes.len());
    for node_id in &way.nodes {
        if let Some(node) = objects.get(&OsmId::Node(*node_id)).and_then(OsmObj::node) {
            coords.push((node.lon(), node.lat()));
        }
    }

    if coords.len() < 2 {
        return None;
    }

    let mut wkt = String::with_capacity(coords.len() * 22 + 24);
    wkt.push_str("MULTILINESTRING((");
    for (index, (lon, lat)) in coords.iter().enumerate() {
        if index > 0 {
            wkt.push(',');
        }
        wkt.push_str(&format!("{lon:.6} {lat:.6}"));
    }
    wkt.push_str("))");
    Some(wkt)
}

async fn insert_power(pool: &PgPool, rows: &[PowerRow]) -> Result<()> {
    for chunk in rows.chunks(400) {
        let mut builder =
            QueryBuilder::<Postgres>::new("INSERT INTO ref.powerlines (voltage_kv, geom) ");
        builder.push_values(chunk, |mut b, row| {
            b.push_bind(row.voltage_kv);
            b.push("ST_GeomFromText(");
            b.push_bind_unseparated(row.wkt.clone());
            b.push_unseparated(", 4326)");
        });
        builder.build().execute(pool).await?;
    }
    Ok(())
}

async fn insert_roads(pool: &PgPool, rows: &[RoadRow]) -> Result<()> {
    for chunk in rows.chunks(400) {
        let mut builder =
            QueryBuilder::<Postgres>::new("INSERT INTO ref.roads (highway, surface, geom) ");
        builder.push_values(chunk, |mut b, row| {
            b.push_bind(row.highway.clone());
            b.push_bind(row.surface.clone());
            b.push("ST_GeomFromText(");
            b.push_bind_unseparated(row.wkt.clone());
            b.push_unseparated(", 4326)");
        });
        builder.build().execute(pool).await?;
    }
    Ok(())
}

async fn insert_settlements(pool: &PgPool, rows: &[SettlementRow]) -> Result<()> {
    for chunk in rows.chunks(400) {
        let mut builder = QueryBuilder::<Postgres>::new(
            "INSERT INTO ref.settlements (name, population, place, geom) ",
        );
        builder.push_values(chunk, |mut b, row| {
            b.push_bind(row.name.clone());
            b.push_bind(row.population);
            b.push_bind(row.place.clone());
            b.push("ST_SetSRID(ST_MakePoint(");
            b.push_bind_unseparated(row.lon);
            b.push_unseparated(", ");
            b.push_bind_unseparated(row.lat);
            b.push_unseparated("), 4326)");
        });
        builder.build().execute(pool).await?;
    }
    Ok(())
}
