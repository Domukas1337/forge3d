//! The editor: menus, toolbar, tabs, play mode and undo.

use crate::{
    audio::Audio,
    build::{self, Platform},
    canvas, complete, dap,
    debug::{self, Control, Dbg, Loc, Step, Stop, Var},
    game::{self, Sim, Stats},
    highlight, inspector,
    launcher::Launcher,
    physics::Physics,
    project::{self, Project},
    render::*,
    scene::*,
    script::*,
    textkeys, theme,
    viewport::{self, GizmoDrag, SceneCam, Tool},
};
use eframe::egui::{
    self, pos2, Color32, Key, KeyboardShortcut, Modifiers, Rect, RichText, Sense, Stroke, Ui,
};
use eframe::egui_wgpu::RenderState;
use egui_dock::{DockArea, DockState, NodeIndex};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

/// Something being dragged with the mouse.
#[derive(Clone)]
pub enum Drag {
    Object(Id),
    Asset(String),
}

/// The tabs of the editor window.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Hierarchy,
    Scene,
    Game,
    Inspector,
    Lighting,
    Project,
    Console,
    Debug,
    Script,
}

impl Tab {
    const ALL: [Tab; 9] = [
        Tab::Hierarchy,
        Tab::Scene,
        Tab::Game,
        Tab::Inspector,
        Tab::Lighting,
        Tab::Project,
        Tab::Console,
        Tab::Debug,
        Tab::Script,
    ];
}

/// A pop-up that is waiting for an answer.
#[derive(Clone, PartialEq)]
enum Ask {
    NewScene,
    Open(String),
    SaveAs(String),
    NewScript { name: String, attach: Option<Id> },
    CloseProject,
    Quit,
    MakePrefab { name: String, id: Id },
    Build,
}

/// Whether the game is running.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Edit,
    Play,
    Pause,
}

/// A line in the Console. `count` is how often it was repeated.
struct LogLine {
    level: Level,
    text: String,
    count: usize,
    loc: Option<Loc>,
}

/// The script open in the Script Editor.
struct OpenScript {
    path: String,
    text: String,
    saved: String,
    popup: complete::Popup,
    /// The first mistake in `text`, and which text that was worked out for.
    syntax: Option<(u32, u32, String)>,
    checked: Option<u64>,
    /// Console lines from before the last save or open are old news.
    log_mark: usize,
}
/// Something wrong in the open script. Lines and columns count from 1.
#[derive(Clone)]
struct Problem {
    line: u32,
    col: Option<u32>,
    text: String,
}

/// Everything wrong with an open script: the mistake in the text as typed, and, while it matches the file,
/// what went wrong loading or running it.
fn problems(s: &OpenScript, load: Option<(&str, Option<u32>)>, log: &[LogLine]) -> Vec<Problem> {
    let mut out = vec![];
    if let Some((line, col, text)) = &s.syntax {
        out.push(Problem {
            line: *line,
            col: Some(*col),
            text: text.clone(),
        })
    }
    if s.text == s.saved {
        if let Some((text, line)) = load.filter(|_| out.is_empty()) {
            out.push(Problem {
                line: line.unwrap_or(1),
                col: None,
                text: text.into(),
            })
        }
        let key = debug::key(&s.path);
        for l in log.iter().filter(|l| l.level == Level::Error) {
            let Some(loc) = l
                .loc
                .as_ref()
                .filter(|loc| loc.path == s.path || loc.path == key)
            else {
                continue;
            };
            if !out.iter().any(|p| p.line == loc.line) {
                out.push(Problem {
                    line: loc.line,
                    col: None,
                    text: l.text.clone(),
                })
            }
        }
    }
    out.sort_by_key(|p| p.line);
    out
}
/// The bytes to underline for a problem: the word at the column, or the whole line without its indentation.
fn problem_span(text: &str, line: u32, col: Option<u32>) -> (usize, usize) {
    let ls: usize = text
        .split_inclusive('\n')
        .take(line.saturating_sub(1) as usize)
        .map(str::len)
        .sum();
    let ls = ls.min(text.len());
    let lt = text[ls..].split('\n').next().unwrap_or("");
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    match col {
        Some(c) => {
            let mut a = ls
                + lt.char_indices()
                    .nth(c.saturating_sub(1) as usize)
                    .map_or(lt.len(), |x| x.0);
            // Past the end of the line: mark the last character instead.
            if a == ls + lt.len() && a > ls {
                a = ls + lt.char_indices().last().map_or(0, |x| x.0)
            }
            let rest = &text[a..ls + lt.len()];
            let n = if rest.starts_with(is_word) {
                rest.find(|c| !is_word(c)).unwrap_or(rest.len())
            } else {
                rest.chars().next().map_or(0, char::len_utf8)
            };
            (a, a + n)
        }
        None => (
            ls + lt.len() - lt.trim_start().len(),
            ls + lt.trim_end().len(),
        ),
    }
}
fn squiggle(p: &egui::Painter, x0: f32, x1: f32, y: f32, color: Color32) {
    let pts: Vec<_> = (0..=((x1 - x0) / 2.0).ceil() as i32)
        .map(|i| {
            pos2(
                (x0 + i as f32 * 2.0).min(x1),
                y + if i % 2 == 0 { -1.0 } else { 1.0 },
            )
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(1.0_f32, color)));
}

/// A build that is running: what it says, and how it ended.
type RunningBuild = (
    mpsc::Receiver<String>,
    mpsc::Receiver<Result<PathBuf, String>>,
);

/// An open project, and everything the editor shows about it.
pub struct Editor {
    project: Project,
    close_project: bool,
    pub scene: Scene,
    pub selected: Option<Id>,
    pub renderer: Renderer,
    pub scripts: ScriptHost,
    pub cam: SceneCam,
    pub tool: Tool,
    pub local: bool,
    pub snap: bool,
    pub show_grid: bool,
    pub show_icons: bool,
    pub drag: Option<GizmoDrag>,
    pub scene_target: Option<Target>,
    game_target: Option<Target>,
    pub show_colliders: bool,
    show_stats: bool,
    error_pause: bool,
    time_scale: f32,
    stats: Stats,
    dbg: Arc<Dbg>,
    /// Stands in for the real scripts while a paused frame owns them.
    spare: Option<ScriptHost>,
    /// A frame that hasn't finished, because a script in it is paused.
    frozen: Option<mpsc::Receiver<Sim>>,
    shown_stop: Option<Arc<Stop>>,
    goto: Option<u32>,
    eval_text: String,
    eval_result: Option<Result<Var, String>>,
    eval_rx: Option<mpsc::Receiver<Result<Var, String>>>,
    pub models: Vec<String>,
    pub textures: Vec<String>,
    pub sounds: Vec<String>,
    prefab_files: Vec<String>,
    audio: Audio,
    cursor: (bool, bool),
    /// A build that is running: what it says, and how it ended.
    building: Option<RunningBuild>,
    build_log: Vec<(Level, String)>,
    build_done: Option<PathBuf>,
    pub script_files: Vec<String>,
    scene_files: Vec<String>,
    path: Option<String>,
    saved: Scene,
    undo: VecDeque<Scene>,
    redo: Vec<Scene>,
    last: Scene,
    mode: Mode,
    step: bool,
    before_play: Option<(Scene, Option<Id>)>,
    physics: Physics,
    accum: f32,
    input: Input,
    pub game_rect: Rect,
    /// The UI element being dragged in the Game view.
    ui_drag: Option<Id>,
    game_focus: bool,
    log: Vec<LogLine>,
    show_level: [bool; 3],
    search: String,
    rename: Option<(Id, String, bool)>,
    closed: HashSet<Id>,
    folder: usize,
    ask: Option<Ask>,
    ask_error: String,
    /// What to do once an untitled scene has been given a name and saved.
    after_save: Option<Ask>,
    script: Option<OpenScript>,
    focus_tab: Option<Tab>,
    last_scan: f64,
    quit_ok: bool,
    shot: Option<Shot>,
}

/// `--screenshot FILE`: draw a few frames, save a picture of the window and quit.
pub struct Shot {
    pub path: String,
    pub play: bool,
    pub select: Option<String>,
    pub script: Option<String>,
    pub tab: Option<String>,
    pub frames: u32,
}

/// The program's window: the start window, or an open project.
pub struct App {
    /// Nothing while the start window is showing.
    ed: Option<Editor>,
    launcher: Launcher,
    dock: DockState<Tab>,
    rs: RenderState,
    dbg: Arc<Dbg>,
    serving: bool,
    shot: Option<Shot>,
}

pub const START_SIZE: [f32; 2] = [820.0, 520.0];

fn layout() -> DockState<Tab> {
    let mut d = DockState::new(vec![Tab::Scene, Tab::Game]);
    let s = d.main_surface_mut();
    let [left, _] = s.split_right(NodeIndex::root(), 0.77, vec![Tab::Inspector, Tab::Lighting]);
    let [top, _] = s.split_below(
        left,
        0.7,
        vec![Tab::Project, Tab::Console, Tab::Debug, Tab::Script],
    );
    s.split_left(top, 0.22, vec![Tab::Hierarchy]);
    d
}

fn list(dir: &str, exts: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| format!("{dir}/{}", e.file_name().to_string_lossy()))
        .filter(|p| exts.iter().any(|x| p.ends_with(x)))
        .collect();
    v.sort();
    v
}

impl App {
    pub fn new(cc: &eframe::CreationContext, start: Option<PathBuf>, shot: Option<Shot>) -> Self {
        theme::apply(&cc.egui_ctx);
        let dbg = Arc::new(Dbg::default());
        let c = cc.egui_ctx.clone();
        *dbg.wake.lock().unwrap() = Some(Box::new(move || c.request_repaint()));
        dbg.lock().closed = true;
        let mut app = Self {
            ed: None,
            launcher: Launcher::new(String::new()),
            dock: layout(),
            rs: cc.wgpu_render_state.clone().expect("wgpu is required"),
            dbg,
            serving: false,
            shot,
        };
        if let Some(p) = start {
            app.open(&cc.egui_ctx, &p)
        }
        app
    }

    fn open(&mut self, ctx: &egui::Context, path: &Path) {
        let dir = project::folder(path);
        let project = Project::load(&dir).and_then(|p| {
            std::env::set_current_dir(&dir)
                .map(|_| p)
                .map_err(|e| format!("Could not open {}: {e}", dir.display()))
        });
        let project = match project {
            Ok(p) => p,
            Err(e) => {
                self.launcher.error = e;
                return;
            }
        };
        if self.shot.is_none() {
            project::remember(&dir)
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
            "{} - Forge3D",
            project.name
        )));
        match self.shot {
            Some(_) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1600.0, 900.0)))
            }
            None => ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true)),
        }
        self.dock = layout();
        let mut ed = Editor::new(self.rs.clone(), self.dbg.clone(), project, self.shot.take());
        self.dbg.lock().closed = false;
        if ed.shot.is_none() && !self.serving {
            match dap::serve(self.dbg.clone(), dap::PORT) {
                Ok(_) => self.serving = true,
                Err(e) => ed.say(
                    Level::Warn,
                    format!(
                        "VS Code can't connect to this window: port {} is taken ({e}). \
Is another Forge3D open?",
                        dap::PORT
                    ),
                ),
            }
        }
        self.ed = Some(ed);
    }

    /// Back to the start window.
    fn close(&mut self, ctx: &egui::Context) {
        let Some(mut ed) = self.ed.take() else { return };
        ed.stop();
        self.dbg.close_project();
        ed.renderer.free(ed.scene_target.take());
        ed.renderer.free(ed.game_target.take());
        // Don't stay in the project's folder, so it can be moved or deleted.
        let _ = std::env::set_current_dir(project::home());
        self.launcher = Launcher::new(String::new());
        ctx.send_viewport_cmd(egui::ViewportCommand::Title("Forge3D".into()));
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(START_SIZE.into()));
    }

    fn start_window(&mut self, ctx: &egui::Context) {
        self.dbg.lock().controls.clear();
        if let Some(p) = self.launcher.ui(ctx) {
            self.open(ctx, &p);
            ctx.request_repaint();
        }
        let Some(s) = &mut self.shot else { return };
        s.frames += 1;
        ctx.request_repaint();
        if s.frames == 20 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()))
        }
        if save_screenshot(ctx, &s.path) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close)
        }
    }
}

