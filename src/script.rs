//! Runs the game's Rhai scripts: when each function is called, and what they share.
//! `bind.rs` has the functions they can use.

use crate::{
    bind::*,
    debug::{self, Dbg, Loc, Var},
    physics::{Phase, Touch},
    scene::*,
};
use glam::*;
use rhai::{CallFnOptions, Dynamic, Engine, EvalAltResult, Map, Scope, AST};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    ops::{Deref, DerefMut},
    sync::Arc,
    time::SystemTime,
};

/// How serious a Console message is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level {
    Info,
    Warn,
    Error,
}

/// What the keyboard and mouse are doing this frame.
#[derive(Default, Clone)]
pub struct Input {
    pub keys: HashSet<String>,
    pub prev: HashSet<String>,
    pub mouse: [bool; 3],
    pub mouse_prev: [bool; 3],
    /// Counted from the bottom left corner, like in Unity.
    pub mouse_pos: Vec2,
    pub mouse_delta: Vec2,
    /// Where the left button went down.
    pub press_pos: Vec2,
    pub scroll: f32,
    /// What was typed this frame. \u{8} is Backspace.
    pub text: String,
    pub screen: Vec2,
    /// Horizontal and Vertical, eased.
    pub smooth: Vec2,
}

impl Input {
    pub fn raw(&self) -> Vec2 {
        let k = |a: &str, b: &str| (self.keys.contains(a) || self.keys.contains(b)) as i32;
        ivec2(
            k("d", "right") - k("a", "left"),
            k("w", "up") - k("s", "down"),
        )
        .as_vec2()
    }

    /// Unity's defaults: full speed after a third of a second, and turning round starts from zero.
    pub fn ease(&mut self, old: Vec2, dt: f32) {
        let raw = self.raw();
        for i in 0..2 {
            let from = if raw[i] * old[i] < 0.0 { 0.0 } else { old[i] };
            self.smooth[i] = from + (raw[i] - from).clamp(-3.0 * dt, 3.0 * dt);
        }
    }

    pub fn axis(&self, name: &str, raw: bool) -> f64 {
        let move_by = if raw { self.raw() } else { self.smooth };
        match name {
            "Horizontal" => move_by.x as f64,
            "Vertical" => move_by.y as f64,
            "Mouse X" => self.mouse_delta.x as f64 * 0.1,
            "Mouse Y" => -self.mouse_delta.y as f64 * 0.1,
            "Mouse ScrollWheel" => self.scroll as f64 * 0.1,
            _ => 0.0,
        }
    }

    /// Is this key or button held: now, and in the frame before?
    pub fn held(&self, name: &str) -> (bool, bool) {
        if let Some(i) = name
            .strip_prefix("mouse")
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|i| *i < 3)
        {
            return (self.mouse[i], self.mouse_prev[i]);
        }
        (self.keys.contains(name), self.prev.contains(name))
    }
}

/// Both spellings of a key: ours ("ctrl") and Unity's ("LeftControl").
pub fn key_name(k: &str) -> String {
    let k = k.to_lowercase();
    match k.as_str() {
        "leftshift" | "rightshift" | "left shift" | "right shift" => "shift".into(),
        "leftcontrol" | "rightcontrol" | "left ctrl" | "right ctrl" | "control" => "ctrl".into(),
        "leftalt" | "rightalt" | "left alt" | "right alt" => "alt".into(),
        "uparrow" | "downarrow" | "leftarrow" | "rightarrow" => k.trim_end_matches("arrow").into(),
        "return" | "keypadenter" => "enter".into(),
        "esc" => "escape".into(),
        _ => k
            .strip_prefix("alpha")
            .or(k.strip_prefix("keypad"))
            .filter(|n| n.len() == 1)
            .map_or(k.clone(), Into::into),
    }
}

/// A Console message, and the line it came from.
pub type LogEntry = (Level, String, Option<Loc>);

/// A line drawn by Debug.DrawLine and friends. `until` is in game time.
#[derive(Clone, Copy)]
pub struct DebugLine {
    pub a: Vec3,
    pub b: Vec3,
    pub color: Vec3,
    pub until: f32,
}

/// Something OnGUI drew this frame. Rectangles are x, y, width, height from the top left.
#[derive(Clone, Debug)]
pub enum Draw {
    Fill(Vec4, Vec3, f32),
    Frame(Vec4, Vec3),
    Text {
        at: Vec4,
        text: String,
        size: f32,
        color: Vec3,
        align: char,
    },
    Image(Vec4, String, Vec3, f32),
}

/// Something a script asked the sound player to do.
#[derive(Clone, Debug)]
pub enum Sound {
    Play(Id),
    Stop(Id),
    Pause(Id),
    UnPause(Id),
    Shot {
        clip: String,
        volume: f32,
        pitch: f32,
        at: Option<Vec3>,
    },
}

/// How OnGUI draws, until a script changes it.
pub struct Style {
    pub color: Vec3,
    pub back: Vec3,
    pub alpha: f32,
    pub size: f32,
    pub align: char,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: Vec3::ONE,
            back: vec3(0.05, 0.06, 0.07),
            alpha: 0.85,
            size: 16.0,
            align: 'l',
        }
    }
}

/// What the game is called and where it runs.
#[derive(Clone, Default)]
pub struct About {
    pub name: String,
    pub version: String,
    pub company: String,
    pub editor: bool,
    pub scenes: Vec<String>,
}

