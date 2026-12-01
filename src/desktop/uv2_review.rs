use super::{
    job::Uv2Action,
    locale::Language,
    model_preview::{ModelPreview, PREVIEW_BACKGROUND, SIDE_COLORS},
    theme,
};
use camo_translator::{
    bake::CAMO_SCALE_PERCENTS,
    scene::Uv,
    uv2::{OverlapCoverage, OverlapSample, OverlapSide, Uv2Overlap, Uv2Report, Uv2Scan},
};
use eframe::egui::{
    self, Button, Color32, ComboBox, Context, Modal, Rect, ScrollArea, Sense, Shape, Stroke,
    TextEdit, Ui, vec2,
};
use std::sync::{Arc, mpsc::Sender};

struct Row {
    label: String,
    searchable: String,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum SortOrder {
    #[default]
    Reused,
    AreaDescending,
    AreaAscending,
}

impl SortOrder {
    fn label(self, lang: Language) -> &'static str {
        match self {
            Self::Reused => lang.text("Reused 优先", "Reused First"),
            Self::AreaDescending => lang.text("面积从大到小", "Largest Area First"),
            Self::AreaAscending => lang.text("面积从小到大", "Smallest Area First"),
        }
    }
}

struct CoverageView {
    index: usize,
    data: OverlapCoverage,
    textures: [Option<egui::TextureHandle>; 2],
}

pub struct Uv2Review {
    scan: Arc<Uv2Scan>,
    report: Arc<Uv2Report>,
    reply: Sender<Uv2Action>,
    pending_scale: Option<u16>,
    rows: Vec<Row>,
    sort: SortOrder,
    order: Vec<usize>,
    reset_scroll: bool,
    reused_only: bool,
    query: String,
    selected: Option<usize>,
    preview_pending: bool,
    coverage: Option<CoverageView>,
    show_tiled: bool,
    model: ModelPreview,
}

impl Uv2Review {
    pub fn new(scan: Arc<Uv2Scan>, report: Arc<Uv2Report>, reply: Sender<Uv2Action>) -> Self {
        let model = ModelPreview::new(scan.model_triangles());
        let reused_only = report.overlaps.iter().any(|pair| pair.reused_sides() > 0);
        let rows = rows(&report);
        let order = (0..rows.len()).collect();
        Self {
            scan,
            report,
            reply,
            pending_scale: None,
            rows,
            sort: SortOrder::default(),
            order,
            reset_scroll: false,
            reused_only,
            query: String::new(),
            selected: None,
            preview_pending: false,
            coverage: None,
            show_tiled: false,
            model,
        }
    }

    pub fn set_report(&mut self, report: Arc<Uv2Report>) {
        self.rows = rows(&report);
        self.report = report;
        self.pending_scale = None;
        self.rebuild_order();
        self.preview_pending = false;
        self.coverage = None;
        self.show_tiled = false;
        self.model.invalidate();
    }

    pub fn set_coverage(&mut self, index: usize, coverage: Option<OverlapCoverage>) {
        self.preview_pending = false;
        if self.selected == Some(index) {
            self.coverage = coverage.map(|data| CoverageView {
                index,
                data,
                textures: [None, None],
            });
        }
    }

    pub fn cancel(self) {
        let _ = self.reply.send(Uv2Action::Cancel);
    }

    pub fn show(&mut self, ctx: &Context, lang: Language) -> bool {
        let response = Modal::new(egui::Id::new("uv2-overlap-review"))
            .frame(theme::card())
            .show(ctx, |ui| self.contents(ui, lang));
        if let Some(action) = response
            .inner
            .or_else(|| response.should_close().then_some(Uv2Action::Cancel))
        {
            let _ = self.reply.send(action);
            return true;
        }
        false
    }

