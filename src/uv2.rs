mod area;

use crate::bake::{CAMO_SCALE_PERCENTS, scale_camo_uv};
use crate::materials::SkinProfile;
use crate::raster;
use crate::scene::{Point, Scene, TriangleUv, Uv};
use anyhow::{Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

type Point2 = [f64; 2];
type Triangle = [Point2; 3];

const MIN_DOUBLE_AREA: f64 = 1e-12;
const GRID: usize = 128;
const PREVIEW_SIZE: u32 = 256;

#[derive(Clone, Debug, Serialize)]
pub struct Uv2Block {
    pub object_index: usize,
    pub object: Vec<String>,
    pub material_slot: String,
    pub game_node: Option<String>,
    pub reused: bool,
}

#[derive(Debug, Serialize)]
pub struct OverlapSide {
    pub block: Uv2Block,
    /// Zero-based source polygon indices, independent of Painter's UV layout.
    pub polygons: Vec<usize>,
    #[serde(skip)]
    pub triangles: Vec<usize>,
}

#[derive(Debug, Serialize)]
pub struct OverlapSample {
    pub sides: [TriangleUv; 2],
    pub intersection: Vec<Uv>,
}

#[derive(Debug, Serialize)]
pub struct Uv2Overlap {
    #[serde(skip)]
    block_ids: [usize; 2],
    pub camouflage: String,
    pub sides: [OverlapSide; 2],
    /// Largest intersection where the two faces are in the same unwrapped tile.
    pub native: Option<OverlapSample>,
    /// Largest intersection between faces in different unwrapped tiles.
    pub tiled: Option<OverlapSample>,
    /// Estimated union area in a single Camo tile at the checked scale.
    pub area: f64,
    /// Bounds of all intersections after repeating the texture.
    pub uv_min: Uv,
    pub uv_max: Uv,
}

impl Uv2Overlap {
    pub fn reused_sides(&self) -> usize {
        self.sides.iter().filter(|side| side.block.reused).count()
    }
}

#[derive(Debug, Serialize)]
pub struct Uv2Report {
    pub scale_percent: u16,
    pub scanned_triangles: usize,
    pub reused_without_uv2: usize,
    pub overlaps: Vec<Uv2Overlap>,
}

pub struct OverlapCoverage {
    pub uv_min: Uv,
    pub uv_max: Uv,
    pub size: u32,
    /// Bit 0 marks native overlap and bit 1 marks overlap due to repeating tiles.
    pub pixels: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Surface {
    index: usize,
    polygon: usize,
    block: usize,
    uv: TriangleUv,
}

/// Matched UV2 geometry retained so other scales can be reviewed without reading
/// the game files or preparing the mesh again.
pub struct Uv2Scan {
    model: Vec<[Point; 3]>,
    blocks: Vec<Uv2Block>,
    patterns: BTreeMap<String, Vec<Surface>>,
    reused_without_uv2: usize,
}

impl Uv2Scan {
    pub fn new<'a>(
        scene: &Scene,
        profile: &SkinProfile,
        game_node: impl Fn(usize) -> Option<&'a str>,
    ) -> Self {
        let patterns: Vec<_> = scene
            .slots
            .iter()
            .map(|slot| profile.slots.get(slot)?.camouflage.as_deref())
            .collect();
        let reused: Vec<_> = scene
            .objects
            .iter()
            .map(|object| object.is_reused())
            .collect();
        let mut scan = Self {
            model: scene.faces.iter().map(|face| face.positions).collect(),
            blocks: Vec::new(),
            patterns: BTreeMap::new(),
            reused_without_uv2: 0,
        };
        let mut blocks = HashMap::new();
        let mut by_pattern = BTreeMap::<&str, Vec<Surface>>::new();
        for (index, face) in scene.faces.iter().enumerate() {
            let uv = face.camo.filter(|uv| {
                uv.iter()
                    .flatten()
                    .all(|v| v.is_finite() && v.abs() <= 16.0)
                    && double_area(uv.map(|p| p.map(f64::from))).abs() > MIN_DOUBLE_AREA
            });
            let (Some(uv), Some(pattern)) = (uv, patterns[face.slot]) else {
                scan.reused_without_uv2 += usize::from(reused[face.object]);
                continue;
            };
            let node = game_node(index);
            let block = *blocks
                .entry((face.object, face.slot, node))
                .or_insert_with(|| {
                    let id = scan.blocks.len();
                    scan.blocks.push(Uv2Block {
                        object_index: face.object,
                        object: scene.objects[face.object].path.clone(),
                        material_slot: scene.slots[face.slot].clone(),
                        game_node: node.map(str::to_owned),
                        reused: reused[face.object],
                    });
                    id
                });
            by_pattern.entry(pattern).or_default().push(Surface {
                index,
                polygon: face.polygon,
                block,
                uv,
            });
        }
        scan.patterns = by_pattern
            .into_iter()
            .map(|(name, surfaces)| (name.into(), surfaces))
            .collect();
        scan
    }

    pub fn model_triangles(&self) -> &[[Point; 3]] {
        &self.model
    }

    pub fn check(&self, scale_percent: u16) -> Result<Uv2Report> {
        ensure!(
            CAMO_SCALE_PERCENTS.contains(&scale_percent),
            "Choose a game camouflage scale from {CAMO_SCALE_PERCENTS:?} percent"
        );
        let mut overlaps = Vec::new();
        for (pattern, surfaces) in &self.patterns {
            let hits = check_pattern(surfaces, scale_percent);
            let areas = area::estimate(surfaces, scale_percent, &hits);
            for ((blocks, hit), area) in hits.into_iter().zip(areas) {
                let sides = std::array::from_fn(|side| {
                    let mut polygons: Vec<_> = hit.sides[side]
                        .iter()
                        .map(|&id| surfaces[id].polygon)
                        .collect();
                    polygons.sort_unstable();
                    polygons.dedup();
                    let mut triangles: Vec<_> = hit.sides[side]
                        .iter()
                        .map(|&id| surfaces[id].index)
                        .collect();
                    triangles.sort_unstable();
                    OverlapSide {
                        block: self.blocks[blocks[side]].clone(),
                        polygons,
                        triangles,
                    }
                });
                overlaps.push(Uv2Overlap {
                    block_ids: blocks,
                    camouflage: pattern.clone(),
                    sides,
                    native: hit.samples[0].as_ref().map(Sample::report),
                    tiled: hit.samples[1].as_ref().map(Sample::report),
                    area,
                    uv_min: unit_uv(hit.bounds.min),
                    uv_max: unit_uv(hit.bounds.max),
                });
            }
        }
        // Put pairs involving two independently painted surfaces first.
        overlaps.sort_by(|a, b| {
            b.reused_sides()
                .cmp(&a.reused_sides())
                .then_with(|| b.area.total_cmp(&a.area))
        });
        Ok(Uv2Report {
            scale_percent,
            scanned_triangles: self.patterns.values().map(Vec::len).sum(),
            reused_without_uv2: self.reused_without_uv2,
            overlaps,
        })
    }

    /// Rasterize the exact intersections for one pair at preview resolution.
    /// This is computed on selection so only one coverage image is kept in memory.
    pub fn coverage(&self, report: &Uv2Report, index: usize) -> Option<OverlapCoverage> {
        let overlap = report.overlaps.get(index)?;
        let surfaces: Vec<_> = self
            .patterns
            .get(&overlap.camouflage)?
            .iter()
            .copied()
            .filter(|face| {
                overlap
                    .block_ids
                    .iter()
                    .zip(&overlap.sides)
                    .any(|(&block, side)| {
                        face.block == block && side.triangles.binary_search(&face.index).is_ok()
                    })
            })
            .collect();
        let center: Uv = std::array::from_fn(|i| (overlap.uv_min[i] + overlap.uv_max[i]) * 0.5);
        let span = (0..2)
            .map(|i| overlap.uv_max[i] - overlap.uv_min[i])
            .fold(0.0001_f32, f32::max)
            * 1.14;
        let uv_min = center.map(|v| v - span * 0.5);
        let uv_max = center.map(|v| v + span * 0.5);
        let mut pixels = vec![0; (PREVIEW_SIZE * PREVIEW_SIZE) as usize];
        visit_intersections(
            &surfaces,
            report.scale_percent,
            |a, b| {
                let mut blocks = [a.block, b.block];
                blocks.sort_unstable();
                blocks == overlap.block_ids
            },
            |a, b, polygon, _| {
                let mask = 1 << usize::from(a.tile != b.tile);
                let normalized =
                    |point: Point2| std::array::from_fn(|i| (point[i] as f32 - uv_min[i]) / span);
                let start = normalized(polygon.points[0]);
                let mut covered = false;
                for edge in polygon.points()[1..].windows(2) {
                    let tri = [start, normalized(edge[0]), normalized(edge[1])];
                    raster::triangle(tri, PREVIEW_SIZE, |index, _| {
                        pixels[index] |= mask;
                        covered = true;
                    });
                }
                if !covered {
                    let count = polygon.len as f32;
                    let center = std::array::from_fn(|i| {
                        polygon
                            .points()
                            .iter()
                            .map(|&point| normalized(point)[i])
                            .sum::<f32>()
                            / count
                    });
                    pixels[raster::texel(center, PREVIEW_SIZE)] |= mask;
                }
            },
        );
        Some(OverlapCoverage {
            uv_min,
            uv_max,
            size: PREVIEW_SIZE,
            pixels,
        })
    }
}

fn to_uv(p: Point2) -> Uv {
    p.map(|v| v as f32)
}

fn unit_uv(p: Point2) -> Uv {
    p.map(|v| if v <= 0.0 { 0.0 } else { v.min(1.0) as f32 })
}

fn edge(a: Point2, b: Point2, p: Point2) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

fn double_area([a, b, c]: Triangle) -> f64 {
    edge(a, b, c)
}

#[derive(Clone, Copy)]
struct Bounds {
    min: Point2,
    max: Point2,
}

impl Bounds {
    const EMPTY: Self = Self {
        min: [f64::INFINITY; 2],
        max: [f64::NEG_INFINITY; 2],
    };

    fn from_points(points: &[Point2]) -> Self {
        let mut bounds = Self::EMPTY;
        for &[u, v] in points {
            bounds.include(Self {
                min: [u, v],
                max: [u, v],
            });
        }
        bounds
    }

    fn include(&mut self, other: Self) {
        for i in 0..2 {
            self.min[i] = self.min[i].min(other.min[i]);
            self.max[i] = self.max[i].max(other.max[i]);
        }
    }

    fn intersects(self, other: Self) -> bool {
        self.min[0] < other.max[0]
            && other.min[0] < self.max[0]
            && self.min[1] < other.max[1]
            && other.min[1] < self.max[1]
    }

    fn bins(self) -> impl Iterator<Item = usize> {
        let cell = |p: f64| ((p * GRID as f64) as usize).min(GRID - 1);
        let [x0, y0] = self.min.map(cell);
        let [x1, y1] = self.max.map(cell);
        (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| y * GRID + x))
    }
}