impl About {
    /// Where the game may save its own files. Nothing until the game has a name.
    pub fn folder(&self) -> Option<std::path::PathBuf> {
        let safe = |s: &str| {
            s.chars()
                .map(|c| {
                    if c.is_alphanumeric() || " _-".contains(c) {
                        c
                    } else {
                        '_'
                    }
                })
                .collect::<String>()
        };
        if self.name.is_empty() {
            return None;
        }
        let var = |n| {
            std::env::var_os(n)
                .filter(|v| !v.is_empty())
                .map(std::path::PathBuf::from)
        };
        let base = if cfg!(windows) {
            var("APPDATA")
        } else {
            var("XDG_DATA_HOME")
        }
        .unwrap_or_else(|| crate::project::home().join(".local/share"));
        Some(
            base.join(if self.company.is_empty() {
                "Forge3D Games".into()
            } else {
                safe(&self.company)
            })
            .join(safe(&self.name)),
        )
    }
}

/// A script that is ready to run.
pub struct Compiled {
    ast: AST,
    pub defaults: Vec<(String, Dynamic)>,
    fns: HashMap<String, usize>,
}

/// A compiled script or its mistake, and when the file was last changed.
struct Cached {
    mtime: Option<SystemTime>,
    result: Result<Arc<Compiled>, (String, Option<u32>)>,
}

/// A running copy of a script on one object.
pub struct Instance {
    pub this: Dynamic,
    awake: bool,
    enabled: bool,
    started: bool,
    failed: bool,
    pub busy: bool,
}

impl Instance {
    fn new(this: Map) -> Self {
        Self {
            this: this.into(),
            awake: false,
            enabled: false,
            started: false,
            failed: false,
            busy: false,
        }
    }
}

/// A script on an object: the object, and the script's file.
pub type Key = (Id, String);

/// A function that Invoke will call later.
pub struct Timer {
    pub key: Key,
    pub name: String,
    pub at: f32,
    pub every: Option<f32>,
}

/// Something waiting to be destroyed.
#[derive(Clone)]
pub enum Doomed {
    Object(Id),
    Part(Id, String),
}

/// Everything scripts share that outlives one call.
#[derive(Default)]
pub struct State {
    pub log: Vec<LogEntry>,
    pub time: f32,
    pub unscaled: f32,
    pub unscaled_dt: f32,
    pub level_start: f32,
    pub frame: u64,
    pub time_scale: Option<f32>,
    /// What Debug.Draw* has drawn.
    pub lines: Vec<DebugLine>,
    /// What Debug.Watch is showing.
    pub watches: Vec<(String, String)>,
    /// Debug.Break was called.
    pub pause: bool,
    cache: HashMap<String, Cached>,
    pub live: BTreeMap<Key, Instance>,
    pub timers: Vec<Timer>,
    pub doomed: Vec<(Doomed, f32)>,
    /// Messages to scripts that were in the middle of something.
    pub queue: Vec<(Id, String, Vec<Dynamic>)>,
    pub sounds: Vec<Sound>,
    pub playing: HashSet<Id>,
    pub load: Option<String>,
    pub scene_name: String,
    pub quit: bool,
    pub urls: Vec<String>,
    pub locked: bool,
    pub hidden: bool,
    pub fullscreen: Option<bool>,
    pub draws: Vec<Draw>,
    pub style: Style,
    pub gui_focus: Option<Vec4>,
    pub about: About,
    pub prefs: Option<BTreeMap<String, FieldValue>>,
    pub prefs_changed: bool,
    pub prefabs: HashMap<String, Arc<Scene>>,
    hover: Option<Id>,
    pressed: Option<Id>,
}

impl State {
    pub fn prefs(&mut self) -> &mut BTreeMap<String, FieldValue> {
        let file = self.about.folder().map(|f| f.join("prefs.json"));
        self.prefs.get_or_insert_with(|| {
            file.and_then(|f| std::fs::read_to_string(f).ok())
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default()
        })
    }

    pub fn save_prefs(&mut self) -> Result<(), String> {
        if !std::mem::take(&mut self.prefs_changed) {
            return Ok(());
        }
        let Some(dir) = self.about.folder() else {
            return Ok(());
        };
        let text = serde_json::to_string_pretty(self.prefs()).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(dir.join("prefs.json.tmp"), text))
            .and_then(|_| std::fs::rename(dir.join("prefs.json.tmp"), dir.join("prefs.json")))
            .map_err(|e| format!("Could not save PlayerPrefs: {e}"))
    }
}

/// Everything scripts can touch while they run.
#[derive(Default)]
pub struct Ctx {
    pub scene: Scene,
    pub input: Input,
    pub st: State,
    pub dt: f32,
    pub fixed: bool,
    pub gui: bool,
    pub cur: Id,
    pub path: String,
    pub depth: u32,
    pub rng: u64,
}
thread_local!(static CTX: RefCell<Ctx> = RefCell::default());
pub fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

pub fn log(l: Level, s: String, loc: Option<Loc>) {
    ctx(|c| {
        if c.st.log.len() < 1000 {
            c.st.log.push((l, s, loc))
        }
    })
}

pub fn here(n: &rhai::NativeCallContext) -> Option<Loc> {
    Some(Loc {
        path: n.call_source()?.into(),
        line: n.call_position().line()? as u32,
    })
}

pub fn draw(lines: &[(Vec3, Vec3)], color: Vec3, secs: f32) {
    ctx(|c| {
        // Keep lines from FixedUpdate until the next fixed step, so they don't flicker.
        let until = c.st.time + secs.max(if c.fixed { c.dt } else { 0.0 });
        if c.st.lines.len() + lines.len() <= 20_000 {
            c.st.lines
                .extend(lines.iter().map(|&(a, b)| DebugLine { a, b, color, until }))
        }
    })
}

pub fn sphere_lines(c: Vec3, r: f32) -> Vec<(Vec3, Vec3)> {
    let mut v = vec![];
    for (x, y) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
        let p = |i: i32| {
            let a = i as f32 / 24.0 * std::f32::consts::TAU;
            c + (x * a.cos() + y * a.sin()) * r
        };
        v.extend((0..24).map(|i| (p(i), p(i + 1))));
    }
    v
}

