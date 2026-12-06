//! The Scene tab: fly camera, click-to-select and the move/rotate/scale handles.

use crate::{
    editor::{Drag, Editor},
    render::View,
    scene::*,
    theme,
};
use eframe::egui::{
    self, pos2, Align2, Color32, FontId, Key, PointerButton, Pos2, Rect, Sense, Stroke, Ui,
};
use glam::*;

/// What dragging in the Scene tab does.
#[derive(Clone, Copy, PartialEq)]
pub enum Tool {
    Hand,
    Move,
    Rotate,
    Scale,
}

/// The camera of the Scene tab.
pub struct SceneCam {
    pub pivot: Vec3,
    pub dist: f32,
    pub yaw: f32,
    pub pitch: f32,
    speed: f32,
}

impl Default for SceneCam {
    fn default() -> Self {
        Self {
            pivot: vec3(0.0, 0.8, 0.0),
            dist: 13.0,
            yaw: -35.0,
            pitch: 22.0,
            speed: 6.0,
        }
    }
}

impl SceneCam {
    pub fn rot(&self) -> Quat {
        quat_from_euler(vec3(self.pitch, self.yaw, 0.0))
    }

    pub fn pos(&self) -> Vec3 {
        self.pivot - self.rot() * Vec3::Z * self.dist
    }

    pub fn view(&self) -> View {
        View {
            pos: self.pos(),
            rot: self.rot(),
            fov: 60.0,
            near: 0.05,
            far: 1000.0,
            background: None,
            ortho: None,
        }
    }

    pub fn frame(&mut self, scene: &Scene, id: Id) {
        let (s, _, t) = scene.world_matrix(id).to_scale_rotation_translation();
        let big = match scene.get(id).and_then(|o| o.renderer()).map(|r| &r.mesh) {
            Some(MeshKind::Plane) => 10.0,
            Some(_) => 1.5,
            None => 1.0,
        };
        self.pivot = t;
        self.dist = (s.abs().max_element() * big * 2.2).clamp(1.0, 200.0);
    }
}

/// Converts between world space and the Scene tab's pixels.
pub struct Proj {
    vp: Mat4,
    inv: Mat4,
    rect: Rect,
    eye: Vec3,
}

impl Proj {
    pub fn new(view: &View, rect: Rect) -> Self {
        let vp = view.matrix(rect.width() / rect.height());
        Self {
            vp,
            inv: vp.inverse(),
            rect,
            eye: view.pos,
        }
    }

    fn screen(&self, p: Vec3) -> Option<Pos2> {
        let c = self.vp * p.extend(1.0);
        if c.w < 0.02 {
            return None;
        }
        Some(pos2(
            self.rect.center().x + c.x / c.w * self.rect.width() / 2.0,
            self.rect.center().y - c.y / c.w * self.rect.height() / 2.0,
        ))
    }

    pub fn ray(&self, p: Pos2) -> (Vec3, Vec3) {
        let n = vec2(
            (p.x - self.rect.center().x) / self.rect.width() * 2.0,
            -(p.y - self.rect.center().y) / self.rect.height() * 2.0,
        );
        let d = self.inv.project_point3(n.extend(0.5)) - self.eye;
        (self.eye, d.normalize())
    }

    fn line(&self, ui: &Ui, a: Vec3, b: Vec3, s: Stroke) {
        if let (Some(a), Some(b)) = (self.screen(a), self.screen(b)) {
            ui.painter().line_segment([a, b], s);
        }
    }

    fn circle(&self, ui: &Ui, c: Vec3, u: Vec3, v: Vec3, s: Stroke) {
        let p = |i: i32| {
            let a = i as f32 / 48.0 * std::f32::consts::TAU;
            c + u * a.cos() + v * a.sin()
        };
        for i in 0..48 {
            self.line(ui, p(i), p(i + 1), s)
        }
    }
}

fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let d = b - a;
    let t = if d.length_sq() > 0.0 {
        ((p - a).dot(d) / d.length_sq()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a + d * t).distance(p)
}

