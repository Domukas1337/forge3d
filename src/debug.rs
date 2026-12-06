//! The script debugger: breakpoints, stepping and what VS Code or the Debug tab sees while paused.

use crate::{scene::Scene, script::Level};
use rhai::{
    debugger::DebuggerCommand, ASTNode, Dynamic, Engine, EvalAltResult, EvalContext, Position,
    Scope, Stmt,
};
use serde_json::{json, Value};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    sync::{mpsc::Sender, Arc, Condvar, Mutex, MutexGuard},
};

/// A line in a script file.
#[derive(Clone, PartialEq, Debug)]
pub struct Loc {
    pub path: String,
    pub line: u32,
}

/// Where to stop. It can have a condition, or write a message instead of stopping.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Breakpoint {
    pub condition: Option<String>,
    pub log: Option<String>,
}

/// Breakpoints by file, then by line.
pub type Breakpoints = BTreeMap<String, BTreeMap<u32, Breakpoint>>;

/// A variable as shown to the person debugging.
#[derive(Clone, Debug, Default)]
pub struct Var {
    pub name: String,
    pub value: String,
    pub kind: String,
    pub children: Vec<Var>,
}

/// One function on the call stack.
#[derive(Clone, Debug)]
pub struct Frame {
    pub name: String,
    pub path: String,
    pub line: u32,
}

/// A paused script: why it stopped, and what can be seen there.
#[derive(Clone)]
pub struct Stop {
    pub reason: &'static str,
    pub frames: Vec<Frame>,
    pub scopes: Vec<(&'static str, Vec<Var>)>,
    pub scene: Scene,
}

/// How far to run before stopping again.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Run,
    Over,
    Into,
    Out,
}

/// Something to do while a script is paused.
pub enum Cmd {
    Go(Step),
    Eval(String, Sender<Result<Var, String>>),
}

/// Something VS Code asks the editor to do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Control {
    Play,
    Stop,
}

/// What the debugger knows. Shared between threads.
#[derive(Default)]
pub struct State {
    /// Set in VS Code. Forgotten when it disconnects.
    pub remote: Breakpoints,
    /// Set in the editor's own Script tab.
    pub local: Breakpoints,
    pub client: Option<Sender<Value>>,
    pub stopped: Option<Arc<Stop>>,
    pub controls: Vec<Control>,
    /// No project is open, so there is nothing to debug.
    pub closed: bool,
    commands: VecDeque<Cmd>,
    step: Option<(Step, usize)>,
    pause: bool,
    abort: bool,
}

/// The debugger. The game, the editor and VS Code all use the same one.
#[derive(Default)]
pub struct Dbg {
    state: Mutex<State>,
    woken: Condvar,
    /// Asks the editor window to redraw.
    pub wake: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

/// Where the current script call has been: per depth, the last line and the first node seen on it.
#[derive(Default)]
struct Trail(Vec<(u32, usize)>);
thread_local! {
    static MAY_STOP: Cell<bool> = const { Cell::new(false) };
    static IN_CALL: Cell<bool> = const { Cell::new(false) };
    static TRAIL: RefCell<Trail> = RefCell::default();
}

/// Only threads that call this can be paused. The window's own thread must never wait.
pub fn allow_stops() {
    MAY_STOP.set(true)
}

pub fn can_stop() -> bool {
    MAY_STOP.get()
}

/// One spelling per file, so VS Code's absolute paths match the project's relative ones.
pub fn key(path: &str) -> String {
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.into());
    let cwd = std::env::current_dir()
        .and_then(std::fs::canonicalize)
        .unwrap_or_default();
    full.strip_prefix(&cwd)
        .unwrap_or(&full)
        .to_string_lossy()
        .into_owned()
}

pub fn absolute(path: &str) -> String {
    std::fs::canonicalize(path).map_or_else(|_| path.into(), |p| p.to_string_lossy().into_owned())
}

/// Lines of a script where a breakpoint can stop.
pub fn stop_lines(text: &str) -> Vec<u32> {
    let mut en = Engine::new();
    en.set_optimization_level(rhai::OptimizationLevel::None);
    en.set_max_expr_depths(256, 128);
    let mut v = vec![];
    if let Ok(ast) = en.compile(text) {
        // Code outside functions only sets defaults and is never paused.
        ast.clone_functions_only().walk(&mut |p| {
            if let Some(l) = p
                .last()
                .filter(|n| !matches!(n, ASTNode::Stmt(Stmt::Noop(..))))
                .and_then(|n| n.position().line())
            {
                v.push(l as u32)
            }
            true
        });
    }
    v.sort();
    v.dedup();
    v
}

