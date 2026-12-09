pub mod atlas;
pub mod bake;
pub mod catalog;
pub mod cli;
pub mod color_adjustment;
pub mod dds;
pub mod extract;
mod fbx;
mod game;
pub mod materials;
pub mod prepare;
pub mod progress;
mod raster;
pub mod render;
pub mod scene;
mod skin_output;
pub mod uv2;

use anyhow::{Context, Result, ensure};
use std::fs;
use std::path::{Path, PathBuf, absolute};
use tempfile::TempDir;

fn new_output(path: &Path) -> Result<(PathBuf, TempDir)> {
    let (target, stage) = stage_output(path)?;
    ensure!(
        !target.exists(),
        "Output already exists: {}",
        target.display()
    );
    Ok((target, stage))
}

fn stage_output(path: &Path) -> Result<(PathBuf, TempDir)> {
    let target = absolute(path)?;
    ensure!(
        target.file_name().is_some(),
        "Provide a name for the output folder"
    );
    let parent = target
        .parent()
        .context("Provide a directory for the output")?;
    fs::create_dir_all(parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".camo-output-")
        .tempdir_in(parent)?;
    Ok((target, stage))
}

fn publish_output(stage: TempDir, target: &Path) -> Result<()> {
    ensure!(
        !target.exists(),
        "Output already exists: {}",
        target.display()
    );
    fs::rename(stage.path(), target).with_context(|| format!("Publishing {}", target.display()))
}

mod obj;
pub mod vehicle;
pub mod visibility;
