//! Minimal GeoTIFF reading and KZ grid mosaicking helpers.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use byteorder::{LittleEndian, WriteBytesExt};
use serde::Serialize;
use tiff::decoder::{Decoder, DecodingResult};
use tiff::tags::Tag;

/// Geographic bounding box in WGS84 degrees.
#[derive(Clone, Copy, Debug)]
pub struct Bbox {
    pub min_lon: f64,
    pub min_lat: f64,
    pub max_lon: f64,
    pub max_lat: f64,
}

/// Kazakhstan bounding box with a small margin.
pub const KAZAKHSTAN_BBOX: Bbox = Bbox {
    min_lon: 46.0,
    min_lat: 40.0,
    max_lon: 88.0,
    max_lat: 56.0,
};

/// Georeferencing of a north-up raster: top-left corner and pixel size.
#[derive(Clone, Copy, Debug)]
pub struct GeoTransform {
    pub x0: f64,
    pub y0: f64,
    pub sx: f64,
    pub sy: f64,
}

impl GeoTransform {
    #[allow(dead_code)]
    pub fn lon_at(&self, col: f64) -> f64 {
        self.x0 + col * self.sx
    }

    #[allow(dead_code)]
    pub fn lat_at(&self, row: f64) -> f64 {
        self.y0 - row * self.sy
    }
}

/// In-memory raster aligned to a target grid.
pub struct Grid {
    pub width: u32,
    pub height: u32,
    pub geo: GeoTransform,
    pub nodata: f32,
    pub data: Vec<f32>,
}

impl Grid {
    pub fn new(width: u32, height: u32, geo: GeoTransform, nodata: f32) -> Self {
        let len = width as usize * height as usize;
        Self {
            width,
            height,
            geo,
            nodata,
            data: vec![nodata; len],
        }
    }

    pub fn sample(&self, lon: f64, lat: f64) -> Option<f32> {
        if lon < self.geo.x0 || lat > self.geo.y0 {
            return None;
        }
        let col = ((lon - self.geo.x0) / self.geo.sx).floor() as i64;
        let row = ((self.geo.y0 - lat) / self.geo.sy).floor() as i64;
        if col < 0 || row < 0 || col >= self.width as i64 || row >= self.height as i64 {
            return None;
        }
        let value = self.data[row as usize * self.width as usize + col as usize];
        if value == self.nodata || value.is_nan() {
            None
        } else {
            Some(value)
        }
    }
}

#[derive(serde::Deserialize)]
struct GridMetaFile {
    width: u32,
    height: u32,
    x0: f64,
    y0: f64,
    sx: f64,
    sy: f64,
    nodata: f32,
}

/// Load a grid previously written by [`write_grid`].
pub fn load_grid(dir: &Path, name: &str) -> Result<Grid> {
    let meta_path = dir.join(format!("{name}.json"));
    let bin_path = dir.join(format!("{name}.f32"));

    let meta: GridMetaFile = serde_json::from_slice(
        &std::fs::read(&meta_path).with_context(|| format!("read {}", meta_path.display()))?,
    )
    .with_context(|| format!("parse {}", meta_path.display()))?;

    let bytes = std::fs::read(&bin_path).with_context(|| format!("read {}", bin_path.display()))?;
    let cells = meta.width as usize * meta.height as usize;
    if bytes.len() != cells * 4 {
        anyhow::bail!(
            "unexpected raster size for {}: {} bytes, expected {}",
            bin_path.display(),
            bytes.len(),
            cells * 4
        );
    }

    let data = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect();

    Ok(Grid {
        width: meta.width,
        height: meta.height,
        geo: GeoTransform {
            x0: meta.x0,
            y0: meta.y0,
            sx: meta.sx,
            sy: meta.sy,
        },
        nodata: meta.nodata,
        data,
    })
}

#[derive(Serialize)]
pub struct GridMeta {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub x0: f64,
    pub y0: f64,
    pub sx: f64,
    pub sy: f64,
    pub nodata: f32,
    pub dtype: String,
    pub valid_cells: u64,
    pub min_value: Option<f32>,
    pub max_value: Option<f32>,
    pub sources: Vec<String>,
}

/// Print dimensions, sample type, chunking and all GeoTIFF tags.
pub fn probe(path: &Path) -> Result<()> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut decoder = Decoder::new(file).context("create TIFF decoder")?;

    let (width, height) = decoder.dimensions()?;
    let colortype = decoder.colortype()?;
    let chunk_type = decoder.get_chunk_type();
    let chunk_dims = decoder.chunk_dimensions();

    println!("file: {}", path.display());
    println!("dimensions: {width} x {height}");
    println!("color type: {colortype:?}");
    println!("chunk type: {chunk_type:?}");
    println!("chunk dimensions: {chunk_dims:?}");

    for item in decoder.tag_iter() {
        let (tag, value) = item?;
        println!("tag {tag:?}: {value:?}");
    }

    Ok(())
}