/// Saves the picture once it has been taken.
pub fn save_screenshot(ctx: &egui::Context, path: &str) -> bool {
    let img = ctx.input(|i| {
        i.events.iter().find_map(|e| {
            if let egui::Event::Screenshot { image, .. } = e {
                Some(image.clone())
            } else {
                None
            }
        })
    });
    let Some(img) = img else { return false };
    let raw: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
    image::save_buffer(
        path,
        &raw,
        img.size[0] as u32,
        img.size[1] as u32,
        image::ColorType::Rgba8,
    )
    .expect("save screenshot");
    true
}

impl Editor {
    fn new(rs: RenderState, dbg: Arc<Dbg>, project: Project, shot: Option<Shot>) -> Self {
        let mut log = vec![];
        // The scene from last time, or else any scene there is.
        let path = project
            .scene
            .clone()
            .filter(|p| Path::new(p).is_file())
            .or_else(|| list("assets/Scenes", &[".scene"]).into_iter().next());
        let (mut scene, mut file) = (Scene::new_default(), None);
        if let Some(p) = path {
            match Scene::load(&p) {
                Ok(s) => (scene, file) = (s, Some(p)),
                Err(e) => log.push(LogLine {
                    level: Level::Warn,
                    text: format!("Could not open {p} ({e}). Started a new scene."),
                    count: 1,
                    loc: None,
                }),
            }
        }
        let mut ed = Editor {
            project,
            close_project: false,
            show_colliders: false,
            show_stats: false,
            error_pause: false,
            time_scale: 1.0,
            stats: Stats::default(),
            spare: None,
            frozen: None,
            shown_stop: None,
            goto: None,
            eval_text: String::new(),
            eval_result: None,
            eval_rx: None,
            saved: scene.clone(),
            last: scene.clone(),
            scene,
            selected: None,
            renderer: Renderer::new(rs),
            scripts: ScriptHost::with_debugger(dbg.clone()),
            dbg,
            cam: SceneCam::default(),
            tool: Tool::Move,
            local: false,
            snap: false,
            show_grid: true,
            show_icons: true,
            drag: None,
            scene_target: None,
            game_target: None,
            models: vec![],
            textures: vec![],
            sounds: vec![],
            prefab_files: vec![],
            audio: Audio::default(),
            cursor: (false, false),
            building: None,
            build_log: vec![],
            build_done: None,
            script_files: vec![],
            scene_files: vec![],
            path: file,
            undo: VecDeque::new(),
            redo: vec![],
            mode: Mode::Edit,
            step: false,
            before_play: None,
            physics: Physics::new(),
            accum: 0.0,
            input: Input::default(),
            game_rect: Rect::NOTHING,
            game_focus: false,
            log,
            show_level: [true; 3],
            search: String::new(),
            rename: None,
            closed: HashSet::new(),
            folder: 0,
            ask: None,
            ask_error: String::new(),
            script: None,
            focus_tab: None,
            last_scan: -1.0,
            quit_ok: false,
            shot,
            ui_drag: None,
            after_save: None,
        };
        ed.scan();
        if let Some(n) = ed.shot.as_ref().and_then(|s| s.select.clone()) {
            ed.selected = ed.scene.find(&n)
        }
        ed
    }

    /// Come back to this scene next time.
    fn remember_scene(&mut self) {
        if self.path.is_none() || self.path == self.project.scene {
            return;
        }
        self.project.scene = self.path.clone();
        if let Err(e) = self.project.save(Path::new(".")) {
            self.say(Level::Warn, e)
        }
    }

    fn scan(&mut self) {
        self.script_files = list("assets/Scripts", &[".rhai"]);
        self.scene_files = list("assets/Scenes", &[".scene"]);
        self.models = list("assets/Models", &[".obj"]);
        self.textures = list("assets/Textures", &[".png", ".jpg", ".jpeg"]);
        self.sounds = list("assets/Audio", &[".wav", ".ogg", ".mp3"]);
        self.prefab_files = list("assets/Prefabs", &[".prefab"]);
    }

    fn say(&mut self, level: Level, text: String) {
        self.say_at(level, text, None)
    }

    fn say_at(&mut self, level: Level, text: String, loc: Option<Loc>) {
        eprintln!("{text}");
        self.dbg.output(level, &text, loc.as_ref());
        match self
            .log
            .iter_mut()
            .find(|l| l.text == text && l.level == level && l.loc == loc)
        {
            Some(l) => l.count += 1,
            None => self.log.push(LogLine {
                level,
                text,
                count: 1,
                loc,
            }),
        }
        if self.log.len() > 1000 {
            self.log.drain(..200);
        }
    }

    pub fn select(&mut self, id: Option<Id>) {
        self.selected = id;
        // Unfold parents so the selection is visible in the Hierarchy.
        let mut cur = id.and_then(|i| self.scene.get(i)).and_then(|o| o.parent);
        while let Some(p) = cur {
            self.closed.remove(&p);
            cur = self.scene.get(p).and_then(|o| o.parent)
        }
    }

    pub fn attach(&mut self, id: Id, kind: Kind) {
        let name = kind.name();
        if let Some(o) = self.scene.get_mut(id) {
            if !o.add(kind) {
                self.say(
                    Level::Warn,
                    format!("This object already has a {name}, or another one of its kind"),
                )
            }
        }
    }

    pub fn drop_asset(&mut self, path: &str, target: Option<Id>) {
        if path.ends_with(".rhai") {
            match target {
                Some(id) => {
                    self.attach(id, Kind::script(path));
                    self.select(Some(id))
                }
                None => self.say(
                    Level::Warn,
                    "Drop the script onto an object to attach it".into(),
                ),
            }
        } else if path.ends_with(".prefab") {
            match Scene::load(path) {
                Ok(p) => {
                    if let Some(id) = self.scene.add_prefab(&p) {
                        if self.mode == Mode::Edit {
                            let at = self.cam.pivot;
                            self.scene.set_world_position(id, at)
                        }
                        self.select(Some(id))
                    }
                }
                Err(e) => self.say(Level::Error, format!("Could not open {path}: {e}")),
            }
        } else if self.textures.iter().any(|t| t == path) {
            match target
                .and_then(|t| self.scene.get_mut(t))
                .and_then(|o| o.renderer_mut())
            {
                Some(r) => r.texture = Some(path.into()),
                None => self.say(
                    Level::Warn,
                    "Drop the texture onto an object to use it".into(),
                ),
            }
        } else if self.sounds.iter().any(|t| t == path) {
            match target.and_then(|t| self.scene.get_mut(t)) {
                Some(o) => {
                    o.add(Kind::audio());
                    if let Some(a) = o.audio_mut() {
                        a.clip = Some(path.into())
                    }
                }
                None => self.say(
                    Level::Warn,
                    "Drop the sound onto an object to use it".into(),
                ),
            }
        } else if path.ends_with(".obj") {
            let mesh = MeshKind::Asset(path.into());
            match target
                .and_then(|t| self.scene.get_mut(t))
                .and_then(|o| o.renderer_mut())
            {
                Some(r) => r.mesh = mesh,
                None => {
                    let n = self.scene.unique_name(&mesh.name());
                    let id = self.scene.create(&n, vec![Kind::mesh(mesh)]);
                    self.select(Some(id))
                }
            }
        }
    }

    pub fn open_script(&mut self, path: &str) {
        self.focus_tab = Some(Tab::Script);
        if let Some(s) = &self.script {
            if s.path == path {
                return;
            }
            if s.text != s.saved {
                self.save_script()
            }
        }
        match std::fs::read_to_string(path) {
            Ok(t) => {
                self.script = Some(OpenScript {
                    path: path.into(),
                    saved: t.clone(),
                    text: t,
                    popup: Default::default(),
                    syntax: None,
                    checked: None,
                    log_mark: self.log.len(),
                })
            }
            Err(e) => self.say(Level::Error, format!("Could not open {path}: {e}")),
        }
    }

    fn open_at(&mut self, loc: &Loc) {
        self.open_script(&loc.path);
        self.goto = Some(loc.line);
    }

    fn open_in_vscode(&mut self, path: &str, line: u32) {
        if self.script.as_ref().is_some_and(|s| s.text != s.saved) {
            self.save_script()
        }
        let folder = std::env::current_dir().unwrap_or_default();
        let file = format!("{}:{line}", debug::absolute(path));
        // Windows hides the `code` command behind a batch file.
        let prog = if cfg!(windows) { "code.cmd" } else { "code" };
        match std::process::Command::new(prog)
            .arg(folder)
            .arg("--goto")
            .arg(file)
            .stdin(std::process::Stdio::null())
            .spawn()
        {
            Ok(mut c) => {
                std::thread::spawn(move || c.wait());
            }
            Err(e) => self.say(
                Level::Error,
                format!("Could not start VS Code ({e}). Is the 'code' command installed?"),
            ),
        }
    }

    fn save_script(&mut self) {
        let Some(s) = &mut self.script else { return };
        match std::fs::write(&s.path, &s.text) {
            Ok(_) => {
                s.saved = s.text.clone();
                s.log_mark = self.log.len();
                let p = s.path.clone();
                self.scripts.refresh(&p)
            }
            Err(e) => {
                let m = format!("Could not save {}: {e}", s.path);
                self.say(Level::Error, m)
            }
        }
    }

    pub fn ask_new_script(&mut self, attach: Option<Id>) {
        self.ask_error.clear();
        self.ask = Some(Ask::NewScript {
            name: "NewScript".into(),
            attach,
        });
    }

    fn ask_save_as(&mut self) {
        self.ask_error.clear();
        self.ask = Some(Ask::SaveAs("MyScene".into()))
    }

    fn dirty(&self) -> bool {
        self.mode == Mode::Edit && self.scene != self.saved
            || self.before_play.as_ref().is_some_and(|b| b.0 != self.saved)
    }

    fn set_scene(&mut self, s: Scene, path: Option<String>) {
        self.stop();
        self.saved = s.clone();
        self.last = s.clone();
        self.scene = s;
        self.path = path;
        self.remember_scene();
        self.selected = None;
        self.undo.clear();
        self.redo.clear();
    }

    fn load(&mut self, p: &str) {
        match Scene::load(p) {
            Ok(s) => self.set_scene(s, Some(p.into())),
            Err(e) => self.say(Level::Error, format!("Could not open {p}: {e}")),
        }
    }

    fn save(&mut self) -> bool {
        if self.mode != Mode::Edit {
            self.say(Level::Warn, "Stop the game before saving the scene".into());
            return false;
        }
        let Some(p) = self.path.clone() else {
            self.ask_save_as();
            return false;
        };
        match self.scene.save(&p) {
            Ok(_) => {
                self.saved = self.scene.clone();
                self.say(Level::Info, format!("Saved {p}"));
                true
            }
            Err(e) => {
                self.say(Level::Error, format!("Could not save {p}: {e}"));
                false
            }
        }
    }
    fn script_dirty(&self) -> bool {
        self.script.as_ref().is_some_and(|s| s.text != s.saved)
    }
    /// What would be lost by doing `a` now.
    fn unsaved(&self, a: &Ask) -> Vec<String> {
        let mut v = vec![];
        if self.dirty() {
            v.push(format!(
                "the scene {}",
                self.path.as_deref().map_or("(untitled)".into(), file_stem)
            ))
        }
        // Changing scene keeps the script open; leaving the project doesn't.
        if matches!(a, Ask::Quit | Ask::CloseProject) && self.script_dirty() {
            v.push(format!(
                "the script {}",
                file_stem(&self.script.as_ref().unwrap().path)
            ))
        }
        v
    }
    /// Ask about unsaved changes first, if there are any.
    fn guarded(&mut self, a: Ask) {
        if !self.unsaved(&a).is_empty() {
            self.ask_error.clear();
            self.ask = Some(a)
        } else {
            self.run_ask(a)
        }
    }

    fn run_ask(&mut self, a: Ask) {
        match a {
            Ask::NewScene => self.set_scene(Scene::new_default(), None),
            Ask::Open(p) => self.load(&p),
            Ask::CloseProject => self.close_project = true,
            Ask::Quit => self.quit_ok = true,
            _ => {}
        }
    }