pub fn box_lines(c: Vec3, size: Vec3) -> Vec<(Vec3, Vec3)> {
    let p = |i: usize| {
        c + (vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32) - 0.5) * size
    };
    (0..8)
        .flat_map(|i| {
            (0..3)
                .filter(move |b| i & (1 << b) == 0)
                .map(move |b| (i, i | 1 << b))
        })
        .map(|(a, b)| (p(a), p(b)))
        .collect()
}

pub fn show(v: &Dynamic) -> String {
    if let Some(v) = v.clone().try_cast::<Vec3>() {
        return format!("({:.2}, {:.2}, {:.2})", v.x, v.y, v.z);
    }
    if let Some(q) = v.clone().try_cast::<Quat>() {
        return format!("({:.3}, {:.3}, {:.3}, {:.3})", q.x, q.y, q.z, q.w);
    }
    if let Some((id, kind)) = handle_of(v) {
        return ctx(|c| {
            c.scene
                .get(id)
                .map_or_else(|| "null".into(), |o| format!("{} ({kind})", o.name))
        });
    }
    v.to_string()
}

/// A script value as a debugger shows it.
pub fn describe(name: &str, d: &Dynamic, depth: usize) -> Var {
    let mut v = Var {
        name: name.into(),
        value: show(d),
        kind: d.type_name().into(),
        children: vec![],
    };
    let d = d.flatten_clone();
    let leaf = |n: &str, t: String| Var {
        name: n.into(),
        value: t,
        ..Default::default()
    };
    let handle = |v: &mut Var, id: Id, kind: &str| {
        v.kind = kind.into();
        v.value = ctx(|c| {
            c.scene.get(id).map_or_else(
                || format!("{kind} (destroyed)"),
                |o| format!("{kind} \"{}\"", o.name),
            )
        });
        if depth < 4 {
            v.children = object_vars(id)
        }
    };
    if d.is_string() {
        v.value = format!("{:?}", d.to_string())
    } else if let Some(p) = d.clone().try_cast::<Vec3>() {
        v.kind = "Vector3".into();
        v.children = vec![
            leaf("x", p.x.to_string()),
            leaf("y", p.y.to_string()),
            leaf("z", p.z.to_string()),
        ];
    } else if let Some((id, kind)) = handle_of(&d) {
        handle(&mut v, id, &kind)
    } else if let (true, Some(m)) = (depth < 4, d.clone().try_cast::<Map>()) {
        v.children = m
            .iter()
            .take(500)
            .map(|(k, x)| describe(k, x, depth + 1))
            .collect();
    } else if let (true, Some(a)) = (depth < 4, d.try_cast::<rhai::Array>()) {
        v.children = a
            .iter()
            .take(500)
            .enumerate()
            .map(|(i, x)| describe(&format!("[{i}]"), x, depth + 1))
            .collect();
    }
    v
}

fn object_vars(id: Id) -> Vec<Var> {
    ctx(|c| {
        let Some(o) = c.scene.get(id) else {
            return vec![];
        };
        let leaf = |n: &str, t: String| Var {
            name: n.into(),
            value: t,
            ..Default::default()
        };
        let vec = |v: Vec3| format!("({:.3}, {:.3}, {:.3})", v.x, v.y, v.z);
        let mut v = vec![
            leaf("name", format!("{:?}", o.name)),
            leaf("active", o.active.to_string()),
            leaf("position", vec(c.scene.world_position(id))),
            leaf("eulerAngles", vec(o.transform.euler)),
            leaf("localScale", vec(o.transform.scale)),
        ];
        if let Some(b) = o.rigidbody() {
            v.push(leaf("velocity", vec(b.velocity)))
        }
        if let Some(l) = o.light() {
            v.push(leaf("intensity", l.intensity.to_string()))
        }
        v.push(leaf(
            "components",
            o.components
                .iter()
                .map(|c| c.kind.name())
                .collect::<Vec<_>>()
                .join(", "),
        ));
        v
    })
}

pub fn describe_object() -> Vec<Var> {
    object_vars(ctx(|c| c.cur))
}

pub fn to_field(d: &Dynamic) -> Option<FieldValue> {
    if let Ok(f) = d.as_float() {
        return Some(FieldValue::Float(f));
    }
    if let Ok(i) = d.as_int() {
        return Some(FieldValue::Int(i));
    }
    if let Ok(b) = d.as_bool() {
        return Some(FieldValue::Bool(b));
    }
    if d.is_string() {
        return Some(FieldValue::Str(d.to_string()));
    }
    d.clone().try_cast::<Vec3>().map(FieldValue::Vec3)
}

pub fn from_field(f: &FieldValue) -> Dynamic {
    match f {
        FieldValue::Float(v) => (*v).into(),
        FieldValue::Int(v) => (*v).into(),
        FieldValue::Bool(v) => (*v).into(),
        FieldValue::Str(v) => v.clone().into(),
        FieldValue::Vec3(v) => Dynamic::from(*v),
    }
}

/// Runs all scripts of a game.
pub struct ScriptHost {
    engine: Engine,
    st: State,
    active: bool,
    dbg: Arc<Dbg>,
}

impl Deref for ScriptHost {
    type Target = State;
    fn deref(&self) -> &State {
        &self.st
    }
}

impl DerefMut for ScriptHost {
    fn deref_mut(&mut self) -> &mut State {
        &mut self.st
    }
}

/// What happened when a script's function was called.
pub enum Called {
    No,
    Busy,
    Done(Dynamic),
    Failed(Box<EvalAltResult>),
}