/// How far along the axis line the mouse ray passes closest.
fn axis_param(o: Vec3, axis: Vec3, ro: Vec3, rd: Vec3) -> Option<f32> {
    let b = axis.dot(rd);
    let den = 1.0 - b * b;
    if den < 1e-4 {
        return None;
    }
    let w = o - ro;
    Some((b * rd.dot(w) - axis.dot(w)) / den)
}

fn plane_hit(o: Vec3, n: Vec3, ro: Vec3, rd: Vec3) -> Option<Vec3> {
    let d = n.dot(rd);
    if d.abs() < 1e-3 {
        return None;
    }
    let t = n.dot(o - ro) / d;
    (t > 0.0).then(|| ro + rd * t)
}

/// 0-2: X, Y, Z. 3: the centre handle.
pub struct GizmoDrag {
    handle: usize,
    start: f32,
    start_hit: Vec3,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    axis: Vec3,
    mouse: Pos2,
}

const COLORS: [Color32; 3] = [
    Color32::from_rgb(219, 62, 29),
    Color32::from_rgb(154, 243, 72),
    Color32::from_rgb(58, 122, 248),
];
const LIT: Color32 = Color32::from_rgb(246, 242, 50);

pub fn scene_tab(ed: &mut Editor, ui: &mut Ui) {
    toolbar(ed, ui);
    let rect = ui.available_rect_before_wrap();
    if rect.width() < 4.0 || rect.height() < 4.0 {
        return;
    }
    let resp = ui.allocate_rect(rect, Sense::click_and_drag());
    if resp.clicked() || resp.drag_started() {
        ui.memory_mut(|m| m.stop_text_input())
    }
    camera_input(ed, ui, &resp);
    let view = ed.cam.view();
    let ppp = ui.ctx().pixels_per_point();
    let size = [(rect.width() * ppp) as u32, (rect.height() * ppp) as u32];
    let sel = ed.selected;
    let tex = ed.renderer.render(
        &mut ed.scene_target,
        size,
        &ed.scene,
        &view,
        ed.show_grid,
        sel,
    );
    ui.painter().image(
        tex,
        rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    ui.set_clip_rect(rect);

    let proj = Proj::new(&view, rect);
    debug_shapes(ed, ui, &proj);
    let icon_hit = icons(ed, ui, &proj, &resp);
    let over_gizmo = gizmo(ed, ui, &proj, &resp);
    let over_compass = compass(ed, ui, rect, &resp);
    if resp.clicked() && !over_gizmo && !over_compass && !ui.input(|i| i.modifiers.alt) {
        if let Some(p) = resp.interact_pointer_pos() {
            let (o, d) = proj.ray(p);
            let hit = icon_hit.or_else(|| ed.renderer.pick(&ed.scene, o, d));
            ed.select(hit);
        }
    }

    // Drop scripts or models from the Project tab straight onto the scene.
    if let Some(drag) = resp.dnd_release_payload::<Drag>() {
        if let (Drag::Asset(path), Some(p)) = (&*drag, ui.input(|i| i.pointer.latest_pos())) {
            let (o, d) = proj.ray(p);
            let hit = ed.renderer.pick(&ed.scene, o, d);
            ed.drop_asset(path, hit);
        }
    }
}

fn toolbar(ed: &mut Editor, ui: &mut Ui) {
    egui::Frame::new()
        .fill(theme::HEADER)
        .inner_margin(egui::Margin::symmetric(6, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (t, n, k) in [
                    (Tool::Hand, "Hand", "Q"),
                    (Tool::Move, "Move", "W"),
                    (Tool::Rotate, "Rotate", "E"),
                    (Tool::Scale, "Scale", "R"),
                ] {
                    ui.selectable_value(&mut ed.tool, t, n).on_hover_text(k);
                }
                ui.separator();
                let l = if ed.local { "Local" } else { "Global" };
                if ui
                    .button(l)
                    .on_hover_text("Handles follow the object (Local) or the world (Global)")
                    .clicked()
                {
                    ed.local = !ed.local
                }
                ui.toggle_value(&mut ed.show_grid, "Grid");
                ui.toggle_value(&mut ed.show_icons, "Gizmos");
                ui.toggle_value(&mut ed.show_colliders, "Colliders")
                    .on_hover_text("Outline every collider");
                ui.toggle_value(&mut ed.snap, "Snap")
                    .on_hover_text("Snap while dragging. Holding Ctrl does the same.");
                if ui.available_width() > 400.0 {
                    let help =
                        "Right-drag: look · WASD: fly · Middle: pan · Scroll: zoom · F: focus";
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(help).small().color(theme::DIM));
                    });
                }
            });
        });
}