    // ---- Play mode ----
    fn play(&mut self) {
        self.before_play = Some((self.scene.clone(), self.selected));
        self.physics = Physics::new();
        self.scripts.refresh_all();
        self.scripts.reset();
        let b = build::with_scenes(&self.project, Path::new("."));
        self.scripts.about = About {
            name: self.project.name.clone(),
            version: b.version,
            company: b.company,
            editor: true,
            scenes: b.scenes,
        };
        self.scripts.scene_name = self.path.as_deref().map_or("Untitled".into(), file_stem);
        game::warm_up(&mut self.scripts);
        self.audio.stop_all();
        self.dbg.fresh();
        self.stats = Stats::default();
        self.accum = 0.0;
        self.input = Input::default();
        self.mode = Mode::Play;
        self.game_focus = true;
        self.focus_tab = Some(Tab::Game);
        if let Some(s) = &self.script {
            if s.text != s.saved {
                self.save_script()
            }
        }
    }

    fn stop(&mut self) {
        if let Some((s, sel)) = self.before_play.take() {
            let frozen = self.frozen.is_some();
            self.abandon();
            if !frozen {
                let i = std::mem::take(&mut self.input);
                self.scripts.quit(&mut self.scene, &i)
            }
            self.audio.stop_all();
            for (l, t, loc) in std::mem::take(&mut self.scripts.log) {
                self.say_at(l, t, loc)
            }
            self.scene = s;
            self.selected = sel;
            self.mode = Mode::Edit;
            self.scripts.reset();
            self.focus_tab = Some(Tab::Scene);
        }
    }

