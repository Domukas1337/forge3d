//! A built game: the engine without the editor.

use crate::{
    audio::Audio,
    build::GameInfo,
    game::{self, Sim, Stats},
    physics::Physics,
    render::*,
    scene::*,
    script::*,
};
use eframe::egui::{self, pos2, Color32, Rect, Sense};
use std::io::Write;

/// The window of a built game.
pub struct Player {
    sim: Sim,
    renderer: Renderer,
    target: Option<Target>,
    audio: Audio,
    cursor: (bool, bool),
    full: bool,
    log: Option<std::fs::File>,
    done: bool,
    shot: Option<(String, u32)>,
}

impl Player {
    pub fn new(cc: &eframe::CreationContext, info: GameInfo, shot: Option<String>) -> Self {
        let about = info.about();
        let log = about.folder().and_then(|d| {
            std::fs::create_dir_all(&d).ok()?;
            std::fs::File::create(d.join("Player.log")).ok()
        });
        let mut scripts = ScriptHost::with_debugger(Default::default());
        scripts.about = about;
        game::warm_up(&mut scripts);
        let first = info.scenes.first().cloned().unwrap_or_default();
        let scene = Scene::load(&first).unwrap_or_else(|e| {
            scripts.log.push((
                Level::Error,
                format!("Could not load the scene {first}: {e}"),
                None,
            ));
            Scene::new_default()
        });
        scripts.scene_name = file_stem(&first);
        Self {
            sim: Sim {
                scene,
                scripts,
                physics: Physics::new(),
                input: Input::default(),
                accum: 0.0,
                stats: Stats::default(),
            },
            renderer: Renderer::new(cc.wgpu_render_state.clone().expect("wgpu is required")),
            target: None,
            audio: Audio::default(),
            cursor: (false, false),
            full: info.fullscreen,
            log,
            done: false,
            shot: shot.map(|s| (s, 0)),
        }
    }

    fn write(&mut self, l: &str) {
        eprintln!("{l}");
        if let Some(f) = &mut self.log {
            let _ = writeln!(f, "{l}");
        }
    }
}

impl eframe::App for Player {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        // The scripts have said goodbye. Another frame would start them all over again.
        if self.done {
            return;
        }
        let rect = ctx.screen_rect();
        let focus = ctx.input(|i| i.focused) || self.shot.is_some();
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        let locked = self.sim.scripts.locked && focus;
        self.sim.input = game::read_input(
            ctx,
            std::mem::take(&mut self.sim.input),
            rect,
            focus,
            locked,
            dt,
        );
        if ctx.input(|i| {
            i.key_pressed(egui::Key::F11) || i.modifiers.alt && i.key_pressed(egui::Key::Enter)
        }) {
            self.sim.scripts.fullscreen = Some(!self.full)
        }
        self.sim.tick(dt);
        let sounds = std::mem::take(&mut self.sim.scripts.sounds);
        self.sim.scripts.playing = self.audio.update(&self.sim.scene, sounds);
        game::cursor(
            ctx,
            self.sim.scripts.locked && focus,
            self.sim.scripts.hidden,
            &mut self.cursor,
        );
        if let Some(f) = self.sim.scripts.fullscreen.take() {
            self.full = f;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(f))
        }
        for u in std::mem::take(&mut self.sim.scripts.urls) {
            ctx.open_url(egui::OpenUrl::new_tab(u))
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::BLACK))
            .show(ctx, |ui| {
                ui.allocate_rect(rect, Sense::click_and_drag());
                let ppp = ctx.pixels_per_point();
                if let Some(view) = self
                    .sim
                    .scene
                    .main_camera()
                    .and_then(|c| View::from_camera(&self.sim.scene, c))
                {
                    let tex = self.renderer.render(
                        &mut self.target,
                        [(rect.width() * ppp) as u32, (rect.height() * ppp) as u32],
                        &self.sim.scene,
                        &view,
                        false,
                        None,
                    );
                    ui.painter().image(
                        tex,
                        rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                game::draw_ui(ui, rect, &self.sim.scene, &self.sim.scripts.draws, |p| {
                    self.renderer.picture(p)
                });
            });
        for (level, text, loc) in std::mem::take(&mut self.sim.scripts.log) {
            let at = loc.map_or(String::new(), |l| format!(" ({}:{})", l.path, l.line));
            self.write(&format!(
                "[{}] {text}{at}",
                ["info", "warn", "error"][level as usize]
            ));
        }
        let errors: Vec<String> = self
            .renderer
            .errors
            .drain(..)
            .chain(self.audio.errors.drain(..))
            .collect();
        for e in errors {
            self.write(&format!("[error] {e}"))
        }
        if let Some((path, n)) = &mut self.shot {
            *n += 1;
            if *n == 90 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()))
            }
            let path = path.clone();
            if crate::editor::save_screenshot(ctx, &path) {
                self.sim.scripts.quit = true
            }
        }
        let closing = ctx.input(|i| i.viewport().close_requested());
        if (self.sim.scripts.quit || closing) && !self.done {
            self.done = true;
            let Sim {
                scripts,
                scene,
                input,
                ..
            } = &mut self.sim;
            scripts.quit(scene, input);
            self.audio.stop_all();
            if !closing {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close)
            }
        }
        ctx.request_repaint();
    }
}