/// Decode a single chunk into `f32` samples, returning `(width, height, data)`.
pub fn read_chunk_f32(decoder: &mut Decoder<File>, index: u32) -> Result<(u32, u32, Vec<f32>)> {
    let (width, height) = decoder.chunk_data_dimensions(index);
    let decoded = decoder.read_chunk(index)?;

    let data = match decoded {
        DecodingResult::U8(values) => values.into_iter().map(f32::from).collect(),
        DecodingResult::U16(values) => values.into_iter().map(f32::from).collect(),
        DecodingResult::U32(values) => values.into_iter().map(|v| v as f32).collect(),
        DecodingResult::U64(values) => values.into_iter().map(|v| v as f32).collect(),
        DecodingResult::I8(values) => values.into_iter().map(f32::from).collect(),
        DecodingResult::I16(values) => values.into_iter().map(f32::from).collect(),
        DecodingResult::I32(values) => values.into_iter().map(|v| v as f32).collect(),
        DecodingResult::I64(values) => values.into_iter().map(|v| v as f32).collect(),
        DecodingResult::F32(values) => values,
        DecodingResult::F64(values) => values.into_iter().map(|v| v as f32).collect(),
        other => anyhow::bail!("unsupported TIFF sample type: {other:?}"),
    };

    if data.len() < width as usize * height as usize {
        anyhow::bail!(
            "chunk {index} decoded {} samples, expected {}",
            data.len(),
            width as usize * height as usize
        );
    }

    Ok((width, height, data))
}

/// Read the model pixel scale and tiepoint tags.
pub fn geo_transform(decoder: &mut Decoder<File>) -> Result<GeoTransform> {
    let scale = decoder
        .get_tag_f64_vec(Tag::Unknown(33550))
        .context("ModelPixelScaleTag (33550)")?;
    let tiepoint = decoder
        .get_tag_f64_vec(Tag::Unknown(33922))
        .context("ModelTiepointTag (33922)")?;

    if scale.len() < 2 || tiepoint.len() < 6 {
        anyhow::bail!("unexpected GeoTIFF tag lengths");
    }

    let sx = scale[0];
    let sy = scale[1];
    let x0 = tiepoint[3] - tiepoint[0] * sx;
    let y0 = tiepoint[4] + tiepoint[1] * sy;

    Ok(GeoTransform { x0, y0, sx, sy })
}

/// Build a grid covering `bbox`, snapped outward to `step` degrees.
pub fn grid_for_bbox(bbox: Bbox, step: f64, nodata: f32) -> Grid {
    grid_for_bbox_xy(bbox, step, step, nodata)
}

/// Build a grid covering `bbox` with separate x/y pixel sizes.
pub fn grid_for_bbox_xy(bbox: Bbox, sx: f64, sy: f64, nodata: f32) -> Grid {
    let x0 = (bbox.min_lon / sx).floor() * sx;
    let x1 = (bbox.max_lon / sx).ceil() * sx;
    let y0 = (bbox.min_lat / sy).floor() * sy;
    let y1 = (bbox.max_lat / sy).ceil() * sy;

    let width = ((x1 - x0) / sx).round() as u32;
    let height = ((y1 - y0) / sy).round() as u32;

    Grid::new(width, height, GeoTransform { x0, y0: y1, sx, sy }, nodata)
}

/// Read only the georeferencing of a GeoTIFF.
pub fn read_geotransform(path: &Path) -> Result<GeoTransform> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut decoder = Decoder::new(file).context("create TIFF decoder")?;
    geo_transform(&mut decoder)
}

