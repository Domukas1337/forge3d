//! The start window: pick a project, or make a new one.

use crate::{
    project::{self, Project, Template},
    theme,
};
use eframe::egui::{self, Align, Key, Layout, RichText, Sense, Ui};
use std::{path::PathBuf, sync::mpsc};

/// A recent project in the list.
struct Row {
    dir: PathBuf,
    name: Result<String, String>,
}

/// What was typed for a new project.
struct Form {
    name: String,
    parent: String,
    template: Template,
}

/// What a folder is being picked for.
#[derive(Clone, Copy, PartialEq)]
enum Picking {
    Open,
    Location,
}

/// The start window.
pub struct Launcher {
    rows: Vec<Row>,
    form: Option<Form>,
    pub error: String,
    picking: Option<(Picking, mpsc::Receiver<Option<PathBuf>>)>,
}

impl Launcher {
    pub fn new(error: String) -> Self {
        let mut l = Self {
            rows: vec![],
            form: None,
            error,
            picking: None,
        };
        l.reload();
        l
    }

    fn reload(&mut self) {
        self.rows = project::recent()
            .into_iter()
            .map(|dir| Row {
                name: Project::load(&dir).map(|p| p.name),
                dir,
            })
            .collect();
    }

    /// Show the system's folder picker. It runs on its own, so the window keeps working.
    fn pick(&mut self, what: Picking, ctx: &egui::Context) {
        if self.picking.is_some() {
            return;
        }
        let title = if what == Picking::Open {
            "Open a Forge3D project"
        } else {
            "Where should the project go?"
        };
        let dialog = rfd::AsyncFileDialog::new().set_title(title).pick_folder();
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(pollster::block_on(dialog).map(|f| f.path().to_path_buf()));
            ctx.request_repaint();
        });
        self.picking = Some((what, rx));
    }

    /// Returns the folder of the project to open, once one is chosen.
    pub fn ui(&mut self, ctx: &egui::Context) -> Option<PathBuf> {
        let mut open = None;
        if let Some((what, rx)) = &self.picking {
            let what = *what;
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                r => {
                    self.picking = None;
                    match (what, r.ok().flatten(), &mut self.form) {
                        (Picking::Open, Some(p), _) => open = Some(p),
                        (Picking::Location, Some(p), Some(f)) => {
                            f.parent = p.to_string_lossy().into_owned()
                        }
                        _ => {}
                    }
                }
            }
        }
        egui::TopBottomPanel::top("start")
            .frame(egui::Frame::new().fill(theme::BAR).inner_margin(16))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("FORGE3D").size(22.0).color(theme::BRIGHT));
                    ui.label(
                        RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).color(theme::DIM),
                    );
                    if self.form.is_some() {
                        return;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(RichText::new("[ new project ]").color(theme::BRIGHT))
                            .clicked()
                        {
                            self.error.clear();
                            self.form = Some(Form {
                                name: "My Game".into(),
                                parent: project::default_parent().to_string_lossy().into_owned(),
                                template: Template::Empty,
                            });
                        }
                        if ui.button("[ open folder… ]").clicked() {
                            self.error.clear();
                            self.pick(Picking::Open, ctx)
                        }
                    });
                });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(16))
            .show(ctx, |ui| {
                if !self.error.is_empty() {
                    ui.colored_label(theme::RED, &self.error);
                    ui.add_space(8.0);
                }
                let chosen = if self.form.is_some() {
                    self.new_project(ui)
                } else {
                    self.list(ui)
                };
                open = open.take().or(chosen);
            });
        open
    }

    fn list(&mut self, ui: &mut Ui) -> Option<PathBuf> {
        ui.label(RichText::new("$ ls projects").color(theme::BRIGHT));
        ui.add_space(6.0);
        if self.rows.is_empty() {
            ui.label(
                RichText::new("No projects yet. Make a new one, or open a folder that has one.")
                    .color(theme::DIM),
            );
            return None;
        }
        let (mut open, mut forget) = (None, None);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for row in &self.rows {
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 46.0),
                        Sense::click(),
                    );
                    let hot = resp.hovered() && row.name.is_ok();
                    ui.painter().rect(
                        rect,
                        0.0,
                        if hot { theme::HOVER } else { theme::HEADER },
                        egui::Stroke::new(1.0_f32, if hot { theme::BRIGHT } else { theme::LINE }),
                        egui::StrokeKind::Inside,
                    );
                    let mut inner = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect.shrink2(egui::vec2(10.0, 5.0)))
                            .layout(Layout::right_to_left(Align::Center)),
                    );
                    inner.style_mut().interaction.selectable_labels = false;
                    if inner
                        .small_button("x")
                        .on_hover_text("Take off this list. The files are kept.")
                        .clicked()
                    {
                        forget = Some(row.dir.clone())
                    }
                    inner.with_layout(Layout::top_down(Align::Min), |ui| {
                        let (name, col) = match &row.name {
                            Ok(n) => (n.clone(), if hot { theme::BRIGHT } else { theme::TEXT }),
                            Err(_) => (
                                row.dir
                                    .file_name()
                                    .map_or("?".into(), |n| n.to_string_lossy().into_owned())
                                    + "  (can't be opened)",
                                theme::DIM,
                            ),
                        };
                        ui.add(
                            egui::Label::new(RichText::new(name).size(14.0).color(col)).truncate(),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(row.dir.display().to_string())
                                    .small()
                                    .color(theme::DIM),
                            )
                            .truncate(),
                        );
                    });
                    let resp = match &row.name {
                        Ok(_) => resp.on_hover_cursor(egui::CursorIcon::PointingHand),
                        Err(e) => resp.on_hover_text(e),
                    };
                    if resp.clicked() {
                        open = Some(row.dir.clone())
                    }
                }
            });
        if let Some(d) = forget {
            project::forget(&d);
            self.reload();
            return None;
        }
        open
    }

    fn new_project(&mut self, ui: &mut Ui) -> Option<PathBuf> {
        let f = self.form.as_mut()?;
        let (mut browse, mut create, mut cancel) = (false, false, false);
        ui.label(RichText::new("$ new project").color(theme::BRIGHT));
        ui.add_space(8.0);
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(400.0));
        ui.add_space(6.0);
        ui.label("Location");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut f.parent).desired_width(400.0));
            browse = ui.button("Browse…").clicked();
        });
        let full = std::path::Path::new(f.parent.trim()).join(f.name.trim());
        ui.label(
            RichText::new(format!("Makes the folder {}", full.display()))
                .small()
                .color(theme::DIM),
        );
        ui.add_space(6.0);
        ui.label("Start with");
        for t in Template::ALL {
            ui.radio_value(&mut f.template, t, t.label());
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            create = ui
                .button(RichText::new("[ create ]").color(theme::BRIGHT))
                .clicked();
            cancel = ui.button("[ cancel ]").clicked();
        });
        create |= ui.input(|i| i.key_pressed(Key::Enter));
        cancel |= ui.input(|i| i.key_pressed(Key::Escape));
        let made = (create && !cancel)
            .then(|| Project::create(std::path::Path::new(f.parent.trim()), &f.name, f.template));
        if browse {
            self.pick(Picking::Location, ui.ctx())
        }
        if cancel {
            self.form = None;
            self.error.clear()
        }
        match made? {
            Ok(dir) => Some(dir),
            Err(e) => {
                self.error = e;
                None
            }
        }
    }
}
