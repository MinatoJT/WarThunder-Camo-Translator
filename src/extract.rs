//! Exports the installed game's LOD 0 as an OBJ archive with its original first UV set.

mod textures;

use crate::{
    catalog::{InstalledVehicle, identifier, is_game_root, text},
    materials::{material_texture, model_texture_names, read_model_descriptor},
    progress::Progress,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf, absolute},
};
use textures::{MaterialMaps, MaterialTextures, TextureArchive};
use wt_formats::{
    dynmodel::DynModel,
    grp::{GrpPack, class_id},
};
use wt_unpack::{
    blk::Block,
    camo::UvTriangle,
    texlib::TextureLibrary,
    vehicle::{self, Library, Vehicle},
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub struct ExtractRequest<'a> {
    pub game_root: &'a Path,
    pub vehicle: &'a InstalledVehicle,
    /// Folder that will receive `<vehicle id>.zip`.
    pub out: &'a Path,
}

pub fn archive(
    request: ExtractRequest<'_>,
    mut progress: impl FnMut(Progress<'_>),
) -> Result<PathBuf> {
    let unit = request.vehicle;
    ensure!(identifier(&unit.id), "Invalid game vehicle ID {}", unit.id);
    let out = absolute(request.out)?;
    let target = out.join(format!("{}.zip", unit.id));
    ensure!(
        !target.exists(),
        "Output already exists: {}",
        target.display()
    );
    ensure!(
        is_game_root(request.game_root),
        "Select the War Thunder installation folder"
    );

    progress(Progress::ReadVehicleMesh);
    let model = Library::with_index(request.game_root, Default::default())?
        .load_geometry(&unit.pack, &unit.model, 0)
        .with_context(|| format!("Reading game model {}", unit.model))?;
    ensure!(!model.meshes.is_empty(), "The game model has no geometry");
    let descriptor = read_model_descriptor(request.game_root, &unit.model)?;
    let texture_names = model_texture_names(&descriptor);
    let mut materials = material_textures(&descriptor, &texture_names, "matR");
    let rigid_count = materials.len();
    materials.extend(material_textures(&descriptor, &texture_names, "matS"));
    ensure!(
        materials.len() == model.materials.len(),
        "Game material count does not match the model"
    );
    let camo_uv = if materials.iter().any(|m| m.camouflage.is_some()) {
        camouflage_uvs(unit, &materials, rigid_count)?
    } else {
        BTreeMap::new()
    };

    progress(Progress::ReadVehicleTextures);
    let library = TextureLibrary::open(request.game_root)?;
    fs::create_dir_all(&out).with_context(|| format!("Opening {}", out.display()))?;
    let mut stage = tempfile::Builder::new()
        .prefix(".camo-model-")
        .tempfile_in(&out)?;
    let mut zip = ZipWriter::new(BufWriter::new(stage.as_file_mut()));
    zip.add_directory("textures/", SimpleFileOptions::default())?;
    let used: BTreeSet<_> = model.meshes.iter().map(|mesh| mesh.material).collect();
    let mut mtl = Vec::new();
    let mut textures = TextureArchive::new(&mut zip, &library);
    for material in used {
        let source = &materials[material];
        let maps = textures.maps(source, model.materials[material].alpha, &camo_uv)?;
        write_material(
            &mut mtl,
            &model.materials[material].name,
            source.glass,
            &maps,
        )?;
    }
    let texture_count = textures.written.len();
    for missing in &textures.unavailable {
        progress(Progress::VehicleTextureMissing(missing));
    }

    progress(Progress::PackVehicleModel);
    let text_options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.start_file(format!("{}.mtl", unit.id), text_options)?;
    zip.write_all(&mtl)?;
    zip.start_file(format!("{}.obj", unit.id), text_options)?;
    let triangles = write_obj(&mut zip, &unit.id, &model)?;
    zip.finish()?.flush()?;
    stage
        .persist_noclobber(&target)
        .with_context(|| format!("Saving {}", target.display()))?;
    progress(Progress::VehicleArchive {
        triangles,
        textures: texture_count,
    });
    Ok(target)
}

fn material_textures<'a>(
    model: &Block,
    names: &'a [Option<String>],
    group: &str,
) -> Vec<MaterialTextures<'a>> {
    model
        .blocks
        .iter()
        .find(|block| block.name == group)
        .into_iter()
        .flat_map(|block| &block.blocks)
        .map(|material| {
            let shader = text(material, "cls").unwrap_or_default();
            let tex = |key| material_texture(material, names, key);
            let color = tex("t0");
            MaterialTextures {
                color,
                camouflage: tex("t1").filter(|name| {
                    shader.contains("masked") && name.contains("_camo") && Some(*name) != color
                }),
                normal: tex("t2").filter(|name| name.ends_with("_n")),
                occlusion: tex("t3").filter(|name| name.ends_with("_ao")),
                glass: shader.contains("glass"),
                packed_occlusion: shader.ends_with("chrome_bump"),
            }
        })
        .collect()
}

