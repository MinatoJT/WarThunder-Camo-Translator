use camo_translator::materials::{SkinProfile, TextureBinding};
use camo_translator::scene::{Face, Object, Scene, TriangleUv};
use camo_translator::uv2::Uv2Scan;

type TestFace = (usize, usize, &'static str, TriangleUv);

fn scan(faces: &[TestFace]) -> Uv2Scan {
    let scene = Scene {
        slots: ["Body".into(), "Turret".into(), "Trim".into()].into(),
        objects: ["Reused", "Body Main"]
            .map(|name| Object {
                path: vec![name.into()],
                point_count: faces.len() * 3,
                polygon_count: faces.len(),
            })
            .into(),
        faces: faces
            .iter()
            .enumerate()
            .map(|(polygon, &(object, slot, _, uv))| Face {
                object,
                polygon,
                corners: [0, 1, 2],
                vertices: [0, 1, 2].map(|i| (polygon * 3 + i) as u32),
                slot,
                positions: [[polygon as f32, 0.0, 0.0]; 3],
                original: uv,
                paint: uv,
                tile: 1001,
                camo: Some(uv),
            })
            .collect(),
    };
    let profile = SkinProfile {
        unit: "test".into(),
        name: "Test".into(),
        slots: ["Body", "Turret", "Trim"]
            .into_iter()
            .zip(["shared_camo", "shared_camo", "other_camo"])
            .map(|(slot, camo)| {
                (
                    slot.into(),
                    TextureBinding {
                        color: format!("{slot}_c"),
                        normal: None,
                        camouflage: Some(camo.into()),
                        overlay: true,
                    },
                )
            })
            .collect(),
        candidates: Vec::new(),
    };
    Uv2Scan::new(&scene, &profile, |index| Some(faces[index].2))
}

const PANEL: TriangleUv = [[0.125, 0.125], [0.375, 0.125], [0.125, 0.375]];

#[test]
fn only_area_overlap_on_the_same_camo_is_reported() {
    let aabb_only = [[0.3125, 0.3125], [0.4375, 0.3125], [0.3125, 0.4375]];
    let edge_only = [[0.125, 0.125], [0.375, 0.125], [0.125, 0.0]];
    let point_only = [[0.0, 0.375], [0.125, 0.375], [0.0, 0.3125]];
    let reversed_panel = [PANEL[2], PANEL[1], PANEL[0]];
    let scan = scan(&[
        (0, 0, "left_fender", PANEL),
        (0, 0, "touching_panel", edge_only),
        (1, 1, "turret_plate", reversed_panel),
        (1, 2, "separate_texture", PANEL),
        (1, 0, "bbox_only", aabb_only),
        (1, 0, "touching_vertex", point_only),
    ]);
    let report = scan.check(200).unwrap();
    assert_eq!(report.overlaps.len(), 1);
    let overlap = &report.overlaps[0];
    assert_eq!(overlap.camouflage, "shared_camo");
    assert_eq!(
        overlap.sides[0].block.game_node.as_deref(),
        Some("left_fender")
    );
    assert_eq!(overlap.sides[1].block.material_slot, "Turret");
    assert_eq!(overlap.sides[1].polygons, [2]);
    assert!(overlap.native.is_some());
    assert!(overlap.tiled.is_none());
    assert_eq!(overlap.uv_min, [0.125, 0.125]);
    assert_eq!(overlap.uv_max, [0.375, 0.375]);
    let coverage = scan.coverage(&report, 0).unwrap();
    assert!(coverage.pixels.contains(&1));
    assert!(coverage.pixels.iter().all(|&pixel| pixel & 2 == 0));
}

#[test]
fn scale_can_create_a_tiled_overlap_without_changing_the_native_layout() {
    let near = [[0.3125, 0.3125], [0.4375, 0.3125], [0.3125, 0.4375]];
    let far = near.map(|[u, v]| [u + 0.5, v]);
    let scan = scan(&[(0, 0, "left_panel", near), (0, 0, "right_panel", far)]);
    assert!(scan.check(200).unwrap().overlaps.is_empty());
    let report = scan.check(100).unwrap();
    assert_eq!(report.overlaps.len(), 1);
    let overlap = &report.overlaps[0];
    assert!(overlap.native.is_none());
    assert!(overlap.tiled.is_some());
    assert_eq!(
        overlap.sides[0].block.game_node.as_deref(),
        Some("left_panel")
    );
    assert_eq!(
        overlap.sides[1].block.game_node.as_deref(),
        Some("right_panel")
    );
    assert_eq!(overlap.uv_min, [0.125, 0.125]);
    assert_eq!(overlap.uv_max, [0.375, 0.375]);
    let coverage = scan.coverage(&report, 0).unwrap();
    assert!(coverage.pixels.contains(&2));
    assert!(coverage.pixels.iter().all(|&pixel| pixel & 1 == 0));
    assert!((overlap.area - 0.03125).abs() < 0.0005);
}

#[test]
fn native_overlap_crossing_the_tile_edge_is_kept_in_the_unit_tile() {
    let across = [[0.875, 0.375], [1.125, 0.375], [1.0, 0.625]];
    let scan = scan(&[(0, 0, "left_panel", across), (1, 0, "body_panel", across)]);
    let report = scan.check(200).unwrap();
    assert_eq!(report.overlaps.len(), 1);
    let overlap = &report.overlaps[0];
    assert!(overlap.native.is_some());
    assert!(overlap.tiled.is_none());
    assert_eq!(overlap.uv_min, [0.0, 0.375]);
    assert_eq!(overlap.uv_max, [1.0, 0.625]);
}

#[test]
fn overlap_area_counts_a_shared_region_only_once() {
    let scan = scan(&[
        (0, 0, "stacked_panels", PANEL),
        (0, 0, "stacked_panels", PANEL),
        (0, 0, "stacked_panels", PANEL),
        (0, 0, "other_panel", PANEL),
        (0, 0, "other_panel", PANEL),
    ]);
    let report = scan.check(200).unwrap();
    assert_eq!(report.overlaps.len(), 3);
    let expected = 0.03125_f64;
    for pair in &report.overlaps {
        assert!((pair.area - expected).abs() < 0.0005, "{pair:?}");
    }
}

#[test]
fn overlap_area_includes_every_disconnected_shared_region() {
    let other = PANEL.map(|[u, v]| [u + 0.5, v + 0.5]);
    let scan = scan(&[
        (0, 0, "first", PANEL),
        (0, 0, "first", other),
        (0, 0, "second", PANEL),
        (0, 0, "second", other),
    ]);
    let report = scan.check(200).unwrap();
    assert_eq!(report.overlaps.len(), 1);
    assert!((report.overlaps[0].area - 0.0625).abs() < 0.0005);
}

#[test]
fn larger_intersection_ranks_above_a_thin_overlap_with_a_larger_bounds() {
    let thin = [[0.0625, 0.0625], [0.4375, 0.4375], [0.453125, 0.4375]];
    let wide = [[0.625, 0.625], [0.8125, 0.625], [0.625, 0.8125]];
    let scan = scan(&[
        (0, 0, "thin_a", thin),
        (0, 0, "thin_b", thin),
        (0, 0, "wide_a", wide),
        (0, 0, "wide_b", wide),
    ]);
    let report = scan.check(200).unwrap();
    assert_eq!(report.overlaps.len(), 2);
    assert_eq!(
        report.overlaps[0].sides[0].block.game_node.as_deref(),
        Some("wide_a")
    );
    assert!(report.overlaps[0].area > 3.0 * report.overlaps[1].area);
}
