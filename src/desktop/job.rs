use super::locale::Message;
use anyhow::{Context, Result};
use camo_translator::{
    bake::{self, ExportOptions},
    catalog::InstalledVehicle,
    extract::{self, ExtractRequest},
    prepare::{self, PrepareRequest},
    progress::Progress,
    render::{self, NormalFormat, RenderRequest},
    uv2::{OverlapCoverage, Uv2Report, Uv2Scan},
    visibility::{HiddenFaces, VisibilityReport},
};
use eframe::egui;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tab {
    Extract,
    Prepare,
    Export,
    Render,
}

pub enum Job {
    Extract {
        game: PathBuf,
        vehicle: InstalledVehicle,
        out: PathBuf,
    },
    Prepare {
        project: String,
        scene: PathBuf,
        game: PathBuf,
        vehicle: InstalledVehicle,
        c4dpy: Option<PathBuf>,
        out: PathBuf,
        camo_scale_percent: u16,
    },
    Export {
        project: PathBuf,
        textures: PathBuf,
        out: PathBuf,
        options: ExportOptions,
    },
    Render {
        painter: PathBuf,
        textures: Option<PathBuf>,
        blender: PathBuf,
        normal_format: NormalFormat,
        png_sets: BTreeMap<String, String>,
        out: PathBuf,
    },
}

pub enum Event {
    Step(Message),
    Note(Message),
    ReviewHiddenFaces {
        report: VisibilityReport,
        reply: Sender<Option<HiddenFaces>>,
    },
    ReviewUv2 {
        scan: Arc<Uv2Scan>,
        report: Arc<Uv2Report>,
        reply: Sender<Uv2Action>,
    },
    Uv2Checked(Arc<Uv2Report>),
    Uv2Coverage {
        index: usize,
        coverage: Option<OverlapCoverage>,
    },
    Finished(Result<Option<PathBuf>, Message>),
}

#[derive(Clone, Copy)]
pub enum Uv2Action {
    Check(u16),
    Preview(usize),
    Continue,
    Cancel,
}

impl Job {
    fn run(
        self,
        progress: impl FnMut(Progress<'_>),
        review: impl FnOnce(&VisibilityReport) -> Result<Option<HiddenFaces>>,
        review_uv2: impl FnOnce(Uv2Scan, Arc<Uv2Report>) -> Result<Option<Arc<Uv2Report>>>,
    ) -> Result<Option<PathBuf>> {
        match self {
            Self::Extract { game, vehicle, out } => extract::archive(
                ExtractRequest {
                    game_root: &game,
                    vehicle: &vehicle,
                    out: &out,
                },
                progress,
            )
            .map(Some),
            Self::Prepare {
                project,
                scene,
                game,
                vehicle,
                c4dpy,
                out,
                camo_scale_percent,
            } => prepare::prepare_with_uv2_review(
                PrepareRequest {
                    name: project,
                    source: &scene,
                    game_root: &game,
                    vehicle: &vehicle,
                    c4dpy: c4dpy.as_deref(),
                    out: &out,
                },
                camo_scale_percent,
                progress,
                review,
                review_uv2,
            ),
            Self::Export {
                project,
                textures,
                out,
                options,
            } => {
                bake::export_with_progress(&project, &textures, &out, &options, progress).map(Some)
            }
            Self::Render {
                painter,
                textures,
                blender,
                normal_format,
                png_sets,
                out,
            } => render::generate(
                RenderRequest {
                    painter: &painter,
                    textures: textures.as_deref(),
                    blender: &blender,
                    normal_format,
                    png_sets,
                    out: &out,
                },
                progress,
            )
            .map(Some),
        }
    }

    pub fn start(self, ctx: egui::Context) -> std::io::Result<Receiver<Event>> {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("camo-translation".to_owned())
            .spawn(move || {
                let progress = |step: Progress<'_>| {
                    let text = progress_message(step);
                    let event = if matches!(
                        step,
                        Progress::ReusedUvWarning { .. }
                            | Progress::CamoUvConflict(_)
                            | Progress::Uv2Summary { .. }
                            | Progress::RenderSummary { .. }
                            | Progress::VehicleTextureMissing(_)
                            | Progress::VehicleArchive { .. }
                    ) {
                        Event::Note(text)
                    } else {
                        Event::Step(text)
                    };
                    let _ = tx.send(event);
                    ctx.request_repaint();
                };
                let review = |report: &VisibilityReport| {
                    if report.default_hidden_nodes.is_empty() {
                        let _ = tx.send(Event::Note(Message::new(
                            "游戏配置未声明默认隐藏节点。",
                            "The game configuration has no default hidden nodes.",
                        )));
                        return Ok(Some(HiddenFaces::Keep));
                    }
                    let (reply, answer) = mpsc::channel();
                    tx.send(Event::ReviewHiddenFaces {
                        report: report.clone(),
                        reply,
                    })
                    .map_err(|_| anyhow::anyhow!("隐藏面检查窗口已关闭"))?;
                    ctx.request_repaint();
                    let choice = answer.recv().context("隐藏面检查窗口已关闭")?;
                    let removed = report.removable_triangles;
                    let detail = match choice {
                        Some(HiddenFaces::Keep) => {
                            Message::new("已保留全部源模型面。", "Kept all source model faces.")
                        }
                        Some(HiddenFaces::Remove) => Message::new(
                            format!("已从 Painter 模型移除 {removed} 个默认隐藏三角面。"),
                            format!(
                                "Removed {removed} default-hidden triangles from the Painter model."
                            ),
                        ),
                        None => return Ok(None),
                    };
                    let _ = tx.send(Event::Note(detail));
                    Ok(choice)
                };
                let review_uv2 = |scan: Uv2Scan, mut report: Arc<Uv2Report>| {
                    if report.scanned_triangles == 0 && report.reused_without_uv2 == 0 {
                        return Ok(Some(report));
                    }
                    let scan = Arc::new(scan);
                    let (reply, actions) = mpsc::channel();
                    if tx
                        .send(Event::ReviewUv2 {
                            scan: Arc::clone(&scan),
                            report: Arc::clone(&report),
                            reply,
                        })
                        .is_err()
                    {
                        return Ok(None);
                    }
                    ctx.request_repaint();
                    while let Ok(action) = actions.recv() {
                        match action {
                            Uv2Action::Check(scale) => {
                                report = Arc::new(scan.check(scale)?);
                                if tx.send(Event::Uv2Checked(Arc::clone(&report))).is_err() {
                                    return Ok(None);
                                }
                                ctx.request_repaint();
                            }
                            Uv2Action::Preview(index) => {
                                let coverage = scan.coverage(&report, index);
                                if tx.send(Event::Uv2Coverage { index, coverage }).is_err() {
                                    return Ok(None);
                                }
                                ctx.request_repaint();
                            }
                            Uv2Action::Continue => return Ok(Some(report)),
                            Uv2Action::Cancel => break,
                        }
                    }
                    Ok(None)
                };
                let result = self
                    .run(progress, review, review_uv2)
                    .map_err(|error| Message::diagnostic(format!("{error:#}")));
                let _ = tx.send(Event::Finished(result));
                ctx.request_repaint();
            })?;
        Ok(rx)
    }
}

