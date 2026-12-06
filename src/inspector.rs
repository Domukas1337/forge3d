//! The Inspector tab: edit the selected object and its components.

use crate::{
    api, canvas,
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
/// Two numbers side by side, such as a position or a size on the screen.
fn pair(ui: &mut Ui, label: &str, v: &mut glam::Vec2, speed: f32, names: [&str; 2]) {
    row(ui, label, |ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.spacing_mut().button_padding.x = 2.0;
        let lw = names.iter().map(|n| n.len()).max().unwrap_or(1) as f32 * 7.0 + 2.0;
        let w = ((ui.available_width() - 2.0 * lw - 3.0 * 3.0 - 8.0) / 2.0).max(20.0);
        ui.style_mut().drag_value_text_style = egui::TextStyle::Small;
        for (i, n) in names.iter().enumerate() {
            ui.add_sized(
                [lw, 19.0],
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
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(full.width());
        let models = ed.models.clone();
        let (textures, sounds) = (ed.textures.clone(), ed.sounds.clone());
        // For UI: how big the parent is, and which objects have functions a Button can call.
        let screen = if ed.game_rect.is_positive() {
            glam::vec2(ed.game_rect.width(), ed.game_rect.height())
        } else {
            glam::vec2(800.0, 600.0)
        };
        let parent_size = canvas::layout(&ed.scene, screen)
            .into_iter()
            .find(|p| p.id == id)
            .map_or(glam::vec2(800.0, 600.0), |p| {
                glam::vec2(p.parent.z, p.parent.w) / p.scale
            });
        let has_control = ed.scene.get(id).is_some_and(|o| {
            o.components.iter().any(|c| {
                matches!(
                    c.kind,
                    Kind::Button(_) | Kind::Slider(_) | Kind::Toggle(_) | Kind::InputField(_)
                )
            })
        });
        let targets = if has_control { event_targets(ed) } else { vec![] };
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
            ui.add(egui::TextEdit::singleline(&mut o.tag).desired_width((ui.available_width() - 120.0).max(50.0)));
            ui.label("Layer");
            ui.add(DragValue::new(&mut o.layer).range(0..=31).speed(0.1))
                .on_hover_text("0 to 31. Scripts use it to choose what rays hit and what collides.");
        });
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        let mut reset = false;
        // UI elements are placed by their Rect Transform instead, like in Unity.
        let is_ui = o
            .components
            .iter()
            .any(|c| matches!(c.kind, Kind::RectTransform(_) | Kind::Canvas(_)));
        if !is_ui
            && header(ui, egui::Id::new("tr"), "+", "Transform", None, |ui| {
                if ui.button("Reset").clicked() {
                    reset = true;
                    ui.close_menu()
                }
            })
        {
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
                Kind::Canvas(_) => "C",
                Kind::RectTransform(_) => "+",
                Kind::Image(_) => "I",
                Kind::Text(_) => "T",
                Kind::Button(_) => "B",
                Kind::Slider(_) => "-",
                Kind::Toggle(_) => "x",
                Kind::InputField(_) => "_",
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
                    if ui.add_enabled(i > 0, egui::Button::new("Move Up")).clicked() {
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
                                        ui.selectable_value(&mut m.mesh, MeshKind::Asset(p.clone()), file_stem(p));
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
                                    for k in [LightKind::Directional, LightKind::Point, LightKind::Spot] {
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
                            ColliderShape::Sphere { radius } => num(ui, "Radius", radius, 0.02, 0.001..=1000.0),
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
                            num(ui, "Min Distance", &mut a.min_distance, 0.05, 0.01..=10000.0);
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
                    Kind::Canvas(c) => {
                        row(ui, "UI Scale Mode", |ui| {
                            egui::ComboBox::from_id_salt("scale")
                                .width(ui.available_width() - 8.0)
                                .selected_text(match c.scale_mode {
                                    ScaleMode::ConstantPixelSize => "Constant Pixel Size",
                                    ScaleMode::ScaleWithScreenSize => "Scale With Screen Size",
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut c.scale_mode,
                                        ScaleMode::ConstantPixelSize,
                                        "Constant Pixel Size",
                                    );
                                    ui.selectable_value(
                                        &mut c.scale_mode,
                                        ScaleMode::ScaleWithScreenSize,
                                        "Scale With Screen Size",
                                    );
                                });
                        });
                        match c.scale_mode {
                            ScaleMode::ConstantPixelSize => num(ui, "Scale Factor", &mut c.scale, 0.01, 0.01..=100.0),
                            ScaleMode::ScaleWithScreenSize => {
                                pair(ui, "Reference Resolution", &mut c.reference, 1.0, ["X", "Y"]);
                                slide(ui, "Match Width/Height", &mut c.match_height, 0.0..=1.0);
                            }
                        }
                        row(ui, "Sort Order", |ui| {
                            ui.add_sized(
                                [ui.available_width().max(30.0), 19.0],
                                DragValue::new(&mut c.sort_order).speed(0.1),
                            );
                        });
                    }
                    Kind::RectTransform(r) => {
                        let current = canvas::PRESETS
                            .iter()
                            .find(|p| r.anchor_min == glam::Vec2::from(p.1) && r.anchor_max == glam::Vec2::from(p.2))
                            .map_or("Custom", |p| p.0);
                        row(ui, "Anchors", |ui| {
                            egui::ComboBox::from_id_salt("anchors")
                                .width(ui.available_width() - 8.0)
                                .selected_text(current)
                                .height(400.0)
                                .show_ui(ui, |ui| {
                                    ui.label(
                                        RichText::new("Keeps the element where it is on screen")
                                            .small()
                                            .color(theme::DIM),
                                    );
                                    for (name, min, max) in canvas::PRESETS {
                                        if ui.selectable_label(current == name, name).clicked() {
                                            canvas::set_anchors(r, parent_size, min.into(), max.into())
                                        }
                                    }
                                });
                        });
                        // Stretched sides are set as a margin, like Unity's Left and Right.
                        let stretched = r.anchor_min.cmpne(r.anchor_max);
                        pair(ui, "Position", &mut r.position, 0.5, ["X", "Y"]);
                        pair(
                            ui,
                            "Size",
                            &mut r.size,
                            0.5,
                            [
                                if stretched.x { "+W" } else { "W" },
                                if stretched.y { "+H" } else { "H" },
                            ],
                        );
                        pair(ui, "Anchor Min", &mut r.anchor_min, 0.01, ["X", "Y"]);
                        pair(ui, "Anchor Max", &mut r.anchor_max, 0.01, ["X", "Y"]);
                        pair(ui, "Pivot", &mut r.pivot, 0.01, ["X", "Y"]);
                    }
                    Kind::Image(i) => {
                        choose(ui, "Source Image", &mut i.texture, &textures);
                        color(ui, "Color", &mut i.color);
                        slide(ui, "Alpha", &mut i.alpha, 0.0..=1.0);
                        check(ui, "Raycast Target", &mut i.raycast_target);
                    }
                    Kind::Text(t) => {
                        ui.add(
                            egui::TextEdit::multiline(&mut t.text)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        );
                        num(ui, "Font Size", &mut t.size, 0.2, 1.0..=500.0);
                        color(ui, "Color", &mut t.color);
                        row(ui, "Alignment", |ui| {
                            for (a, n) in [
                                (TextAlign::Left, "Left"),
                                (TextAlign::Center, "Center"),
                                (TextAlign::Right, "Right"),
                            ] {
                                ui.selectable_value(&mut t.align, a, n);
                            }
                        });
                        check(ui, "Raycast Target", &mut t.raycast_target);
                    }
                    Kind::Button(b) => {
                        check(ui, "Interactable", &mut b.interactable);
                        color(ui, "Normal Color", &mut b.normal);
                        color(ui, "Highlighted Color", &mut b.highlighted);
                        color(ui, "Pressed Color", &mut b.pressed);
                        color(ui, "Disabled Color", &mut b.disabled);
                        events(ui, "On Click ()", &mut b.on_click, &targets, false);
                        ui.label(
                            RichText::new("Scripts on this object also get OnClick()")
                                .small()
                                .color(theme::DIM),
                        );
                    }
                    Kind::Slider(sl) => {
                        check(ui, "Interactable", &mut sl.interactable);
                        num(ui, "Min Value", &mut sl.min, 0.05, f32::MIN..=f32::MAX);
                        num(ui, "Max Value", &mut sl.max, 0.05, f32::MIN..=f32::MAX);
                        check(ui, "Whole Numbers", &mut sl.whole_numbers);
                        let (lo, hi) = (sl.min.min(sl.max), sl.max.max(sl.min));
                        slide(ui, "Value", &mut sl.value, lo..=hi);
                        if sl.whole_numbers {
                            sl.value = sl.value.round()
                        }
                        color(ui, "Background", &mut sl.background);
                        color(ui, "Fill", &mut sl.fill);
                        color(ui, "Handle", &mut sl.handle);
                        events(
                            ui,
                            "On Value Changed (number)",
                            &mut sl.on_value_changed,
                            &targets,
                            true,
                        );
                        ui.label(
                            RichText::new("Scripts on this object also get OnValueChanged(value)")
                                .small()
                                .color(theme::DIM),
                        );
                    }
                    Kind::Toggle(tg) => {
                        check(ui, "Interactable", &mut tg.interactable);
                        check(ui, "Is On", &mut tg.is_on);
                        color(ui, "Box Color", &mut tg.box_color);
                        color(ui, "Check Color", &mut tg.check_color);
                        events(
                            ui,
                            "On Value Changed (true/false)",
                            &mut tg.on_value_changed,
                            &targets,
                            true,
                        );
                        ui.label(
                            RichText::new("Scripts on this object also get OnValueChanged(isOn)")
                                .small()
                                .color(theme::DIM),
                        );
                    }
                    Kind::InputField(f) => {
                        check(ui, "Interactable", &mut f.interactable);
                        row(ui, "Text", |ui| {
                            ui.text_edit_singleline(&mut f.text);
                        });
                        row(ui, "Placeholder", |ui| {
                            ui.text_edit_singleline(&mut f.placeholder);
                        });
                        row(ui, "Character Limit", |ui| {
                            ui.add_sized(
                                [ui.available_width().max(30.0), 19.0],
                                DragValue::new(&mut f.character_limit).range(0..=10000),
                            )
                            .on_hover_text("0 for no limit");
                        });
                        check(ui, "Password", &mut f.password);
                        num(ui, "Font Size", &mut f.size, 0.2, 1.0..=500.0);
                        color(ui, "Text Color", &mut f.color);
                        events(ui, "On Value Changed (text)", &mut f.on_value_changed, &targets, true);
                        events(ui, "On End Edit (text)", &mut f.on_end_edit, &targets, true);
                        ui.label(
                            RichText::new("Scripts on this object also get OnValueChanged(text) and OnEndEdit(text)")
                                .small()
                                .color(theme::DIM),
                        );
                    }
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
            ui.menu_button("Add Component", |ui| add_menu(ed, id, ui));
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

/// An object a UI control can call: its id, name, and its scripts' functions that take nothing and that take one value.
struct Target {
    id: Id,
    name: String,
    no_value: Vec<String>,
    one_value: Vec<String>,
}

fn event_targets(ed: &mut Editor) -> Vec<Target> {
    // Unity's own callbacks (Update and friends) aren't something to call from a button.
    let engine: Vec<&str> = api::owner("fn").iter().map(|e| e.name()).collect();
    let mut out = vec![];
    let objects: Vec<(Id, String, Vec<String>)> = ed
        .scene
        .objects
        .values()
        .map(|o| {
            let scripts = o
                .components
                .iter()
                .filter_map(|c| match &c.kind {
                    Kind::Script(s) => Some(s.path.clone()),
                    _ => None,
                })
                .collect();
            (o.id, o.name.clone(), scripts)
        })
        .collect();
    for (id, name, scripts) in objects {
        if scripts.is_empty() {
            continue;
        }
        let mut list = |params| {
            let mut f: Vec<String> = scripts
                .iter()
                .flat_map(|p| ed.scripts.functions(p, params))
                .filter(|f| !engine.contains(&f.as_str()))
                .collect();
            f.sort();
            f.dedup();
            f
        };
        let (no_value, one_value) = (list(0), list(1));
        out.push(Target {
            id,
            name,
            no_value,
            one_value,
        });
    }
    out
}

/// A control's list of functions to call, like Unity's On Click () box: pick an object, then one of its functions.
/// With `value`, the functions take the control's new value.
fn events(ui: &mut Ui, title: &str, list: &mut Vec<OnClick>, targets: &[Target], value: bool) {
    ui.label(RichText::new(title).color(theme::BRIGHT));
    let mut gone = None;
    for (n, c) in list.iter_mut().enumerate() {
        ui.push_id((title, n), |ui| {
            ui.horizontal(|ui| {
                let w = ((ui.available_width() - 30.0) / 2.0).max(40.0);
                let target = c.target.and_then(|t| targets.iter().find(|x| x.id == t));
                egui::ComboBox::from_id_salt("target")
                    .width(w)
                    .selected_text(target.map_or("None (Object)", |t| &t.name))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut c.target, None, "None");
                        for t in targets {
                            ui.selectable_value(&mut c.target, Some(t.id), &t.name);
                        }
                    });
                let fns = target.map_or(&[][..], |t| {
                    if value {
                        &t.one_value[..]
                    } else {
                        &t.no_value[..]
                    }
                });
                let shown = if c.function.is_empty() {
                    "No Function"
                } else {
                    &c.function
                };
                egui::ComboBox::from_id_salt("fn")
                    .width(w)
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        if fns.is_empty() {
                            let need = if value {
                                "one value, e.g. fn SetVolume(v)"
                            } else {
                                "nothing, e.g. fn Fire()"
                            };
                            ui.label(
                                RichText::new(format!(
                                    "Pick an object whose script has a function taking {need}"
                                ))
                                .color(theme::DIM),
                            );
                        }
                        for f in fns {
                            ui.selectable_value(&mut c.function, f.clone(), f);
                        }
                    });
                if ui.small_button("x").on_hover_text("Remove").clicked() {
                    gone = Some(n)
                }
            })
        });
    }
    if let Some(n) = gone {
        list.remove(n);
    }
    if ui
        .small_button("+")
        .on_hover_text("Call another function")
        .clicked()
    {
        list.push(OnClick {
            target: None,
            function: String::new(),
        })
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
    ui.menu_button("UI", |ui| {
        for k in [
            Kind::canvas(),
            Kind::rect(100.0, 100.0),
            Kind::image(),
            Kind::text("New Text"),
            Kind::button(),
            Kind::slider(),
            Kind::toggle(),
            Kind::input_field(),
        ] {
            if ui.button(k.name()).clicked() {
                add = Some(k)
            }
        }
    });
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
        ui.add_space(4.0);
        slide(ui, "Exposure", &mut e.exposure, 0.1..=4.0);
        check(ui, "Tone Mapping", &mut e.tone_mapping);
        check(ui, "Sun in Sky", &mut e.sun);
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
