use super::{locale::Language, theme};
use camo_translator::{scene::Point, uv2::Uv2Overlap};
use eframe::egui::{
    Color32, ColorImage, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2,
};

pub const SIDE_COLORS: [Color32; 2] = [
    Color32::from_rgb(66, 183, 238),
    Color32::from_rgb(255, 154, 76),
];
pub const PREVIEW_BACKGROUND: Color32 = Color32::from_rgb(35, 36, 38);
const BOTH_SIDES: Color32 = Color32::from_rgb(196, 157, 240);
const SAMPLES_PER_AXIS: usize = 2;
const DEPTH_TOLERANCE: f32 = 1e-5;

#[derive(Clone, Copy, PartialEq)]
struct View {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    focused: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            yaw: 0.95,
            pitch: 0.35,
            zoom: 1.0,
            focused: false,
        }
    }
}

pub struct ModelPreview {
    view: View,
    bounds: [Point; 2],
    cache_key: Option<([usize; 2], usize, View)>,
    texture: Option<TextureHandle>,
}

impl ModelPreview {
    pub fn new(triangles: &[[Point; 3]]) -> Self {
        Self {
            view: View::default(),
            bounds: bounds(triangles.iter()),
            cache_key: None,
            texture: None,
        }
    }

    pub fn invalidate(&mut self) {
        self.cache_key = None;
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        height: f32,
        triangles: &[[Point; 3]],
        index: usize,
        overlap: &Uv2Overlap,
        lang: Language,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::label(lang.text("模型预览", "Model Preview")));
            if ui
                .selectable_value(&mut self.view.focused, false, lang.text("全车", "Full"))
                .clicked()
            {
                self.view.zoom = 1.0;
            }
            if ui
                .selectable_value(&mut self.view.focused, true, lang.text("定位", "Focus"))
                .clicked()
            {
                self.view.zoom = 1.0;
            }
        });
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::drag());
        let delta = response.drag_delta();
        self.view.yaw -= delta.x * 0.012;
        self.view.pitch = (self.view.pitch + delta.y * 0.012).clamp(-1.55, 1.55);
        if response.hovered() {
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            self.view.zoom = (self.view.zoom * (scroll * 0.003).exp()).clamp(0.6, 5.0);
        }
        response.on_hover_text(lang.text(
            "拖动旋转，滚轮缩放。蓝色和橙色对应重叠双方，紫色表示两边都包含该面。",
            "Drag to rotate. Scroll to zoom. Blue and orange mark the two sides. Purple marks faces included on both sides.",
        ));

        let pixels = rect.size() * ui.ctx().pixels_per_point();
        let limit = (1200.0 / pixels.x).min(480.0 / pixels.y).min(1.0);
        let size = [pixels.x, pixels.y].map(|axis| (axis * limit).round().max(1.0) as usize);
        let key = (size, index, self.view);
        if self.cache_key != Some(key) {
            let image = self.render(size, triangles, overlap);
            match &mut self.texture {
                Some(texture) => texture.set(image, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(ui.ctx().load_texture(
                        "uv2-model-preview",
                        image,
                        TextureOptions::LINEAR,
                    ));
                }
            }
            self.cache_key = Some(key);
        }
        if let Some(texture) = &self.texture {
            ui.painter().image(
                texture.id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    }

    fn render(
        &self,
        size: [usize; 2],
        triangles: &[[Point; 3]],
        overlap: &Uv2Overlap,
    ) -> ColorImage {
        let (sy, cy) = self.view.yaw.sin_cos();
        let (sp, cp) = self.view.pitch.sin_cos();
        let projection = [
            [cy, 0.0, -sy],
            [-sy * sp, cp, -cy * sp],
            [sy * cp, sp, cy * cp],
        ];
        let orient = |point| projection.map(|axis| dot(point, axis));
        let ids = || {
            overlap
                .sides
                .iter()
                .flat_map(|side| side.triangles.iter().copied())
        };
        let [min, max] = if self.view.focused {
            bounds(ids().map(|index| &triangles[index]))
        } else {
            self.bounds
        };
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for corner in 0..8 {
            let point = orient(std::array::from_fn(|i| {
                if corner & (1 << i) == 0 {
                    min[i]
                } else {
                    max[i]
                }
            }));
            for i in 0..2 {
                lo[i] = lo[i].min(point[i]);
                hi[i] = hi[i].max(point[i]);
            }
        }
        let center = std::array::from_fn::<_, 2, _>(|i| (lo[i] + hi[i]) * 0.5);
        let [width, height] = size.map(|axis| axis as f32);
        let scale = ((width * 0.92) / (hi[0] - lo[0]).max(0.00001))
            .min((height * 0.88) / (hi[1] - lo[1]).max(0.00001))
            * self.view.zoom;
        let project = |[x, y, depth]: Point| {
            [
                width * 0.5 + (x - center[0]) * scale,
                height * 0.5 + (center[1] - y) * scale,
                depth,
            ]
        };
        let mut raster = PreviewRaster::new(size);
        let mut selected = overlap
            .sides
            .each_ref()
            .map(|side| side.triangles.iter().copied().peekable());
        for (index, triangle) in triangles.iter().enumerate() {
            let highlight = match selected
                .each_mut()
                .map(|side| side.next_if_eq(&index).is_some())
            {
                [true, true] => Some(BOTH_SIDES),
                [true, false] => Some(SIDE_COLORS[0]),
                [false, true] => Some(SIDE_COLORS[1]),
                _ => None,
            };
            let p = triangle.map(orient);
            let normal = cross(sub(p[1], p[0]), sub(p[2], p[0]));
            if normal[2].abs() * scale * scale < 1e-6 {
                continue;
            }
            let lighting = dot(normal, [-0.28, 0.45, 0.85]).abs() / dot(normal, normal).sqrt();
            let gray = (74.0 + 92.0 * lighting) as u8;
            raster.draw(p.map(project), Color32::from_gray(gray), highlight);
        }
        raster.finish()
    }
}

