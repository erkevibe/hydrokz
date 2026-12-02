use anyhow::{bail, Result};
use hydrokz_common::Config;

pub mod dem;
pub mod osm;
pub mod protected;
pub mod rivers;

pub async fn run(cfg: &Config, target: &str) -> Result<()> {
    match target {
        "dem" => dem::run(cfg).await,
        "rivers" => rivers::run(cfg).await,
        "osm" => osm::run(cfg).await,
        "protected" => protected::run(cfg).await,
        "all" => {
            dem::run(cfg).await?;
            rivers::run(cfg).await?;
            osm::run(cfg).await?;
            protected::run(cfg).await?;
            Ok(())
        }
        other => bail!("unknown ingest target: {other} (expected dem|rivers|osm|protected|all)"),
    }
}