fn progress_message(progress: Progress<'_>) -> Message {
    let chinese = match progress {
        Progress::ReadVehicleMesh => "读取游戏载具模型与原始 UV1".into(),
        Progress::ReadVehicleTextures => "读取游戏材质贴图".into(),
        Progress::VehicleTextureMissing(texture) => format!("无法读取贴图 {texture}"),
        Progress::PackVehicleModel => "打包 OBJ、MTL 和贴图".into(),
        Progress::VehicleArchive {
            triangles,
            textures,
        } => {
            format!("已打包 {triangles} 个三角面和 {textures} 张贴图")
        }
        Progress::ReadMesh => "读取源模型与材质槽".into(),
        Progress::ScanDefaultHiddenFaces => "读取游戏默认隐藏节点".into(),
        Progress::DefaultHiddenFaces { nodes, removable } => {
            format!("游戏声明 {nodes} 个默认隐藏节点，找到 {removable} 个可移除三角面")
        }
        Progress::ScanUv2 => "扫描游戏 Camo UV2 重叠".into(),
        Progress::Uv2Summary {
            scale_percent,
            pairs,
            reused_pairs,
        } => {
            format!(
                "UV2 在 {scale_percent}% 下有 {pairs} 组重叠，其中 {reused_pairs} 组涉及 Reused。"
            )
        }
        Progress::MatchCamouflage(_) => "匹配游戏模型、材质和迷彩 UV".into(),
        Progress::FaceMatches { matched, total } => format!("已匹配 {matched} / {total} 个三角面"),
        Progress::SeparateUvIslands => "安排 Reused 的独立 UV".into(),
        Progress::WritePainterMesh => "保存 Painter 模型和项目".into(),
        Progress::ReadProject => "读取项目与 UV 对照".into(),
        Progress::ReadTextures { slot, tiles } => format!("读取 {slot} 的 {tiles} 个 UDIM"),
        Progress::ReprojectTextures { slot, .. } => format!("正在回写 {slot} 贴图"),
        Progress::AdjustColors(texture) => format!("正在补偿 {texture} 的色差"),
        Progress::ReusedUvWarning {
            slot,
            mixed,
            missing,
        } => {
            format!("{slot} 的 Reused 像素中，{mixed} 个与普通对象共用原 UV，{missing} 个缺少 UV2")
        }
        Progress::CamoUvConflict(pixels) => {
            format!("{pixels} 个迷彩像素同时收到不同颜色，详见导出报告")
        }
        Progress::WriteCamouflage => "保存涂装与导出报告".into(),
        Progress::AssembleRenderModel => "按 UDIM 拆分材质槽并链接 Painter 贴图".into(),
        Progress::RenderSummary {
            slots,
            linked,
            missing,
        } => {
            format!(
                "已生成 {slots} 个材质槽，链接 {linked} 张 PNG。缺少 {missing} 张贴图，详见 render-report.json。"
            )
        }
    };
    let english = match progress {
        Progress::ReadMesh => "Reading the source model and material slots".into(),
        Progress::MatchCamouflage(_) => {
            "Matching the game model, materials, and camouflage UVs".into()
        }
        Progress::WritePainterMesh => "Saving the Painter model and project".into(),
        Progress::ReusedUvWarning {
            slot,
            mixed,
            missing,
        } => format!(
            "{slot}: {mixed} Reused texels share original UVs with ordinary objects, and {missing} lack UV2."
        ),
        Progress::CamoUvConflict(pixels) => format!(
            "{pixels} camouflage texels received different colors. See the export report for details."
        ),
        _ => progress.to_string(),
    };
    Message::new(chinese, english)
}