#[derive(Clone, Copy)]
struct Polygon {
    // The intersection of two triangles and a tile has at most ten vertices.
    points: [Point2; 10],
    len: usize,
}

impl Polygon {
    fn triangle(points: Triangle) -> Self {
        let mut polygon = Self {
            points: [[0.0; 2]; 10],
            len: 3,
        };
        polygon.points[..3].copy_from_slice(&points);
        polygon
    }

    fn points(&self) -> &[Point2] {
        &self.points[..self.len]
    }

    fn push(&mut self, point: Point2) {
        self.points[self.len] = point;
        self.len += 1;
    }

    fn clip(&mut self, distance: impl Fn(Point2) -> f64) {
        if self.len == 0 {
            return;
        }
        let old = *self;
        self.len = 0;
        let mut a = old.points[old.len - 1];
        let mut da = distance(a);
        for &b in old.points() {
            let db = distance(b);
            if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
                let t = da / (da - db);
                self.push(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t));
            }
            if db >= 0.0 {
                self.push(b);
            }
            a = b;
            da = db;
        }
    }

    fn double_area(&self) -> f64 {
        if self.len < 3 {
            return 0.0;
        }
        self.points()[1..]
            .windows(2)
            .map(|p| edge(self.points[0], p[0], p[1]))
            .sum::<f64>()
            .abs()
    }
}

