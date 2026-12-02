//! The Inspector tab: edit the selected object and its components.

use crate::{
    editor::{Drag, Editor},
    scene::*,
    script::ScriptHost,
    theme,
};
use eframe::egui::{self, Color32, DragValue, RichText, Sense, Ui};

fn row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let w = (ui.available_width() * 0.42).clamp(70.0, 160.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, 19.0), Sense::hover());
        ui.painter().with_clip_rect(r).text(
            r.left_center(),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(11.0),
            theme::TEXT,
        );
        add(ui);
    });
}

fn vec3_row(ui: &mut Ui, label: &str, v: &mut glam::Vec3, speed: f32) {
    row(ui, label, |ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.spacing_mut().button_padding.x = 2.0;
        let w = ((ui.available_width() - 3.0 * 8.0 - 6.0 * 3.0) / 3.0).max(20.0);
        ui.spacing_mut().interact_size.x = w;
        // Three numbers have to fit in a narrow panel.
        ui.style_mut().drag_value_text_style = egui::TextStyle::Small;
        for (i, n) in ["X", "Y", "Z"].iter().enumerate() {
            ui.add_sized(
                [8.0, 19.0],
                egui::Label::new(RichText::new(*n).color(theme::DIM)),
            );
            ui.add_sized(
                [w, 19.0],
                DragValue::new(&mut v[i]).speed(speed).max_decimals(3),
            );
        }
    });
}

fn num(ui: &mut Ui, label: &str, v: &mut f32, speed: f32, range: std::ops::RangeInclusive<f32>) {
    row(ui, label, |ui| {
        ui.add_sized(
            [ui.available_width().max(30.0), 19.0],
            DragValue::new(v).speed(speed).range(range).max_decimals(3),
        );
    });
}

fn slide(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) {
    row(ui, label, |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.spacing_mut().slider_width = (ui.available_width() - 56.0).max(30.0);
        ui.add(egui::Slider::new(v, range).max_decimals(2));
    });
}

fn color(ui: &mut Ui, label: &str, c: &mut [f32; 3]) {
    row(ui, label, |ui| {
        ui.spacing_mut().interact_size.x = ui.available_width().max(30.0);
        // The picker rounds colours slightly, so only keep real edits.
        let mut edited = *c;
        if ui.color_edit_button_rgb(&mut edited).changed() {
            *c = edited
        }
    });
}

fn check(ui: &mut Ui, label: &str, b: &mut bool) {
    row(ui, label, |ui| {
        ui.checkbox(b, "");
    });
}

/// Pick one of the project's files, or none.
fn choose(ui: &mut Ui, label: &str, pick: &mut Option<String>, files: &[String]) {
    row(ui, label, |ui| {
        egui::ComboBox::from_id_salt(label)
            .width(ui.available_width() - 8.0)
            .selected_text(pick.as_deref().map_or("None".into(), file_stem))
            .show_ui(ui, |ui| {
                ui.selectable_value(pick, None, "None");
                for f in files {
                    ui.selectable_value(pick, Some(f.clone()), file_stem(f));
                }
            });
    });
}

/// A component's title bar. Returns whether the body should show.
fn header(
    ui: &mut Ui,
    id: egui::Id,
    icon: &str,
    name: &str,
    enabled: Option<&mut bool>,
    menu: impl FnOnce(&mut Ui),
) -> bool {
    let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(id, true));
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 23.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::HEADER);
    ui.painter().hline(
        rect.x_range(),
        rect.top(),
        egui::Stroke::new(1.0_f32, theme::LINE),
    );
    let bar = ui.interact(rect, id.with("bar"), Sense::click());
    if bar.hovered() {
        ui.painter().rect_filled(rect, 0.0, theme::HOVER);
    }
    if bar.clicked() {
        open = !open
    }
    ui.data_mut(|d| d.insert_persisted(id, open));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(6.0, 1.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.label(RichText::new(if open { "[-]" } else { "[+]" }).color(theme::DIM));
            ui.label(RichText::new(icon).color(theme::CYAN));
            if let Some(e) = enabled {
                ui.checkbox(e, "");
            }
            ui.add(
                egui::Label::new(RichText::new(name).color(theme::BRIGHT))
                    .selectable(false)
                    .truncate(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button("...", menu);
            });
        },
    );
    open
}

fn body(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 12,
            right: 12,
            top: 4,
            bottom: 8,
        })
        .show(ui, add);
}