    fn contents(&mut self, ui: &mut Ui, lang: Language) -> Option<Uv2Action> {
        let space = ui.ctx().content_rect().size();
        let width = (space.x - 72.0).min(1000.0);
        ui.set_width(width);
        ui.label(theme::title(
            lang.text("UV2 复用检查", "UV2 Overlap Review"),
        ));
        ui.label(theme::note(lang.text(
            "点选一组查看重叠面。如果两边都使用 Camo，重叠处会共用颜色。",
            "Select a pair to locate its overlapping faces. Where both surfaces use Camo, the shared area uses the same color.",
        )));
        let pending = self.pending_scale.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::label(
                lang.text("游戏内 Camo 缩放", "In-Game Camo Scale"),
            ));
            let scale = self.report.scale_percent;
            let mut chosen = self.pending_scale.unwrap_or(scale);
            ui.add_enabled_ui(!pending && self.report.scanned_triangles > 0, |ui| {
                ComboBox::from_id_salt("uv2-review-scale")
                    .width(80.0)
                    .height(240.0)
                    .selected_text(format!("{chosen}%"))
                    .show_ui(ui, |ui| {
                        for percent in CAMO_SCALE_PERCENTS.into_iter().rev() {
                            ui.selectable_value(&mut chosen, percent, format!("{percent}%"));
                        }
                    });
            });
            if chosen != scale && !pending && self.reply.send(Uv2Action::Check(chosen)).is_ok() {
                self.pending_scale = Some(chosen);
            }
            if self.pending_scale.is_some() {
                ui.spinner();
                ui.label(theme::note(
                    lang.text("正在重新检查…", "Checking this scale…"),
                ));
            }
        });

        let reused_count = self
            .report
            .overlaps
            .iter()
            .filter(|pair| pair.reused_sides() > 0)
            .count();
        let total = self.report.overlaps.len();
        let missing = self.report.reused_without_uv2;
        if missing > 0 {
            ui.label(theme::note(match lang {
                Language::Chinese => {
                    format!("另有 {missing} 个 Reused 三角面没有可用的 Camo UV2。")
                }
                Language::English => format!("{missing} Reused triangles have no usable Camo UV2."),
            }));
        }
        if self.report.scanned_triangles == 0 {
            ui.label(lang.text(
                "没有匹配到可检查的 Camo UV2。",
                "No usable Camo UV2 was matched.",
            ));
        } else if total == 0 {
            ui.label(lang.text(
                "这个比例下未发现 UV2 面积重叠。",
                "No UV2 area overlaps at this scale.",
            ));
        } else {
            ui.add_enabled_ui(self.pending_scale.is_none(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    let previous_filter = self.reused_only;
                    ui.selectable_value(
                        &mut self.reused_only,
                        true,
                        match lang {
                            Language::Chinese => format!("涉及 Reused（{reused_count}）"),
                            Language::English => format!("Involving Reused ({reused_count})"),
                        },
                    );
                    ui.selectable_value(
                        &mut self.reused_only,
                        false,
                        match lang {
                            Language::Chinese => format!("全部（{total}）"),
                            Language::English => format!("All ({total})"),
                        },
                    );
                    let query = ui.add(
                        TextEdit::singleline(&mut self.query)
                            .desired_width(220.0)
                            .hint_text(lang.text(
                                "搜索对象、材质槽或游戏节点",
                                "Search objects, materials or game nodes",
                            )),
                    );
                    if query.changed() || previous_filter != self.reused_only {
                        self.reset_scroll = true;
                    }
                    let previous_sort = self.sort;
                    ui.label(lang.text("排序", "Sort"));
                    ComboBox::from_id_salt("uv2-sort")
                        .selected_text(self.sort.label(lang))
                        .show_ui(ui, |ui| {
                            for order in [
                                SortOrder::Reused,
                                SortOrder::AreaDescending,
                                SortOrder::AreaAscending,
                            ] {
                                ui.selectable_value(&mut self.sort, order, order.label(lang));
                            }
                        });
                    if previous_sort != self.sort {
                        self.rebuild_order();
                    }
                });
                ui.separator();
                ScrollArea::vertical()
                    .id_salt("uv2-review-content")
                    .max_height((space.y - 270.0).min(450.0))
                    .show(ui, |ui| self.overlaps(ui, width, space.y, lang));
            });
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.pending_scale.is_none(),
                    Button::new(lang.text("继续生成 Painter 模型", "Generate Painter Model"))
                        .fill(theme::ACCENT)
                        .min_size(vec2(178.0, 36.0)),
                )
                .clicked()
            {
                return Some(Uv2Action::Continue);
            }
            if ui
                .button(lang.text("取消生成", "Cancel Preparation"))
                .clicked()
            {
                return Some(Uv2Action::Cancel);
            }
            None
        })
        .inner
    }

    fn overlaps(&mut self, ui: &mut Ui, width: f32, window_height: f32, lang: Language) {
        let query = self.query.trim().to_lowercase();
        let matches: Vec<_> = self
            .order
            .iter()
            .copied()
            .filter(|&index| {
                (!self.reused_only || self.report.overlaps[index].reused_sides() > 0)
                    && self.rows[index].searchable.contains(&query)
            })
            .collect();
        let Some(first) = matches.first().copied() else {
            self.selected = None;
            ui.label(lang.text("当前筛选下没有重叠项。", "No overlaps match these filters."));
            return;
        };
        if self.selected.is_none_or(|index| !matches.contains(&index)) {
            self.select(first);
        }
        let list_width = (width * 0.33).clamp(218.0, 326.0);
        let height = (window_height - 282.0).min(430.0);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(list_width);
                let mut list = ScrollArea::vertical()
                    .id_salt("uv2-overlap-list")
                    .max_height(height)
                    .auto_shrink([false, false]);
                if std::mem::take(&mut self.reset_scroll) {
                    list = list.vertical_scroll_offset(0.0);
                }
                list.show_rows(ui, 31.0, matches.len(), |ui, range| {
                    for &index in &matches[range] {
                        let row = &self.rows[index];
                        let area = area_label(self.report.overlaps[index].area);
                        let label = format!("{area}  ·  {}", row.label);
                        let clicked = ui
                            .add(
                                Button::selectable(self.selected == Some(index), &label)
                                    .truncate()
                                    .min_size(vec2(ui.available_width(), 31.0)),
                            )
                            .on_hover_text(&label)
                            .clicked();
                        if clicked {
                            self.select(index);
                        }
                    }
                });
            });
            ui.add_space(4.0);
            ui.vertical(|ui| {
                let detail_width = width - list_width - 34.0;
                ui.set_width(detail_width);
                let index = self.selected.unwrap_or(first);
                if self
                    .coverage
                    .as_ref()
                    .is_none_or(|coverage| coverage.index != index)
                    && !self.preview_pending
                    && self.pending_scale.is_none()
                    && self.reply.send(Uv2Action::Preview(index)).is_ok()
                {
                    self.preview_pending = true;
                }
                let overlap = &self.report.overlaps[index];
                let model_height = if window_height < 705.0 { 146.0 } else { 181.0 };
                self.model.show(
                    ui,
                    model_height,
                    self.scan.model_triangles(),
                    index,
                    overlap,
                    lang,
                );
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        let uv_width = (detail_width * 0.36).clamp(115.0, 165.0);
                        ui.set_width(uv_width);
                        ui.label(theme::label(lang.text("UV2 重叠区域", "UV2 Overlap Area")));
                        if overlap.native.is_some() && overlap.tiled.is_some() {
                            ui.horizontal_wrapped(|ui| {
                                ui.selectable_value(
                                    &mut self.show_tiled,
                                    false,
                                    lang.text("原生", "Native"),
                                );
                                ui.selectable_value(
                                    &mut self.show_tiled,
                                    true,
                                    lang.text("平铺", "Tiled"),
                                );
                            });
                        }
                        let sample = if self.show_tiled {
                            overlap.tiled.as_ref().or(overlap.native.as_ref())
                        } else {
                            overlap.native.as_ref().or(overlap.tiled.as_ref())
                        };
                        if let Some(sample) = sample {
                            if let Some(coverage) = self
                                .coverage
                                .as_mut()
                                .filter(|coverage| coverage.index == index)
                            {
                                coverage.show(ui, uv_width, self.show_tiled);
                            } else {
                                uv_sample(ui, sample, uv_width);
                            }
                        }
                    });
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        ui.label(theme::note(format!(
                            "{} · {}",
                            overlap.camouflage,
                            overlap_kind(overlap, lang)
                        )));
                        let area = area_label(overlap.area);
                        ui.label(theme::note(match lang {
                            Language::Chinese => format!("重叠面积约 {area}"),
                            Language::English => format!("Estimated overlap area {area}"),
                        }))
                        .on_hover_text(lang.text(
                            "占单张 Camo 贴图的比例。同一区域只计一次。",
                            "Fraction of one Camo texture tile. Shared regions are counted once.",
                        ));
                        for (side, color) in overlap.sides.iter().zip(SIDE_COLORS) {
                            side_detail(ui, side, color, lang);
                        }
                        ui.label(theme::note(format!(
                            "{}  U {:.4}–{:.4}  V {:.4}–{:.4}",
                            lang.text("交集范围", "Overlap bounds"),
                            overlap.uv_min[0],
                            overlap.uv_max[0],
                            overlap.uv_min[1],
                            overlap.uv_max[1],
                        )));
                    });
                });
            });
        });
    }

    fn select(&mut self, index: usize) {
        self.selected = Some(index);
        self.show_tiled = self.report.overlaps[index].native.is_none();
    }

    fn rebuild_order(&mut self) {
        self.order = (0..self.rows.len()).collect();
        if self.sort != SortOrder::Reused {
            let pairs = &self.report.overlaps;
            self.order.sort_by(|&a, &b| {
                let order = pairs[a].area.total_cmp(&pairs[b].area);
                if self.sort == SortOrder::AreaDescending {
                    order.reverse()
                } else {
                    order
                }
            });
        }
        self.selected = None;
        self.reset_scroll = true;
    }
}

