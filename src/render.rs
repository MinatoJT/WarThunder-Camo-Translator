use crate::{prepare, progress::Progress, scene};
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf, absolute};
use std::process::Command;

const ADAPTER: &str = include_str!("../adapters/render_blender.py");

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum NormalFormat {
    #[default]
    Directx,
    Opengl,
}

pub struct RenderRequest<'a> {
    pub painter: &'a Path,
    pub textures: Option<&'a Path>,
    pub blender: &'a Path,
    pub normal_format: NormalFormat,
    pub png_sets: BTreeMap<String, String>,
    pub out: &'a Path,
}

#[derive(Serialize)]
struct Manifest<'a> {
    painter: &'a Path,
    textures: Option<&'a Path>,
    png_sets: BTreeMap<String, String>,
    normal_format: NormalFormat,
    blend: &'a Path,
    fbx: &'a Path,
    report: &'a Path,
}

#[derive(Deserialize)]
struct RenderReport {
    material_slots: usize,
    linked_pngs: Vec<String>,
    missing_pngs: Vec<String>,
}

pub fn parse_png_sets<'a>(
    lines: impl IntoIterator<Item = &'a str>,
) -> Result<BTreeMap<String, String>> {
    let mut mapping = BTreeMap::new();
    for line in lines
        .into_iter()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        let (from, to) = line
            .split_once('=')
            .context("Use Painter slot=PNG Texture Set for each mapping")?;
        let (from, to) = (from.trim(), to.trim());
        ensure!(
            !from.is_empty() && !to.is_empty(),
            "Incomplete PNG Texture Set mapping: {line}"
        );
        ensure!(
            mapping.insert(from.to_owned(), to.to_owned()).is_none(),
            "More than one mapping for Painter slot {from}"
        );
    }
    Ok(mapping)
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension().is_some_and(|ext| {
        extensions
            .iter()
            .any(|valid| ext.eq_ignore_ascii_case(valid))
    })
}

pub fn generate(
    request: RenderRequest<'_>,
    mut progress: impl FnMut(Progress<'_>),
) -> Result<PathBuf> {
    let painter = absolute(request.painter)?;
    ensure!(
        painter.is_file() && has_extension(&painter, &["fbx", "obj"]),
        "Select an exported Painter model (.fbx or .obj): {}",
        painter.display()
    );
    let textures = if let Some(path) = request.textures {
        let path = absolute(path)?;
        ensure!(
            path.is_dir(),
            "Painter PNG folder is missing: {}",
            path.display()
        );
        Some(path)
    } else {
        let sibling = painter.with_file_name(prepare::PAINTER_PNG_DIR);
        sibling.is_dir().then_some(sibling)
    };
    ensure!(request.blender.is_file(), "Select the Blender executable");

    let (target, stage) = crate::new_output(request.out)?;
    let scratch = tempfile::Builder::new()
        .prefix(".render-inputs-")
        .tempdir_in(stage.path())?;
    let adapter = scratch.path().join("render_blender.py");
    fs::write(&adapter, ADAPTER)?;
    let manifest = scratch.path().join("render-inputs.json");
    let blend = stage.path().join("Render.blend");
    let fbx = stage.path().join("Render.fbx");
    let report_path = stage.path().join("render-report.json");
    scene::write_json(
        &manifest,
        &Manifest {
            painter: &painter,
            textures: textures.as_deref(),
            png_sets: request.png_sets,
            normal_format: request.normal_format,
            blend: &blend,
            fbx: &fbx,
            report: &report_path,
        },
        false,
    )?;
    progress(Progress::AssembleRenderModel);
    let mut command = Command::new(request.blender);
    command
        .args([
            "--background",
            "--factory-startup",
            "--disable-autoexec",
            "--python-exit-code",
            "1",
            "--python",
        ])
        .arg(adapter)
        .arg("--")
        .arg(manifest);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let result = command.output().context("Starting Blender")?;
    ensure!(
        result.status.success() && blend.is_file() && fbx.is_file() && report_path.is_file(),
        "Blender could not generate the render model ({}).\n{}\n{}",
        result.status,
        String::from_utf8_lossy(&result.stderr),
        String::from_utf8_lossy(&result.stdout)
    );
    let report: RenderReport = scene::read_json(&report_path)?;
    scratch.close()?;
    crate::publish_output(stage, &target)?;
    progress(Progress::RenderSummary {
        slots: report.material_slots,
        linked: report.linked_pngs.len(),
        missing: report.missing_pngs.len(),
    });
    Ok(target)
}