/// Copy pixels from a tiled GeoTIFF into `grid`.
/// Returns `(written, failed_tiles)`; undecodable tiles are skipped and counted.
pub fn paint_geotiff(
    grid: &mut Grid,
    path: &Path,
    is_nodata: &dyn Fn(f32) -> bool,
) -> Result<(u64, u64)> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut decoder = Decoder::new(file).context("create TIFF decoder")?;

    let (src_width, src_height) = decoder.dimensions()?;
    let src_geo = geo_transform(&mut decoder)?;

    if (src_geo.sx - grid.geo.sx).abs() > 1e-9 || (src_geo.sy - grid.geo.sy).abs() > 1e-9 {
        anyhow::bail!(
            "resolution mismatch for {}: source {:?}, target {:?}",
            path.display(),
            (src_geo.sx, src_geo.sy),
            (grid.geo.sx, grid.geo.sy)
        );
    }

    // Source pixel coordinates of the target grid origin.
    let c0 = ((grid.geo.x0 - src_geo.x0) / src_geo.sx).round() as i64;
    let r0 = ((src_geo.y0 - grid.geo.y0) / src_geo.sy).round() as i64;

    // Intersection of the target window with the source raster.
    let src_w = src_width as i64;
    let src_h = src_height as i64;
    let x_begin = c0.max(0);
    let x_end = (c0 + grid.width as i64).min(src_w);
    let y_begin = r0.max(0);
    let y_end = (r0 + grid.height as i64).min(src_h);

    if x_begin >= x_end || y_begin >= y_end {
        return Ok((0, 0));
    }

    let (chunk_w, chunk_h) = decoder.chunk_dimensions();
    if chunk_w == 0 || chunk_h == 0 {
        anyhow::bail!("invalid chunk dimensions in {}", path.display());
    }

    let tiles_x = src_width.div_ceil(chunk_w);
    let tx0 = x_begin as u32 / chunk_w;
    let tx1 = (x_end as u32 - 1) / chunk_w;
    let ty0 = y_begin as u32 / chunk_h;
    let ty1 = (y_end as u32 - 1) / chunk_h;

    let mut written = 0u64;
    let mut failed = 0u64;

    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let index = ty * tiles_x + tx;
            let (cw, ch, data) = match read_chunk_f32(&mut decoder, index) {
                Ok(chunk) => chunk,
                Err(error) => {
                    failed += 1;
                    if failed <= 20 {
                        tracing::warn!(tile = index, %error, "skipping undecodable tile");
                    }
                    continue;
                }
            };

            let px0 = (tx * chunk_w) as i64;
            let py0 = (ty * chunk_h) as i64;
            let px1 = px0 + cw as i64;
            let py1 = py0 + ch as i64;

            let xs = x_begin.max(px0);
            let xe = x_end.min(px1);
            let ys = y_begin.max(py0);
            let ye = y_end.min(py1);

            if xs >= xe || ys >= ye {
                continue;
            }

            for sy in ys..ye {
                let dst_row = (sy - r0) as usize;
                for sx in xs..xe {
                    let value = data[((sy - py0) as usize) * cw as usize + (sx - px0) as usize];
                    if is_nodata(value) || value.is_nan() {
                        continue;
                    }
                    let dst_col = (sx - c0) as usize;
                    let offset = dst_row * grid.width as usize + dst_col;
                    grid.data[offset] = value;
                    written += 1;
                }
            }
        }
    }

    Ok((written, failed))
}

/// Write a grid as raw little-endian f32 with a JSON sidecar.
pub fn write_grid(
    grid: &Grid,
    out_dir: &Path,
    name: &str,
    sources: &[PathBuf],
) -> Result<GridMeta> {
    std::fs::create_dir_all(out_dir)?;
    let bin_path = out_dir.join(format!("{name}.f32"));
    let meta_path = out_dir.join(format!("{name}.json"));

    let mut writer = BufWriter::new(File::create(&bin_path)?);
    for value in &grid.data {
        writer.write_f32::<LittleEndian>(*value)?;
    }
    writer.flush()?;

    let mut valid = 0u64;
    let mut min_value = f32::INFINITY;
    let mut max_value = f32::NEG_INFINITY;
    for value in &grid.data {
        if *value == grid.nodata || value.is_nan() {
            continue;
        }
        valid += 1;
        min_value = min_value.min(*value);
        max_value = max_value.max(*value);
    }

    let meta = GridMeta {
        name: name.to_string(),
        width: grid.width,
        height: grid.height,
        x0: grid.geo.x0,
        y0: grid.geo.y0,
        sx: grid.geo.sx,
        sy: grid.geo.sy,
        nodata: grid.nodata,
        dtype: "f32le".to_string(),
        valid_cells: valid,
        min_value: (valid > 0).then_some(min_value),
        max_value: (valid > 0).then_some(max_value),
        sources: sources
            .iter()
            .map(|p| {
                p.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect(),
    };

    std::fs::write(&meta_path, serde_json::to_vec_pretty(&meta)?)?;
    Ok(meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_snaps_outward_and_covers_bbox() {
        let bbox = Bbox {
            min_lon: 46.0,
            min_lat: 40.0,
            max_lon: 46.01,
            max_lat: 40.01,
        };
        let grid = grid_for_bbox_xy(bbox, 1.0 / 3600.0, 1.0 / 3600.0, -9999.0);

        assert!(grid.width >= 36);
        assert!(grid.height >= 36);
        assert!(grid.geo.x0 <= bbox.min_lon + 1e-12);
        assert!(grid.geo.y0 >= bbox.max_lat - 1e-12);
    }
}
