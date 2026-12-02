use anyhow::Context;
use clap::{Parser, Subcommand};
use hydrokz_common::{db, Config};

mod candidates;
mod hydrology;
mod ingest;
mod raster;
mod refine;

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
        Command::Score => stub("M5", "score candidates"),
        Command::Validate => stub("M5", "validate against existing HPPs"),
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

fn stub(stage: &str, task: &str) {
    tracing::info!(stage, task, "not implemented yet");
    println!("[{stage}] {task}: запланировано, см. docs/methodology.md");
}