pub fn ui(ed: &mut Editor, ui: &mut Ui) {
    let Some(id) = ed.selected.filter(|i| ed.scene.get(*i).is_some()) else {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Select an object to see its settings").color(theme::DIM))
        });
        return;
    };
    let full = ui.available_rect_before_wrap();
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.set_max_width(full.width());
            let models = ed.models.clone();
            let (textures, sounds) = (ed.textures.clone(), ed.sounds.clone());
            let o = ed.scene.get_mut(id).unwrap();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.checkbox(&mut o.active, "").on_hover_text("Active");
                ui.add_sized(
                    [ui.available_width() - 8.0, 21.0],
                    egui::TextEdit::singleline(&mut o.name),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label("Tag");
                ui.add(
                    egui::TextEdit::singleline(&mut o.tag)
                        .desired_width((ui.available_width() - 120.0).max(50.0)),
                );
                ui.label("Layer");
                ui.add(DragValue::new(&mut o.layer).range(0..=31).speed(0.1))
                    .on_hover_text(
                        "0 to 31. Scripts use it to choose what rays hit and what collides.",
                    );
            });
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.y = 3.0;
            let mut reset = false;
            if header(ui, egui::Id::new("tr"), "+", "Transform", None, |ui| {
                if ui.button("Reset").clicked() {
                    reset = true;
                    ui.close_menu()
                }
            }) {
                body(ui, |ui| {
                    vec3_row(ui, "Position", &mut o.transform.position, 0.05);
                    vec3_row(ui, "Rotation", &mut o.transform.euler, 0.5);
                    vec3_row(ui, "Scale", &mut o.transform.scale, 0.02);
                });
            }
            if reset {
                o.transform = Transform::default()
            }
            let (mut remove, mut up, mut edit) = (None, None, None);
            for (i, c) in o.components.iter_mut().enumerate() {
                let name = c.kind.name();
                let icon = match &c.kind {
                    Kind::MeshRenderer(_) => "#",
                    Kind::Light(_) => "*",
                    Kind::Camera(_) => "@",
                    Kind::Rigidbody(_) => "v",
                    Kind::Collider(_) => "o",
                    Kind::Script(_) => "$",
                    Kind::AudioSource(_) => "~",
                    Kind::CharacterController(_) => "i",
                    Kind::ParticleSystem(_) => "%",
                };
                let open = header(
                    ui,
                    egui::Id::new(("comp", &name)),
                    icon,
                    &name,
                    Some(&mut c.enabled),
                    |ui| {
                        if ui.button("Remove Component").clicked() {
                            remove = Some(i);
                            ui.close_menu()
                        }
                        if ui
                            .add_enabled(i > 0, egui::Button::new("Move Up"))
                            .clicked()
                        {
                            up = Some(i);
                            ui.close_menu()
                        }
                    },
                );
                if !open {
                    continue;
                }
                ui.push_id(i, |ui| {
                    body(ui, |ui| match &mut c.kind {
                        Kind::MeshRenderer(m) => {
                            row(ui, "Mesh", |ui| {
                                egui::ComboBox::from_id_salt("mesh")
                                    .width(ui.available_width() - 8.0)
                                    .selected_text(m.mesh.name())
                                    .show_ui(ui, |ui| {
                                        for k in MeshKind::PRIMITIVES {
                                            let n = k.name();
                                            ui.selectable_value(&mut m.mesh, k, n);
                                        }
                                        for p in &models {
                                            ui.selectable_value(
                                                &mut m.mesh,
                                                MeshKind::Asset(p.clone()),
                                                file_stem(p),
                                            );
                                        }
                                    });
                            });
                            color(ui, "Color", &mut m.color);
                            slide(ui, "Alpha", &mut m.alpha, 0.0..=1.0);
                            choose(ui, "Texture", &mut m.texture, &textures);
                            if m.texture.is_some() {
                                num(ui, "Tiling X", &mut m.tiling[0], 0.05, -1000.0..=1000.0);
                                num(ui, "Tiling Y", &mut m.tiling[1], 0.05, -1000.0..=1000.0);
                            }
                            slide(ui, "Metallic", &mut m.metallic, 0.0..=1.0);
                            slide(ui, "Smoothness", &mut m.smoothness, 0.0..=1.0);
                            color(ui, "Emission", &mut m.emission);
                            check(ui, "Cast Shadows", &mut m.cast_shadows);
                        }
                        Kind::Light(l) => {
                            row(ui, "Type", |ui| {
                                egui::ComboBox::from_id_salt("lt")
                                    .width(ui.available_width() - 8.0)
                                    .selected_text(format!("{:?}", l.kind))
                                    .show_ui(ui, |ui| {
                                        for k in [
                                            LightKind::Directional,
                                            LightKind::Point,
                                            LightKind::Spot,
                                        ] {
                                            ui.selectable_value(&mut l.kind, k, format!("{k:?}"));
                                        }
                                    });
                            });
                            color(ui, "Color", &mut l.color);
                            num(ui, "Intensity", &mut l.intensity, 0.02, 0.0..=100.0);
                            if l.kind != LightKind::Directional {
                                num(ui, "Range", &mut l.range, 0.05, 0.01..=1000.0)
                            }
                            if l.kind == LightKind::Spot {
                                slide(ui, "Spot Angle", &mut l.spot_angle, 1.0..=179.0)
                            }
                            if l.kind == LightKind::Directional {
                                check(ui, "Shadows", &mut l.shadows)
                            }
                        }
                        Kind::Camera(c) => {
                            row(ui, "Background", |ui| {
                                egui::ComboBox::from_id_salt("bg")
                                    .width(ui.available_width() - 8.0)
                                    .selected_text(if c.skybox { "Skybox" } else { "Solid Color" })
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut c.skybox, true, "Skybox");
                                        ui.selectable_value(&mut c.skybox, false, "Solid Color");
                                    });
                            });
                            if !c.skybox {
                                color(ui, "Color", &mut c.background)
                            }
                            check(ui, "Orthographic", &mut c.orthographic);
                            if c.orthographic {
                                num(ui, "Size", &mut c.ortho_size, 0.05, 0.01..=10000.0)
                            } else {
                                slide(ui, "Field of View", &mut c.fov, 1.0..=179.0)
                            }
                            num(ui, "Depth", &mut c.depth, 0.1, -100.0..=100.0);
                            num(ui, "Near", &mut c.near, 0.01, 0.01..=100.0);
                            num(ui, "Far", &mut c.far, 1.0, 1.0..=10000.0);
                        }
                        Kind::Rigidbody(r) => {
                            num(ui, "Mass", &mut r.mass, 0.05, 0.001..=100000.0);
                            num(ui, "Drag", &mut r.drag, 0.01, 0.0..=100.0);
                            num(ui, "Angular Drag", &mut r.angular_drag, 0.01, 0.0..=100.0);
                            check(ui, "Use Gravity", &mut r.use_gravity);
                            check(ui, "Is Kinematic", &mut r.is_kinematic);
                            check(ui, "Freeze Rotation", &mut r.freeze_rotation);
                            row(ui, "Freeze Position", |ui| {
                                for (b, n) in r.freeze_position.iter_mut().zip(["X", "Y", "Z"]) {
                                    ui.checkbox(b, n);
                                }
                            });
                        }
                        Kind::Collider(c) => {
                            check(ui, "Is Trigger", &mut c.is_trigger);
                            vec3_row(ui, "Center", &mut c.center, 0.02);
                            match &mut c.shape {
                                ColliderShape::Box { size } => vec3_row(ui, "Size", size, 0.02),
                                ColliderShape::Sphere { radius } => {
                                    num(ui, "Radius", radius, 0.02, 0.001..=1000.0)
                                }
                                ColliderShape::Mesh { convex } => check(ui, "Convex", convex),
                                ColliderShape::Capsule { radius, height } => {
                                    num(ui, "Radius", radius, 0.02, 0.001..=1000.0);
                                    num(ui, "Height", height, 0.02, 0.001..=1000.0);
                                }
                            }
                            slide(ui, "Bounciness", &mut c.bounciness, 0.0..=1.0);
                            slide(ui, "Friction", &mut c.friction, 0.0..=2.0);
                        }
                        Kind::AudioSource(a) => {
                            choose(ui, "Clip", &mut a.clip, &sounds);
                            slide(ui, "Volume", &mut a.volume, 0.0..=1.0);
                            slide(ui, "Pitch", &mut a.pitch, 0.1..=3.0);
                            check(ui, "Loop", &mut a.looping);
                            check(ui, "Play On Awake", &mut a.play_on_awake);
                            check(ui, "Mute", &mut a.mute);
                            slide(ui, "Spatial Blend", &mut a.spatial, 0.0..=1.0);
                            if a.spatial > 0.0 {
                                num(
                                    ui,
                                    "Min Distance",
                                    &mut a.min_distance,
                                    0.05,
                                    0.01..=10000.0,
                                );
                                num(ui, "Max Distance", &mut a.max_distance, 0.5, 0.02..=10000.0);
                            }
                        }
                        Kind::CharacterController(c) => {
                            num(ui, "Radius", &mut c.radius, 0.02, 0.01..=100.0);
                            num(ui, "Height", &mut c.height, 0.02, 0.02..=100.0);
                            vec3_row(ui, "Center", &mut c.center, 0.02);
                            slide(ui, "Slope Limit", &mut c.slope_limit, 0.0..=90.0);
                            num(ui, "Step Offset", &mut c.step_offset, 0.01, 0.0..=10.0);
                        }
                        Kind::ParticleSystem(p) => {
                            check(ui, "Play On Awake", &mut p.play_on_awake);
                            check(ui, "Loop", &mut p.looping);
                            num(ui, "Duration", &mut p.duration, 0.05, 0.01..=1000.0);
                            num(ui, "Per Second", &mut p.rate, 0.5, 0.0..=2000.0);
                            row(ui, "Burst", |ui| {
                                ui.add_sized(
                                    [ui.available_width().max(30.0), 19.0],
                                    DragValue::new(&mut p.burst).range(0..=5000),
                                );
                            });
                            row(ui, "Most At Once", |ui| {
                                ui.add_sized(
                                    [ui.available_width().max(30.0), 19.0],
                                    DragValue::new(&mut p.max).range(1..=5000),
                                );
                            });
                            num(ui, "Lifetime", &mut p.lifetime, 0.05, 0.01..=100.0);
                            num(ui, "Speed", &mut p.speed, 0.05, -1000.0..=1000.0);
                            slide(ui, "Spread", &mut p.spread, 0.0..=180.0);
                            num(ui, "Gravity", &mut p.gravity, 0.02, -100.0..=100.0);
                            num(ui, "Size", &mut p.size, 0.01, 0.0..=100.0);
                            num(ui, "End Size", &mut p.end_size, 0.01, 0.0..=100.0);
                            color(ui, "Color", &mut p.color);
                            color(ui, "End Color", &mut p.end_color);
                        }
                        Kind::Script(s) => script(&mut ed.scripts, s, ui, &mut edit),
                    })
                });
            }
            if let Some(i) = up {
                o.components.swap(i, i - 1)
            }
            if let Some(i) = remove {
                o.components.remove(i);
            }
            if let Some(p) = edit {
                ed.open_script(&p)
            }

            ui.separator();
            ui.add_space(6.0);
            ui.vertical_centered(|ui| {
                ui.menu_button("[ Add Component ]", |ui| add_menu(ed, id, ui));
            });
            ui.add_space(30.0);
        });
    // Drop a script anywhere on the Inspector to attach it.
    let area = ui.interact(full, ui.id().with("drop"), Sense::hover());
    if area
        .dnd_hover_payload::<Drag>()
        .is_some_and(|d| matches!(&*d, Drag::Asset(_)))
    {
        ui.painter().rect_stroke(
            full.shrink(2.0),
            2.0,
            egui::Stroke::new(2.0_f32, theme::SELECT),
            egui::StrokeKind::Inside,
        );
    }
    if let Some(d) = area.dnd_release_payload::<Drag>() {
        if let Drag::Asset(p) = &*d {
            ed.drop_asset(p, Some(id))
        }
    }
}