fn camera_input(ed: &mut Editor, ui: &Ui, resp: &egui::Response) {
    let (delta, scroll, dt, alt, shift) = ui.input(|i| {
        (
            i.pointer.delta(),
            i.smooth_scroll_delta.y,
            i.stable_dt.min(0.1),
            i.modifiers.alt,
            i.modifiers.shift,
        )
    });
    let c = &mut ed.cam;
    let rot = c.rot();
    if resp.dragged_by(PointerButton::Secondary) {
        let p = c.pos();
        c.yaw += delta.x * 0.2;
        c.pitch = (c.pitch + delta.y * 0.2).clamp(-89.0, 89.0);
        c.pivot = p + c.rot() * Vec3::Z * c.dist; // turn in place
        let k = |k| ui.input(|i| i.key_down(k)) as i32 as f32;
        let d = vec3(
            k(Key::D) - k(Key::A),
            k(Key::E) - k(Key::Q),
            k(Key::W) - k(Key::S),
        );
        if scroll != 0.0 {
            c.speed = (c.speed * (1.0 + scroll * 0.003)).clamp(0.5, 60.0)
        }
        c.pivot += c.rot() * d.normalize_or_zero() * c.speed * if shift { 3.0 } else { 1.0 } * dt;
        ui.ctx().request_repaint();
    } else if resp.dragged_by(PointerButton::Primary) && alt {
        c.yaw += delta.x * 0.3;
        c.pitch = (c.pitch + delta.y * 0.3).clamp(-89.0, 89.0);
    } else if resp.dragged_by(PointerButton::Middle)
        || (resp.dragged_by(PointerButton::Primary) && ed.tool == Tool::Hand)
    {
        let k = c.dist * 1.155 / resp.rect.height();
        c.pivot += rot * vec3(-delta.x, delta.y, 0.0) * k;
    } else if resp.contains_pointer() && scroll != 0.0 {
        c.dist = (c.dist * (1.0 - scroll * 0.002).clamp(0.5, 1.5)).clamp(0.2, 400.0);
    }
}

