use anyhow::Context;
use clap::{Parser, Subcommand};
use hydrokz_common::{db, Config};

mod candidates;
mod fetch;
mod hydrology;
mod ingest;
mod raster;
mod refine;
mod score;
mod validate;

#[derive(Parser)]
#[command(
    name = "hydrokz-worker",
    version,
    about = "HydroKZ offline data pipeline (ingest, hydrology, candidates, scoring)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Apply database migrations.
    Migrate,
    /// Download and extract all source datasets into data/.
    Fetch,
    /// One-shot setup: migrate, fetch, ingest, hydrology, candidates, score.
    Bootstrap {
        #[arg(long, default_value_t = 500)]
        limit: usize,
        #[arg(long, default_value_t = 200)]
        top: usize,
        /// Also refine the top candidates on GLO-30 and estimate reservoirs.
        #[arg(long)]
        refine: bool,
    },
    /// Download and load source layers (all|dem|osm|protected|dams|atlas).
    Ingest {
        #[arg(default_value = "all")]
        target: String,
    },
    /// Build DEM hydrology: depression filling, flow direction, accumulation, streams.
    Hydrology,
    /// Generate ranked candidate sites from the stream network.
    Candidates {
        #[arg(long, default_value_t = 500)]
        limit: usize,
    },
    /// Refine the top candidates on Copernicus GLO-30 and estimate reservoirs.
    Refine {
        #[arg(long, default_value_t = 200)]
        top: usize,
    },
    /// Compute multi-criteria scores and exclusions.
    Score,
    /// Validate results against existing hydropower plants.
    Validate,
    /// Print metadata and GeoTIFF tags of a raster (debug helper).
    RasterInfo { path: String },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_tracing();

    let cli = Cli::parse();
    let cfg = Config::from_env()?;

    match cli.command {
        Command::Migrate => {
            let pool = db::connect(&cfg.database_url)
                .await
                .context("connect to database")?;
            db::migrate(&pool).await.context("apply migrations")?;
            println!("migrations applied");
        }
        Command::Fetch => {
            fetch::run(&cfg)?;
        }
        Command::Bootstrap { limit, top, refine } => {
            let pool = db::connect(&cfg.database_url)
                .await
                .context("connect to database")?;
            db::migrate(&pool).await.context("apply migrations")?;
            fetch::run(&cfg)?;
            ingest::run(&cfg, "all").await?;
            hydrology::run(&cfg).await?;
            candidates::run(&cfg, limit).await?;
            score::run(&cfg).await?;
            if refine {
                refine::run(&cfg, top).await?;
                score::run(&cfg).await?;
            }
            validate::run(&cfg).await?;
            println!("bootstrap complete");
        }
        Command::Ingest { target } => {
            ingest::run(&cfg, &target).await?;
        }
        Command::Hydrology => {
            hydrology::run(&cfg).await?;
        }
        Command::Candidates { limit } => {
            candidates::run(&cfg, limit).await?;
        }
        Command::Refine { top } => {
            refine::run(&cfg, top).await?;
        }
        Command::Score => {
            score::run(&cfg).await?;
        }
        Command::Validate => {
            validate::run(&cfg).await?;
        }
        Command::RasterInfo { path } => {
            raster::probe(std::path::Path::new(&path))?;
        }
    }

    Ok(())
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}