fn script(host: &mut ScriptHost, s: &mut Script, ui: &mut Ui, edit: &mut Option<String>) {
    let fields = host.fields(&s.path);
    row(ui, "Script", |ui| {
        if ui
            .add_sized(
                [ui.available_width(), 19.0],
                egui::Button::new(file_stem(&s.path)).truncate(),
            )
            .on_hover_text("Open in the Script Editor")
            .clicked()
        {
            *edit = Some(s.path.clone())
        }
    });
    if let Some(e) = host.error(&s.path) {
        ui.colored_label(theme::RED, e);
    }
    for (name, default) in fields {
        // Ignore a saved value whose type no longer matches the script.
        let saved = s
            .fields
            .get(&name)
            .filter(|v| std::mem::discriminant(*v) == std::mem::discriminant(&default));
        let mut v = saved.cloned().unwrap_or_else(|| default.clone());
        let before = v.clone();
        ui.push_id(&name, |ui| match &mut v {
            FieldValue::Float(x) => row(ui, &name, |ui| {
                ui.add_sized(
                    [ui.available_width(), 19.0],
                    DragValue::new(x).speed(0.05).max_decimals(3),
                );
            }),
            FieldValue::Int(x) => row(ui, &name, |ui| {
                ui.add_sized([ui.available_width(), 19.0], DragValue::new(x));
            }),
            FieldValue::Bool(b) => check(ui, &name, b),
            FieldValue::Str(t) => row(ui, &name, |ui| {
                ui.text_edit_singleline(t);
            }),
            FieldValue::Vec3(x) => vec3_row(ui, &name, x, 0.05),
        });
        if v != before {
            s.fields.insert(name, v);
        }
    }
}