/// Lights and cameras have no mesh, so draw something to click on.
fn icons(ed: &Editor, ui: &Ui, proj: &Proj, resp: &egui::Response) -> Option<Id> {
    if !ed.show_icons {
        return None;
    }
    let mut hit: Option<(f32, Id)> = None;
    for (&id, o) in &ed.scene.objects {
        if !ed.scene.is_active(id)
            || (o.light().is_none()
                && o.camera().is_none()
                && o.audio().is_none()
                && o.particles().is_none())
        {
            continue;
        }
        let wp = ed.scene.world_position(id);
        let Some(p) = proj.screen(wp) else { continue };
        let on = ed.selected == Some(id);
        let q = ed.scene.world_rotation(id);
        if let Some(l) = o.light() {
            let col = Color32::from(egui::Rgba::from_rgb(l.color[0], l.color[1], l.color[2]));
            let paint = ui.painter();
            paint.circle_filled(p, 6.0, col);
            for i in 0..8 {
                let d = egui::Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                paint.line_segment([p + d * 9.0, p + d * 13.0], Stroke::new(2.0_f32, col));
            }
            if on {
                let s = Stroke::new(1.0_f32, Color32::from_rgb(240, 230, 140));
                match l.kind {
                    LightKind::Directional => {
                        for i in 0..8 {
                            let a = i as f32 * std::f32::consts::FRAC_PI_4;
                            let c = wp + q * vec3(a.cos(), a.sin(), 0.0) * 0.4;
                            proj.line(ui, c, c + q * Vec3::Z * 1.5, s);
                        }
                    }
                    LightKind::Point => {
                        for (u, v) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
                            proj.circle(ui, wp, u * l.range, v * l.range, s);
                        }
                    }
                    LightKind::Spot => {
                        let r = l.range * (l.spot_angle * 0.5).to_radians().tan().min(50.0);
                        let end = wp + q * Vec3::Z * l.range;
                        proj.circle(ui, end, q * Vec3::X * r, q * Vec3::Y * r, s);
                        for d in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y] {
                            proj.line(ui, wp, end + q * d * r, s)
                        }
                    }
                }
            }
        } else if let Some(c) = o.camera() {
            let paint = ui.painter();
            let body = Rect::from_center_size(p, egui::vec2(18.0, 13.0));
            paint.rect_filled(body, 2.0, Color32::from_gray(215));
            paint.add(egui::Shape::convex_polygon(
                vec![
                    body.right_center(),
                    body.right_center() + egui::vec2(8.0, -6.0),
                    body.right_center() + egui::vec2(8.0, 6.0),
                ],
                Color32::from_gray(215),
                Stroke::NONE,
            ));
            paint.circle_filled(p, 3.5, Color32::from_gray(60));
            if on {
                let s = Stroke::new(1.0_f32, Color32::WHITE);
                let corner = |z: f32, x: f32, y: f32| {
                    let h = z * (c.fov * 0.5).to_radians().tan();
                    wp + q * vec3(x * h * 16.0 / 9.0, y * h, z)
                };
                let xs = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
                let far = c.far.min(15.0);
                for i in 0..4 {
                    let (a, b) = (xs[i], xs[(i + 1) % 4]);
                    proj.line(ui, corner(c.near, a.0, a.1), corner(far, a.0, a.1), s);
                    proj.line(ui, corner(far, a.0, a.1), corner(far, b.0, b.1), s);
                }
            }
        } else {
            let (mark, col) = if o.audio().is_some() {
                ("\u{266A}", theme::CYAN)
            } else {
                ("*", theme::YELLOW)
            };
            ui.painter().text(
                p,
                Align2::CENTER_CENTER,
                mark,
                FontId::proportional(20.0),
                col,
            );
        }
        if let Some(m) = resp.interact_pointer_pos() {
            let d = m.distance(p);
            if d < 14.0 && hit.is_none_or(|h| d < h.0) {
                hit = Some((d, id))
            }
        }
    }

    // Green wireframe for the selected object's collider.
    if let Some(id) = ed.selected.filter(|_| !ed.show_colliders) {
        collider_wire(ed, ui, proj, id)
    }
    hit.map(|h| h.1)
}

