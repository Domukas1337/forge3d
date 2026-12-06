//! Lets VS Code debug the running game, using its Debug Adapter Protocol over a local socket.

use crate::{debug::*, script::Level};
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{mpsc, Arc},
    time::Duration,
};

pub const PORT: u16 = 7707;

/// Listens on this computer only. Returns the port in use.
pub fn serve(dbg: Arc<Dbg>, port: u16) -> io::Result<u16> {
    let l = TcpListener::bind(("127.0.0.1", port))?;
    let port = l.local_addr()?.port();
    std::thread::Builder::new()
        .name("vscode".into())
        .spawn(move || {
            for s in l.incoming().flatten() {
                let dbg = dbg.clone();
                std::thread::spawn(move || {
                    let _ = session(&dbg, s);
                });
            }
        })?;
    Ok(port)
}

/// The first line must be a DAP header. Anything else (such as a web page poking at the port) is
/// hung up on.
fn read(r: &mut impl BufRead) -> io::Result<Value> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    let mut len = None;
    for n in 0.. {
        let mut line = String::new();
        if r.by_ref().take(256).read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let line = line.trim_end();
        if line.is_empty() && n > 0 {
            break;
        }
        let v = line
            .strip_prefix("Content-Length:")
            .ok_or_else(|| bad("not a debugger"))?;
        len = v.trim().parse::<usize>().ok();
    }
    let len = len
        .filter(|l| *l < 4 << 20)
        .ok_or_else(|| bad("bad length"))?;
    let mut buf = vec![0; len];
    r.read_exact(&mut buf)?;
    Ok(serde_json::from_slice(&buf)?)
}

fn session(dbg: &Dbg, stream: TcpStream) -> io::Result<()> {
    let mut out = stream.try_clone()?;
    let (tx, rx) = mpsc::channel::<Value>();
    std::thread::spawn(move || {
        for (i, mut m) in rx.into_iter().enumerate() {
            m["seq"] = json!(i + 1);
            let text = m.to_string();
            if write!(out, "Content-Length: {}\r\n\r\n{text}", text.len()).is_err() {
                break;
            }
        }
        let _ = out.shutdown(std::net::Shutdown::Both);
    });
    let mut s = Session {
        dbg,
        tx,
        plays: false,
        ours: false,
        vars: vec![],
        shown: None,
    };
    let mut r = BufReader::new(stream);
    while let Ok(m) = read(&mut r) {
        if m["type"] != "request" {
            continue;
        }
        if !s.request(&m) {
            break;
        }
    }
    s.close();
    Ok(())
}

/// Shown on a breakpoint that can never be reached.
const NOTHING_HERE: &str = "Nothing to stop at here. Put it on a line inside a function.";

/// One conversation with VS Code.
struct Session<'a> {
    dbg: &'a Dbg,
    tx: mpsc::Sender<Value>,
    /// VS Code asked for the game to start, so it also ends with VS Code.
    plays: bool,
    ours: bool,
    /// Things VS Code can unfold: number n is at n - 1.
    vars: Vec<Vec<Var>>,
    shown: Option<Arc<Stop>>,
}