#[derive(Clone, Copy)]
struct Piece {
    surface: usize,
    tile: [i32; 2],
    triangle: Triangle,
    bounds: Bounds,
}

struct Sample {
    sides: [Triangle; 2],
    intersection: Polygon,
    area: f64,
}

impl Sample {
    fn report(&self) -> OverlapSample {
        OverlapSample {
            sides: self.sides.map(|tri| tri.map(to_uv)),
            intersection: self
                .intersection
                .points()
                .iter()
                .copied()
                .map(unit_uv)
                .collect(),
        }
    }
}

struct PairHit {
    sides: [HashSet<usize>; 2],
    samples: [Option<Sample>; 2],
    bounds: Bounds,
}

fn check_pattern(surfaces: &[Surface], scale: u16) -> BTreeMap<[usize; 2], PairHit> {
    let mut hits = HashMap::<[usize; 2], PairHit>::new();
    visit_intersections(
        surfaces,
        scale,
        |_, _| true,
        |a, b, intersection, area| {
            let pair = if (surfaces[a.surface].block, a.surface, a.tile)
                <= (surfaces[b.surface].block, b.surface, b.tile)
            {
                [a, b]
            } else {
                [b, a]
            };
            let key = pair.map(|p| surfaces[p.surface].block);
            let hit = hits.entry(key).or_insert_with(|| PairHit {
                sides: Default::default(),
                samples: [None, None],
                bounds: Bounds::EMPTY,
            });
            for (side, piece) in hit.sides.iter_mut().zip(pair) {
                side.insert(piece.surface);
            }
            hit.bounds
                .include(Bounds::from_points(intersection.points()));
            let sample = &mut hit.samples[usize::from(a.tile != b.tile)];
            if sample.as_ref().is_none_or(|sample| area > sample.area) {
                *sample = Some(Sample {
                    sides: pair.map(|p| p.triangle),
                    intersection,
                    area,
                });
            }
        },
    );
    hits.into_iter().collect()
}