fn collider_wire(ed: &Editor, ui: &Ui, proj: &Proj, id: Id) {
    if let Some(c) = ed.scene.get(id).and_then(|o| o.character()) {
        let (sc, _, p) = ed.scene.world_matrix(id).to_scale_rotation_translation();
        let (sc, p) = (sc.abs(), p + c.center * sc);
        let r = c.radius * sc.x.max(sc.z);
        let h = (c.height * sc.y * 0.5 - r).max(0.0);
        let s = Stroke::new(1.0_f32, Color32::from_rgb(130, 230, 130));
        for y in [h, -h] {
            proj.circle(ui, p + Vec3::Y * y, Vec3::X * r, Vec3::Z * r, s)
        }
        for d in [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z] {
            proj.line(ui, p + d * r + Vec3::Y * h, p + d * r - Vec3::Y * h, s)
        }
        for y in [h + r, -h - r] {
            proj.circle(ui, p + Vec3::Y * y, Vec3::X * r * 0.3, Vec3::Z * r * 0.3, s)
        }
    }
    let Some(c) = ed.scene.get(id).and_then(|o| o.collider()) else {
        return;
    };
    let m = ed.scene.world_matrix(id);
    let s = Stroke::new(1.0_f32, Color32::from_rgb(130, 230, 130));
    let t = |v: Vec3| m.transform_point3(c.center + v);
    match c.shape {
        ColliderShape::Box { size } => {
            for i in 0..8usize {
                for b in 0..3 {
                    if i & (1 << b) == 0 {
                        let p = |i: usize| {
                            t(
                                (vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32)
                                    - 0.5)
                                    * size,
                            )
                        };
                        proj.line(ui, p(i), p(i | 1 << b), s);
                    }
                }
            }
        }
        ColliderShape::Mesh { .. } => {
            // Outlining every triangle would be too busy, so show the box around it.
            if let Some((c, size)) = crate::physics::bounds(&ed.scene, id) {
                for i in 0..8usize {
                    for b in 0..3 {
                        if i & (1 << b) == 0 {
                            let p = |i: usize| {
                                c + (vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32)
                                    - 0.5)
                                    * size
                            };
                            proj.line(ui, p(i), p(i | 1 << b), s);
                        }
                    }
                }
            }
        }
        ColliderShape::Sphere { radius } => {
            let (sc, q, _) = m.to_scale_rotation_translation();
            let r = radius * sc.abs().max_element();
            for (u, v) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
                proj.circle(ui, t(Vec3::ZERO), q * u * r, q * v * r, s)
            }
        }
        ColliderShape::Capsule { radius, height } => {
            let h = (height * 0.5 - radius).max(0.0);
            for y in [h, -h] {
                proj.circle(
                    ui,
                    t(Vec3::Y * y),
                    m.transform_vector3(Vec3::X * radius),
                    m.transform_vector3(Vec3::Z * radius),
                    s,
                )
            }
            for d in [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z] {
                proj.line(
                    ui,
                    t(d * radius + Vec3::Y * h),
                    t(d * radius - Vec3::Y * h),
                    s,
                )
            }
        }
    }
}

/// Debug.Draw lines, and every collider if that is switched on.
pub fn debug_shapes(ed: &Editor, ui: &Ui, proj: &Proj) {
    if ed.show_icons {
        for l in &ed.scripts.lines {
            let col = Color32::from(egui::Rgba::from_rgb(l.color.x, l.color.y, l.color.z));
            proj.line(ui, l.a, l.b, Stroke::new(1.5_f32, col));
        }
    }
    if ed.show_colliders {
        for &id in ed.scene.objects.keys() {
            if ed.scene.is_active(id) {
                collider_wire(ed, ui, proj, id)
            }
        }
    }
}

