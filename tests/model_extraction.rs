use camo_translator::{
    catalog::{Catalog, Family, InstalledVehicle},
    extract::{self, ExtractRequest},
};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
use zip::ZipArchive;

#[test]
fn model_extraction_keeps_an_existing_archive() {
    let output = tempfile::tempdir().unwrap();
    let target = output.path().join("germ_leopard_2a8.zip");
    fs::write(&target, b"previous export").unwrap();
    let vehicle = InstalledVehicle {
        id: "germ_leopard_2a8".into(),
        model: "leopard_2a8".into(),
        name: "Leopard 2A8".into(),
        english: "Leopard 2A8".into(),
        family: Family::Ground,
        pack: PathBuf::from("unused.grp"),
    };
    let error = extract::archive(
        ExtractRequest {
            game_root: Path::new("unused"),
            vehicle: &vehicle,
            out: output.path(),
        },
        |_| {},
    )
    .unwrap_err();
    assert!(error.to_string().contains("already exists"), "{error:#}");
    assert_eq!(fs::read(target).unwrap(), b"previous export");
}

#[test]
#[ignore = "requires a local War Thunder installation"]
fn extracted_zip_has_portable_obj_material_and_texture_references() {
    let game = PathBuf::from(std::env::var_os("CAMO_TEST_GAME_ROOT").unwrap());
    let id =
        std::env::var("CAMO_TEST_EXTRACT_VEHICLE").unwrap_or_else(|_| "germ_leopard_2a8".into());
    let catalog = Catalog::scan(&game).unwrap();
    let vehicle = catalog.vehicle(&id).unwrap();
    let out = tempfile::tempdir().unwrap();
    let path = extract::archive(
        ExtractRequest {
            game_root: &game,
            vehicle,
            out: out.path(),
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(path, out.path().join(format!("{id}.zip")));
    let mut zip = ZipArchive::new(File::open(path).unwrap()).unwrap();
    for name in zip.file_names() {
        assert!(
            name == format!("{id}.obj")
                || name == format!("{id}.mtl")
                || (name.starts_with("textures/") && !name.contains('\\') && !name.contains("..")),
            "{name}"
        );
    }
    let mut mtl = String::new();
    zip.by_name(&format!("{id}.mtl"))
        .unwrap()
        .read_to_string(&mut mtl)
        .unwrap();
    let maps: Vec<_> = mtl
        .lines()
        .filter_map(|line| {
            line.strip_prefix("map_")?
                .split_once(' ')
                .map(|(_, name)| name)
        })
        .collect();
    assert!(!maps.is_empty());
    for map in maps {
        assert!(map.starts_with("textures/"), "{map}");
        assert!(zip.by_name(map).unwrap().size() > 0, "{map}");
    }
    let mut obj = String::new();
    zip.by_name(&format!("{id}.obj"))
        .unwrap()
        .read_to_string(&mut obj)
        .unwrap();
    assert!(obj.starts_with(&format!("mtllib {id}.mtl\n")));
    assert!(obj.lines().any(|line| line.starts_with("vt ")));
    assert!(obj.lines().any(|line| line.starts_with("f ")));
    for material in obj.lines().filter_map(|line| line.strip_prefix("usemtl ")) {
        assert!(
            mtl.lines()
                .any(|line| line.strip_prefix("newmtl ") == Some(material))
        );
    }
}