fn area_label(area: f64) -> String {
    let percent = area * 100.0;
    if percent < 0.0001 {
        "<0.0001%".to_owned()
    } else {
        format!("{percent:.4}%")
    }
}

impl CoverageView {
    fn show(&mut self, ui: &mut Ui, width: f32, tiled: bool) {
        let size = self.data.size as usize;
        let kind = usize::from(tiled);
        let texture = self.textures[kind].get_or_insert_with(|| {
            let mask = 1 << kind;
            let pixels = self
                .data
                .pixels
                .iter()
                .map(|&pixel| {
                    if pixel & mask != 0 {
                        theme::ACCENT
                    } else {
                        Color32::TRANSPARENT
                    }
                })
                .collect();
            ui.ctx().load_texture(
                "uv2-overlap-coverage",
                egui::ColorImage::new([size, size], pixels),
                egui::TextureOptions::LINEAR,
            )
        });
        let (rect, _) =
            ui.allocate_exact_size(vec2(width, (width * 0.76).max(105.0)), Sense::hover());
        let canvas = Rect::from_center_size(
            rect.center(),
            egui::Vec2::splat(rect.height().min(rect.width())),
        );
        let [u0, v0] = self.data.uv_min;
        let [u1, v1] = self.data.uv_max;
        let position = |[u, v]: Uv| {
            canvas.left_top() + vec2((u - u0) / (u1 - u0), (v1 - v) / (v1 - v0)) * canvas.size()
        };
        let tile = Rect::from_two_pos(position([0.0, 0.0]), position([1.0, 1.0]));
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, 0, PREVIEW_BACKGROUND);
        painter.rect_stroke(
            tile,
            0,
            Stroke::new(1.0_f32, Color32::GRAY),
            egui::StrokeKind::Inside,
        );
        painter.image(
            texture.id(),
            canvas,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

fn rows(report: &Uv2Report) -> Vec<Row> {
    report
        .overlaps
        .iter()
        .map(|pair| {
            let label = pair
                .sides
                .iter()
                .map(|side| {
                    side.block
                        .game_node
                        .as_deref()
                        .filter(|name| !name.is_empty())
                        .or_else(|| side.block.object.last().map(String::as_str))
                        .unwrap_or("—")
                })
                .collect::<Vec<_>>()
                .join("  ↔  ");
            let mut searchable = format!("{label} {}", pair.camouflage);
            for side in &pair.sides {
                searchable.push_str(&format!(
                    " {} {}",
                    side.block.object.join(" / "),
                    side.block.material_slot
                ));
            }
            Row {
                label,
                searchable: searchable.to_lowercase(),
            }
        })
        .collect()
}

fn overlap_kind(overlap: &Uv2Overlap, lang: Language) -> &str {
    match (overlap.native.is_some(), overlap.tiled.is_some()) {
        (true, true) => lang.text("原生及平铺重叠", "Native and tiled"),
        (true, false) => lang.text("原生重叠", "Native overlap"),
        _ => lang.text("仅平铺后重叠", "Tiled overlap only"),
    }
}

fn side_detail(ui: &mut Ui, side: &OverlapSide, color: Color32, lang: Language) {
    let block = &side.block;
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(9.0, 13.0), Sense::hover());
        ui.painter().rect_filled(rect, 1, color);
        let object = block.object.join(" / ");
        let node = block.game_node.as_deref().filter(|node| !node.is_empty());
        let title = if let Some(node) = node {
            format!("{node} · {object} · {}", block.material_slot)
        } else {
            format!("{object} · {}", block.material_slot)
        };
        ui.add(egui::Label::new(theme::label(title)).wrap());
    });
    let mut faces = polygon_text(side.polygons.iter().take(8));
    if side.polygons.len() > 8 {
        faces.push_str(", …");
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(theme::note(format!(
            "{}  {faces}",
            lang.text("面号", "Faces")
        )));
        if ui
            .small_button(lang.text("复制", "Copy"))
            .on_hover_text(lang.text(
                "复制该侧全部源模型多边形编号（从 0 开始）。",
                "Copy all source polygon indices for this side (zero-based).",
            ))
            .clicked()
        {
            ui.ctx().copy_text(polygon_text(side.polygons.iter()));
        }
    });
}