/// Returns true while the mouse is on a handle, so clicks don't change the selection.
fn gizmo(ed: &mut Editor, ui: &Ui, proj: &Proj, resp: &egui::Response) -> bool {
    let Some(id) = ed.selected.filter(|i| ed.scene.get(*i).is_some()) else {
        ed.drag = None;
        return false;
    };
    if ed.tool == Tool::Hand {
        ed.drag = None;
        return false;
    }
    let o = ed.scene.world_position(id);
    let Some(so) = proj.screen(o) else {
        return false;
    };
    let q = ed.scene.world_rotation(id);
    // Scale always works along the object's own axes.
    let frame = if ed.local || ed.tool == Tool::Scale {
        q
    } else {
        Quat::IDENTITY
    };
    let axes = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| frame * a);
    let size = proj.eye.distance(o) * 0.17;
    let mouse = ui
        .input(|i| i.pointer.latest_pos())
        .filter(|_| resp.contains_pointer() || ed.drag.is_some());
    let others =
        ui.input(|i| i.pointer.secondary_down() || i.pointer.middle_down() || i.modifiers.alt);

    let mut hover = None;
    let ring = |a: usize, i: i32| {
        let t = i as f32 / 48.0 * std::f32::consts::TAU;
        o + (axes[(a + 1) % 3] * t.cos() + axes[(a + 2) % 3] * t.sin()) * size
    };
    if let (Some(m), None, false) = (mouse, &ed.drag, others) {
        let mut best = 9.0;
        for (a, axis) in axes.iter().enumerate() {
            let d = if ed.tool == Tool::Rotate {
                (0..48)
                    .filter_map(|i| {
                        Some(seg_dist(
                            m,
                            proj.screen(ring(a, i))?,
                            proj.screen(ring(a, i + 1))?,
                        ))
                    })
                    .fold(f32::MAX, f32::min)
            } else {
                proj.screen(o + *axis * size)
                    .map_or(f32::MAX, |e| seg_dist(m, so, e))
            };
            if d < best {
                best = d;
                hover = Some(a)
            }
        }
        if ed.tool != Tool::Rotate && m.distance(so) < 10.0 {
            hover = Some(3)
        }
    }
    let start_at = ui.input(|i| i.pointer.press_origin());
    if let (true, Some(h), Some(m)) = (
        resp.drag_started_by(PointerButton::Primary)
            || (resp.is_pointer_button_down_on()
                && ed.drag.is_none()
                && ui.input(|i| i.pointer.primary_pressed())),
        hover,
        start_at,
    ) {
        let axis = if h < 3 { axes[h] } else { Vec3::ZERO };
        let (ro, rd) = proj.ray(m);
        let normal = if h == 3 {
            (o - proj.eye).normalize()
        } else {
            axis
        };
        let hit = plane_hit(o, normal, ro, rd).unwrap_or(o);
        let start = if h < 3 {
            axis_param(o, axis, ro, rd).unwrap_or(0.0)
        } else {
            0.0
        };
        ed.drag = Some(GizmoDrag {
            handle: h,
            start,
            start_hit: hit,
            pos: o,
            rot: q,
            scale: ed.scene.get(id).unwrap().transform.scale,
            axis,
            mouse: m,
        });
    }
    if !ui.input(|i| i.pointer.primary_down()) {
        ed.drag = None
    }
    if let (Some(d), Some(m)) = (&ed.drag, mouse) {
        let (ro, rd) = proj.ray(m);
        let snap = ed.snap || ui.input(|i| i.modifiers.ctrl);
        let sn = |v: f32, s: f32| if snap { (v / s).round() * s } else { v };
        match ed.tool {
            Tool::Move if d.handle < 3 => {
                if let Some(t) = axis_param(d.pos, d.axis, ro, rd) {
                    let p = d.pos + d.axis * sn(t - d.start, 0.25);
                    ed.scene.set_world_position(id, p);
                }
            }
            Tool::Move => {
                if let Some(h) = plane_hit(d.pos, (d.pos - proj.eye).normalize(), ro, rd) {
                    let v = h - d.start_hit;
                    let p = d.pos + vec3(sn(v.x, 0.25), sn(v.y, 0.25), sn(v.z, 0.25));
                    ed.scene.set_world_position(id, p);
                }
            }
            Tool::Rotate => {
                if let Some(h) = plane_hit(d.pos, d.axis, ro, rd) {
                    let (a, b) = (d.start_hit - d.pos, h - d.pos);
                    let ang = d.axis.dot(a.cross(b)).atan2(a.dot(b));
                    let r = Quat::from_axis_angle(d.axis, sn(ang.to_degrees(), 15.0).to_radians())
                        * d.rot;
                    ed.scene.set_world_rotation(id, r);
                }
            }
            Tool::Scale => {
                let mut s = d.scale;
                if d.handle < 3 {
                    if let Some(t) = axis_param(d.pos, d.axis, ro, rd) {
                        let k = sn(t / if d.start.abs() > 1e-3 { d.start } else { 1.0 }, 0.1);
                        s[d.handle] = d.scale[d.handle] * k;
                    }
                } else {
                    s *= sn(
                        (1.0 + (m.x - d.mouse.x - (m.y - d.mouse.y)) * 0.01).max(0.01),
                        0.1,
                    );
                }
                if let Some(o) = ed.scene.get_mut(id) {
                    o.transform.scale = s
                }
            }
            Tool::Hand => {}
        }
    }

    // Draw.
    let active = ed.drag.as_ref().map(|d| d.handle).or(hover);
    let o = ed.scene.world_position(id);
    let Some(so) = proj.screen(o) else {
        return false;
    };
    let paint = ui.painter();
    for a in 0..3 {
        let col = if active == Some(a) { LIT } else { COLORS[a] };
        if ed.tool == Tool::Rotate {
            for i in 0..48 {
                // Dim the half of the ring facing away.
                let back = (ring(a, i) - o).dot(proj.eye - o) < 0.0;
                proj.line(
                    ui,
                    ring(a, i),
                    ring(a, i + 1),
                    Stroke::new(
                        if back { 1.0_f32 } else { 2.5_f32 },
                        if back { col.gamma_multiply(0.35) } else { col },
                    ),
                );
            }
            continue;
        }
        let Some(e) = proj.screen(o + axes[a] * size) else {
            continue;
        };
        paint.line_segment([so, e], Stroke::new(2.5_f32, col));
        let dir = (e - so).normalized();
        if ed.tool == Tool::Scale {
            paint.rect_filled(Rect::from_center_size(e, egui::vec2(10.0, 10.0)), 1.0, col);
        } else if (e - so).length() > 6.0 {
            let n = egui::vec2(-dir.y, dir.x) * 6.0;
            paint.add(egui::Shape::convex_polygon(
                vec![e + dir * 14.0, e + n, e - n],
                col,
                Stroke::NONE,
            ));
        }
    }
    if ed.tool != Tool::Rotate {
        let col = if active == Some(3) {
            LIT
        } else {
            Color32::from_gray(200)
        };
        paint.rect_filled(Rect::from_center_size(so, egui::vec2(10.0, 10.0)), 1.0, col);
    }
    active.is_some()
}