impl Session<'_> {
    fn event(&self, name: &str, body: Value) {
        let _ = self
            .tx
            .send(json!({"type": "event", "event": name, "body": body}));
    }

    fn close(&mut self) {
        if !std::mem::take(&mut self.ours) {
            return;
        }
        {
            let mut s = self.dbg.lock();
            s.client = None;
            s.remote.clear();
            if self.plays {
                s.controls.push(Control::Stop)
            }
        }
        self.dbg.go(Step::Run);
        self.dbg.wake();
    }

    fn unfold(&mut self, v: Vec<Var>) -> usize {
        if v.is_empty() {
            return 0;
        }
        self.vars.push(v);
        self.vars.len()
    }

    fn show(&mut self, v: Var) -> Value {
        json!({
            "name": v.name,
            "value": v.value,
            "type": v.kind,
            "variablesReference": self.unfold(v.children),
        })
    }

    /// The paused state. Old variable numbers stop working once the game has moved on.
    fn stop(&mut self) -> Option<Arc<Stop>> {
        let now = self.dbg.lock().stopped.clone();
        if !matches!((&now, &self.shown), (Some(a), Some(b)) if Arc::ptr_eq(a, b)) {
            self.vars.clear();
            self.shown = now.clone();
        }
        now
    }

    /// Returns false when the conversation is over.
    fn request(&mut self, m: &Value) -> bool {
        let cmd = m["command"].as_str().unwrap_or("");
        let a = &m["arguments"];
        let result = self.run(cmd, a);
        let mut reply = json!({
            "type": "response",
            "request_seq": m["seq"],
            "command": cmd,
            "success": result.is_ok(),
        });
        match result {
            Ok(b) => reply["body"] = b,
            Err(e) => reply["message"] = json!(e),
        }
        let ok = reply["success"] == true;
        let _ = self.tx.send(reply);
        // Things that must come after the reply.
        match cmd {
            "attach" | "launch" if ok => self.event("initialized", json!({})),
            "configurationDone" if ok && self.plays => {
                self.dbg.lock().controls.push(Control::Play);
                self.dbg.wake()
            }
            "continue" => self.dbg.go(Step::Run),
            "next" => self.dbg.go(Step::Over),
            "stepIn" => self.dbg.go(Step::Into),
            "stepOut" => self.dbg.go(Step::Out),
            "terminate" => {
                self.close();
                self.event("terminated", json!({}))
            }
            "disconnect" => return false,
            _ => {}
        }
        true
    }

    fn run(&mut self, cmd: &str, a: &Value) -> Result<Value, String> {
        Ok(match cmd {
            "initialize" => json!({
                "supportsConfigurationDoneRequest": true,
                "supportsConditionalBreakpoints": true,
                "supportsLogPoints": true,
                "supportsEvaluateForHovers": true,
                "supportsTerminateRequest": true,
            }),
            "attach" | "launch" => {
                let mut s = self.dbg.lock();
                if s.closed {
                    return Err("Open a project in Forge3D first".into());
                }
                if let Some(want) = a["project"].as_str() {
                    let real = |p: &std::path::Path| std::fs::canonicalize(p).ok();
                    if real(want.as_ref()) != std::env::current_dir().ok().and_then(|d| real(&d)) {
                        return Err(
                            "Forge3D has a different project open. Close that one first.".into(),
                        );
                    }
                }
                if s.client.is_some() {
                    return Err("Forge3D is already being debugged".into());
                }
                s.client = Some(self.tx.clone());
                drop(s);
                self.ours = true;
                self.plays = a["play"].as_bool().unwrap_or(cmd == "launch");
                self.dbg.output(Level::Info, "Connected to Forge3D", None);
                json!({})
            }
            "setBreakpoints" if self.ours => {
                let path = a["source"]["path"].as_str().ok_or("no file given")?;
                let lines = stop_lines(&std::fs::read_to_string(path).unwrap_or_default());
                let mut map = std::collections::BTreeMap::new();
                let mut shown = vec![];
                for b in a["breakpoints"].as_array().into_iter().flatten() {
                    let want = b["line"].as_u64().unwrap_or(0) as u32;
                    let text = |k: &str| {
                        b[k].as_str()
                            .map(str::trim)
                            .filter(|t| !t.is_empty())
                            .map(String::from)
                    };

                    // Blank lines and comments move down to the next line that does something.
                    match lines.iter().find(|l| **l >= want) {
                        Some(&l) => {
                            let breakpoint = Breakpoint {
                                condition: text("condition"),
                                log: text("logMessage"),
                            };
                            map.insert(l, breakpoint);
                            shown.push(json!({"verified": true, "line": l}));
                        }
                        None => shown.push(json!({
                            "verified": false,
                            "line": want,
                            "message": NOTHING_HERE,
                        })),
                    }
                }
                let mut s = self.dbg.lock();
                if map.is_empty() {
                    s.remote.remove(&key(path));
                } else {
                    s.remote.insert(key(path), map);
                }
                json!({"breakpoints": shown})
            }
            "threads" => json!({"threads": [{"id": 1, "name": "Game"}]}),
            "stackTrace" => {
                let frames = self.stop().map_or(vec![], |s| s.frames.clone());
                let list: Vec<_> = frames
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        json!({
                            "id": i + 1, "name": f.name, "line": f.line, "column": 1,
                            "source": {"name": f.path.rsplit('/').next(), "path": absolute(&f.path)},
                        })
                    })
                    .collect();
                json!({"totalFrames": list.len(), "stackFrames": list})
            }
            "scopes" => {
                // Rhai only lets us look inside the function that is running right now.
                let s = self
                    .stop()
                    .filter(|_| a["frameId"].as_u64().unwrap_or(1) == 1);
                let list: Vec<_> = s
                    .map_or(vec![], |s| s.scopes.clone())
                    .into_iter()
                    .map(|(n, v)| json!({"name": n, "variablesReference": self.unfold(v), "expensive": false}))
                    .collect();
                json!({"scopes": list})
            }
            "variables" => {
                self.stop();
                let n = a["variablesReference"].as_u64().unwrap_or(0) as usize;
                let v = n
                    .checked_sub(1)
                    .and_then(|i| self.vars.get(i))
                    .cloned()
                    .unwrap_or_default();
                let list: Vec<_> = v.into_iter().map(|v| self.show(v)).collect();
                json!({"variables": list})
            }
            "evaluate" => {
                self.stop();
                let (tx, rx) = mpsc::channel();
                self.dbg
                    .eval(a["expression"].as_str().unwrap_or("").into(), tx);
                let v = rx
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(|_| "The game did not answer".to_string())??;
                let r = self.show(v);
                json!({
                    "result": r["value"],
                    "type": r["type"],
                    "variablesReference": r["variablesReference"],
                })
            }
            "pause" => {
                self.dbg.pause();
                json!({})
            }
            "continue" => json!({"allThreadsContinued": true}),
            "next"
            | "stepIn"
            | "stepOut"
            | "configurationDone"
            | "disconnect"
            | "terminate"
            | "setExceptionBreakpoints" => json!({}),
            _ => return Err(format!("Forge3D does not support '{cmd}'")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{scene::*, script::*};

    struct Client {
        w: TcpStream,
        r: BufReader<TcpStream>,
        seq: u64,
        events: Vec<Value>,
    }

    impl Client {
        fn new(port: u16) -> Self {
            let w = TcpStream::connect(("127.0.0.1", port)).unwrap();
            w.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            Self {
                r: BufReader::new(w.try_clone().unwrap()),
                w,
                seq: 0,
                events: vec![],
            }
        }

        fn ask(&mut self, cmd: &str, a: Value) -> Value {
            self.seq += 1;
            let t = json!({"seq": self.seq, "type": "request", "command": cmd, "arguments": a})
                .to_string();
            write!(self.w, "Content-Length: {}\r\n\r\n{t}", t.len()).unwrap();
            loop {
                let m = read(&mut self.r).unwrap();
                if m["type"] == "response" {
                    assert_eq!(m["success"], true, "{m}");
                    return m["body"].clone();
                }
                self.events.push(m);
            }
        }

        fn event(&mut self, name: &str) -> Value {
            loop {
                if let Some(i) = self.events.iter().position(|e| e["event"] == name) {
                    return self.events.remove(i)["body"].clone();
                }
                let m = read(&mut self.r).unwrap();
                self.events.push(m);
            }
        }

        fn line(&mut self) -> u64 {
            self.event("stopped");
            self.ask("stackTrace", json!({"threadId": 1}))["stackFrames"][0]["line"]
                .as_u64()
                .unwrap()
        }

        fn eval(&mut self, e: &str) -> String {
            self.ask("evaluate", json!({"expression": e}))["result"]
                .as_str()
                .unwrap()
                .into()
        }
    }

    const SRC: &str = "let n = 0;
fn helper(x) {
    let y = x * 2;
    y + 1
}
fn Update() {
    // comment
    this.n += 1;
    let h = helper(this.n);
    for i in 0..2 {
        Debug.Log(i);
    }
    this.n += h;
}
";
    fn game(
        name: &str,
    ) -> (
        String,
        Arc<Dbg>,
        u16,
        impl FnOnce(usize) -> std::thread::JoinHandle<Vec<String>>,
    ) {
        let path = std::env::temp_dir()
            .join(format!("forge-dap-{name}-{}.rhai", std::process::id()))
            .to_string_lossy()
            .into_owned();
        std::fs::write(&path, SRC).unwrap();
        let dbg = Arc::new(Dbg::default());
        let port = serve(dbg.clone(), 0).unwrap();
        let (p, d) = (path.clone(), dbg.clone());
        (path, dbg, port, move |frames| {
            std::thread::spawn(move || {
                allow_stops();
                let (mut s, mut h) = (Scene::default(), ScriptHost::with_debugger(d));
                let id = s.create_primitive(MeshKind::Cube);
                s.get_mut(id).unwrap().add(Kind::script(&p));
                for _ in 0..frames {
                    h.run("Update", &mut s, &Input::default(), 0.1)
                }
                h.log.drain(..).map(|l| l.1).collect()
            })
        })
    }

    #[test]
    fn a_whole_debugging_session() {
        let (path, dbg, port, start) = game("full");
        let mut c = Client::new(port);
        c.ask("initialize", json!({}));
        c.ask("attach", json!({}));
        c.event("initialized");
        // Line 7 is a comment, so the breakpoint moves to 8.
        let b = c.ask(
            "setBreakpoints",
            json!({"source": {"path": path}, "breakpoints": [{"line": 7}, {"line": 99}]}),
        );
        assert_eq!(
            (
                &b["breakpoints"][0]["line"],
                &b["breakpoints"][1]["verified"]
            ),
            (&json!(8), &json!(false))
        );
        c.ask("configurationDone", json!({}));
        let t = start(2);
        assert_eq!(c.line(), 8);
        c.ask("next", json!({}));
        assert_eq!(c.line(), 9);
        c.ask("stepIn", json!({}));
        assert_eq!(c.line(), 3);
        let f = c.ask("stackTrace", json!({}));
        assert_eq!(
            (&f["stackFrames"][1]["name"], &f["stackFrames"][1]["line"]),
            (&json!("Update"), &json!(9))
        );
        let sc = c.ask("scopes", json!({"frameId": 1}));
        let v = c.ask(
            "variables",
            json!({"variablesReference": sc["scopes"][0]["variablesReference"]}),
        );
        assert_eq!(
            (&v["variables"][0]["name"], &v["variables"][0]["value"]),
            (&json!("x"), &json!("1")),
            "{v}"
        );
        assert_eq!(c.eval("x + 10"), "11");
        assert_eq!(c.eval("gameObject.name"), "\"Cube\"");
        c.ask("stepOut", json!({}));
        let l = c.line();
        assert!(l == 9 || l == 10, "{l}");
        c.ask("continue", json!({}));
        // Second frame: n is 1 + 3, and the breakpoint hits before adding 1.
        assert_eq!(c.line(), 8);
        assert_eq!(c.eval("this.n"), "4");
        c.ask("disconnect", json!({}));
        assert_eq!(t.join().unwrap(), ["0", "1", "0", "1"]);
        assert!(!dbg.active());
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn loops_conditions_and_logpoints() {
        let (path, _, port, start) = game("cond");
        let mut c = Client::new(port);
        c.ask("attach", json!({}));
        c.ask(
            "setBreakpoints",
            json!({"source": {"path": path}, "breakpoints": [
            {"line": 11}, {"line": 13, "condition": "h > 100"}, {"line": 9, "logMessage": "n={this.n}"}]}),
        );
        let t = start(1);
        for i in ["0", "1"] {
            assert_eq!(c.line(), 11);
            assert_eq!(c.eval("i"), i);
            c.ask("continue", json!({}));
        }
        t.join().unwrap();
        c.event("output"); // "Connected"
        assert_eq!(c.event("output")["output"], "n=1\n");
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn stopping_the_game_frees_a_paused_script() {
        let (path, dbg, port, start) = game("abort");
        let mut c = Client::new(port);
        c.ask("attach", json!({}));
        c.ask("pause", json!({}));
        let t = start(1);
        c.line();
        dbg.abort();
        t.join().unwrap();
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn web_pages_are_hung_up_on() {
        let (path, dbg, port, _) = game("web");
        let body = r#"{"seq":1,"type":"request","command":"attach","arguments":{}}"#;
        let mut w = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            w,
            "POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        w.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut s = vec![];
        let _ = w.read_to_end(&mut s);
        assert!(s.is_empty() && !dbg.attached());
        std::fs::remove_file(path).ok();
    }
}
