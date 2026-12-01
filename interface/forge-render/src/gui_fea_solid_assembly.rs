//! Pick exterior Tet10 faces in their solved assembly positions.
use super::super::{gui_fea_solid_view::draw_triangles, gui_fea_view::panes};
use super::*;
use forge_fea_lang::assembly::SolidScene;

pub(in super::super) struct Document {
    pub(in super::super) scene: SolidScene,
    surfaces: Vec<DrawSurface>,
}
pub(in super::super) struct DrawSurface {
    points: Vec<Point3>,
    triangles: Vec<[u32; 3]>,
}
impl Surface for DrawSurface {
    fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }
    fn points(&self) -> &[Point3] {
        &self.points
    }
}
impl Document {
    pub(in super::super) fn new(scene: SolidScene) -> Result<Self, String> {
        let mut surfaces = Vec::with_capacity(scene.definitions.len());
        for d in &scene.definitions {
            let p = &d.preview;
            if p.domain.mesh.points.len() > u32::MAX as usize
                || p.inspection.boundary.len() > u32::MAX as usize / 4
            {
                return Err("solid assembly mesh exceeds the viewport index range".into());
            }
            surfaces.push(DrawSurface {
                points: p
                    .domain
                    .mesh
                    .points
                    .iter()
                    .map(|v| Point3::new(v.x, v.y, v.z))
                    .collect(),
                triangles: p
                    .inspection
                    .boundary
                    .iter()
                    .flat_map(|f| draw_triangles(f.nodes))
                    .collect(),
            });
        }
        Ok(Self { scene, surfaces })
    }
    fn pick_info(&self, id: u64) -> (&PlacedSheet, usize) {
        let (occ, facet) = decode(id);
        let occ = &self.scene.occurrences[occ];
        let tet = self.scene.definitions[occ.definition].preview.inspection.boundary[(facet - 1) / 4].cell;
        (occ, tet)
    }
}
impl InstanceGeometry for Document {
    type Surface = DrawSurface;
    fn instances(&self) -> &[PlacedSheet] {
        &self.scene.occurrences
    }
    fn definition_count(&self) -> usize {
        self.surfaces.len()
    }
    fn surface(&self, id: usize) -> &DrawSurface {
        &self.surfaces[id]
    }
    fn quality(&self, id: usize, facet: usize) -> f64 {
        let p = &self.scene.definitions[id].preview;
        p.inspection.cells[p.inspection.boundary[facet / 4].cell].mean_ratio
    }
}