/// Runs one function of one script. `dbg` is left out for calls made by other scripts.
pub fn run_fn(
    engine: &Engine,
    dbg: Option<&Dbg>,
    key: &Key,
    name: &str,
    mut args: Vec<Dynamic>,
    force: bool,
) -> Called {
    let ready = ctx(|c| {
        let comp = c.st.cache.get(&key.1)?.result.as_ref().ok()?.clone();
        let want = *comp.fns.get(name)?;
        // Scripts can delete or disable objects mid-frame.
        if !force && !c.scene.is_active(key.0) {
            return None;
        }
        let inst = c.st.live.get_mut(key)?;
        if inst.failed {
            return None;
        }
        if inst.busy || c.depth >= 16 {
            return Some(Err(()));
        }
        inst.busy = true;
        c.depth += 1;
        let this = std::mem::take(&mut inst.this);
        let before = (
            std::mem::replace(&mut c.cur, key.0),
            std::mem::replace(&mut c.path, key.1.clone()),
        );
        Some(Ok((comp, want, this, before)))
    });
    let (comp, want, mut this, before) = match ready {
        None => return Called::No,
        Some(Err(())) => return Called::Busy,
        Some(Ok(r)) => r,
    };
    args.truncate(want); // a script may leave out parameters it doesn't need
    let opts = CallFnOptions::new()
        .eval_ast(false)
        .bind_this_ptr(&mut this);
    let go =
        || engine.call_fn_with_options::<Dynamic>(opts, &mut Scope::new(), &comp.ast, name, args);
    let r = match dbg {
        Some(d) => d.in_call(go),
        None => go(),
    };
    ctx(|c| {
        c.depth -= 1;
        (c.cur, c.path) = before;
        if let Some(i) = c.st.live.get_mut(key) {
            i.this = this;
            i.busy = false;
            i.failed |= r.is_err()
        }
    });
    match r {
        Ok(v) => Called::Done(v),
        Err(e) => Called::Failed(e),
    }
}

/// Writes down why a script stopped.
pub fn report(key: &Key, e: &EvalAltResult) {
    if matches!(e.unwrap_inner(), EvalAltResult::ErrorTerminated(..)) {
        return;
    } // the game is being stopped
    let loc = error_line(e).map(|line| Loc {
        path: debug::key(&key.1),
        line,
    });
    let obj = ctx(|c| c.scene.get(key.0).map_or("?".into(), |o| o.name.clone()));
    log(
        Level::Error,
        format!("{} on '{obj}' stopped: {e}", file_stem(&key.1)),
        loc,
    );
}

pub fn scripts_on(id: Id) -> Vec<Key> {
    ctx(|c| c.st.live.keys().filter(|k| k.0 == id).cloned().collect())
}

/// Call a function on every script of an object, now or as soon as those scripts are free.
pub fn message(engine: &Engine, id: Id, name: &str, args: &[Dynamic]) {
    ensure_all(id);
    for k in scripts_on(id) {
        match run_fn(engine, None, &k, name, args.to_vec(), false) {
            Called::Busy => ctx(|c| {
                if c.st.queue.len() < 1000 {
                    c.st.queue.push((id, name.into(), args.to_vec()))
                }
            }),
            Called::Failed(e) => report(&k, &e),
            _ => {}
        }
    }
}

/// Make sure the scripts on a new object can be used straight away.
pub fn ensure_all(id: Id) {
    ctx(|c| {
        let Some(o) = c.scene.get(id) else { return };
        for s in o.components.iter().filter_map(|k| match &k.kind {
            Kind::Script(s) => Some(s),
            _ => None,
        }) {
            let key = (id, s.path.clone());
            if c.st.live.contains_key(&key) {
                continue;
            }
            if let Some(Ok(comp)) = c.st.cache.get(&s.path).map(|r| &r.result) {
                c.st.live.insert(key, Instance::new(fresh(comp, s)));
            }
        }
    })
}

fn fresh(comp: &Compiled, s: &Script) -> Map {
    comp.defaults
        .iter()
        .map(|(n, v)| {
            (
                n.as_str().into(),
                s.fields.get(n).map(from_field).unwrap_or_else(|| v.clone()),
            )
        })
        .collect()
}

impl ScriptHost {
    #[cfg(test)]
    pub fn new() -> Self {
        Self::with_debugger(Arc::default())
    }

    pub fn with_debugger(dbg: Arc<Dbg>) -> Self {
        Self {
            engine: build_engine(dbg.clone()),
            st: State::default(),
            active: false,
            dbg,
        }
    }

    /// Drop all running scripts (called on Play and Stop).
    pub fn reset(&mut self) {
        if let Err(e) = self.st.save_prefs() {
            self.st.log.push((Level::Warn, e, None))
        }
        let old = std::mem::take(&mut self.st);
        self.st = State {
            log: old.log,
            cache: old.cache,
            about: old.about,
            ..Default::default()
        };
    }

    /// Move the game clock on, and drop debug lines whose time is up.
    pub fn advance(&mut self, dt: f32, unscaled: f32) {
        self.st.time += dt;
        self.st.unscaled += unscaled;
        self.st.unscaled_dt = unscaled;
        self.st.frame += 1;
        let t = self.st.time;
        self.st.lines.retain(|l| l.until >= t);
    }

    pub fn running(&self) -> usize {
        self.st.live.len()
    }

    /// The current variables of the scripts on an object, for the Debug tab.
    pub fn live_vars(&self, id: Id) -> Vec<(String, Vec<Var>)> {
        self.st
            .live
            .iter()
            .filter(|(k, _)| k.0 == id)
            .map(|(k, i)| (file_stem(&k.1), describe("this", &i.this, 0).children))
            .collect()
    }

    fn state<R>(&mut self, f: impl FnOnce(&mut State) -> R) -> R {
        if self.active {
            ctx(|c| f(&mut c.st))
        } else {
            f(&mut self.st)
        }
    }