// The game's camouflage is sampled with UV2, then written to the diffuse image on UV1.
// Only the original first UV set is written to the OBJ.
fn camouflage_uvs(
    vehicle: &InstalledVehicle,
    materials: &[MaterialTextures<'_>],
    rigid_count: usize,
) -> Result<BTreeMap<String, Vec<UvTriangle>>> {
    let file = vehicle::map(&vehicle.pack)?;
    let pack = GrpPack::parse(&file)?;
    let resource = pack
        .find(&vehicle.model, class_id::DYN_MODEL)
        .context("Missing game model")?;
    let model = DynModel::parse(pack.data(resource))?;
    let lod = model.lods.first().context("Missing LOD 0")?;
    let rigid = lod
        .rigids
        .iter()
        .flat_map(|part| &part.elems)
        .map(|elem| (elem, &model.vdata, 0));
    let skin = lod
        .skins
        .iter()
        .flat_map(|part| &part.elems)
        .map(|elem| (elem, &model.skin_vdata, rigid_count));
    let mut by_texture = BTreeMap::<String, Vec<_>>::new();
    for (elem, buffers, offset) in rigid.chain(skin) {
        let material = &materials[offset + elem.material];
        if material.camouflage.is_none() {
            continue;
        }
        let Some(name) = material.color_name() else {
            continue;
        };
        let buffer = &buffers[elem.vdata];
        if !buffer.has_uv1() {
            continue;
        }
        let out = by_texture.entry(name).or_default();
        let indices = &buffer.indices[elem.first_index..elem.first_index + elem.triangles * 3];
        for &[a, b, c] in indices.as_chunks::<3>().0 {
            let [a, b, c] =
                [a, b, c].map(|index| model.vertex(buffer, index as usize + elem.base_vertex));
            let triangle = [a?, b?, c?].map(|p| [p.uv[0], p.uv[1], p.uv1[0], p.uv1[1]]);
            if triangle.iter().flatten().all(|v| v.is_finite()) {
                out.push(triangle);
            }
        }
    }
    Ok(by_texture)
}

fn obj_label(label: &str) -> String {
    label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '@') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn write_material(
    output: &mut impl Write,
    name: &str,
    glass: bool,
    maps: &MaterialMaps,
) -> Result<()> {
    writeln!(output, "newmtl {}", obj_label(name))?;
    if glass {
        writeln!(
            output,
            "Kd 0.000 0.000 0.000\nKs 1.000 1.000 1.000\nNs 255\nd 0.1"
        )?;
    } else {
        writeln!(output, "Kd 1.000 1.000 1.000\nKs 0.502 0.502 0.502\nNs 30")?;
    }
    writeln!(output, "Ke 0.000 0.000 0.000")?;
    for (tag, file) in [
        ("map_Kd", &maps.color),
        ("map_Ks", &maps.specular),
        ("map_normal", &maps.normal),
        ("map_ao", &maps.occlusion),
        ("map_d", &maps.opacity),
    ] {
        if let Some(file) = file {
            writeln!(output, "{tag} textures/{file}")?;
        }
    }
    writeln!(output)?;
    Ok(())
}

fn write_obj(mut output: impl Write, id: &str, model: &Vehicle) -> Result<usize> {
    writeln!(output, "mtllib {id}.mtl")?;
    let mut meshes: Vec<_> = model.meshes.iter().collect();
    meshes.sort_by_key(|mesh| (mesh.node, mesh.material));
    let mut previous = None;
    let mut offset = 1;
    let mut triangles = 0;
    for mesh in meshes {
        if previous != Some(mesh.node) {
            let name = obj_label(&model.nodes[mesh.node].name);
            writeln!(output, "o vehicle#{name}_{}", mesh.node)?;
            previous = Some(mesh.node);
        }
        let n = mesh.positions.len();
        ensure!(
            n == mesh.uvs.len() && n == mesh.normals.len(),
            "Incomplete game vertex data"
        );
        // Y up, with the length of the vehicle along Z, as in the source OBJ example.
        for &[x, y, z] in &mesh.positions {
            writeln!(output, "v {} {y} {x}", -z)?;
        }
        for &[u, v] in &mesh.uvs {
            writeln!(output, "vt {u} {}", 1.0 - v)?;
        }
        for &[x, y, z] in &mesh.normals {
            writeln!(output, "vn {} {y} {x}", -z)?;
        }
        let material = obj_label(&model.materials[mesh.material].name);
        writeln!(output, "g {material}\nusemtl {material}")?;
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = [a, b, c].map(|i| i as usize + offset);
            writeln!(output, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}")?;
            triangles += 1;
        }
        offset += n;
    }
    Ok(triangles)
}