pub fn add_menu(ed: &mut Editor, id: Id, ui: &mut Ui) {
    let mut add = None;
    ui.set_min_width(170.0);
    ui.menu_button("Mesh", |ui| {
        for k in MeshKind::PRIMITIVES {
            if ui.button(k.name()).clicked() {
                add = Some(Kind::mesh(k))
            }
        }
    });
    ui.menu_button("Rendering", |ui| {
        for k in [LightKind::Directional, LightKind::Point, LightKind::Spot] {
            if ui.button(format!("{k:?} Light")).clicked() {
                add = Some(Kind::light(k))
            }
        }
        if ui.button("Camera").clicked() {
            add = Some(Kind::camera())
        }
    });
    ui.menu_button("Physics", |ui| {
        for k in [
            Kind::rigidbody(),
            Kind::collider(ColliderShape::Box {
                size: glam::Vec3::ONE,
            }),
            Kind::collider(ColliderShape::Sphere { radius: 0.5 }),
            Kind::collider(ColliderShape::Capsule {
                radius: 0.5,
                height: 2.0,
            }),
            Kind::collider(ColliderShape::Mesh { convex: false }),
            Kind::character(),
        ] {
            if ui.button(k.name()).clicked() {
                add = Some(k)
            }
        }
    });
    if ui.button("Audio Source").clicked() {
        add = Some(Kind::audio())
    }
    if ui.button("Particle System").clicked() {
        add = Some(Kind::particles())
    }
    let mut new = false;
    ui.menu_button("Scripts", |ui| {
        for p in ed.script_files.clone() {
            if ui.button(file_stem(&p)).clicked() {
                add = Some(Kind::script(&p))
            }
        }
        ui.separator();
        new = ui.button("+ New Script…").clicked();
    });
    if new {
        ed.ask_new_script(Some(id));
        ui.close_menu()
    }
    if let Some(k) = add {
        ed.attach(id, k);
        ui.close_menu()
    }
}