    fn compile(&mut self, path: &str) -> Result<Compiled, (String, Option<u32>)> {
        let text = std::fs::read_to_string(path).map_err(|e| (e.to_string(), None))?;
        let mut ast = self
            .engine
            .compile(text)
            .map_err(|e| (e.to_string(), e.position().line().map(|l| l as u32)))?;
        ast.set_source(debug::key(path));
        let mut scope = Scope::new();
        let ran = self.engine.run_ast_with_scope(&mut scope, &ast);
        if !self.active {
            self.st
                .log
                .append(&mut ctx(|c| std::mem::take(&mut c.st.log)))
        }
        ran.map_err(|e| (e.to_string(), error_line(&e)))?;
        let mut defaults: Vec<(String, Dynamic)> = vec![];
        for (n, _, v) in scope.iter() {
            if !defaults.iter().any(|(d, _)| d == n) {
                defaults.push((n.to_string(), v))
            }
        }
        let fns = ast
            .iter_functions()
            .map(|f| (f.name.to_string(), f.params.len()))
            .collect();
        Ok(Compiled { ast, defaults, fns })
    }

    /// Compile if new or changed on disk.
    pub fn refresh(&mut self, path: &str) {
        let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if self.state(|s| s.cache.get(path).is_some_and(|c| c.mtime == mtime)) {
            return;
        }
        let result = self.compile(path).map(Arc::new);
        self.state(|s| {
            if let Err((e, line)) = &result {
                s.log.push((
                    Level::Error,
                    format!("{path}: {e}"),
                    line.map(|line| Loc {
                        path: path.into(),
                        line,
                    }),
                ))
            }
            s.cache.insert(path.into(), Cached { mtime, result });
            s.live.retain(|(_, p), _| p != path);
        })
    }
    /// Call functions on objects' scripts from outside a frame, such as those a UI control asks for.
    pub fn send(
        &mut self,
        scene: &mut Scene,
        input: &Input,
        dt: f32,
        calls: &[crate::canvas::Call],
    ) {
        self.begin(scene, input, dt);
        for c in calls {
            let args: Vec<Dynamic> = c.arg.iter().map(from_field).collect();
            message(&self.engine, c.id, &c.function, &args)
        }
        self.end(scene);
    }
    /// The functions a script has that take this many values, for the event lists of UI controls.
    pub fn functions(&mut self, path: &str, params: usize) -> Vec<String> {
        self.refresh(path);
        let mut v: Vec<String> = self.state(|s| {
            s.cache
                .get(path)
                .and_then(|c| {
                    c.result.as_ref().ok().map(|r| {
                        r.fns
                            .iter()
                            .filter(|f| *f.1 == params)
                            .map(|f| f.0.clone())
                            .collect()
                    })
                })
                .unwrap_or_default()
        });
        v.sort();
        v
    }
    pub fn refresh_all(&mut self) {
        for p in self.st.cache.keys().cloned().collect::<Vec<_>>() {
            self.refresh(&p)
        }
    }

    pub fn error(&self, path: &str) -> Option<&str> {
        self.st
            .cache
            .get(path)?
            .result
            .as_ref()
            .err()
            .map(|s| s.0.as_str())
    }
    /// The last error from loading the saved file, and its line if known.
    pub fn error_at(&self, path: &str) -> Option<(&str, Option<u32>)> {
        self.st
            .cache
            .get(path)?
            .result
            .as_ref()
            .err()
            .map(|s| (s.0.as_str(), s.1))
    }
    /// The first mistake in code that may not be saved yet: line, column (both from 1) and what is wrong.
    pub fn syntax(&self, text: &str) -> Option<(u32, u32, String)> {
        syntax_error(&self.engine, text)
    }
    /// The variables a script exposes to the Inspector.
    pub fn fields(&mut self, path: &str) -> Vec<(String, FieldValue)> {
        if !self.st.cache.contains_key(path) {
            self.refresh(path)
        }
        match &self.st.cache[path].result {
            Ok(c) => c
                .defaults
                .iter()
                .filter_map(|(n, v)| Some((n.clone(), to_field(v)?)))
                .collect(),
            Err(_) => vec![],
        }
    }

    fn begin(&mut self, scene: &mut Scene, input: &Input, dt: f32) {
        self.active = true;
        ctx(|c| {
            c.scene = std::mem::take(scene);
            c.input.clone_from(input);
            c.dt = dt;
            c.depth = 0;
            std::mem::swap(&mut c.st, &mut self.st);
            // Scripts may run on a new thread each frame, so make sure it has its own random seed.
            if c.rng == 0 {
                c.rng = SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .map_or(1, |d| d.as_nanos() as u64)
                    | 1
            }
        });
    }

    fn end(&mut self, scene: &mut Scene) {
        self.settle();
        ctx(|c| {
            *scene = std::mem::take(&mut c.scene);
            std::mem::swap(&mut c.st, &mut self.st);
        });
        self.active = false;
    }

    fn call(&self, key: &Key, name: &str, args: Vec<Dynamic>, force: bool) {
        if let Called::Failed(e) = run_fn(&self.engine, Some(&self.dbg), key, name, args, force) {
            report(key, &e)
        }
    }