impl Dbg {
    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn wake(&self) {
        if let Ok(w) = self.wake.lock() {
            if let Some(w) = &*w {
                w()
            }
        }
    }

    /// Is there any reason to run scripts under the debugger? If not, they run at full speed.
    pub fn active(&self) -> bool {
        let s = self.lock();
        s.client.is_some()
            || s.pause
            || s.step.is_some()
            || !s.remote.is_empty()
            || !s.local.is_empty()
    }

    pub fn attached(&self) -> bool {
        self.lock().client.is_some()
    }

    pub fn send(&self, kind: &str, body: Value) {
        if let Some(c) = &self.lock().client {
            let _ = c.send(json!({"type": "event", "event": kind, "body": body}));
        }
    }

    pub fn output(&self, level: Level, text: &str, loc: Option<&Loc>) {
        let category = if level == Level::Info {
            "stdout"
        } else {
            "stderr"
        };
        let mut b = json!({"category": category, "output": format!("{text}\n")});
        if let Some(l) = loc {
            b["source"] = json!({"name": l.path.rsplit('/').next(), "path": absolute(&l.path)});
            b["line"] = json!(l.line);
        }
        self.send("output", b);
    }

    /// The project is closing: say goodbye to VS Code and forget its breakpoints.
    pub fn close_project(&self) {
        self.send("terminated", json!({}));
        let mut s = self.lock();
        s.local.clear();
        s.remote.clear();
        s.controls.clear();
        s.closed = true;
    }

    pub fn toggle_local(&self, path: &str, line: u32) {
        let mut s = self.lock();
        let m = s.local.entry(key(path)).or_default();
        if m.remove(&line).is_none() {
            m.insert(line, Breakpoint::default());
        }
        s.local.retain(|_, m| !m.is_empty());
    }

    pub fn breakpoint_lines(&self, path: &str) -> Vec<u32> {
        let (s, k) = (self.lock(), key(path));
        s.local
            .get(&k)
            .into_iter()
            .chain(s.remote.get(&k))
            .flat_map(|m| m.keys().copied())
            .collect()
    }

    /// Stop at the next line any script runs.
    pub fn pause(&self) {
        self.lock().pause = true
    }

    /// Continue or step. Does nothing unless paused.
    pub fn go(&self, step: Step) {
        let mut s = self.lock();
        if s.stopped.is_some() {
            s.commands.push_back(Cmd::Go(step));
            self.woken.notify_all()
        }
    }

    /// Ask for a value while paused. The answer arrives on `to`.
    pub fn eval(&self, expr: String, to: Sender<Result<Var, String>>) {
        let mut s = self.lock();
        if s.stopped.is_some() {
            s.commands.push_back(Cmd::Eval(expr, to));
            self.woken.notify_all()
        } else {
            let _ = to.send(Err("Pause the game first".into()));
        }
    }

    /// Make every running script give up, so the game can end even while paused.
    pub fn abort(&self) {
        self.lock().abort = true;
        self.woken.notify_all()
    }

    /// Forget stepping and pausing left over from the last run.
    pub fn fresh(&self) {
        let mut s = self.lock();
        (s.abort, s.pause, s.step) = (false, false, None);
        s.commands.clear();
        s.stopped = None;
    }

    /// Wraps one call from the engine into a script, e.g. Update.
    pub fn in_call<R>(&self, f: impl FnOnce() -> R) -> R {
        TRAIL.with_borrow_mut(|t| t.0.clear());
        let mut s = self.lock();
        // Finishing a function: "step over" carries on into the next one, "step out" lets go.
        s.step = match s.step {
            Some((Step::Out, _)) => None,
            Some((k, _)) => Some((k, usize::MAX)),
            None => None,
        };
        drop(s);
        IN_CALL.set(true);
        let r = f();
        IN_CALL.set(false);
        r
    }