fn visit_intersections(
    surfaces: &[Surface],
    scale: u16,
    include_pair: impl Fn(&Surface, &Surface) -> bool,
    mut visit: impl FnMut(Piece, Piece, Polygon, f64),
) {
    let mut bins = vec![Vec::<usize>::new(); GRID * GRID];
    let mut pieces = Vec::<Piece>::new();
    let mut seen = Vec::<usize>::new();
    for (surface, face) in surfaces.iter().enumerate() {
        let mut triangle = scale_camo_uv(face.uv, scale).map(|p| p.map(f64::from));
        let area = double_area(triangle);
        if area.abs() <= MIN_DOUBLE_AREA {
            continue;
        }
        if area < 0.0 {
            triangle.swap(1, 2);
        }
        let bounds = Bounds::from_points(&triangle);
        let [x0, y0] = bounds.min.map(|v| v.floor() as i32);
        let [x1, y1] = bounds.max.map(|v| v.ceil() as i32);
        for y in y0..y1 {
            for x in x0..x1 {
                let tile = [x, y];
                // Move the entire triangle into each intersected copy of the texture.
                // Wrapping individual vertices would incorrectly join opposite tile edges.
                let shifted = triangle.map(|[u, v]| [u - f64::from(x), v - f64::from(y)]);
                let mut polygon = Polygon::triangle(shifted);
                if x != x0 || x + 1 != x1 {
                    polygon.clip(|p| p[0]);
                    polygon.clip(|p| 1.0 - p[0]);
                }
                if y != y0 || y + 1 != y1 {
                    polygon.clip(|p| p[1]);
                    polygon.clip(|p| 1.0 - p[1]);
                }
                if polygon.double_area() <= MIN_DOUBLE_AREA {
                    continue;
                }
                let current = Piece {
                    surface,
                    tile,
                    triangle: shifted,
                    bounds: Bounds::from_points(polygon.points()),
                };
                let stamp = pieces.len() + 1;
                for bin in current.bounds.bins() {
                    for &candidate in &bins[bin] {
                        if seen[candidate] == stamp {
                            continue;
                        }
                        seen[candidate] = stamp;
                        let other = pieces[candidate];
                        if !current.bounds.intersects(other.bounds)
                            || !include_pair(face, &surfaces[other.surface])
                        {
                            continue;
                        }
                        let mut intersection = polygon;
                        for i in 0..3 {
                            intersection
                                .clip(|p| edge(other.triangle[i], other.triangle[(i + 1) % 3], p));
                            if intersection.len < 3 {
                                break;
                            }
                        }
                        let area = intersection.double_area();
                        if area > MIN_DOUBLE_AREA {
                            visit(other, current, intersection, area);
                        }
                    }
                    bins[bin].push(pieces.len());
                }
                pieces.push(current);
                seen.push(0);
            }
        }
    }
}