    /// Deliver waiting messages and remove what was destroyed.
    fn settle(&self) {
        for _ in 0..100 {
            let (queue, doomed) = ctx(|c| {
                let (t, mut now) = (c.st.time, vec![]);
                c.st.doomed.retain(|(d, at)| {
                    if *at <= t {
                        now.push(d.clone())
                    }
                    *at > t
                });
                (std::mem::take(&mut c.st.queue), now)
            });
            if queue.is_empty() && doomed.is_empty() {
                return;
            }
            for (id, name, args) in queue {
                message(&self.engine, id, &name, &args)
            }
            for d in doomed {
                match d {
                    Doomed::Object(id) => {
                        for i in ctx(|c| c.scene.tree(id)) {
                            for k in scripts_on(i) {
                                self.goodbye(&k)
                            }
                        }
                        ctx(|c| c.scene.delete(id));
                    }
                    Doomed::Part(id, name) => {
                        for k in scripts_on(id) {
                            if file_stem(&k.1) == name || k.1 == name {
                                self.goodbye(&k)
                            }
                        }
                        ctx(|c| {
                            if let Some(o) = c.scene.get_mut(id) {
                                if let Some(i) = o.components.iter().position(|c| c.kind.is(&name))
                                {
                                    o.components.remove(i);
                                }
                            }
                        });
                    }
                }
            }
        }
    }

    fn goodbye(&self, k: &Key) {
        let (on, awake) = ctx(|c| {
            c.st.live.get_mut(k).map_or((false, false), |i| {
                (std::mem::take(&mut i.enabled), std::mem::take(&mut i.awake))
            })
        });
        if on {
            self.call(k, "OnDisable", vec![], true)
        }
        if awake {
            self.call(k, "OnDestroy", vec![], true)
        }
        ctx(|c| {
            c.st.live.remove(k);
            c.st.timers.retain(|t| t.key != *k)
        });
    }

    /// Makes sure every active script has a running copy, and calls Awake, OnEnable, Start and
    /// OnDisable when due.
    fn sync(&mut self) -> Vec<Key> {
        let wanted: Vec<(Id, Script)> = ctx(|c| {
            c.scene
                .objects
                .values()
                .filter(|o| c.scene.is_active(o.id))
                .flat_map(|o| {
                    o.components.iter().filter_map(move |k| match &k.kind {
                        Kind::Script(s) if k.enabled => Some((o.id, s.clone())),
                        _ => None,
                    })
                })
                .collect()
        });
        let keys: Vec<Key> = wanted.iter().map(|(i, s)| (*i, s.path.clone())).collect();
        // Drop scripts whose object or component is gone, but keep merely-inactive ones so they
        // resume.
        let asleep: Vec<Key> = ctx(|c| {
            let scene = &c.scene;
            c.st.live.retain(|k, _| {
                scene.get(k.0).is_some_and(|o| {
                    o.components
                        .iter()
                        .any(|c| matches!(&c.kind, Kind::Script(s) if s.path == k.1))
                })
            });
            let on: HashSet<&Key> = keys.iter().collect();
            c.st.live
                .iter_mut()
                .filter(|(k, i)| i.enabled && !on.contains(k))
                .map(|(k, i)| {
                    i.enabled = false;
                    k.clone()
                })
                .collect()
        });
        for k in asleep {
            self.call(&k, "OnDisable", vec![], true)
        }
        for (id, s) in wanted {
            let key = (id, s.path.clone());
            if ctx(|c| c.st.live.contains_key(&key)) {
                continue;
            }
            if !ctx(|c| c.st.cache.contains_key(&s.path)) {
                self.refresh(&s.path)
            }
            ctx(|c| {
                if let Ok(comp) = &c.st.cache[&s.path].result {
                    let m = fresh(comp, &s);
                    c.st.live.insert(key, Instance::new(m));
                }
            });
        }

        type Flag = fn(&mut Instance) -> &mut bool;
        let due = |k: &Key, flag: Flag| {
            ctx(|c| {
                c.st.live
                    .get_mut(k)
                    .is_some_and(|i| !std::mem::replace(flag(i), true))
            })
        };
        for k in &keys {
            if due(k, |i| &mut i.awake) {
                self.call(k, "Awake", vec![], false)
            }
            if due(k, |i| &mut i.enabled) {
                self.call(k, "OnEnable", vec![], false)
            }
        }
        for k in &keys {
            if due(k, |i| &mut i.started) {
                self.call(k, "Start", vec![], false)
            }
        }
        keys
    }

    pub fn run(&mut self, func: &str, scene: &mut Scene, input: &Input, dt: f32) {
        self.begin(scene, input, dt);
        ctx(|c| {
            c.fixed = func == "FixedUpdate";
            c.gui = func == "OnGUI";
            if c.gui {
                c.st.draws.clear()
            }
        });
        let keys = self.sync();
        if func == "Update" {
            self.mouse();
            self.timers()
        }
        for k in keys {
            if func == "OnGUI" {
                ctx(|c| c.st.style = Style::default())
            }
            self.call(&k, func, vec![], false)
        }
        self.end(scene);
    }

    fn timers(&self) {
        let now = ctx(|c| c.st.time);
        // A timer that fires several times in one frame is capped, so a tiny interval can't hang
        // the game.
        for _ in 0..20 {
            let due: Vec<(Key, String)> = ctx(|c| {
                let mut v = vec![];
                c.st.timers.retain_mut(|t| {
                    if t.at > now {
                        return true;
                    }
                    v.push((t.key.clone(), t.name.clone()));
                    match t.every {
                        Some(e) => {
                            t.at += e.max(0.001);
                            true
                        }
                        None => false,
                    }
                });
                v
            });
            if due.is_empty() {
                return;
            }
            for (k, n) in due {
                self.call(&k, &n, vec![], false)
            }
        }
        ctx(|c| {
            for t in &mut c.st.timers {
                if t.at <= now {
                    t.at = now + t.every.unwrap_or(0.0)
                }
            }
        });
    }