    /// Decides whether to stop at this line.
    fn visit(
        &self,
        cx: &mut EvalContext,
        node: ASTNode,
        src: Option<&str>,
        pos: Position,
        info: Info,
    ) -> Result<(), Box<EvalAltResult>> {
        if !IN_CALL.get() || !MAY_STOP.get() || matches!(node, ASTNode::Stmt(Stmt::Noop(..))) {
            return Ok(());
        }
        if self.lock().abort {
            return Err(EvalAltResult::ErrorTerminated("the game was stopped".into(), pos).into());
        }
        let (Some(line), Some(src)) = (pos.line(), src) else {
            return Ok(());
        };
        let line = line as u32;
        let depth = cx.debugger().map_or(0, |d| d.call_stack().len());
        let ptr = match node {
            ASTNode::Stmt(s) => s as *const _ as usize,
            ASTNode::Expr(e) => e as *const _ as usize,
            _ => return Ok(()),
        };

        // One stop per line, however many expressions are on it - but a loop coming round again
        // counts.
        let new_line = TRAIL.with_borrow_mut(|t| {
            let deeper = t.0.len() < depth;
            t.0.resize(depth, (0, 0));
            let Some(last) = t.0.last_mut() else {
                return false;
            };
            if deeper || last.0 != line {
                *last = (line, ptr);
                true
            } else {
                last.1 == ptr
            }
        });
        if !new_line {
            return Ok(());
        }

        let (bp, why) = {
            let s = self.lock();
            let bp = [&s.local, &s.remote]
                .into_iter()
                .find_map(|m| m.get(src)?.get(&line).cloned());
            let step = match s.step {
                Some((Step::Into, _)) => true,
                Some((Step::Over, d)) => depth <= d,
                Some((Step::Out, d)) => depth < d,
                _ => false,
            };
            (
                bp,
                if s.pause {
                    Some("pause")
                } else if step {
                    Some("step")
                } else {
                    None
                },
            )
        };
        let mut why = why;
        if let Some(bp) = bp {
            let yes = match &bp.condition {
                None => true,
                Some(c) => match evaluate(cx, c) {
                    Ok(v) => v.as_bool().unwrap_or(false),
                    Err(e) => {
                        self.output(
                            Level::Error,
                            &format!("Breakpoint condition '{c}': {e}"),
                            Some(&Loc {
                                path: src.into(),
                                line,
                            }),
                        );
                        true
                    }
                },
            };
            match (&bp.log, yes) {
                (Some(t), true) => {
                    let t = interpolate(cx, t);
                    self.output(
                        Level::Info,
                        &t,
                        Some(&Loc {
                            path: src.into(),
                            line,
                        }),
                    )
                }
                (None, true) => why = Some("breakpoint"),
                _ => {}
            }
        }
        match why {
            Some(w) => self.wait(cx, w, src, line, depth, pos, info),
            None => Ok(()),
        }
    }

    /// Holds the script here until someone says to go on.
    #[allow(clippy::too_many_arguments)]
    fn wait(
        &self,
        cx: &mut EvalContext,
        reason: &'static str,
        src: &str,
        line: u32,
        depth: usize,
        pos: Position,
        info: Info,
    ) -> Result<(), Box<EvalAltResult>> {
        // Each call on the stack knows where it was called from, which is the line its caller is
        // on.
        let mut frames = vec![];
        let mut at = line;
        for f in cx
            .debugger()
            .map_or(&[][..], |d| d.call_stack())
            .iter()
            .rev()
        {
            frames.push(Frame {
                name: f.fn_name.to_string(),
                path: src.into(),
                line: at,
            });
            at = f.pos.line().unwrap_or(0) as u32;
        }
        let mut locals: Vec<Var> = vec![];
        for (n, _, v) in cx.scope().iter() {
            locals.retain(|l| l.name != n); // hidden by a newer variable with the same name
            locals.push((info.describe)(n, &v, 0));
        }
        let this = cx
            .this_ptr()
            .map_or(vec![], |t| (info.describe)("this", t, 0).children);
        let scopes = vec![
            ("Locals", locals),
            ("this", this),
            ("GameObject", (info.object)()),
        ];
        {
            let mut s = self.lock();
            if s.abort {
                return Err(
                    EvalAltResult::ErrorTerminated("the game was stopped".into(), pos).into(),
                );
            }
            (s.pause, s.step) = (false, None);
            s.commands.clear();
            s.stopped = Some(Arc::new(Stop {
                reason,
                frames,
                scopes,
                scene: (info.scene)(),
            }));
        }
        self.send(
            "stopped",
            json!({"reason": reason, "threadId": 1, "allThreadsStopped": true}),
        );
        self.wake();
        loop {
            let mut s = self.lock();
            while s.commands.is_empty() && !s.abort {
                s = self.woken.wait(s).unwrap_or_else(|e| e.into_inner())
            }
            if s.abort {
                s.stopped = None;
                return Err(
                    EvalAltResult::ErrorTerminated("the game was stopped".into(), pos).into(),
                );
            }
            match s.commands.pop_front() {
                Some(Cmd::Go(k)) => {
                    s.stopped = None;
                    s.step = (k != Step::Run).then_some((k, depth));
                    break;
                }
                Some(Cmd::Eval(e, to)) => {
                    drop(s);
                    let _ = to.send(evaluate(cx, &e).map(|v| (info.describe)(&e, &v, 0)));
                }
                None => {}
            }
        }
        self.send(
            "continued",
            json!({"threadId": 1, "allThreadsContinued": true}),
        );
        self.wake();
        Ok(())
    }
}