/// The little axis widget in the corner. Click an arm to look along it.
fn compass(ed: &mut Editor, ui: &Ui, rect: Rect, resp: &egui::Response) -> bool {
    let c = pos2(rect.right() - 48.0, rect.top() + 48.0);
    let inv = ed.cam.rot().inverse();
    let mut arms: Vec<(f32, Pos2, usize, bool)> = vec![];
    for a in 0..3 {
        for pos in [true, false] {
            let v = inv * (Vec3::AXES[a] * if pos { 1.0 } else { -1.0 });
            arms.push((v.z, c + egui::vec2(v.x, -v.y) * 32.0, a, pos));
        }
    }
    arms.sort_by(|a, b| b.0.total_cmp(&a.0));
    let m = resp.hover_pos();
    let mut over = false;
    for (_, p, a, pos) in &arms {
        let hot = m.is_some_and(|m| m.distance(*p) < 9.0);
        over |= hot;
        let col = if hot { LIT } else { COLORS[*a] };
        if *pos {
            ui.painter()
                .line_segment([c, *p], Stroke::new(2.0_f32, col));
            ui.painter().circle_filled(*p, 8.0, col);
            ui.painter().text(
                *p,
                Align2::CENTER_CENTER,
                ["x", "y", "z"][*a],
                FontId::proportional(11.0),
                Color32::BLACK,
            );
        } else {
            ui.painter()
                .circle_filled(*p, 5.0, if hot { LIT } else { Color32::from_gray(150) });
        }
        if hot && resp.clicked() {
            (ed.cam.yaw, ed.cam.pitch) = match (a, pos) {
                (0, true) => (-90.0, 0.0),
                (0, false) => (90.0, 0.0),
                (1, true) => (0.0, 89.0),
                (1, false) => (0.0, -89.0),
                (_, true) => (180.0, 0.0),
                (_, false) => (0.0, 0.0),
            };
        }
    }
    over
}