    /// OnMouseDown and friends, for the collider under the pointer.
    fn mouse(&self) {
        let any = ctx(|c| {
            c.st.cache.values().any(|s| {
                s.result
                    .as_ref()
                    .is_ok_and(|r| r.fns.keys().any(|f| f.starts_with("OnMouse")))
            })
        });
        if !any {
            return;
        }
        let (now, was, held, pressed) = ctx(|c| {
            let p = c.input.mouse_pos;
            let inside =
                p.x >= 0.0 && p.y >= 0.0 && p.x <= c.input.screen.x && p.y <= c.input.screen.y;
            let hit = if inside {
                c.scene
                    .main_camera()
                    .and_then(|cam| screen_ray(c, cam, p))
                    .and_then(|(o, d)| {
                        crate::physics::raycast(&c.scene, o, d, 1e6, Default::default())
                            .into_iter()
                            .next()
                    })
                    .map(|h| h.id)
            } else {
                None
            };
            (
                hit,
                std::mem::replace(&mut c.st.hover, hit),
                (c.input.mouse[0], c.input.mouse_prev[0]),
                c.st.pressed,
            )
        });
        let say = |id: Option<Id>, name: &str| {
            if let Some(id) = id {
                for k in scripts_on(id) {
                    self.call(&k, name, vec![], false)
                }
            }
        };
        if now != was {
            say(was, "OnMouseExit");
            say(now, "OnMouseEnter")
        }
        say(now, "OnMouseOver");
        match held {
            (true, false) => {
                ctx(|c| c.st.pressed = now);
                say(now, "OnMouseDown")
            }
            (true, true) => say(pressed, "OnMouseDrag"),
            (false, true) => {
                say(pressed, "OnMouseUp");
                if pressed == now {
                    say(pressed, "OnMouseUpAsButton")
                }
                ctx(|c| c.st.pressed = None);
            }
            _ => {}
        }
    }

    pub fn collisions(&mut self, touches: &[Touch], scene: &mut Scene, input: &Input, dt: f32) {
        if touches.is_empty() {
            return;
        }
        self.begin(scene, input, dt);
        for t in touches {
            let name = match (t.trigger, t.phase) {
                (false, Phase::Enter) => "OnCollisionEnter",
                (false, Phase::Stay) => "OnCollisionStay",
                (false, Phase::Exit) => "OnCollisionExit",
                (true, Phase::Enter) => "OnTriggerEnter",
                (true, Phase::Stay) => "OnTriggerStay",
                (true, Phase::Exit) => "OnTriggerExit",
            };
            for (me, other) in [(t.a, t.b), (t.b, t.a)] {
                for k in scripts_on(me) {
                    self.call(&k, name, vec![Dynamic::from(ObjH(other))], false)
                }
            }
        }
        self.end(scene);
    }

    /// Say goodbye to everything in the old scene and start the next one.
    pub fn change_scene(&mut self, scene: &mut Scene, next: Scene, name: &str, input: &Input) {
        self.begin(scene, input, 0.0);
        let keys: Vec<Key> = ctx(|c| {
            let stay: HashSet<Id> = c
                .scene
                .roots
                .iter()
                .filter(|r| c.scene.get(**r).is_some_and(|o| o.keep))
                .flat_map(|r| c.scene.tree(*r))
                .collect();
            c.st.live
                .keys()
                .filter(|k| !stay.contains(&k.0))
                .cloned()
                .collect()
        });
        for k in keys {
            self.goodbye(&k)
        }
        ctx(|c| {
            c.scene.replace_with(next);
            c.st.scene_name = name.into();
            c.st.level_start = c.st.time;
            (c.st.hover, c.st.pressed) = (None, None);
        });
        self.end(scene);
    }

    /// The game is closing.
    pub fn quit(&mut self, scene: &mut Scene, input: &Input) {
        self.begin(scene, input, 0.0);
        let keys: Vec<Key> = ctx(|c| c.st.live.keys().cloned().collect());
        for k in &keys {
            self.call(k, "OnApplicationQuit", vec![], false)
        }
        for k in &keys {
            self.goodbye(k)
        }
        self.end(scene);
        if let Err(e) = self.st.save_prefs() {
            self.st.log.push((Level::Warn, e, None))
        }
    }
}

/// The line where things really went wrong, not where the failing function was called from.
fn error_line(e: &EvalAltResult) -> Option<u32> {
    let line = |p: rhai::Position| p.line().map(|l| l as u32);
    line(e.unwrap_inner().position()).or_else(|| line(e.position()))
}
fn syntax_error(engine: &Engine, text: &str) -> Option<(u32, u32, String)> {
    let e = engine.compile(text).err()?;
    let p = e.position();
    Some((
        p.line().unwrap_or(1) as u32,
        p.position().unwrap_or(1).max(1) as u32,
        e.err_type().to_string(),
    ))
}
/// `forge3d --check`: report mistakes as file:line:column: error: message.
pub fn check(path: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}:1:1: error: {e}"))?;
    build_engine(Arc::default())
        .compile(text)
        .map(|_| ())
        .map_err(|e| {
            let p = e.position();
            format!(
                "{path}:{}:{}: error: {}",
                p.line().unwrap_or(1),
                p.position().unwrap_or(1).max(1),
                e.err_type()
            )
        })
}

pub const TEMPLATE: &str = r#"// Variables up here show in the Inspector. Use them below as this.speed
let speed = 90.0;

// Runs once, when the game starts
fn Start() {
    Debug.Log("Hello from " + gameObject.name);
}