    fn tick(&mut self, dt: f32) {
        // Scripts under the debugger run in their own thread, so the window still works while one
        // is paused.
        let debugging = self.dbg.active();
        let spare = match self.spare.take() {
            Some(s) => s,
            None => ScriptHost::with_debugger(Default::default()),
        };
        let mut sim = Sim {
            scene: if debugging {
                self.scene.clone()
            } else {
                std::mem::take(&mut self.scene)
            },
            scripts: std::mem::replace(&mut self.scripts, spare),
            physics: std::mem::replace(&mut self.physics, Physics::new()),
            input: self.input.clone(),
            accum: self.accum,
            stats: Stats::default(),
        };
        if !debugging {
            sim.tick(dt);
            return self.finish(sim);
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            debug::allow_stops();
            sim.tick(dt);
            let _ = tx.send(sim);
        });
        self.frozen = Some(rx);
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(200) {
            match self
                .frozen
                .as_ref()
                .unwrap()
                .recv_timeout(Duration::from_millis(1))
            {
                Ok(sim) => {
                    self.frozen = None;
                    return self.finish(sim);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if self.dbg.lock().stopped.is_some() {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        self.poll_frozen();
    }

    /// Take back what a frame borrowed.
    fn finish(&mut self, sim: Sim) {
        self.scene = sim.scene;
        self.spare = Some(std::mem::replace(&mut self.scripts, sim.scripts));
        if let Some(s) = &mut self.spare {
            s.log.clear()
        }
        self.physics = sim.physics;
        self.accum = sim.accum;
        self.stats = sim.stats;
        if std::mem::take(&mut self.scripts.pause) {
            self.mode = Mode::Pause
        }
        if self.selected.is_some_and(|s| self.scene.get(s).is_none()) {
            self.selected = None
        }
    }

    /// Check on a frame that is paused part-way through.
    fn poll_frozen(&mut self) {
        let Some(rx) = &self.frozen else { return };
        match rx.try_recv() {
            Ok(sim) => {
                self.frozen = None;
                self.finish(sim)
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.frozen = None;
                self.say(Level::Error, "The game crashed, so it was stopped".into());
                self.dbg.fresh();
                self.scripts = ScriptHost::with_debugger(self.dbg.clone());
                self.stop();
            }
        }
        let now = self.dbg.lock().stopped.clone();
        let same = match (&now, &self.shown_stop) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.shown_stop = now.clone();
        self.eval_result = None;
        if let Some(st) = now {
            self.scene = st.scene.clone();
            // VS Code shows the line itself. On our own, go there.
            if let (false, Some(f)) = (self.dbg.attached(), st.frames.first()) {
                let loc = Loc {
                    path: f.path.clone(),
                    line: f.line,
                };
                self.open_at(&loc);
                self.focus_tab = Some(Tab::Debug);
            }
        }
    }

    /// The game is ending while a script is paused: let go of it.
    fn abandon(&mut self) {
        if let Some(rx) = self.frozen.take() {
            self.dbg.abort();
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(sim) => self.finish(sim),
                Err(_) => self.scripts = ScriptHost::with_debugger(self.dbg.clone()),
            }
        }
        self.shown_stop = None;
        self.dbg.fresh();
    }

    fn read_input(&mut self, ctx: &egui::Context, dt: f32) {
        let focus = self.game_focus && !ctx.wants_keyboard_input();
        // Escape always gives the pointer back.
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.game_focus = false
        }
        let locked = self.scripts.locked && self.game_focus;
        self.input = game::read_input(
            ctx,
            std::mem::take(&mut self.input),
            self.game_rect,
            focus,
            locked,
            dt,
        );
    }

    // ---- Undo ----
    fn track(&mut self, ctx: &egui::Context) {
        if self.mode != Mode::Edit
            || ctx.input(|i| i.pointer.any_down())
            || ctx.wants_keyboard_input()
        {
            return;
        }
        if self.scene != self.last {
            self.undo
                .push_back(std::mem::replace(&mut self.last, self.scene.clone()));
            if self.undo.len() > 200 {
                self.undo.pop_front();
            }
            self.redo.clear();
        }
    }

    fn do_undo(&mut self) {
        if self.mode != Mode::Edit {
            return;
        }
        if self.scene != self.last {
            self.undo
                .push_back(std::mem::replace(&mut self.last, self.scene.clone()));
            self.redo.clear()
        }
        if let Some(s) = self.undo.pop_back() {
            self.redo.push(std::mem::replace(&mut self.scene, s));
            self.last = self.scene.clone();
        }
    }

    fn do_redo(&mut self) {
        if self.mode != Mode::Edit {
            return;
        }
        if let Some(s) = self.redo.pop() {
            self.undo.push_back(std::mem::replace(&mut self.scene, s));
            self.last = self.scene.clone();
        }
    }

    fn duplicate(&mut self) {
        if let Some(n) = self.selected.and_then(|i| self.scene.duplicate(i)) {
            self.select(Some(n))
        }
    }

    fn delete(&mut self) {
        if let Some(i) = self.selected.take() {
            self.scene.delete(i)
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let hit = |m, k| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
        let cmd = Modifiers::COMMAND;
        if hit(cmd, Key::P) {
            if self.mode == Mode::Edit {
                self.play()
            } else {
                self.stop()
            }
        }
        if hit(cmd, Key::S) {
            if self.script.as_ref().is_some_and(|s| s.text != s.saved) {
                self.save_script()
            }
            if self.mode == Mode::Edit && (self.dirty() || self.path.is_none()) {
                self.save();
            }
        }
        if hit(cmd, Key::B) && self.ask.is_none() {
            self.open_build()
        }
        if self.shown_stop.is_some() {
            if hit(Modifiers::SHIFT, Key::F11) {
                self.dbg.go(Step::Out)
            }
            for (k, st) in [
                (Key::F5, Step::Run),
                (Key::F10, Step::Over),
                (Key::F11, Step::Into),
            ] {
                if hit(Modifiers::NONE, k) {
                    self.dbg.go(st)
                }
            }
        }
        if ctx.wants_keyboard_input() || self.ask.is_some() {
            return;
        }
        if hit(cmd | Modifiers::SHIFT, Key::Z) || hit(cmd, Key::Y) {
            self.do_redo()
        }
        if hit(cmd, Key::Z) {
            self.do_undo()
        }
        if hit(cmd, Key::D) {
            self.duplicate()
        }

        // While playing, plain keys belong to the game.
        if self.mode == Mode::Play && self.game_focus {
            return;
        }
        if hit(Modifiers::NONE, Key::Delete) {
            self.delete()
        }
        if hit(Modifiers::NONE, Key::F2) {
            if let Some(o) = self.selected.and_then(|i| self.scene.get(i)) {
                self.rename = Some((o.id, o.name.clone(), true))
            }
        }
        if ctx.input(|i| i.pointer.secondary_down()) {
            return;
        } // flying with WASD
        if hit(Modifiers::NONE, Key::F) {
            if let Some(i) = self.selected {
                self.cam.frame(&self.scene, i)
            }
        }
        for (k, t) in [
            (Key::Q, Tool::Hand),
            (Key::W, Tool::Move),
            (Key::E, Tool::Rotate),
            (Key::R, Tool::Scale),
        ] {
            if hit(Modifiers::NONE, k) {
                self.tool = t
            }
        }
    }

    // ---- Menus ----
    fn create_menu(&mut self, ui: &mut Ui, parent: Option<Id>) {
        ui.set_min_width(150.0);
        let mut new = None;
        if ui.button("Create Empty").clicked() {
            new = Some(self.scene.create("GameObject", vec![]))
        }
        ui.menu_button("3D Object", |ui| {
            for k in MeshKind::PRIMITIVES {
                if ui.button(k.name()).clicked() {
                    new = Some(self.scene.create_primitive(k))
                }
            }
        });
        ui.menu_button("Light", |ui| {
            for k in [LightKind::Directional, LightKind::Point, LightKind::Spot] {
                let n = format!("{k:?} Light");
                if ui.button(&n).clicked() {
                    let id = self.scene.create(&n, vec![Kind::light(k)]);
                    let t = &mut self.scene.get_mut(id).unwrap().transform;
                    t.position.y = 3.0;
                    if k != LightKind::Point {
                        t.euler = if k == LightKind::Spot {
                            glam::vec3(90.0, 0.0, 0.0)
                        } else {
                            glam::vec3(50.0, -30.0, 0.0)
                        }
                    }
                    new = Some(id);
                }
            }
        });
        if ui.button("Camera").clicked() {
            new = Some(self.scene.create("Camera", vec![Kind::camera()]))
        }
        if ui.button("Audio Source").clicked() {
            new = Some(self.scene.create("Audio Source", vec![Kind::audio()]))
        }
        if ui.button("Particle System").clicked() {
            new = Some(
                self.scene
                    .create("Particle System", vec![Kind::particles()]),
            )
        }
        let mut ui_new = None;
        ui.menu_button("UI", |ui| {
            for what in [
                "Canvas",
                "Panel",
                "Image",
                "Text",
                "Button",
                "Slider",
                "Toggle",
                "Input Field",
            ] {
                if ui.button(what).clicked() {
                    ui_new = Some(what)
                }
            }
        });
        if let Some(what) = ui_new {
            ui.close_menu();
            let id = self.create_ui(what, parent);
            self.select(Some(id));
            self.focus_tab = Some(Tab::Game);
            return;
        }
        if let Some(id) = new {
            ui.close_menu();
            // So it doesn't clash with its own name.
            let o = self.scene.objects.remove(&id).unwrap();
            let name = self.scene.unique_name(&o.name);
            self.scene.objects.insert(id, GameObject { name, ..o });
            match parent {
                // Children start at their parent's position, like in Unity.
                Some(p) => {
                    let t = self.scene.get(id).unwrap().transform;
                    self.scene.set_parent(id, Some(p));
                    self.scene.get_mut(id).unwrap().transform = t;
                    self.closed.remove(&p);
                }
                None if self.scene.get(id).unwrap().light().is_none() => {
                    let p = self.cam.pivot;
                    self.scene.get_mut(id).unwrap().transform.position = p
                }
                None => {}
            }
            self.select(Some(id));
        }
    }

    fn menu_bar(&mut self, ui: &mut Ui, dock: &mut DockState<Tab>) {
        egui::menu::bar(ui, |ui| {
            ui.menu_button("File", |ui| {
                ui.set_min_width(150.0);
                if ui.button("New Scene").clicked() {
                    self.guarded(Ask::NewScene);
                    ui.close_menu()
                }
                ui.menu_button("Open Scene", |ui| {
                    for p in self.scene_files.clone() {
                        if ui.button(file_stem(&p)).clicked() {
                            self.guarded(Ask::Open(p));
                            ui.close_menu()
                        }
                    }
                });
                if ui
                    .add(egui::Button::new("Save").shortcut_text("Ctrl+S"))
                    .clicked()
                {
                    self.save();
                    ui.close_menu()
                }
                if ui.button("Save As…").clicked() {
                    self.ask_save_as();
                    ui.close_menu()
                }
                ui.separator();
                if ui
                    .add(egui::Button::new("Build Settings…").shortcut_text("Ctrl+B"))
                    .clicked()
                {
                    self.open_build();
                    ui.close_menu()
                }
                ui.separator();
                if ui.button("Close Project").clicked() {
                    self.guarded(Ask::CloseProject);
                    ui.close_menu()
                }
                if ui.button("Exit").clicked() {
                    self.guarded(Ask::Quit);
                    ui.close_menu()
                }
            });
            ui.menu_button("Edit", |ui| {
                ui.set_min_width(150.0);
                let edit = self.mode == Mode::Edit;
                let sel = self.selected.is_some();
                let item = |ui: &mut Ui, on, n: &str, k: &str| {
                    let c = ui
                        .add_enabled(on, egui::Button::new(n).shortcut_text(k))
                        .clicked();
                    if c {
                        ui.close_menu()
                    }
                    c
                };
                if item(ui, edit && !self.undo.is_empty(), "Undo", "Ctrl+Z") {
                    self.do_undo()
                }
                if item(ui, edit && !self.redo.is_empty(), "Redo", "Ctrl+Y") {
                    self.do_redo()
                }
                ui.separator();
                if item(ui, sel, "Duplicate", "Ctrl+D") {
                    self.duplicate()
                }
                if item(ui, sel, "Delete", "Del") {
                    self.delete()
                }
            });
            ui.menu_button("Assets", |ui| {
                if ui.button("Create Script…").clicked() {
                    self.ask_new_script(None);
                    ui.close_menu()
                }
                if ui.button("Refresh").clicked() {
                    self.scan();
                    self.renderer.forget_assets();
                    ui.close_menu()
                }
                if ui.button("Open Project in VS Code").clicked() {
                    self.open_in_vscode(project::FILE, 1);
                    ui.close_menu()
                }
            });
            ui.menu_button("GameObject", |ui| self.create_menu(ui, None));
            ui.menu_button("Component", |ui| match self.selected {
                Some(id) => inspector::add_menu(self, id, ui),
                None => {
                    ui.label("Select an object first");
                }
            });
            ui.menu_button("Window", |ui| {
                for t in Tab::ALL {
                    if ui.button(format!("{t:?}")).clicked() {
                        self.focus_tab = Some(t);
                        ui.close_menu()
                    }
                }
                ui.separator();
                if ui.button("Reset Layout").clicked() {
                    *dock = layout();
                    ui.close_menu()
                }
            });
            ui.menu_button("Help", |ui| {
                if ui.button("Documentation").clicked() {
                    self.open_docs(ui.ctx());
                    ui.close_menu()
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let n = self.path.as_deref().map_or("Untitled".into(), file_stem);
                ui.label(
                    RichText::new(format!(
                        "{} / {n}{}",
                        self.project.name,
                        if self.dirty() { " *" } else { "" }
                    ))
                    .color(theme::DIM),
                );
            });
        });
    }

    fn play_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add_space((ui.available_width() - 248.0).max(0.0) / 2.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            let b = |ui: &mut Ui, t: &str, on: bool, tip: &str| {
                let (fg, bg) = if on {
                    (Color32::BLACK, theme::BRIGHT)
                } else {
                    (theme::BRIGHT, theme::BUTTON)
                };
                ui.add_sized(
                    [80.0, 23.0],
                    egui::Button::new(RichText::new(t).color(fg)).fill(bg),
                )
                .on_hover_text(tip)
                .clicked()
            };
            let playing = self.mode != Mode::Edit;
            if b(
                ui,
                if playing { "■ Stop" } else { "▶ Play" },
                playing,
                "Play / Stop (Ctrl+P)",
            ) {
                if playing {
                    self.stop()
                } else {
                    self.play()
                }
            }
            let frozen = self.shown_stop.is_some();
            if b(ui, "Pause", self.mode == Mode::Pause || frozen, "Pause") {
                if frozen {
                    self.dbg.go(Step::Run)
                } else {
                    self.mode = match self.mode {
                        Mode::Play => Mode::Pause,
                        Mode::Pause => Mode::Play,
                        m => m,
                    }
                }
            }
            if b(ui, "Step", false, "Step one frame") && playing && !frozen {
                self.mode = Mode::Pause;
                self.step = true
            }
        });
    }

    // ---- Hierarchy ----
    fn hierarchy(&mut self, ui: &mut Ui) {
        egui::Frame::new()
            .fill(theme::HEADER)
            .inner_margin(egui::Margin::symmetric(6, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.menu_button("+", |ui| self.create_menu(ui, None));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text("Search")
                            .desired_width(f32::INFINITY),
                    );
                })
            });
        let full = ui.available_rect_before_wrap();
        // Empty space: click to deselect, right-click to create, drop to un-parent.
        let bg = ui.interact(full, ui.id().with("bg"), Sense::click());
        if bg.clicked() {
            self.selected = None
        }
        bg.context_menu(|ui| self.create_menu(ui, None));
        let mut dropped = false;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let name = self.path.as_deref().map_or("Untitled".into(), file_stem);
                let (r, _) =
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), Sense::hover());
                ui.painter().rect_filled(r, 0.0, theme::HEADER);
                ui.painter().text(
                    r.left_center() + egui::vec2(8.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    format!("{name}{}", if self.dirty() { "*" } else { "" }),
                    egui::FontId::proportional(12.5),
                    theme::BRIGHT,
                );
                if self.search.is_empty() {
                    let ids = self.scene.roots.clone();
                    for (i, id) in ids.iter().enumerate() {
                        self.row(ui, *id, &mut vec![i + 1 < ids.len()], &mut dropped)
                    }
                } else {
                    let q = self.search.to_lowercase();
                    let ids: Vec<Id> = self
                        .scene
                        .objects
                        .values()
                        .filter(|o| o.name.to_lowercase().contains(&q))
                        .map(|o| o.id)
                        .collect();
                    for id in ids {
                        self.row(ui, id, &mut vec![], &mut dropped)
                    }
                }
            });
        if !dropped {
            if let Some(d) = bg.dnd_release_payload::<Drag>() {
                if let Drag::Object(i) = &*d {
                    self.scene.set_parent(*i, None)
                }
            }
        }
    }

    /// `more` says, for each level above, whether another branch follows below.
    fn row(&mut self, ui: &mut Ui, id: Id, more: &mut Vec<bool>, dropped: &mut bool) {
        let Some(o) = self.scene.get(id) else { return };
        let (name, kids) = (o.name.clone(), o.children.clone());
        let kind = if o.light().is_some() {
            1
        } else if o.camera().is_some() {
            2
        } else if o.canvas().is_some() || o.rect().is_some() {
            3
        } else {
            0
        };
        let active = self.scene.is_active(id);
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 19.0), Sense::hover());
        let resp = ui.interact(rect, egui::Id::new(("row", id)), Sense::click_and_drag());
        let p = ui.painter();
        if self.selected == Some(id) {
            p.rect_filled(rect, 0.0, theme::SELECT);
        } else if resp.hovered() {
            p.rect_filled(rect, 0.0, theme::HOVER);
        }
        let x = rect.left() + 8.0 + more.len() as f32 * 16.0;
        let mid = rect.center().y;
        // Branches, like the `tree` command draws.
        let ink = Stroke::new(1.0_f32, theme::LINE);
        for (i, go_on) in more.iter().enumerate() {
            let (bx, last) = (rect.left() + 12.0 + i as f32 * 16.0, i + 1 == more.len());
            if last {
                p.hline(bx..=bx + 9.0, mid, ink);
            }
            if last || *go_on {
                p.vline(
                    bx,
                    rect.top()..=if *go_on { rect.bottom() } else { mid },
                    ink,
                );
            }
        }
        let open = !self.closed.contains(&id);
        let selected = self.selected == Some(id);
        let col = if selected {
            Color32::WHITE
        } else if active {
            theme::TEXT
        } else {
            theme::DIM
        };
        let font = egui::FontId::monospace(12.0);
        let fold = !kids.is_empty() && self.search.is_empty();
        if fold {
            let r = Rect::from_min_size(pos2(x, rect.top()), egui::vec2(24.0, rect.height()));
            p.text(
                r.left_center(),
                egui::Align2::LEFT_CENTER,
                if open { "[-]" } else { "[+]" },
                font.clone(),
                theme::YELLOW,
            );
            let a = ui.interact(r, egui::Id::new(("fold", id)), Sense::click());
            if a.clicked() {
                if open {
                    self.closed.insert(id);
                } else {
                    self.closed.remove(&id);
                }
            }
        }
        let x = if fold { x + 26.0 } else { x };
        let (mark, mark_col) = [
            ("#", theme::BRIGHT),
            ("*", theme::YELLOW),
            ("@", theme::CYAN),
            ("▭", theme::CYAN),
        ][kind];
        p.text(
            pos2(x + 4.0, mid),
            egui::Align2::CENTER_CENTER,
            mark,
            font.clone(),
            if active { mark_col } else { theme::DIM },
        );
        let text = Rect::from_min_max(pos2(x + 14.0, rect.top()), rect.right_bottom());
        if let Some((rid, buf, fresh)) = self.rename.as_mut().filter(|r| r.0 == id) {
            let e = ui.put(text, egui::TextEdit::singleline(buf));
            if std::mem::take(fresh) {
                e.request_focus()
            }
            if e.lost_focus() {
                let (rid, buf) = (*rid, buf.clone());
                self.rename = None;
                if !buf.trim().is_empty() && !ui.input(|i| i.key_pressed(Key::Escape)) {
                    if let Some(o) = self.scene.get_mut(rid) {
                        o.name = buf
                    }
                }
            }
        } else {
            p.with_clip_rect(text.intersect(ui.clip_rect())).text(
                text.left_center(),
                egui::Align2::LEFT_CENTER,
                &name,
                font,
                col,
            );
        }
        if resp.clicked() {
            self.select(Some(id))
        }
        if resp.double_clicked() {
            self.cam.frame(&self.scene, id)
        }
        resp.dnd_set_drag_payload(Drag::Object(id));
        if resp.dnd_hover_payload::<Drag>().is_some() {
            ui.painter().rect_stroke(
                rect,
                2.0,
                Stroke::new(1.5_f32, theme::BRIGHT),
                egui::StrokeKind::Inside,
            );
        }
        if let Some(d) = resp.dnd_release_payload::<Drag>() {
            *dropped = true;
            match &*d {
                Drag::Object(i) if *i != id => {
                    self.scene.set_parent(*i, Some(id));
                    self.closed.remove(&id);
                }
                Drag::Asset(p) => self.drop_asset(p, Some(id)),
                _ => {}
            }
        }
        resp.context_menu(|ui| {
            ui.set_min_width(150.0);
            if ui.button("Rename").clicked() {
                self.rename = Some((id, name.clone(), true));
                ui.close_menu()
            }
            if ui.button("Duplicate").clicked() {
                self.selected = Some(id);
                self.duplicate();
                ui.close_menu()
            }
            if ui.button("Delete").clicked() {
                self.selected = Some(id);
                self.delete();
                ui.close_menu()
            }
            if ui.button("Make Prefab…").clicked() {
                self.ask_error.clear();
                self.ask = Some(Ask::MakePrefab {
                    name: name.clone(),
                    id,
                });
                ui.close_menu()
            }
            ui.separator();
            self.create_menu(ui, Some(id));
        });
        if open && self.search.is_empty() {
            let n = kids.len();
            for (i, k) in kids.into_iter().enumerate() {
                more.push(i + 1 < n);
                self.row(ui, k, more, dropped);
                more.pop();
            }
        }
    }

    // ---- Game ----
    /// A new UI element, like Unity's GameObject > UI menu. It goes under the Canvas that the parent or the
    /// selection is on; without one a Canvas is made first.
    fn create_ui(&mut self, what: &str, parent: Option<Id>) -> Id {
        let named = |s: &mut Scene, n: &str, kinds: Vec<Kind>| {
            let n = s.unique_name(n);
            s.create(&n, kinds)
        };
        if what == "Canvas" {
            return named(&mut self.scene, "Canvas", vec![Kind::canvas()]);
        }
        let near = parent
            .or(self.selected)
            .filter(|p| self.scene.canvas_of(*p).is_some());
        let under = match near.or_else(|| {
            self.scene
                .objects
                .values()
                .find(|o| o.canvas().is_some())
                .map(|o| o.id)
        }) {
            Some(p) => p,
            None => named(&mut self.scene, "Canvas", vec![Kind::canvas()]),
        };
        let id = match what {
            "Panel" => {
                let id = named(
                    &mut self.scene,
                    "Panel",
                    vec![Kind::rect_stretched(), Kind::image()],
                );
                if let Some(i) = self.scene.get_mut(id).and_then(|o| o.image_mut()) {
                    i.alpha = 0.39
                }
                id
            }
            "Image" => named(
                &mut self.scene,
                "Image",
                vec![Kind::rect(100.0, 100.0), Kind::image()],
            ),
            "Text" => named(
                &mut self.scene,
                "Text",
                vec![Kind::rect(160.0, 30.0), Kind::text("New Text")],
            ),
            "Slider" => named(
                &mut self.scene,
                "Slider",
                vec![Kind::rect(160.0, 20.0), Kind::slider()],
            ),
            "Toggle" => {
                let id = named(
                    &mut self.scene,
                    "Toggle",
                    vec![Kind::rect(160.0, 20.0), Kind::toggle()],
                );
                // The label fills the rest of the row, right of the box.
                let mut label = Kind::text("Toggle");
                if let Kind::Text(t) = &mut label {
                    t.align = TextAlign::Left
                }
                let text = named(
                    &mut self.scene,
                    "Label",
                    vec![Kind::rect_stretched(), label],
                );
                if let Some(r) = self.scene.get_mut(text).and_then(|o| o.rect_mut()) {
                    r.size.x = -26.0;
                    r.position.x = 13.0
                }
                self.scene.set_parent(text, Some(id));
                id
            }
            "Input Field" => named(
                &mut self.scene,
                "InputField",
                vec![Kind::rect(160.0, 30.0), Kind::image(), Kind::input_field()],
            ),
            _ => {
                let id = named(
                    &mut self.scene,
                    "Button",
                    vec![Kind::rect(160.0, 30.0), Kind::image(), Kind::button()],
                );
                let label = named(
                    &mut self.scene,
                    "Text",
                    vec![Kind::rect_stretched(), Kind::text("Button")],
                );
                self.scene.set_parent(label, Some(id));
                id
            }
        };
        self.scene.set_parent(id, Some(under));
        self.closed.remove(&under);
        id
    }
    /// In edit mode the Game view edits the UI: click to pick an element, drag it to move it, drag a corner to resize.
    fn edit_ui(&mut self, ui: &mut Ui, rect: Rect, r: &egui::Response) {
        let placed = canvas::layout(&self.scene, glam::vec2(rect.width(), rect.height()));
        if placed.is_empty() {
            return;
        }
        let to_screen = |v: glam::Vec4| {
            Rect::from_min_size(rect.min + egui::vec2(v.x, v.y), egui::vec2(v.z, v.w))
        };
        let local = |p: egui::Pos2| glam::vec2(p.x - rect.left(), p.y - rect.top());
        // Anything can be picked, not just what catches clicks in the game, except the Canvas itself.
        let pick = |at: egui::Pos2| {
            placed
                .iter()
                .rev()
                .find(|p| !p.canvas && canvas::contains(p.rect, local(at)))
                .map(|p| p.id)
        };
        let hover = r.hover_pos().and_then(pick);
        if let Some(h) = hover
            .filter(|h| Some(*h) != self.selected)
            .and_then(|h| placed.iter().find(|p| p.id == h))
        {
            ui.painter().rect_stroke(
                to_screen(h.rect),
                0.0,
                Stroke::new(1.0_f32, theme::BRIGHT.gamma_multiply(0.5)),
                egui::StrokeKind::Inside,
            );
        }
        if r.clicked() {
            if let Some(h) = hover {
                self.select(Some(h))
            }
        }
        if r.drag_started() {
            self.ui_drag = r.interact_pointer_pos().and_then(pick);
            if let Some(h) = self.ui_drag {
                if self.selected != Some(h) {
                    self.select(Some(h))
                }
            }
        }
        if !r.dragged() {
            self.ui_drag = None
        }
        let Some(sel) = self
            .selected
            .and_then(|i| placed.iter().find(|p| p.id == i && !p.canvas))
            .cloned()
        else {
            return;
        };
        // Screen drags become UI units, with y going up.
        let units = |d: egui::Vec2| glam::vec2(d.x, -d.y) / sel.scale;
        if self.ui_drag == Some(sel.id) && r.dragged() {
            let d = units(r.drag_delta());
            if let Some(t) = self.scene.get_mut(sel.id).and_then(|o| o.rect_mut()) {
                t.position += d
            }
        }
        let box_ = to_screen(sel.rect);
        let p = ui.painter();
        p.rect_stroke(
            box_,
            0.0,
            Stroke::new(1.5_f32, theme::BRIGHT),
            egui::StrokeKind::Middle,
        );
        // The anchors, as small triangles on the parent's rect.
        if let Some(t) = self.scene.get(sel.id).and_then(|o| o.rect()) {
            let par = to_screen(sel.parent);
            for (ax, ay) in [
                (t.anchor_min.x, t.anchor_min.y),
                (t.anchor_max.x, t.anchor_min.y),
                (t.anchor_min.x, t.anchor_max.y),
                (t.anchor_max.x, t.anchor_max.y),
            ] {
                let at = pos2(
                    par.left() + par.width() * ax,
                    par.bottom() - par.height() * ay,
                );
                p.add(egui::Shape::convex_polygon(
                    vec![
                        at,
                        at + egui::vec2(-4.0, if ay > 0.5 { -7.0 } else { 7.0 }),
                        at + egui::vec2(4.0, if ay > 0.5 { -7.0 } else { 7.0 }),
                    ],
                    theme::CYAN,
                    Stroke::NONE,
                ));
            }
        }
        for (sx, sy, corner) in [
            (-1.0, 1.0, box_.left_top()),
            (1.0, 1.0, box_.right_top()),
            (-1.0, -1.0, box_.left_bottom()),
            (1.0, -1.0, box_.right_bottom()),
        ] {
            let h = Rect::from_center_size(corner, egui::vec2(8.0, 8.0));
            let resp = ui.interact(
                h,
                egui::Id::new(("ui handle", sx as i32, sy as i32)),
                Sense::drag(),
            );
            let hot = resp.hovered() || resp.dragged();
            ui.painter()
                .rect_filled(h, 1.0, if hot { theme::BRIGHT } else { Color32::WHITE });
            ui.painter().rect_stroke(
                h,
                1.0,
                Stroke::new(1.0_f32, theme::SELECT),
                egui::StrokeKind::Inside,
            );
            if hot {
                ui.ctx().set_cursor_icon(if sx * sy > 0.0 {
                    egui::CursorIcon::ResizeNeSw
                } else {
                    egui::CursorIcon::ResizeNwSe
                })
            }
            if resp.dragged() {
                let d = units(resp.drag_delta());
                if let Some(t) = self.scene.get_mut(sel.id).and_then(|o| o.rect_mut()) {
                    canvas::resize(t, sx, sy, d)
                }
            }
        }
        if hover == Some(sel.id) && !r.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Move)
        }
    }
    fn game(&mut self, ui: &mut Ui) {
        egui::Frame::new()
            .fill(theme::HEADER)
            .inner_margin(egui::Margin::symmetric(6, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.toggle_value(&mut self.show_icons, "Gizmos")
                        .on_hover_text("Show lines drawn with Debug.DrawLine and friends");
                    ui.toggle_value(&mut self.show_colliders, "Colliders");
                    ui.toggle_value(&mut self.show_stats, "Stats");
                    ui.separator();
                    ui.label("Speed");
                    ui.add(egui::Slider::new(&mut self.time_scale, 0.0..=2.0).max_decimals(2));
                    if self.time_scale != 1.0 && ui.button("Reset").clicked() {
                        self.time_scale = 1.0
                    }
                })
            });
        let rect = ui.available_rect_before_wrap();
        if rect.width() < 4.0 || rect.height() < 4.0 {
            return;
        }
        self.game_rect = rect;
        let r = ui.allocate_rect(rect, Sense::click_and_drag());
        if r.clicked() || r.drag_started() {
            ui.memory_mut(|m| m.stop_text_input())
        }
        if self.game_focus && self.scripts.locked {
            ui.ctx().set_cursor_icon(egui::CursorIcon::None)
        }
        let view = self
            .scene
            .main_camera()
            .and_then(|c| View::from_camera(&self.scene, c));
        let Some(view) = view else {
            ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "No camera in this scene",
                egui::FontId::proportional(18.0),
                Color32::WHITE,
            );
            return;
        };
        let ppp = ui.ctx().pixels_per_point();
        let tex = self.renderer.render(
            &mut self.game_target,
            [(rect.width() * ppp) as u32, (rect.height() * ppp) as u32],
            &self.scene,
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
        ui.set_clip_rect(rect);
        viewport::debug_shapes(self, ui, &viewport::Proj::new(&view, rect));
        let gui: &[_] = if self.mode != Mode::Edit {
            &self.scripts.draws
        } else {
            &[]
        };
        let renderer = &mut self.renderer;
        game::draw_ui(ui, rect, &self.scene, gui, |p| renderer.picture(p));
        if self.mode == Mode::Edit {
            self.edit_ui(ui, rect, &r)
        }
        if self.show_stats {
            let dt = ui.input(|i| i.stable_dt).max(1e-4);
            let bodies = self
                .scene
                .objects
                .values()
                .filter(|o| o.rigidbody().is_some())
                .count();
            let (fps, ms) = (1.0 / dt, dt * 1000.0);
            let (scripts, physics) = (self.stats.scripts, self.stats.physics);
            let (objects, running) = (self.scene.objects.len(), self.scripts.running());
            let text = format!(
                "{fps:.0} FPS  ({ms:.1} ms)\nScripts  {scripts:.2} ms\nPhysics  {physics:.2} ms\n\
                 Objects  {objects}\nRigidbodies  {bodies}\nRunning scripts  {running}"
            );
            let g = ui
                .painter()
                .layout_no_wrap(text, egui::FontId::monospace(12.0), theme::BRIGHT);
            let at = rect.right_top() + egui::vec2(-g.size().x - 14.0, 10.0);
            ui.painter().rect_filled(
                Rect::from_min_size(at, g.size()).expand(6.0),
                0.0,
                Color32::from_black_alpha(200),
            );
            ui.painter().galley(at, g, Color32::WHITE);
        }
        if let Some(st) = &self.shown_stop {
            let f = st.frames.first();
            let text = format!(
                "Paused in {}",
                f.map_or("a script".into(), |f| format!(
                    "{}, line {}",
                    file_stem(&f.path),
                    f.line
                ))
            );
            let r = Rect::from_center_size(
                rect.center_top() + egui::vec2(0.0, 22.0),
                egui::vec2(260.0, 26.0),
            );
            ui.painter()
                .rect_filled(r, 0.0, Color32::from_black_alpha(220));
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(13.0),
                theme::YELLOW,
            );
        }
    }

    // ---- Project ----
    fn project(&mut self, ui: &mut Ui) {
        const FOLDERS: [&str; 6] = [
            "Scenes", "Scripts", "Prefabs", "Models", "Textures", "Audio",
        ];
        /// What to do with the files in each of the folders above.
        const HINTS: [&str; 6] = [
            "Double-click a scene to open it",
            "Drag a script onto an object to attach it. Double-click to edit.",
            "Right-click an object > Make Prefab. Drag it here into the scene, or use Instantiate.",
            "Put .obj files in assets/Models, then drag them into the scene",
            "Put .png or .jpg files in assets/Textures, then drag them onto objects",
            "Put .wav, .ogg or .mp3 files in assets/Audio, then drag them onto objects",
        ];
        egui::Frame::new()
            .fill(theme::HEADER)
            .inner_margin(egui::Margin::symmetric(6, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.menu_button("+", |ui| {
                        if ui.button("Script…").clicked() {
                            self.ask_new_script(None);
                            ui.close_menu()
                        }
                    });
                    ui.label(
                        RichText::new(format!("assets/{}", FOLDERS[self.folder]))
                            .color(theme::BRIGHT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(HINTS[self.folder]).small().color(theme::DIM));
                    });
                })
            });
        egui::SidePanel::left("folders")
            .resizable(false)
            .exact_width(120.0)
            .show_inside(ui, |ui| {
                ui.add_space(4.0);
                for (i, f) in FOLDERS.iter().enumerate() {
                    ui.selectable_value(&mut self.folder, i, format!("{f}/"));
                }
            });
        let files = [
            &self.scene_files,
            &self.script_files,
            &self.prefab_files,
            &self.models,
            &self.textures,
            &self.sounds,
        ][self.folder]
            .clone();
        let col = [
            theme::TEXT,
            theme::BRIGHT,
            theme::YELLOW,
            theme::CYAN,
            theme::CYAN,
            theme::CYAN,
        ][self.folder];
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    for p in files {
                        let (r, resp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 19.0),
                            Sense::click_and_drag(),
                        );
                        if resp.hovered() {
                            ui.painter().rect_filled(r, 0.0, theme::HOVER);
                        }
                        let size = std::fs::metadata(&p).map_or(0, |m| m.len());
                        let font = egui::FontId::monospace(12.0);
                        let w = ui
                            .painter()
                            .text(
                                r.left_center() + egui::vec2(8.0, 0.0),
                                egui::Align2::LEFT_CENTER,
                                format!("{size:>8} B  "),
                                font.clone(),
                                theme::DIM,
                            )
                            .width();
                        let name = p.rsplit('/').next().unwrap_or(&p).to_string();
                        ui.painter()
                            .with_clip_rect(r.intersect(ui.clip_rect()))
                            .text(
                                r.left_center() + egui::vec2(8.0 + w, 0.0),
                                egui::Align2::LEFT_CENTER,
                                name,
                                font,
                                col,
                            );
                        resp.dnd_set_drag_payload(Drag::Asset(p.clone()));
                        if resp.double_clicked() {
                            match self.folder {
                                0 => self.guarded(Ask::Open(p.clone())),
                                1 => self.open_script(&p),
                                _ => {
                                    let t = if self.folder > 3 { self.selected } else { None };
                                    self.drop_asset(&p, t)
                                }
                            }
                        }
                        if self.folder == 1 {
                            resp.context_menu(|ui| {
                                if ui.button("Edit").clicked() {
                                    self.open_script(&p);
                                    ui.close_menu()
                                }
                                if ui.button("Open in VS Code").clicked() {
                                    self.open_in_vscode(&p, 1);
                                    ui.close_menu()
                                }
                                if let Some(id) = self.selected {
                                    if ui.button("Attach to selected object").clicked() {
                                        self.drop_asset(&p, Some(id));
                                        ui.close_menu()
                                    }
                                }
                            });
                        }
                    }
                });
            });
    }

    fn console(&mut self, ui: &mut Ui) {
        egui::Frame::new()
            .fill(theme::HEADER)
            .inner_margin(egui::Margin::symmetric(6, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Clear").clicked() {
                        self.log.clear()
                    }
                    ui.toggle_value(&mut self.error_pause, "Error Pause")
                        .on_hover_text("Pause the game when an error appears");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        for (i, (l, n)) in [
                            (Level::Error, "Errors"),
                            (Level::Warn, "Warnings"),
                            (Level::Info, "Messages"),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            let c: usize = self
                                .log
                                .iter()
                                .filter(|x| x.level == l)
                                .map(|x| x.count)
                                .sum();
                            ui.toggle_value(&mut self.show_level[i], format!("{n} {c}"));
                        }
                    });
                })
            });
        let mut open = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for l in &self.log {
                    let (i, icon, col) = match l.level {
                        Level::Error => (0, "[error]", theme::RED),
                        Level::Warn => (1, "[warn] ", theme::YELLOW),
                        Level::Info => (2, "[info] ", theme::DIM),
                    };
                    if !self.show_level[i] {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.colored_label(col, icon);
                        ui.label(&l.text);
                        if let Some(loc) = &l.loc {
                            let name = format!("{}:{}", file_stem(&loc.path), loc.line);
                            let r = ui
                                .link(RichText::new(name).color(theme::CYAN))
                                .on_hover_text("Click: open here. Right-click: open in VS Code");
                            if r.clicked() {
                                open = Some((loc.clone(), false))
                            }
                            if r.secondary_clicked() {
                                open = Some((loc.clone(), true))
                            }
                        }
                        if l.count > 1 {
                            ui.label(RichText::new(format!("×{}", l.count)).color(theme::DIM));
                        }
                    });
                }
            });
        match open {
            Some((l, true)) => self.open_in_vscode(&l.path, l.line),
            Some((l, false)) => self.open_at(&l),
            None => {}
        }
    }

    // ---- Debug ----
    fn debug_tab(&mut self, ui: &mut Ui) {
        let stop = self.shown_stop.clone();
        egui::Frame::new()
            .fill(theme::HEADER)
            .inner_margin(egui::Margin::symmetric(6, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (n, tip, st) in [
                        ("Continue", "F5", Step::Run),
                        ("Step Over", "F10", Step::Over),
                        ("Step Into", "F11", Step::Into),
                        ("Step Out", "Shift+F11", Step::Out),
                    ] {
                        if ui
                            .add_enabled(stop.is_some(), egui::Button::new(n))
                            .on_hover_text(tip)
                            .clicked()
                        {
                            self.dbg.go(st)
                        }
                    }
                    ui.separator();
                    if self.mode == Mode::Play
                        && stop.is_none()
                        && ui
                            .button("Break")
                            .on_hover_text("Stop at the next line any script runs")
                            .clicked()
                    {
                        self.dbg.pause()
                    }
                    let (text, col) = if self.dbg.attached() {
                        ("VS Code connected", theme::BRIGHT)
                    } else {
                        ("VS Code not connected", theme::DIM)
                    };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(text).small().color(col))
                    });
                })
            });
        let mut open = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::Frame::new().inner_margin(8).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    if let Some(st) = &stop {
                        ui.colored_label(theme::YELLOW, format!("Paused ({})", st.reason));
                        for f in &st.frames {
                            if ui
                                .link(format!("{}  –  {}:{}", f.name, file_stem(&f.path), f.line))
                                .clicked()
                            {
                                open = Some(Loc {
                                    path: f.path.clone(),
                                    line: f.line,
                                })
                            }
                        }
                        ui.horizontal(|ui| {
                            let e = ui.add(
                                egui::TextEdit::singleline(&mut self.eval_text)
                                    .hint_text("Work out an expression, e.g. this.speed * 2")
                                    .desired_width(320.0),
                            );
                            if e.lost_focus()
                                && ui.input(|i| i.key_pressed(Key::Enter))
                                && !self.eval_text.trim().is_empty()
                            {
                                let (tx, rx) = mpsc::channel();
                                self.dbg.eval(self.eval_text.clone(), tx);
                                self.eval_rx = Some(rx);
                                e.request_focus();
                            }
                        });
                        if let Some(rx) = &self.eval_rx {
                            match rx.try_recv() {
                                Ok(v) => {
                                    self.eval_result = Some(v);
                                    self.eval_rx = None
                                }
                                Err(mpsc::TryRecvError::Empty) => ui.ctx().request_repaint(),
                                Err(_) => self.eval_rx = None,
                            }
                        }
                        match &self.eval_result {
                            Some(Ok(v)) => {
                                ui.push_id("eval", |ui| var_row(ui, v));
                            }
                            Some(Err(e)) => {
                                ui.colored_label(theme::RED, e);
                            }
                            None => {}
                        }
                        for (n, vars) in &st.scopes {
                            if vars.is_empty() {
                                continue;
                            }
                            egui::CollapsingHeader::new(*n)
                                .default_open(true)
                                .show(ui, |ui| {
                                    for v in vars {
                                        var_row(ui, v)
                                    }
                                });
                        }
                    } else if let Some(id) = self.selected.filter(|_| self.mode != Mode::Edit) {
                        for (n, vars) in self.scripts.live_vars(id) {
                            egui::CollapsingHeader::new(format!("{n} (live)"))
                                .default_open(true)
                                .show(ui, |ui| {
                                    for v in &vars {
                                        var_row(ui, v)
                                    }
                                });
                        }
                    } else {
                        let hint = "While playing, select an object to see its script variables. \
                    Click beside a line number in the Script Editor to add a breakpoint.";
                        ui.label(RichText::new(hint).color(theme::DIM));
                    }
                    if !self.scripts.watches.is_empty() {
                        egui::CollapsingHeader::new("Watches")
                            .default_open(true)
                            .show(ui, |ui| {
                                for (n, v) in &self.scripts.watches {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(n).color(theme::DIM));
                                        ui.monospace(v);
                                    });
                                }
                            });
                    }
                    let local: Vec<Loc> = self
                        .dbg
                        .lock()
                        .local
                        .iter()
                        .flat_map(|(p, m)| {
                            m.keys().map(|l| Loc {
                                path: p.clone(),
                                line: *l,
                            })
                        })
                        .collect();
                    if !local.is_empty() {
                        egui::CollapsingHeader::new("Breakpoints")
                            .default_open(true)
                            .show(ui, |ui| {
                                for l in local {
                                    ui.horizontal(|ui| {
                                        if ui.small_button("x").on_hover_text("Remove").clicked() {
                                            self.dbg.toggle_local(&l.path, l.line)
                                        }
                                        if ui
                                            .link(format!("{}:{}", file_stem(&l.path), l.line))
                                            .clicked()
                                        {
                                            open = Some(l.clone())
                                        }
                                    });
                                }
                            });
                    }
                })
            });
        if let Some(l) = open {
            self.open_at(&l)
        }
    }

    fn script_tab(&mut self, ui: &mut Ui) {
        let Some(s) = &mut self.script else {
            ui.vertical_centered(|ui| {
                ui.add_space(16.0);
                ui.label(
                    RichText::new("Double-click a script in the Project tab to edit it here")
                        .color(theme::DIM),
                )
            });
            return;
        };
        let (mut save, mut code, mut toggle) = (false, false, None);
        egui::Frame::new()
            .fill(theme::HEADER)
            .inner_margin(egui::Margin::symmetric(6, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "{}{}",
                        s.path,
                        if s.text != s.saved { " *" } else { "" }
                    ));
                    save = ui.button("Save (Ctrl+S)").clicked();
                    code = ui.button("Open in VS Code").clicked();
                    ui.label(RichText::new("⌨ Keys").color(theme::CYAN))
                        .on_hover_ui(|ui| {
                            egui::Grid::new("script keys")
                                .num_columns(2)
                                .spacing([16.0, 2.0])
                                .show(ui, |ui| {
                                    for (k, what) in textkeys::HELP {
                                        ui.label(
                                            RichText::new(*k).monospace().color(theme::BRIGHT),
                                        );
                                        ui.label(*what);
                                        ui.end_row()
                                    }
                                });
                        });
                    ui.label(
                        RichText::new("click beside a line number to add a breakpoint")
                            .small()
                            .color(theme::DIM),
                    );
                })
            });
        let id = egui::Id::new(("script text", &s.path));
        let problems = {
            let hash = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                s.text.hash(&mut h);
                h.finish()
            };
            if s.checked != Some(hash) {
                s.checked = Some(hash);
                s.syntax = self.scripts.syntax(&s.text)
            }
            if self.log.len() < s.log_mark {
                s.log_mark = 0
            }
            problems(s, self.scripts.error_at(&s.path), &self.log[s.log_mark..])
        };
        let mut jump = None;
        // F8 / Shift+F8: on to the next or previous problem.
        if !problems.is_empty() && ui.memory(|m| m.has_focus(id)) {
            let back = ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F8));
            if back || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F8)) {
                let at = egui::TextEdit::load_state(ui.ctx(), id)
                    .and_then(|st| st.cursor.char_range())
                    .map_or(0, |r| r.primary.index);
                let line = s.text.chars().take(at).filter(|c| *c == '\n').count() as u32 + 1;
                let p = if back {
                    problems
                        .iter()
                        .rev()
                        .find(|p| p.line < line)
                        .or(problems.last())
                } else {
                    problems.iter().find(|p| p.line > line).or(problems.first())
                };
                jump = p.cloned();
            }
        }
        egui::TopBottomPanel::bottom(id.with("problems"))
            .frame(
                egui::Frame::new()
                    .fill(theme::HEADER)
                    .inner_margin(egui::Margin::symmetric(8, 4)),
            )
            .show_inside(ui, |ui| {
                if problems.is_empty() {
                    ui.label(RichText::new("✔ No problems").color(theme::DIM));
                    return;
                }
                ui.label(
                    RichText::new(format!(
                        "✖ {} problem{}   (F8: next)",
                        problems.len(),
                        if problems.len() == 1 { "" } else { "s" }
                    ))
                    .color(theme::RED),
                );
                egui::ScrollArea::vertical()
                    .max_height(80.0)
                    .show(ui, |ui| {
                        for p in &problems {
                            let where_ = match p.col {
                                Some(c) => format!("{}:{c}", p.line),
                                None => p.line.to_string(),
                            };
                            let text = RichText::new(format!(
                                "{where_:>7}  {}",
                                p.text.lines().next().unwrap_or("")
                            ))
                            .monospace()
                            .color(theme::TEXT);
                            if ui
                                .add(egui::Label::new(text).sense(Sense::click()))
                                .on_hover_text(&p.text)
                                .clicked()
                            {
                                jump = Some(p.clone())
                            }
                        }
                    });
            });
        if let Some(p) = &jump {
            textkeys::place(ui, id, &s.text, problem_span(&s.text, p.line, p.col).0)
        }
        let dots = self.dbg.breakpoint_lines(&s.path);
        let here = self
            .shown_stop
            .as_ref()
            .and_then(|st| st.frames.first())
            .filter(|f| f.path == debug::key(&s.path))
            .map(|f| f.line);
        let goto = self.goto.take().or(jump.map(|p| p.line));
        egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let (gutter, _) = ui.allocate_exact_size(egui::vec2(46.0, 1.0), Sense::hover());
                let mut paint = |ui: &Ui, text: &str, _: f32| {
                    ui.fonts(|f| f.layout_job(highlight::job(text, 12.5)))
                };
                let asked = s.popup.keys(ui, id, &mut s.text);
                if textkeys::keys(ui, id, &mut s.text) {
                    s.popup.close()
                }
                let out = egui::TextEdit::multiline(&mut s.text)
                    .id(id)
                    .code_editor()
                    .layouter(&mut paint)
                    .frame(false)
                    .desired_width(f32::INFINITY)
                    .min_size(egui::vec2(0.0, ui.available_height()))
                    .show(ui);
                let cursor = out.cursor_range.filter(|c| c.is_empty()).map(|c| {
                    (
                        c.primary.ccursor.index,
                        out.galley
                            .pos_from_ccursor(c.primary.ccursor)
                            .translate(out.galley_pos.to_vec2()),
                    )
                });
                s.popup
                    .show(ui, id, &s.text, out.response.changed(), asked, cursor);
                // Wavy lines under each mistake, and its message when the mouse is over that line.
                for p in &problems {
                    let (a, b) = problem_span(&s.text, p.line, p.col);
                    let at = |i: usize| {
                        out.galley
                            .pos_from_ccursor(egui::text::CCursor::new(s.text[..i].chars().count()))
                            .translate(out.galley_pos.to_vec2())
                    };
                    let (ra, rb) = (at(a), at(b));
                    squiggle(
                        ui.painter(),
                        ra.left(),
                        rb.left().max(ra.left() + 6.0),
                        ra.bottom() - 1.0,
                        theme::RED,
                    );
                    let row = Rect::from_min_max(
                        pos2(gutter.left(), ra.top()),
                        pos2(ui.clip_rect().right(), ra.bottom()),
                    );
                    ui.painter()
                        .rect_filled(row, 0.0, theme::RED.gamma_multiply(0.07));
                    if ui.rect_contains_pointer(row)
                        && !ui.rect_contains_pointer(
                            gutter.with_max_y(row.bottom()).with_min_y(row.top()),
                        )
                    {
                        egui::show_tooltip_at_pointer(
                            ui.ctx(),
                            ui.layer_id(),
                            id.with(("problem", p.line)),
                            |ui| {
                                ui.label(RichText::new(&p.text).color(theme::RED));
                            },
                        );
                    }
                }
                let (mut line, mut first) = (1u32, true);
                for row in &out.galley.rows {
                    let y = out.galley_pos.y + row.rect.top();
                    let r = Rect::from_min_size(
                        pos2(gutter.left(), y),
                        egui::vec2(gutter.width(), row.rect.height()),
                    );
                    if first {
                        let resp = ui.interact(r, ui.id().with(("line", line)), Sense::click());
                        if here == Some(line) {
                            let full =
                                Rect::from_min_max(r.min, pos2(ui.clip_rect().right(), r.bottom()));
                            ui.painter().rect_filled(
                                full,
                                0.0,
                                Color32::from_rgba_unmultiplied(255, 193, 7, 45),
                            );
                        }
                        if dots.contains(&line) {
                            ui.painter().circle_filled(
                                r.left_center() + egui::vec2(9.0, 0.0),
                                5.0,
                                theme::RED,
                            );
                        } else if resp.hovered() {
                            ui.painter().circle_filled(
                                r.left_center() + egui::vec2(9.0, 0.0),
                                5.0,
                                theme::RED.gamma_multiply(0.4),
                            );
                        }
                        let bad = problems.iter().any(|p| p.line == line);
                        ui.painter().text(
                            r.right_center() - egui::vec2(6.0, 0.0),
                            egui::Align2::RIGHT_CENTER,
                            line,
                            egui::FontId::monospace(11.0),
                            if bad { theme::RED } else { theme::DIM },
                        );
                        if resp.clicked() {
                            toggle = Some(line)
                        }
                        if goto == Some(line) {
                            ui.scroll_to_rect(r, Some(egui::Align::Center))
                        }
                    }
                    first = row.ends_with_newline;
                    if first {
                        line += 1
                    }
                }
            })
        });
        let path = s.path.clone();
        if let Some(want) = toggle {
            // Like VS Code, move down to the next line that does something.
            let lines = debug::stop_lines(&s.text);
            match lines.into_iter().find(|l| *l >= want) {
                _ if dots.contains(&want) => self.dbg.toggle_local(&path, want),
                Some(l) if !dots.contains(&l) => self.dbg.toggle_local(&path, l),
                Some(_) => {}
                None => self.say(
                    Level::Warn,
                    "Nothing to stop at there. Pick a line inside a function.".into(),
                ),
            }
        }
        if save {
            self.save_script()
        }
        if code {
            self.open_in_vscode(&path, 1)
        }
    }

    // ---- Building ----
    fn open_build(&mut self) {
        if self.project.build.scenes.is_empty() {
            self.project.build = build::with_scenes(&self.project, Path::new("."))
        }
        let files = &self.scene_files;
        self.project.build.scenes.retain(|s| files.contains(s));
        self.ask_error.clear();
        self.ask = Some(Ask::Build);
    }

    fn start_build(&mut self, p: Platform) {
        self.build_log.clear();
        self.build_done = None;
        self.stop();
        if self.script.as_ref().is_some_and(|s| s.text != s.saved) {
            self.save_script()
        }
        if self.dirty() && !self.save() {
            self.build_log.push((
                Level::Error,
                "Save the scene first (File > Save As).".into(),
            ));
            return;
        }
        let (project, dir) = (
            self.project.clone(),
            std::env::current_dir().unwrap_or_default(),
        );
        let (tx, rx) = mpsc::channel();
        let (end, ended) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = end.send(build::build(&dir, &project, p, &tx));
        });
        self.building = Some((rx, ended));
    }

    fn poll_build(&mut self, ctx: &egui::Context) {
        let Some((rx, ended)) = &self.building else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(200));
        let news: Vec<String> = rx.try_iter().collect();
        let end = ended.try_recv();
        for n in news {
            self.build_log.push((Level::Info, n))
        }
        match end {
            Ok(Ok(p)) => {
                self.build_log
                    .push((Level::Info, format!("Done: {}", p.display())));
                self.say(Level::Info, format!("Built the game in {}", p.display()));
                self.build_done = Some(p)
            }
            Ok(Err(e)) => {
                self.say(Level::Error, format!("The build failed. {e}"));
                self.build_log.push((Level::Error, e))
            }
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => self
                .build_log
                .push((Level::Error, "The build stopped unexpectedly.".into())),
        }
        self.building = None;
    }

    fn open_path(&mut self, p: &Path) {
        let prog = if cfg!(windows) {
            "explorer"
        } else {
            "xdg-open"
        };
        match std::process::Command::new(prog)
            .arg(p)
            .stdin(std::process::Stdio::null())
            .spawn()
        {
            Ok(mut c) => {
                std::thread::spawn(move || c.wait());
            }
            Err(e) => self.say(Level::Error, format!("Could not open {}: {e}", p.display())),
        }
    }

    fn open_docs(&mut self, ctx: &egui::Context) {
        let _ = ctx;
        let file = build::store().join("docs.html");
        let r = std::fs::create_dir_all(build::store())
            .and_then(|_| std::fs::write(&file, crate::api::page()));
        match r {
            Ok(_) => self.open_path(&file),
            Err(e) => self.say(
                Level::Error,
                format!("Could not write the documentation: {e}"),
            ),
        }
    }

    fn build_window(&mut self, ui: &mut Ui) -> bool {
        ui.set_width(560.0);
        ui.heading("Build Settings");
        ui.add_space(6.0);
        let files = self.scene_files.clone();
        let b = &mut self.project.build;
        ui.label(RichText::new("Scenes in the game. The first one opens first.").color(theme::DIM));
        let (mut up, mut remove) = (None, None);
        for (i, p) in b.scenes.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.monospace(format!("{i}"));
                if ui
                    .small_button("x")
                    .on_hover_text("Leave out of the game")
                    .clicked()
                {
                    remove = Some(i)
                }
                if ui
                    .add_enabled(i > 0, egui::Button::new("up").small())
                    .clicked()
                {
                    up = Some(i)
                }
                ui.label(file_stem(p));
            });
        }
        if let Some(i) = up {
            b.scenes.swap(i, i - 1)
        }
        if let Some(i) = remove {
            b.scenes.remove(i);
        }
        ui.horizontal_wrapped(|ui| {
            for p in files {
                if !b.scenes.contains(&p) && ui.button(format!("+ {}", file_stem(&p))).clicked() {
                    b.scenes.push(p)
                }
            }
        });
        ui.add_space(6.0);
        egui::Grid::new("build")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Game name");
                ui.text_edit_singleline(&mut self.project.name);
                ui.end_row();
                ui.label("Version");
                ui.text_edit_singleline(&mut b.version);
                ui.end_row();
                ui.label("Company");
                ui.text_edit_singleline(&mut b.company);
                ui.end_row();
                ui.label("Window size");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut b.width).range(160..=7680));
                    ui.label("x");
                    ui.add(egui::DragValue::new(&mut b.height).range(120..=4320));
                });
                ui.end_row();
                ui.label("");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut b.fullscreen, "Start full screen");
                    ui.checkbox(&mut b.vsync, "VSync");
                });
                ui.end_row();
                ui.label("Put it in");
                ui.text_edit_singleline(&mut b.out)
                    .on_hover_text("A folder inside the project, or a full path");
                ui.end_row();
            });
        ui.add_space(8.0);
        let mut close = false;
        ui.horizontal(|ui| {
            for p in Platform::ALL {
                if ui
                    .add_enabled(
                        self.building.is_none(),
                        egui::Button::new(
                            RichText::new(format!("Build for {p:?}")).color(theme::BRIGHT),
                        ),
                    )
                    .clicked()
                {
                    if let Err(e) = self.project.save(Path::new(".")) {
                        self.say(Level::Warn, e)
                    }
                    self.start_build(p);
                }
            }
            close = ui.button("Close").clicked();
            if self.building.is_some() {
                ui.spinner();
            }
        });
        if !self.build_log.is_empty() {
            ui.add_space(6.0);
            egui::ScrollArea::vertical()
                .max_height(140.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for (l, t) in &self.build_log {
                        ui.colored_label(
                            if *l == Level::Error {
                                theme::RED
                            } else {
                                theme::TEXT
                            },
                            t,
                        );
                    }
                });
        }
        if let Some(p) = self.build_done.clone() {
            if ui.button("Open folder").clicked() {
                self.open_path(&p)
            }
        }
        close
    }

    // ---- Pop-ups ----
    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut a) = self.ask.take() else { return };
        let (mut go, mut close, mut save) = (false, false, false);
        egui::Modal::new(egui::Id::new("ask")).show(ctx, |ui| {
            if a == Ask::Build {
                close = self.build_window(ui) | ui.input(|i| i.key_pressed(Key::Escape));
                return;
            }
            ui.set_width(330.0);
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            match &mut a {
                Ask::NewScript { name, .. } | Ask::SaveAs(name) | Ask::MakePrefab { name, .. } => {
                    ui.label("Name:");
                    let e = ui.text_edit_singleline(name);
                    if !e.has_focus() && !e.lost_focus() {
                        e.request_focus()
                    }
                    if !self.ask_error.is_empty() {
                        ui.colored_label(theme::RED, &self.ask_error);
                    }
                    ui.horizontal(|ui| {
                        go = ui.button("OK").clicked() || enter;
                        close = ui.button("Cancel").clicked()
                    });
                }
                _ => {
                    let what = self.unsaved(&a);
                    ui.heading("Save your changes first?");
                    let leaving = match a {
                        Ask::Quit => "Before you exit: ",
                        Ask::CloseProject => "Before you close the project: ",
                        _ => "",
                    };
                    ui.label(format!(
                        "{leaving}{} {} changes that aren't saved. If you don't save, they will be lost.",
                        what.join(" and "),
                        if what.len() == 1 { "has" } else { "have" }
                    ));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        save = ui.button("Save").clicked();
                        go = ui.button("Don't Save").clicked();
                        close = ui.button("Cancel").clicked()
                    });
                }
            }
            close |= ui.input(|i| i.key_pressed(Key::Escape));
        });
        if close {
            if a == Ask::Build {
                if let Err(e) = self.project.save(Path::new(".")) {
                    self.say(Level::Warn, e)
                }
            }
            if matches!(a, Ask::SaveAs(_)) {
                self.after_save = None
            }
            return;
        }
        if save {
            self.stop();
            if self.script_dirty() {
                self.save_script()
            }
            if self.script_dirty() {
                return;
            } // couldn't write it: the error is in the console
            if !self.dirty() {
                return self.run_ask(a);
            }
            // An untitled scene needs a name first; the Save As box takes over, then carries on.
            if self.path.is_none() {
                self.after_save = Some(a);
                self.ask_save_as();
                return;
            }
            if self.save() {
                self.run_ask(a)
            }
            return;
        }
        if !go {
            self.ask = Some(a);
            return;
        }
        match &a {
            Ask::NewScript { name, attach } => {
                match self.new_file("assets/Scripts", name, "rhai", TEMPLATE) {
                    Ok(p) => {
                        if let Some(id) = attach {
                            self.attach(*id, Kind::script(&p))
                        }
                        self.scan();
                        self.open_script(&p)
                    }
                    Err(e) => {
                        self.ask_error = e;
                        self.ask = Some(a)
                    }
                }
            }
            Ask::MakePrefab { name, id } => {
                let made = self
                    .new_file("assets/Prefabs", name, "prefab", "")
                    .and_then(|p| self.scene.save_prefab(*id, &p).map(|_| p));
                match made {
                    Ok(p) => {
                        self.say(Level::Info, format!("Made {p}"));
                        self.scan()
                    }
                    Err(e) => {
                        self.ask_error = e;
                        self.ask = Some(a)
                    }
                }
            }
            Ask::SaveAs(name) => {
                self.stop();
                match self.new_file("assets/Scenes", name, "scene", "") {
                    Ok(p) => {
                        self.path = Some(p);
                        let saved = self.save();
                        self.remember_scene();
                        self.scan();
                        if let Some(next) = self.after_save.take().filter(|_| saved) {
                            self.run_ask(next)
                        }
                    }
                    Err(e) => {
                        self.ask_error = e;
                        self.ask = Some(a)
                    }
                }
            }
            _ => self.run_ask(a),
        }
    }

    fn new_file(&self, dir: &str, name: &str, ext: &str, text: &str) -> Result<String, String> {
        let n = name.trim();
        if n.is_empty() || !n.chars().all(|c| c.is_alphanumeric() || " _-".contains(c)) {
            return Err("Use only letters, numbers, spaces, - and _".into());
        }
        let p = format!("{dir}/{n}.{ext}");
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        // create_new refuses to overwrite an existing file
        let mut f = std::fs::File::create_new(&p).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                "A file with that name already exists".into()
            } else {
                e.to_string()
            }
        })?;
        std::io::Write::write_all(&mut f, text.as_bytes()).map_err(|e| e.to_string())?;
        Ok(p)
    }

    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(s) = &mut self.shot else { return };
        s.frames += 1;
        let (n, play) = (s.frames, s.play);
        ctx.request_repaint();
        if n == 3 {
            let (script, tab) = (
                self.shot.as_ref().and_then(|s| s.script.clone()),
                self.shot.as_ref().and_then(|s| s.tab.clone()),
            );
            if let Some(p) = script {
                self.open_script(&p)
            }
            if let Some(t) = Tab::ALL.into_iter().find(|t| tab == Some(format!("{t:?}"))) {
                self.focus_tab = Some(t)
            }
        }
        if n == 5 && play {
            self.play()
        }
        if n == if play { 130 } else { 20 } {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()))
        }
        if save_screenshot(ctx, &self.shot.as_ref().unwrap().path) {
            self.quit_ok = true
        }
    }
}

