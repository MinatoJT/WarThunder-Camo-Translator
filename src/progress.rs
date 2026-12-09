use std::fmt;
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub enum Progress<'a> {
    ReadVehicleMesh,
    ReadVehicleTextures,
    VehicleTextureMissing(&'a str),
    PackVehicleModel,
    VehicleArchive {
        triangles: usize,
        textures: usize,
    },
    ReadMesh,
    ScanDefaultHiddenFaces,
    MatchCamouflage(&'a Path),
    FaceMatches {
        matched: usize,
        total: usize,
    },
    DefaultHiddenFaces {
        nodes: usize,
        removable: usize,
    },
    ScanUv2,
    Uv2Summary {
        scale_percent: u16,
        pairs: usize,
        reused_pairs: usize,
    },
    SeparateUvIslands,
    WritePainterMesh,
    ReadProject,
    ReadTextures {
        slot: &'a str,
        tiles: usize,
    },
    ReprojectTextures {
        slot: &'a str,
        tiles: usize,
    },
    AdjustColors(&'a str),
    ReusedUvWarning {
        slot: &'a str,
        mixed: usize,
        missing: usize,
    },
    CamoUvConflict(usize),
    WriteCamouflage,
    AssembleRenderModel,
    RenderSummary {
        slots: usize,
        linked: usize,
        missing: usize,
    },
}

impl fmt::Display for Progress<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadVehicleMesh => f.write_str("Reading the vehicle model and original UV1"),
            Self::ReadVehicleTextures => f.write_str("Reading the vehicle's game textures"),
            Self::VehicleTextureMissing(texture) => write!(f, "Texture unavailable: {texture}"),
            Self::PackVehicleModel => f.write_str("Packing OBJ, MTL and textures into ZIP"),
            Self::VehicleArchive {
                triangles,
                textures,
            } => {
                write!(f, "Packed {triangles} triangles and {textures} textures")
            }
            Self::ReadMesh => f.write_str("Reading objects and material slots"),
            Self::ScanDefaultHiddenFaces => f.write_str("Reading the game's default hidden nodes"),
            Self::MatchCamouflage(pack) => {
                write!(f, "Matching game camouflage UVs from {}", pack.display())
            }
            Self::FaceMatches { matched, total } => {
                write!(f, "Matched {matched} of {total} overall faces")
            }
            Self::DefaultHiddenFaces { nodes, removable } => {
                write!(
                    f,
                    "{nodes} default hidden nodes, {removable} removable source triangles"
                )
            }
            Self::ScanUv2 => f.write_str("Checking for overlapping camouflage UV2"),
            Self::Uv2Summary {
                scale_percent,
                pairs,
                reused_pairs,
            } => write!(
                f,
                "UV2 at {scale_percent}%: {pairs} overlapping pairs, {reused_pairs} involving Reused"
            ),
            Self::SeparateUvIslands => f.write_str("Arranging Reused UVs for independent painting"),
            Self::WritePainterMesh => f.write_str("Exporting the Painter mesh"),
            Self::ReadProject => f.write_str("Reading project"),
            Self::ReadTextures { slot, tiles } => {
                write!(f, "Reading {tiles} Painter tiles for {slot}")
            }
            Self::ReprojectTextures { slot, tiles } => {
                write!(f, "Reprojecting {slot} from {tiles} Painter tiles")
            }
            Self::AdjustColors(texture) => write!(f, "Adjusting colors for {texture}"),
            Self::ReusedUvWarning {
                slot,
                mixed,
                missing,
            } => write!(
                f,
                "{slot}: {mixed} Reused texels also cover ordinary objects; {missing} lack UV2"
            ),
            Self::CamoUvConflict(pixels) => write!(
                f,
                "{pixels} camouflage texels received different Reused colors"
            ),
            Self::WriteCamouflage => f.write_str("Writing skin files and export report"),
            Self::AssembleRenderModel => {
                f.write_str("Creating material slots for each used Painter UDIM and linking PNGs")
            }
            Self::RenderSummary {
                slots,
                linked,
                missing,
            } => write!(
                f,
                "Created {slots} material slots and linked {linked} PNGs. Missing maps: {missing}. See render-report.json."
            ),
        }
    }
}