fn polygon_text<'a>(polygons: impl Iterator<Item = &'a usize>) -> String {
    polygons
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn uv_sample(ui: &mut Ui, sample: &OverlapSample, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, (width * 0.76).max(105.0)), Sense::hover());
    let mut lo = [1.0_f32; 2];
    let mut hi = [0.0_f32; 2];
    for vertex in &sample.intersection {
        for i in 0..2 {
            lo[i] = lo[i].min(vertex[i]);
            hi[i] = hi[i].max(vertex[i]);
        }
    }
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(0.0001);
    let center = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
    let scale = rect.height().min(rect.width()) / (span * 1.6);
    let position =
        |[u, v]: Uv| rect.center() + vec2((u - center[0]) * scale, (center[1] - v) * scale);
    let tile = Rect::from_two_pos(position([0.0, 0.0]), position([1.0, 1.0]));
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 0, PREVIEW_BACKGROUND);
    painter.rect_stroke(
        tile,
        0,
        Stroke::new(1.0_f32, Color32::GRAY),
        egui::StrokeKind::Inside,
    );
    let tile_painter = painter.with_clip_rect(tile.intersect(rect));
    for (triangle, color) in sample.sides.iter().zip(SIDE_COLORS) {
        tile_painter.add(Shape::convex_polygon(
            triangle.map(position).to_vec(),
            color.gamma_multiply(0.30),
            Stroke::new(1.0_f32, color),
        ));
    }
    tile_painter.add(Shape::convex_polygon(
        sample.intersection.iter().copied().map(position).collect(),
        theme::ACCENT,
        Stroke::NONE,
    ));
}