pub fn lighting(ed: &mut Editor, ui: &mut Ui) {
    body(ui, |ui| {
        ui.label(RichText::new("Environment").strong());
        let e = &mut ed.scene.env;
        color(ui, "Sky", &mut e.sky);
        color(ui, "Horizon", &mut e.horizon);
        color(ui, "Ground", &mut e.ground);
        slide(ui, "Ambient", &mut e.ambient, 0.0..=2.0);
        check(ui, "Fog", &mut e.fog);
        if e.fog {
            color(ui, "Fog Color", &mut e.fog_color);
            slide(ui, "Fog Density", &mut e.fog_density, 0.0..=0.2);
        }
        if ui.button("Reset").clicked() {
            *e = Environment::default()
        }
        ui.add_space(6.0);
        ui.label(RichText::new("Physics").strong());
        vec3_row(ui, "Gravity", &mut ed.scene.gravity, 0.05);
        ui.add_space(6.0);
        ui.label(RichText::new("Lights in this scene").strong());
        let lights: Vec<(Id, String)> = ed
            .scene
            .objects
            .values()
            .filter(|o| o.light().is_some())
            .map(|o| (o.id, o.name.clone()))
            .collect();
        for (id, n) in lights {
            if ui
                .add(egui::Button::new(format!("* {n}")).fill(Color32::TRANSPARENT))
                .clicked()
            {
                ed.select(Some(id))
            }
        }
    });
}
