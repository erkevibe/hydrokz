use std::fs::File;
use std::io::copy;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use hydrokz_common::Config;

struct Source {
    url: &'static str,
    extract: bool,
}

const SOURCES: &[Source] = &[
    Source {
        url: "https://data.hydrosheds.org/file/hydrosheds-v1-dem/hyd_eu_dem_15s.zip",
        extract: true,
    },
    Source {
        url: "https://data.hydrosheds.org/file/hydrosheds-v1-dem/hyd_as_dem_15s.zip",
        extract: true,
    },
    Source {
        url: "https://data.hydrosheds.org/file/hydrosheds-v1-dir/hyd_eu_dir_15s.zip",
        extract: true,
    },
    Source {
        url: "https://data.hydrosheds.org/file/hydrosheds-v1-dir/hyd_as_dir_15s.zip",
        extract: true,
    },
    Source {
        url: "https://data.hydrosheds.org/file/hydrosheds-v1-acc/hyd_eu_acc_15s.zip",
        extract: true,
    },
    Source {
        url: "https://data.hydrosheds.org/file/hydrosheds-v1-acc/hyd_as_acc_15s.zip",
        extract: true,
    },
    Source {
        url: "https://data.hydrosheds.org/file/HydroRIVERS/HydroRIVERS_v10_eu_shp.zip",
        extract: true,
    },
    Source {
        url: "https://data.hydrosheds.org/file/HydroRIVERS/HydroRIVERS_v10_as_shp.zip",
        extract: true,
    },
    Source {
        url: "https://data.hydrosheds.org/file/HydroRIVERS/HydroRIVERS_v10_si_shp.zip",
        extract: true,
    },
    Source {
        url: "https://download.geofabrik.de/asia/kazakhstan-latest.osm.pbf",
        extract: false,
    },
];

/// Download and extract every source needed by the pipeline.
pub fn run(cfg: &Config) -> Result<()> {
    let raw = Path::new(&cfg.data_dir).join("raw");
    let extracted = Path::new(&cfg.data_dir).join("extracted");
    std::fs::create_dir_all(&raw)?;
    std::fs::create_dir_all(&extracted)?;

    for source in SOURCES {
        let filename = source
            .url
            .rsplit('/')
            .next()
            .context("source URL has no file name")?;

        if source.extract {
            let stem = filename.trim_end_matches(".zip");
            let zip_path = raw.join(filename);
            let dest = extracted.join(stem);

            tracing::info!(%filename, "checking archive");
            ensure_download(source.url, &zip_path)?;
            ensure_extracted(&zip_path, &dest)?;
        } else {
            let path = raw.join(filename);
            tracing::info!(%filename, "checking data file");
            ensure_download(source.url, &path)?;
        }
    }

    println!("fetch: источники готовы в {}", raw.display());
    Ok(())
}

fn ensure_download(url: &str, path: &Path) -> Result<()> {
    if path.exists() && std::fs::metadata(path)?.len() > 1_000_000 {
        return Ok(());
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let tmp = path.with_extension("part");
    tracing::info!(%url, "downloading");
    let result = (|| -> Result<()> {
        let response = ureq::get(url)
            .timeout(Duration::from_secs(7200))
            .call()
            .with_context(|| format!("download {url}"))?;
        let mut reader = response.into_reader();
        let mut file = File::create(&tmp)?;
        let bytes = copy(&mut reader, &mut file)?;
        drop(file);
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        std::fs::rename(&tmp, path)?;
        tracing::info!(bytes, path = %path.display(), "downloaded");
        Ok(())
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn ensure_extracted(zip_path: &Path, dest: &Path) -> Result<()> {
    if dest.exists() && dir_has_files(dest) {
        return Ok(());
    }

    let name = dest
        .file_name()
        .context("destination has no file name")?
        .to_string_lossy()
        .into_owned();
    let tmp = dest.with_file_name(format!(".tmp-{name}"));
    if tmp.exists() {
        std::fs::remove_dir_all(&tmp)?;
    }
    std::fs::create_dir_all(&tmp)?;

    tracing::info!(archive = %zip_path.display(), "extracting");
    let result = extract_zip(zip_path, &tmp);
    if let Err(error) = result {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(error);
    }

    if dest.exists() {
        std::fs::remove_dir_all(dest)?;
    }
    std::fs::rename(&tmp, dest)?;
    tracing::info!(dest = %dest.display(), "extracted");
    Ok(())
}

fn extract_zip(zip_path: &Path, dest: &Path) -> Result<()> {
    let file = File::open(zip_path).with_context(|| format!("open {}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).context("open zip archive")?;

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let Some(relative) = entry.enclosed_name() else {
            continue;
        };
        let out = dest.join(relative);

        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }

        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = File::create(&out)?;
        copy(&mut entry, &mut file)?;
    }

    Ok(())
}

fn dir_has_files(dir: &Path) -> bool {
    dir.read_dir()
        .map(|mut entries| entries.any(|entry| entry.is_ok()))
        .unwrap_or(false)
}
