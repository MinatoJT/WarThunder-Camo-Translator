use super::locale::Language;
use anyhow::{Context, Result};
use camo_translator::render::NormalFormat;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(super) struct PreparePaths {
    pub game: String,
    pub scene: String,
    pub vehicle: String,
    pub c4dpy: String,
    pub parent: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(super) struct ExtractPaths {
    pub parent: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(super) struct ExportPaths {
    pub project: String,
    pub textures: String,
    pub parent: String,
    pub auto_parent: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(super) struct RenderPaths {
    pub painter: String,
    pub textures: String,
    pub blender: String,
    pub parent: String,
    pub normal_format: NormalFormat,
    pub png_sets: String,
}

#[derive(Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(super) struct Defaults {
    pub extract: ExtractPaths,
    pub prepare: PreparePaths,
    pub export: ExportPaths,
    pub render: RenderPaths,
    pub language: Language,
}

pub(super) fn folder() -> Result<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").context("找不到本机应用数据目录")?;
    Ok(PathBuf::from(local).join("Camo Translator"))
}

pub(super) fn file() -> Result<PathBuf> {
    Ok(folder()?.join("settings.json"))
}

impl Defaults {
    pub fn load(path: &Path) -> Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error).with_context(|| format!("打开 {}", path.display())),
        };
        serde_json::from_reader(BufReader::new(file))
            .with_context(|| format!("读取 {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let folder = path.parent().context("找不到默认路径配置目录")?;
        fs::create_dir_all(folder).with_context(|| format!("创建 {}", folder.display()))?;
        let mut staged = tempfile::NamedTempFile::new_in(folder)?;
        serde_json::to_writer_pretty(&mut staged, self)?;
        staged.write_all(b"\n")?;
        staged
            .persist(path)
            .with_context(|| format!("保存 {}", path.display()))?;
        Ok(())
    }

    pub fn save_language(path: &Path, language: Language) -> Result<()> {
        let mut saved = Self::load(path)?;
        saved.language = language;
        saved.save(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_paths_can_be_restored_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(
            &path,
            r#"{"prepare":{"vehicle":"jp_type_90b"},"export":{}}"#,
        )
        .unwrap();
        let mut paths = Defaults::load(&path).unwrap();
        assert_eq!(paths.language, Language::Chinese);
        assert_eq!(paths.prepare.vehicle, "jp_type_90b");
        paths.prepare.game = r"D:\Steam Library\steamapps\common\War Thunder".into();
        paths.prepare.scene = r"D:\模型\90B fixed.obj".into();
        paths.export.textures = r"D:\贴图\Painter PNG".into();
        paths.save(&path).unwrap();
        assert_eq!(Defaults::load(&path).unwrap(), paths);

        Defaults::save_language(&path, Language::English).unwrap();
        paths.language = Language::English;
        assert_eq!(Defaults::load(&path).unwrap(), paths);
        paths.export.parent = r"D:\涂装\UserSkins".into();
        paths.save(&path).unwrap();
        assert_eq!(Defaults::load(&path).unwrap(), paths);
    }
}