/// What the debugger needs to know about the game, supplied by the script host.
#[derive(Clone, Copy)]
pub struct Info {
    pub describe: fn(&str, &Dynamic, usize) -> Var,
    pub object: fn() -> Vec<Var>,
    pub scene: fn() -> Scene,
}

pub fn install(en: &mut Engine, dbg: Arc<Dbg>, info: Info) {
    #[allow(deprecated)]
    en.register_debugger(
        |_, d| d,
        move |mut cx, _, node, src, pos| {
            // "Continue" here means the rest of this call runs at full speed.
            if !IN_CALL.get() || !MAY_STOP.get() || !dbg.active() {
                return Ok(DebuggerCommand::Continue);
            }
            dbg.visit(&mut cx, node, src, pos, info)?;
            Ok(DebuggerCommand::StepInto)
        },
    );
}

/// Work out an expression using the variables visible where the script is paused.
fn evaluate(cx: &EvalContext, expr: &str) -> Result<Dynamic, String> {
    let mut scope = Scope::new();
    for (n, _, v) in cx.scope().iter() {
        scope.push_dynamic(n.to_string(), v.flatten_clone());
    }
    if let Some(t) = cx.this_ptr() {
        scope.push_dynamic("this__", t.flatten_clone());
    }

    // The debugger must not debug itself.
    IN_CALL.set(false);
    let r = cx
        .engine()
        .eval_expression_with_scope::<Dynamic>(&mut scope, &rename_this(expr));
    IN_CALL.set(true);
    r.map_err(|e| {
        if cx.this_ptr().is_none() && e.to_string().contains("this__") {
            "this function has no 'this'".into()
        } else {
            e.to_string()
        }
    })
}

/// `this` only exists inside functions, so expressions use an ordinary variable instead.
fn rename_this(s: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let (mut out, mut quote, mut chars) = (String::new(), None, s.char_indices().peekable());
    while let Some((i, c)) = chars.next() {
        out.push(c);
        match quote {
            Some(q) => {
                if c == '\\' {
                    if let Some((_, n)) = chars.next() {
                        out.push(n)
                    }
                } else if c == q {
                    quote = None
                }
            }
            None if c == '"' || c == '\'' || c == '`' => quote = Some(c),
            None if s[i..].starts_with("this")
                && !s[..i].ends_with(word)
                && !s[i + 4..].starts_with(word) =>
            {
                out.push_str("his__");
                for _ in 0..3 {
                    chars.next();
                }
            }
            None => {}
        }
    }
    out
}

/// Fill in the {expressions} of a VS Code logpoint.
fn interpolate(cx: &EvalContext, text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some((a, b)) = rest.split_once('{') {
        let Some((e, after)) = b.split_once('}') else {
            break;
        };
        out += a;
        out += &evaluate(cx, e).map_or_else(|e| format!("<{e}>"), |v| v.to_string());
        rest = after;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn this_is_renamed_only_as_a_word() {
        assert_eq!(
            rename_this(r#"this.x + thisx + a_this + "this" + (this)"#),
            r#"this__.x + thisx + a_this + "this" + (this__)"#
        );
    }

    #[test]
    fn stop_lines_skip_blanks_and_defaults() {
        assert_eq!(
            stop_lines(
                "let a = 1;\nfn Update() {\n\n    // hi\n    Debug.Log(1);\n    if a {\n        b();\n    }\n}\n"
            ),
            [5, 6, 7]
        );
    }
}