// Runs every frame
fn Update() {
    transform.Rotate(0, this.speed * Time.deltaTime, 0);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn syntax_mistakes_are_found_while_typing() {
        let h = ScriptHost::new();
        assert_eq!(h.syntax(TEMPLATE), None);
        let (line, col, _) = h.syntax("fn Update() {\n    let a = ;\n}").unwrap();
        assert_eq!((line, col), (2, 13));
        assert!(h.syntax("fn Update() {\n    foo(\n").is_some());
    }
    fn run(
        src: &str,
        frames: usize,
        setup: impl FnOnce(&mut Scene, Id),
    ) -> (Scene, Id, Vec<String>) {
        let p = std::env::temp_dir().join(format!(
            "forge-{:?}-{}.rhai",
            std::thread::current().id(),
            std::process::id()
        ));
        std::fs::write(&p, src).unwrap();
        let path = p.to_string_lossy().into_owned();
        let (mut s, mut h) = (Scene::default(), ScriptHost::new());
        let id = s.create_primitive(MeshKind::Cube);
        s.get_mut(id).unwrap().add(Kind::script(&path));
        setup(&mut s, id);
        let mut input = Input::default();
        input.keys.insert("w".into());
        h.about.scenes = vec!["assets/Scenes/Menu.scene".into()];
        for _ in 0..frames {
            h.run("Update", &mut s, &input, 0.1)
        }
        std::fs::remove_file(p).ok();
        (s, id, h.log.drain(..).map(|l| l.1).collect())
    }

    #[test]
    fn unity_style_api_works() {
        let (s, id, log) = run(
            r#"
            let speed = 2.0; let dir = Vector3(1, 0, 0); let n = 0;
            fn Start() { renderer.color = Color(1, 0, 0); Debug.Log("hi " + gameObject.name); Debug.Log(Vector3.up); }
            fn Update() {
                this.n += 1;
                transform.position += this.dir * this.speed * Time.deltaTime;
                transform.position.y = 3;
                transform.Rotate(0, 10, 0);
                transform.Translate(0, 0, 0);
                if Input.GetKey("W") && this.n == 1 {
                    let c = GameObject.CreatePrimitive("Sphere");
                    c.name = "Ball"; c.transform.position = Vector3(0, 9, 0);
                    c.AddComponent("Rigidbody"); c.rigidbody.velocity = Vector3.up * 2;
                }
                let b = GameObject.Find("Ball");
                if b != () && this.n == 3 { Destroy(b); }
                transform.localScale = Vector3.one * (1 + Mathf.Abs(Mathf.Sin(0)) + Random.Range(0, 0));
            }"#,
            2,
            |_, _| {},
        );
        assert_eq!(log, ["hi Cube", "(0.00, 1.00, 0.00)"]);
        let o = s.get(id).unwrap();
        assert!(
            (o.transform.position - vec3(0.4, 3.0, 0.0)).length() < 1e-4,
            "{:?}",
            o.transform
        );
        assert!((o.transform.euler.y - 20.0).abs() < 0.01);
        assert_eq!(o.renderer().unwrap().color, [1.0, 0.0, 0.0]);
        assert_eq!(s.objects.len(), 2);
    }

    #[test]
    fn inspector_fields_override_defaults() {
        let (s, id, log) = run(
            "let speed = 1.0;\nfn Update() { transform.Translate(this.speed, 0, 0); }",
            1,
            |s, id| {
                for c in &mut s.get_mut(id).unwrap().components {
                    if let Kind::Script(x) = &mut c.kind {
                        x.fields.insert("speed".into(), FieldValue::Float(7.0));
                    }
                }
            },
        );
        assert!(log.is_empty(), "{log:?}");
        assert_eq!(s.get(id).unwrap().transform.position.x, 7.0);
    }

    #[test]
    fn errors_and_endless_loops_are_contained() {
        assert_eq!(run("fn Update() { nope(); }", 3, |_, _| {}).2.len(), 1);
        assert_eq!(run("fn Update() { loop {} }", 2, |_, _| {}).2.len(), 1);
        assert_eq!(run("fn Update( {", 2, |_, _| {}).2.len(), 1);
        let (s, _, log) = run("fn Update() { Destroy(gameObject); }", 2, |_, _| {});
        assert!(s.objects.is_empty() && log.is_empty(), "{log:?}");
    }

    #[test]
    fn debug_functions_work() {
        let p = std::env::temp_dir().join(format!("forge-debug-{}.rhai", std::process::id()));
        std::fs::write(&p, "fn Update() {\n    Debug.DrawLine(Vector3.zero, Vector3.up);\n    Debug.DrawRay(Vector3.zero, Vector3.up, Color(1, 0, 0), 5);\n    Debug.DrawSphere(transform.position, 1);\n    Debug.DrawBox(Vector3.zero, Vector3.one, Color(0, 1, 0));\n    Debug.Watch(\"t\", Time.time);\n    Debug.Assert(1 == 1);\n    Debug.Assert(1 == 2, \"math\");\n    Debug.Break();\n}").unwrap();
        let path = p.to_string_lossy().into_owned();
        let (mut s, mut h) = (Scene::default(), ScriptHost::new());
        let id = s.create_primitive(MeshKind::Cube);
        s.get_mut(id).unwrap().add(Kind::script(&path));
        h.run("Update", &mut s, &Input::default(), 0.1);
        assert_eq!(
            h.log,
            vec![(
                Level::Error,
                "Assertion failed: math".into(),
                Some(Loc {
                    path: debug::key(&path),
                    line: 8
                })
            )]
        );
        assert_eq!(h.lines.len(), 1 + 1 + 72 + 12);
        assert_eq!(h.watches, vec![("Cube: t".to_string(), "0.0".to_string())]);
        assert!(h.pause);
        h.advance(0.1, 0.1);
        assert_eq!(h.lines.len(), 1, "only the 5 second line is left");
        std::fs::write(&p, "fn f() {\n    nope();\n}\nfn Update() { f(); }").unwrap();
        let mut h = ScriptHost::new();
        h.run("Update", &mut s, &Input::default(), 0.1);
        assert_eq!(h.log[0].2.as_ref().map(|l| l.line), Some(2), "{:?}", h.log);
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn template_runs() {
        assert_eq!(run(TEMPLATE, 2, |_, _| {}).2.len(), 1);
    }
}