#[derive(Default)]
pub(in super::super) struct SolidInspector {
    revision: Option<u64>,
    index: Index,
    view: View,
    picture: Option<Picture>,
    selected: Option<u64>,
    query: String,
    query_error: bool,
    frame: Option<usize>,
}
pub(in super::super) fn show(
    ui: &mut Ui,
    rect: Rect,
    s: &mut Session,
    places: &mut Vec<(String, Rect)>,
) -> Option<Action> {
    if rect.width() < 10. || rect.height() < 10. {
        return None;
    }
    let status = s.status().to_owned();
    let (canvas, panel) = panes(rect);
    ui.painter().rect_filled(rect, 0., ui.visuals().panel_fill);
    let paint = ui.painter().with_clip_rect(canvas);
    paint.rect_filled(canvas, 0., BACKGROUND);
    let Some(doc) = s.solid_assembly.as_ref() else {
        paint.text(
            canvas.center(),
            egui::Align2::CENTER_CENTER,
            status,
            egui::FontId::proportional(14.),
            Color32::WHITE,
        );
        return None;
    };
    let i = &mut s.solid_assembly_inspector;
    if i.revision != Some(s.revision) {
        *i = SolidInspector {
            revision: Some(s.revision),
            view: i.view,
            ..Default::default()
        };
        i.index
            .definitions
            .resize_with(doc.definition_count(), Default::default);
    }
    let size = raster_size(canvas, ui.input(|i| i.max_texture_side));
    let ready = !doc.instances().is_empty() && i.index.tick(doc, i.view);
    note(places, "mesh", canvas);
    if ready {
        let bounds = i.frame.map_or(i.index.bounds, |n| i.index.placed[n]);
        let camera = Camera {
            size,
            center: bounds.center(),
            scale: bounds.scale(size),
        };
        if i.picture.as_ref().is_none_or(|p| {
            p.camera.size != size || p.camera.center != camera.center || p.camera.scale != camera.scale
        }) {
            i.picture = Some(Picture::new(camera));
        }
        let pic = i.picture.as_mut().unwrap();
        pic.draw(ui.ctx(), doc, &i.index, i.view);
        if let Some(texture) = &pic.texture {
            paint.image(
                texture.id(),
                canvas,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                Color32::WHITE,
            );
            let hit = ui.interact(canvas, ui.scope_id().with("solid assembly pick"), Sense::click());
            if hit.clicked()
                && let Some(pos) = hit.interact_pointer_pos()
            {
                i.selected = pic.pick(pos, canvas);
                if let Some(id) = i.selected {
                    i.query = doc.pick_info(id).0.name.clone();
                }
            }
            if let Some(id) = i.selected {
                let (occ, n) = decode(id);
                let occ = &doc.instances()[occ];
                let surf = doc.surface(occ.definition);
                let face = surf.triangles[n - 1].map(|v| {
                    camera.screen(
                        i.view.project(occ.pose.point_to_world(surf.points[v as usize])),
                        canvas,
                    )
                });
                for k in 0..3 {
                    paint.line_segment([face[k], face[(k + 1) % 3]], Stroke::new(2., SELECTION));
                }
            }
            if let Some((at, _)) = pic.sample(None) {
                let p = Pos2::new(
                    canvas.left() + ((at % size[0]) as f32 + 0.5) * canvas.width() / size[0] as f32,
                    canvas.top() + ((at / size[0]) as f32 + 0.5) * canvas.height() / size[1] as f32,
                );
                note(places, "sample", Rect::from_center_size(p, Vec2::splat(2.)));
            }
        }
    } else if !doc.instances().is_empty() {
        ui.ctx().request_repaint();
    }
    let mut action = None;
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("solid assembly controls")
            .max_rect(panel)
            .layout(egui::Layout::top_down(egui::Align::Min)),
        |ui| {
            ui.set_clip_rect(panel);
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Solid assembly mesh");
                ui.label(format!(
                    "{} occurrences · {} definitions",
                    doc.instances().len(),
                    doc.definition_count()
                ));
                if doc.scene.unassigned + doc.scene.reference + doc.scene.suppressed > 0 {
                    ui.label(format!(
                        "{} unassigned · {} reference · {} suppressed",
                        doc.scene.unassigned, doc.scene.reference, doc.scene.suppressed
                    ));
                }
                for issue in &s.assembly_issues {
                    ui.colored_label(ui.visuals().error_fg_color, issue);
                }
                ui.horizontal_wrapped(|ui| {
                    for (key, label, view) in VIEWS {
                        if super::super::gui_fea_view::toggle(ui, places, key, label, i.view == view)
                            && view != i.view
                        {
                            i.view = view;
                            i.index.reset_poses();
                            i.picture = None;
                        }
                    }
                });
                ui.label("Occurrence path");
                let hint = doc.instances().first().map_or(String::new(), |o| o.name.clone());
                let r = ui.add(egui::TextEdit::singleline(&mut i.query).hint_text(hint));
                note(places, "occurrence", r.rect);
                if control(
                    ui,
                    places,
                    "frame",
                    "Frame occurrence",
                    ready && !i.query.trim().is_empty(),
                ) {
                    i.frame = doc.instances().iter().position(|o| o.name == i.query.trim());
                    i.query_error = i.frame.is_none();
                    i.selected = None;
                }
                if i.query_error {
                    ui.label("Occurrence path was not found");
                } else if !ready {
                    crate::gui::gui_fea_view::caption(ui, "Frame is available once the assembly is meshed");
                } else if i.query.trim().is_empty() {
                    crate::gui::gui_fea_view::caption(
                        ui,
                        "Type an occurrence path, as in the hint, to frame it",
                    );
                }
                if control(ui, places, "fit", "Fit assembly", i.frame.is_some()) {
                    i.frame = None;
                }
                if let Some(id) = i.selected {
                    let (occ, tet) = doc.pick_info(id);
                    let d = &doc.scene.definitions[occ.definition];
                    let q = d.preview.inspection.cells[tet];
                    ui.separator();
                    ui.strong(format!("{} · Tet10 {}", occ.name, tet + 1));
                    ui.label(format!("Definition {}", d.label));
                    ui.label(format!("Mean ratio {:.6}", q.mean_ratio));
                    ui.label(format!(
                        "Minimum sampled scaled Jacobian {:.6}",
                        q.min_scaled_jacobian
                    ));
                    if control(ui, places, "open-study", "Open solid study", true) {
                        action = Some(Action::OpenDocument(d.study.display().to_string()));
                    }
                }
            });
        },
    );
    action
}

#[cfg(target_arch = "wasm32")]
pub(in super::super) fn ui_state(s: &Session) -> Json {
    let doc = s.solid_assembly.as_ref();
    let inspector = &s.solid_assembly_inspector;
    let selection = doc
        .zip(
            inspector
                .selected
                .filter(|_| inspector.revision == Some(s.revision)),
        )
        .map(|(d, id)| d.pick_info(id));
    Json::obj(vec![
        ("kind", "solid_assembly".into()),
        ("pending", s.pending.into()),
        ("status", s.status().into()),
        ("error", s.error.clone().map_or(Json::Null, Json::Str)),
        (
            "occurrences",
            Json::Num(doc.map_or(0, |d| d.instances().len()) as f64),
        ),
        (
            "definitions",
            Json::Num(doc.map_or(0, |d| d.definition_count()) as f64),
        ),
        (
            "selected_occurrence",
            selection.map_or(Json::Null, |(o, _)| o.name.clone().into()),
        ),
        (
            "selected_element",
            selection.map_or(Json::Null, |(_, i)| Json::Num((i + 1) as f64)),
        ),
        (
            "rasterized",
            (doc.is_some() && inspector.picture.as_ref().is_some_and(|p| p.texture.is_some())).into(),
        ),
    ])
}