fn bounds<'a>(triangles: impl Iterator<Item = &'a [Point; 3]>) -> [Point; 2] {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for triangle in triangles {
        for point in triangle {
            for axis in 0..3 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
    }
    [min, max]
}

fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn cross(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}

#[derive(Clone, Copy)]
struct PreviewSample {
    depth: f32,
    color: Color32,
    highlight_depth: f32,
    highlight: Color32,
}

struct PreviewRaster {
    size: [usize; 2],
    samples: Vec<PreviewSample>,
}

impl PreviewRaster {
    fn new(size: [usize; 2]) -> Self {
        let clear = PreviewSample {
            depth: f32::NEG_INFINITY,
            color: PREVIEW_BACKGROUND,
            highlight_depth: f32::NEG_INFINITY,
            highlight: Color32::TRANSPARENT,
        };
        Self {
            size,
            samples: vec![clear; size[0] * size[1] * SAMPLES_PER_AXIS.pow(2)],
        }
    }

    fn draw(&mut self, points: [Point; 3], color: Color32, highlight: Option<Color32>) {
        let xy = points.map(|p| [p[0], p[1]].map(|v| f64::from(v) * SAMPLES_PER_AXIS as f64));
        let [width, height] = self.size.map(|axis| axis * SAMPLES_PER_AXIS);
        let range = |axis: usize, extent: usize| {
            let min = xy.iter().map(|p| p[axis]).fold(f64::INFINITY, f64::min);
            let max = xy.iter().map(|p| p[axis]).fold(f64::NEG_INFINITY, f64::max);
            let first = ((min - 0.5).ceil() as usize).min(extent);
            let end = (((max - 0.5).floor() + 1.0) as usize).min(extent);
            first..end
        };
        let columns = range(0, width);
        let rows = range(1, height);
        if columns.is_empty() || rows.is_empty() {
            return;
        }

        let line = |[ax, ay]: [f64; 2], [bx, by]: [f64; 2]| [ay - by, bx - ax, ax * by - ay * bx];
        let edges = [line(xy[1], xy[2]), line(xy[2], xy[0]), line(xy[0], xy[1])];
        let eval = |[a, b, c]: [f64; 3], [x, y]: [f64; 2]| a * x + b * y + c;
        let area = eval(edges[0], xy[0]);
        if area.abs() <= 1e-10 {
            return;
        }
        let sign = area.signum();
        for y in rows {
            let sample_y = y as f64 + 0.5;
            for x in columns.clone() {
                let sample_x = x as f64 + 0.5;
                let weights = edges.map(|edge| eval(edge, [sample_x, sample_y]));
                if weights.iter().any(|w| w * sign < 0.0) {
                    continue;
                }
                let depth = (weights[0] * f64::from(points[0][2])
                    + weights[1] * f64::from(points[1][2])
                    + weights[2] * f64::from(points[2][2]))
                    / area;
                let depth = depth as f32;
                let sample = &mut self.samples[y * width + x];
                if depth > sample.depth + DEPTH_TOLERANCE {
                    sample.depth = depth;
                    sample.color = color;
                }
                // Keep hidden selections visible and resolve overlap between highlighted faces.
                if let Some(highlight) = highlight
                    && depth > sample.highlight_depth + DEPTH_TOLERANCE
                {
                    sample.highlight_depth = depth;
                    sample.highlight = highlight;
                }
            }
        }
    }

    fn finish(self) -> ColorImage {
        let [width, height] = self.size;
        let stride = width * SAMPLES_PER_AXIS;
        let count = SAMPLES_PER_AXIS.pow(2) as u16;
        let mut pixels = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let mut rgb = [0_u16; 3];
                for dy in 0..SAMPLES_PER_AXIS {
                    let row = (y * SAMPLES_PER_AXIS + dy) * stride;
                    for dx in 0..SAMPLES_PER_AXIS {
                        let sample = &self.samples[row + x * SAMPLES_PER_AXIS + dx];
                        let color = if sample.highlight == Color32::TRANSPARENT {
                            sample.color
                        } else {
                            sample.highlight
                        };
                        for (sum, value) in rgb.iter_mut().zip(color.to_array()) {
                            *sum += u16::from(value);
                        }
                    }
                }
                let [r, g, b] = rgb.map(|channel| ((channel + count / 2) / count) as u8);
                pixels.push(Color32::from_rgb(r, g, b));
            }
        }
        ColorImage::new(self.size, pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_faces_use_depth_at_each_pixel() {
        let mut frame = PreviewRaster::new([8, 8]);
        let flat = [[0.0, 0.0, 0.0], [8.0, 0.0, 0.0], [0.0, 8.0, 0.0]];
        let sloped = [[0.0, 0.0, -1.0], [8.0, 0.0, 1.0], [0.0, 8.0, -1.0]];
        frame.draw(flat, Color32::WHITE, None);
        frame.draw(sloped, Color32::GRAY, None);
        let image = frame.finish();
        assert_eq!(image[(1, 1)], Color32::WHITE);
        assert_eq!(image[(6, 0)], Color32::GRAY);
    }

    #[test]
    fn diagonal_edge_blends_covered_and_uncovered_samples() {
        let mut frame = PreviewRaster::new([4, 4]);
        let triangle = [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0]];
        frame.draw(triangle, Color32::WHITE, None);
        let image = frame.finish();
        assert_eq!(image[(0, 0)], Color32::WHITE);
        assert_eq!(image[(3, 3)], PREVIEW_BACKGROUND);
        let edge = image[(2, 1)].r();
        assert!(edge > PREVIEW_BACKGROUND.r() && edge < 255);
    }
}