/// One variable, which unfolds if it has parts.
fn var_row(ui: &mut Ui, v: &Var) {
    let text = format!("{} = {}", v.name, v.value);
    if v.children.is_empty() {
        ui.add(egui::Label::new(RichText::new(text).monospace()).truncate());
    } else {
        egui::CollapsingHeader::new(RichText::new(text).monospace())
            .id_salt(&v.name)
            .show(ui, |ui| {
                for c in &v.children {
                    var_row(ui, c)
                }
            });
    }
}

/// Lets the tab library draw the editor's tabs.
struct Tabs<'a>(&'a mut Editor);

impl egui_dock::TabViewer for Tabs<'_> {
    type Tab = Tab;
    fn title(&mut self, t: &mut Tab) -> egui::WidgetText {
        match t {
            Tab::Script => "editor".into(),
            t => format!("{t:?}").to_lowercase().into(),
        }
    }

    fn id(&mut self, t: &mut Tab) -> egui::Id {
        egui::Id::new(("tab", format!("{t:?}")))
    }

    fn scroll_bars(&self, _: &Tab) -> [bool; 2] {
        [false, false]
    }

    fn ui(&mut self, ui: &mut Ui, t: &mut Tab) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let e = &mut *self.0;
        match t {
            Tab::Hierarchy => e.hierarchy(ui),
            Tab::Scene => viewport::scene_tab(e, ui),
            Tab::Game => e.game(ui),
            Tab::Inspector => inspector::ui(e, ui),
            Tab::Lighting => {
                ui.spacing_mut().item_spacing.y = 4.0;
                inspector::lighting(e, ui)
            }
            Tab::Project => e.project(ui),
            Tab::Console => e.console(ui),
            Tab::Debug => e.debug_tab(ui),
            Tab::Script => e.script_tab(ui),
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if self.ed.as_ref().is_some_and(|e| e.close_project) {
            self.close(ctx)
        }
        let Some(ed) = &mut self.ed else {
            return self.start_window(ctx);
        };
        let now = ctx.input(|i| i.time);
        if now - ed.last_scan > 0.5 {
            ed.last_scan = now;
            ed.scan();
            ed.scripts.refresh_all(); // scripts edited in another program reload by themselves
        }

        // Which tab did the user click last? Keys only reach the game from the Game tab.
        if ctx.input(|i| i.pointer.any_pressed()) {
            let p = ctx.input(|i| i.pointer.interact_pos());
            ed.game_focus = p.is_some_and(|p| ed.game_rect.contains(p));
        }
        ed.game_rect = Rect::NOTHING; // set again if the Game tab draws
        ed.poll_frozen();
        let asked = std::mem::take(&mut ed.dbg.lock().controls);
        for c in asked {
            match c {
                Control::Play if ed.mode == Mode::Edit => {
                    ed.play();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus)
                }
                Control::Play => {}
                Control::Stop => ed.stop(),
            }
        }
        ed.shortcuts(ctx);
        if ed.frozen.is_some() {
            // Part-way through a frame. The debugger wakes us when that changes.
            ctx.request_repaint_after(Duration::from_millis(100));
        } else if ed.mode == Mode::Play || ed.step {
            let dt = if ed.step {
                Physics::STEP
            } else {
                ctx.input(|i| i.stable_dt).min(0.1) * ed.time_scale
            };
            ed.step = false;
            ed.read_input(ctx, dt);
            ed.tick(dt);
            ctx.request_repaint();
        }
        for (l, t, loc) in std::mem::take(&mut ed.scripts.log) {
            if l == Level::Error && ed.error_pause && ed.mode == Mode::Play {
                ed.mode = Mode::Pause
            }
            ed.say_at(l, t, loc);
        }
        if ed.frozen.is_none() && ed.mode != Mode::Edit {
            let sounds = std::mem::take(&mut ed.scripts.sounds);
            if ed.mode == Mode::Play {
                ed.scripts.playing = ed.audio.update(&ed.scene, sounds)
            }
            for u in std::mem::take(&mut ed.scripts.urls) {
                ctx.open_url(egui::OpenUrl::new_tab(u))
            }
            ed.scripts.fullscreen = None; // only built games have a window of their own
            if std::mem::take(&mut ed.scripts.quit) {
                ed.stop()
            }
        }
        ed.audio
            .pause_all(ed.mode == Mode::Pause || ed.frozen.is_some());
        let grab = ed.mode == Mode::Play && ed.game_focus && ed.frozen.is_none();
        game::cursor(
            ctx,
            grab && ed.scripts.locked,
            grab && ed.scripts.hidden,
            &mut ed.cursor,
        );
        ed.poll_build(ctx);
        for t in std::mem::take(&mut ed.audio.errors) {
            ed.say(Level::Error, t)
        }
        for t in std::mem::take(&mut ed.renderer.errors) {
            ed.say(Level::Error, t)
        }
        if ed.selected.is_some_and(|s| ed.scene.get(s).is_none()) {
            ed.selected = None
        }

        if let Some(t) = ed.focus_tab.take() {
            match self.dock.find_tab(&t) {
                Some(p) => {
                    self.dock.set_active_tab(p);
                    self.dock.set_focused_node_and_surface((p.0, p.1))
                }
                None => self.dock.push_to_focused_leaf(t),
            }
        }
        let bar = |m| egui::Frame::new().fill(theme::BAR).inner_margin(m);
        egui::TopBottomPanel::top("menu")
            .frame(bar(egui::Margin::symmetric(6, 2)))
            .show(ctx, |ui| ed.menu_bar(ui, &mut self.dock));
        let tint = if ed.mode == Mode::Edit {
            theme::BAR
        } else {
            theme::PLAY
        };
        egui::TopBottomPanel::top("play")
            .frame(egui::Frame::new().fill(tint).inner_margin(4))
            .show(ctx, |ui| ed.play_bar(ui));
        egui::TopBottomPanel::bottom("status")
            .frame(bar(egui::Margin::symmetric(8, 2)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let scene = ed.path.as_deref().map_or("untitled".into(), file_stem);
                    ui.label(RichText::new(scene).color(theme::BRIGHT));
                    let (text, col) = match ed.log.last() {
                        Some(l) => (
                            l.text.lines().next().unwrap_or("").to_string(),
                            match l.level {
                                Level::Error => theme::RED,
                                Level::Warn => theme::YELLOW,
                                Level::Info => theme::TEXT,
                            },
                        ),
                        None => (
                            ["ready", "playing", "paused"][ed.mode as usize].into(),
                            theme::DIM,
                        ),
                    };
                    let max = ui.available_width().max(20.0);
                    ui.scope(|ui| {
                        ui.set_max_width(max);
                        if ui
                            .add(
                                egui::Label::new(RichText::new(text).color(col))
                                    .truncate()
                                    .sense(Sense::click()),
                            )
                            .clicked()
                        {
                            ed.focus_tab = Some(Tab::Console)
                        }
                    });
                });
            });
        let style = theme::dock(&ctx.style());
        DockArea::new(&mut self.dock)
            .style(style)
            .show_leaf_close_all_buttons(false)
            .show_leaf_collapse_buttons(false)
            .show(ctx, &mut Tabs(ed));
        ed.dialogs(ctx);
        ed.track(ctx);
        ed.screenshot(ctx);

        if ed.quit_ok {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close)
        } else if ed.close_project {
            ctx.request_repaint()
        } else if ctx.input(|i| i.viewport().close_requested())
            && !ed.unsaved(&Ask::Quit).is_empty()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ed.guarded(Ask::Quit);
        }
    }
}
