//! One running game. The editor's Play mode and built games both use this.

use crate::{canvas, physics::Physics, scene::*, script::*};
use eframe::egui::{self, pos2, Color32, Rect, Ui};
use std::time::Instant;

/// Everything that moves while the game plays, so a paused script can hold on to it in its own
/// thread.
pub struct Sim {
    pub scene: Scene,
    pub scripts: ScriptHost,
    pub physics: Physics,
    pub input: Input,
    pub accum: f32,
    pub stats: Stats,
}

/// How long the last frame took, in milliseconds.
#[derive(Clone, Copy, Default)]
pub struct Stats {
    pub scripts: f32,
    pub physics: f32,
}

impl Sim {
    /// `real` is how long the frame took; Time.timeScale is applied here.
    pub fn tick(&mut self, real: f32) {
        self.stats = Stats::default();
        let ms = |t: Instant| t.elapsed().as_secs_f32() * 1000.0;
        let dt = real * self.scripts.time_scale.unwrap_or(1.0);
        self.scripts.advance(dt, real);
        self.accum += dt;
        let mut n = 0;
        while self.accum >= Physics::STEP && n < 5 {
            self.accum -= Physics::STEP;
            n += 1;
            let t = Instant::now();
            self.scripts
                .run("FixedUpdate", &mut self.scene, &self.input, Physics::STEP);
            self.stats.scripts += ms(t);
            let t = Instant::now();
            let touches = self.physics.step(&mut self.scene);
            self.stats.physics += ms(t);
            let t = Instant::now();
            self.scripts
                .collisions(&touches, &mut self.scene, &self.input, Physics::STEP);
            self.stats.scripts += ms(t);
        }
        if n == 5 {
            self.accum = 0.0
        } // can't keep up: drop time instead of spiralling
        let t = Instant::now();
        // UI buttons are clicked before Update, like Unity's event system.
        let clicks = canvas::interact(&mut self.scene, &self.input);
        if !clicks.is_empty() {
            self.scripts.send(&mut self.scene, &self.input, dt, &clicks)
        }
        for f in ["Update", "LateUpdate", "OnGUI"] {
            self.scripts.run(f, &mut self.scene, &self.input, dt)
        }
        self.particles(dt);
        if let Some(path) = self.scripts.load.take() {
            match Scene::load(&path) {
                Ok(next) => {
                    self.scripts
                        .change_scene(&mut self.scene, next, &file_stem(&path), &self.input)
                }
                Err(e) => self.scripts.log.push((
                    Level::Error,
                    format!("Could not load the scene {path}: {e}"),
                    None,
                )),
            }
        }
        self.stats.scripts += ms(t);
    }

    fn particles(&mut self, dt: f32) {
        let ids: Vec<Id> = self
            .scene
            .objects
            .values()
            .filter(|o| o.particles().is_some() && self.scene.is_active(o.id))
            .map(|o| o.id)
            .collect();
        for id in ids {
            let (p, q, g) = (
                self.scene.world_position(id),
                self.scene.world_rotation(id),
                self.scene.gravity,
            );
            if let Some(s) = self.scene.get_mut(id).and_then(|o| o.particles_mut()) {
                if s.seed == 0 {
                    s.seed = id.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1
                }
                s.tick(dt, p, q, g)
            }
        }
    }
}

/// Compile every script up front, so objects made while playing are ready at once.
pub fn warm_up(host: &mut ScriptHost) {
    for e in std::fs::read_dir("assets/Scripts")
        .into_iter()
        .flatten()
        .flatten()
    {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.ends_with(".rhai") {
            host.refresh(&format!("assets/Scripts/{n}"))
        }
    }
}

pub fn read_input(
    ctx: &egui::Context,
    old: Input,
    rect: Rect,
    focus: bool,
    locked: bool,
    dt: f32,
) -> Input {
    ctx.input(|i| {
        let mut n = Input {
            prev: old.keys,
            mouse_prev: old.mouse,
            press_pos: old.press_pos,
            mouse_pos: old.mouse_pos,
            ..Default::default()
        };
        if rect.is_positive() {
            n.screen = glam::vec2(rect.width(), rect.height())
        } else {
            n.screen = old.screen
        }
        if let Some(p) = i
            .pointer
            .latest_pos()
            .filter(|_| rect.is_positive() && !locked)
        {
            n.mouse_pos = glam::vec2(p.x - rect.left(), rect.bottom() - p.y)
        }
        if focus {
            n.keys = i
                .keys_down
                .iter()
                .map(|k| k.name().to_lowercase())
                .collect();
            for (on, name) in [
                (i.modifiers.shift, "shift"),
                (i.modifiers.ctrl, "ctrl"),
                (i.modifiers.alt, "alt"),
            ] {
                if on {
                    n.keys.insert(name.into());
                }
            }
            n.mouse = [
                i.pointer.primary_down(),
                i.pointer.secondary_down(),
                i.pointer.middle_down(),
            ];
            n.mouse_delta = glam::vec2(i.pointer.delta().x, i.pointer.delta().y);
            let mut raw = None;
            for e in &i.events {
                match e {
                    egui::Event::MouseMoved(d) => raw = Some(raw.unwrap_or(egui::Vec2::ZERO) + *d),
                    egui::Event::Text(t) => n.text += t,
                    egui::Event::Key {
                        key: egui::Key::Backspace,
                        pressed: true,
                        ..
                    } => n.text.push('\u{8}'),
                    egui::Event::MouseWheel { unit, delta, .. } => {
                        n.scroll += if *unit == egui::MouseWheelUnit::Point {
                            delta.y / 40.0
                        } else {
                            delta.y
                        }
                    }
                    _ => {}
                }
            }

            // A locked pointer stays still, so use the movement of the mouse itself.
            if let (true, Some(d)) = (locked, raw) {
                n.mouse_delta = glam::vec2(d.x, d.y)
            }
            if n.mouse[0] && !n.mouse_prev[0] {
                n.press_pos = n.mouse_pos
            }
        }
        n.ease(old.smooth, dt);
        n
    })
}

/// Hide or lock the pointer as the game asks. `last` remembers what was done.
pub fn cursor(ctx: &egui::Context, locked: bool, hidden: bool, last: &mut (bool, bool)) {
    let want = (locked, hidden || locked);
    if want.0 != last.0 {
        let grab = if !locked {
            egui::CursorGrab::None
        } else if cfg!(windows) || std::env::var_os("WAYLAND_DISPLAY").is_none() {
            egui::CursorGrab::Confined
        } else {
            egui::CursorGrab::Locked
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::CursorGrab(grab));
    }
    if want.1 != last.1 {
        ctx.send_viewport_cmd(egui::ViewportCommand::CursorVisible(!want.1))
    }
    *last = want;
}
/// Show the scene's UI, then what OnGUI drew on top.
pub fn draw_ui(
    ui: &Ui,
    rect: Rect,
    scene: &Scene,
    gui: &[Draw],
    mut picture: impl FnMut(&str) -> Option<egui::TextureId>,
) {
    let placed = canvas::layout(scene, glam::vec2(rect.width(), rect.height()));
    draw_gui(ui, rect, &canvas::draws(scene, &placed), &mut picture);
    draw_gui(ui, rect, gui, picture);
}
/// Show what OnGUI drew.
pub fn draw_gui(
    ui: &Ui,
    rect: Rect,
    draws: &[Draw],
    mut picture: impl FnMut(&str) -> Option<egui::TextureId>,
) {
    let paint = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let col = |c: glam::Vec3, a: f32| {
        Color32::from(egui::Rgba::from_rgba_unmultiplied(
            c.x,
            c.y,
            c.z,
            a.clamp(0.0, 1.0),
        ))
    };
    let area =
        |v: &glam::Vec4| Rect::from_min_size(rect.min + egui::vec2(v.x, v.y), egui::vec2(v.z, v.w));
    for d in draws {
        match d {
            Draw::Fill(r, c, a) => {
                paint.rect_filled(area(r), 2.0, col(*c, *a));
            }
            Draw::Frame(r, c) => {
                paint.rect_stroke(
                    area(r),
                    2.0,
                    egui::Stroke::new(1.0_f32, col(*c, 1.0)),
                    egui::StrokeKind::Inside,
                );
            }
            Draw::Image(r, path, c, a) => {
                if let Some(t) = picture(path) {
                    paint.image(
                        t,
                        area(r),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        col(*c, *a),
                    );
                }
            }
            Draw::Text {
                at,
                text,
                size,
                color,
                align,
            } => {
                let r = area(at);
                let g = paint.layout(
                    text.clone(),
                    egui::FontId::proportional(*size),
                    col(*color, 1.0),
                    r.width().max(1.0),
                );
                // One line sits in the middle of its box. More lines start at the top.
                let y = if g.rows.len() > 1 {
                    r.top()
                } else {
                    r.center().y - g.size().y / 2.0
                };
                let x = match align {
                    'c' => r.center().x - g.size().x / 2.0,
                    'r' => r.right() - g.size().x,
                    _ => r.left(),
                };
                paint.galley(pos2(x, y), g, Color32::WHITE);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Plays a few frames of a small project made of these scripts and scenes.
    fn sim(
        scripts: &[(&str, &str)],
        setup: impl FnOnce(&mut Scene, &dyn Fn(&str) -> String),
    ) -> Sim {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "forge-game-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |n: &str| dir.join(format!("{n}.rhai")).to_string_lossy().into_owned();
        let mut s = Sim {
            scene: Scene::default(),
            scripts: ScriptHost::new(),
            physics: Physics::new(),
            input: Input {
                screen: glam::vec2(800.0, 600.0),
                ..Default::default()
            },
            accum: 0.0,
            stats: Stats::default(),
        };
        for (n, t) in scripts {
            std::fs::write(path(n), t).unwrap();
            s.scripts.refresh(&path(n))
        }
        setup(&mut s.scene, &path);
        s
    }

    fn logs(s: &Sim) -> Vec<&str> {
        s.scripts.log.iter().map(|l| l.1.as_str()).collect()
    }

    #[test]
    fn callbacks_come_in_unitys_order() {
        let mut s = sim(
            &[(
                "Life",
                r#"
            let n = 0;
            fn Awake() { Debug.Log("awake"); } fn OnEnable() { Debug.Log("enable"); } fn Start() { Debug.Log("start"); }
            fn FixedUpdate() { if this.n == 0 { Debug.Log("fixed"); } }
            fn Update() { this.n += 1; if this.n == 1 { Debug.Log("update"); } if this.n == 3 { gameObject.SetActive(false); } }
            fn LateUpdate() { if this.n == 1 { Debug.Log("late"); } }
            fn OnGUI() { if this.n == 1 { Debug.Log("gui"); GUI.Label(Rect(0, 0, 10, 10), "x"); } if this.n == 5 { Destroy(gameObject); } }
            fn OnDisable() { Debug.Log("disable"); } fn OnDestroy() { Debug.Log("destroy"); }"#,
            )],
            |s, p| {
                let i = s.create("A", vec![Kind::script(&p("Life"))]);
                assert_eq!(i, 1)
            },
        );
        for _ in 0..4 {
            s.tick(0.02)
        }
        assert_eq!(
            logs(&s),
            ["awake", "enable", "start", "fixed", "update", "late", "gui", "disable"]
        );
        s.scene.get_mut(1).unwrap().active = true;
        s.scripts.log.clear();
        for _ in 0..3 {
            s.tick(0.02)
        }
        assert_eq!(logs(&s), ["enable", "disable", "destroy"]);
        assert!(s.scene.objects.is_empty());
    }

    #[test]
    fn scripts_can_use_each_other() {
        let mut s = sim(&[
            ("Enemy", "let health = 10; let pal = ();\nfn TakeDamage(n) { this.health -= n; if this.health <= 0 { Destroy(gameObject); } }\nfn Add(a, b) { return a + b + this.health; }\nfn Back() { GameObject.Find(\"Hero\").SendMessage(\"Hit\"); }"),
            ("Hero", r#"
                let hits = 0; let t = 0;
                fn Start() {
                    let e = GameObject.Find("Enemy").GetComponent("Enemy");
                    Debug.Log(e.health); e.health = 7; Debug.Log(e.Call("Add", 1, 2));
                    GameObject.Find("Enemy").SendMessage("Back");
                    Debug.Log(this.hits);
                    let copy = Instantiate(GameObject.Find("Enemy"), Vector3(5, 0, 0));
                    let c = copy.GetComponent("Enemy"); c.health = 1;
                    copy.SendMessage("TakeDamage", 1);
                    Invoke("Later", 0.05); InvokeRepeating("Tick", 0.0, 0.02);
                    Debug.Log(GameObject.Find("Enemy").GetComponent("Light") == ());
                }
                fn Hit() { this.hits += 1; }
                fn Later() { Debug.Log("later " + this.hits); CancelInvoke("Tick"); Debug.Log(IsInvoking("Tick")); }
                fn Tick() { this.t += 1; }"#)],
            |s, p| { s.create("Enemy", vec![Kind::script(&p("Enemy"))]); s.create("Hero", vec![Kind::script(&p("Hero"))]); });
        for _ in 0..10 {
            s.tick(0.02)
        }

        // The message back arrives once Start is over.
        assert_eq!(logs(&s), ["10", "10", "0", "true", "later 1", "false"]);
        assert_eq!(
            s.scene.objects.len(),
            2,
            "the copy died, the original lives"
        );
    }

    #[test]
    fn unity_functions_give_unitys_answers() {
        let mut s = sim(
            &[(
                "T",
                r##"
            fn eq(a, b, what) { if a != b { Debug.Log(what + ": " + a + " is not " + b); } }
            fn near(a, b, what) { if !Mathf.Approximately(Mathf.Round(a * 1000.0), Mathf.Round(b * 1000.0)) { Debug.Log(what + ": " + a + " is not " + b); } }
            fn Start() {
                eq(Vector3.Cross(Vector3.right, Vector3.up), Vector3.forward, "cross");
                near(Vector3.Angle(Vector3.up, Vector3.right), 90.0, "angle");
                near(Vector3.SignedAngle(Vector3.forward, Vector3.right, Vector3.up), 90.0, "signed");
                eq(Vector3.Reflect(Vector3(1, -1, 0), Vector3.up), Vector3(1, 1, 0), "reflect");
                eq(Vector3.MoveTowards(Vector3.zero, Vector3(10, 0, 0), 3), Vector3(3, 0, 0), "towards");
                eq(Vector3.ClampMagnitude(Vector3(9, 0, 0), 2), Vector3(2, 0, 0), "clampmag");
                eq(Quaternion.Euler(0, 90, 0) * Vector3.forward, Vector3.right, "euler");
                eq(Quaternion.LookRotation(Vector3.right) * Vector3.forward, Vector3.right, "look");
                eq(Quaternion.AngleAxis(90, Vector3.up) * Vector3.forward, Vector3.right, "axis");
                near(Quaternion.Angle(Quaternion.identity, Quaternion.Euler(0, 30, 0)), 30.0, "qangle");
                eq(Quaternion.Slerp(Quaternion.identity, Quaternion.Euler(0, 90, 0), 0.5) == Quaternion.Euler(0, 45, 0), true, "slerp");
                eq(Mathf.Clamp(5, 0, 3), 3, "clamp"); eq(Mathf.Max(1, 2), 2, "max"); eq(Mathf.FloorToInt(-1.5), -2, "floor");
                near(Mathf.DeltaAngle(350, 10), 20.0, "delta"); near(Mathf.PingPong(3, 2), 1.0, "pingpong"); near(Mathf.Repeat(-1, 3), 2.0, "repeat");
                near(Mathf.InverseLerp(10, 20, 15), 0.5, "inv"); near(Mathf.LerpAngle(350, 10, 0.5), 360.0, "lerpangle"); near(Mathf.SmoothStep(0, 1, 0.5), 0.5, "smooth");
                let r = Random.Range(0, 3); eq(type_of(r), "i64", "range"); eq(r >= 0 && r < 3, true, "range2");
                let n = Mathf.PerlinNoise(1.3, 2.7); eq(n >= 0.0 && n <= 1.0, true, "noise");
                let a = GameObject("A"); let b = GameObject("B");
                a.transform.position = Vector3(1, 2, 3); a.transform.eulerAngles = Vector3(0, 90, 0);
                b.transform.SetParent(a.transform, false); b.transform.localPosition = Vector3(0, 0, 2);
                eq(b.transform.position, Vector3(3, 2, 3), "child"); eq(a.transform.childCount, 1, "count"); eq(a.transform.GetChild(0).name, "B", "getchild");
                eq(a.transform.Find("B").gameObject == b, true, "find"); eq(b.transform.root == a.transform, true, "root"); eq(b.transform.IsChildOf(a.transform), true, "ischild");
                eq(a.transform.TransformPoint(Vector3(0, 0, 2)), Vector3(3, 2, 3), "point"); eq(a.transform.InverseTransformPoint(Vector3(3, 2, 3)), Vector3(0, 0, 2), "inverse");
                eq(GameObject.Find("A/B") == b, true, "path");
                b.transform.parent = (); eq(b.transform.parent, (), "noparent");
                b.transform.position = Vector3(1, 0, 0); b.transform.RotateAround(Vector3.zero, Vector3.up, 90); eq(b.transform.position, Vector3(0, 0, -1), "around");
                b.transform.forward = Vector3.right; eq(b.transform.forward, Vector3.right, "forward");
                b.tag = "Enemy"; eq(b.CompareTag("Enemy"), true, "tag"); eq(GameObject.FindWithTag("Enemy") == b, true, "withtag"); eq(GameObject.FindGameObjectsWithTag("Enemy").len(), 1, "tags");
                b.layer = 4; b.AddComponent("SphereCollider"); let rb = b.AddComponent("Rigidbody"); rb.mass = 3; eq(b.GetComponent("Rigidbody").mass, 3.0, "mass");
                b.transform.position = Vector3(0, 0, 5);
                let hit = Physics.Raycast(Vector3.zero, Vector3.forward, 10, 1 << 4);
                near(hit.distance, 4.5, "ray"); eq(hit.gameObject == b, true, "rayobj"); eq(Physics.Raycast(Vector3.zero, Vector3.forward, 10, 1 << 2), (), "mask"); eq(hit.collider.CompareTag("Enemy"), true, "coltag");
                eq(Physics.OverlapSphere(Vector3(0, 0, 5), 1).len(), 1, "overlap"); eq(Physics.CheckSphere(Vector3(50, 0, 5), 1), false, "check");
                let cam = GameObject("Cam"); cam.AddComponent("Camera"); let c = Camera.main;
                let sp = c.WorldToScreenPoint(Vector3(0, 0, 5)); near(sp.x, 400.0, "sx"); near(sp.y, 300.0, "sy"); near(sp.z, 5.0, "sz");
                eq(Vector3.Distance(c.ScreenToWorldPoint(Vector3(400, 300, 5)), Vector3(0, 0, 5)) < 0.01, true, "stw");
                let rh = Physics.Raycast(c.ScreenPointToRay(Vector3(400, 300, 0))); eq(rh.gameObject == b, true, "camray");
                c.orthographic = true; c.orthographicSize = 3; near(c.WorldToScreenPoint(Vector3(0, 3, 5)).y, 600.0, "ortho"); 
                PlayerPrefs.SetInt("hi", 4); eq(PlayerPrefs.GetInt("hi"), 4, "prefs"); eq(PlayerPrefs.GetInt("no", 9), 9, "prefs2"); eq(PlayerPrefs.HasKey("no"), false, "prefs3");
                let sd = Vector3.SmoothDamp(Vector3.zero, Vector3.one, Vector3.zero, 0.3); eq(sd.value.x >= 0.0, true, "damp");
                eq(KeyCode.Space, "Space", "keycode"); eq(Space.World, "World", "space");
                Destroy(b.rigidbody); eq(Exists(b), true, "exists"); eq(Exists(hit.collider), true, "exists2");
                RenderSettings.fog = true; Physics.gravity = Vector3(0, -1, 0); Time.timeScale = 0.5; Cursor.lockState = CursorLockMode.Locked;
                let lost = GameObject.Find("Nope"); eq(lost, (), "lost");
                a.transform.Translate(Vector3.up, Space.World); a.transform.Rotate(Vector3.up, 45); a.transform.LookAt(b.transform);
                Debug.Log(b); 
            }
            fn Update() { if Time.frameCount == 3 { Debug.Log(GameObject.Find("B").GetComponent("Rigidbody") == ()); } }"##,
            )],
            |s, p| {
                s.create("T", vec![Kind::script(&p("T"))]);
            },
        );
        for _ in 0..4 {
            s.tick(0.02)
        }
        assert_eq!(logs(&s), ["B (GameObject)", "true"]);
        assert!(s.scene.env.fog && s.scene.gravity.y == -1.0 && s.scripts.locked);
        assert!(
            (s.scripts.time - 0.05).abs() < 1e-4,
            "half speed: {}",
            s.scripts.time
        );
    }

    #[test]
    fn buttons_and_mouse_events() {
        let mut s = sim(&[("G", r#"
            let name = ""; let on = false; let v = 0.0;
            fn OnGUI() { if GUI.Button(Rect(10, 10, 100, 30), "Play") { Debug.Log("clicked"); } this.v = GUI.HorizontalSlider(Rect(10, 60, 100, 20), this.v, 0, 10); this.name = GUI.TextField(Rect(10, 100, 100, 20), this.name); this.on = GUI.Toggle(Rect(10, 140, 100, 20), this.on, "t"); }
            fn Update() { if Input.GetButtonDown("Fire1") { Debug.Log("fire"); } if Input.GetKeyDown(KeyCode.LeftShift) { Debug.Log("shift"); } }"#),
            ("M", "fn OnMouseEnter() { Debug.Log(\"enter\"); } fn OnMouseDown() { Debug.Log(\"down\"); } fn OnMouseUpAsButton() { Debug.Log(\"up\"); } fn OnMouseExit() { Debug.Log(\"exit\"); }")],
            |s, p| {
                s.create("G", vec![Kind::script(&p("G"))]);
                s.create("Cam", vec![Kind::camera()]);
                let c = s.create_primitive(MeshKind::Cube);
                s.get_mut(c).unwrap().transform.position.z = 5.0;
                s.get_mut(c).unwrap().add(Kind::script(&p("M")));
            });
        let mut go = |x: f32, y: f32, down: bool, text: &str| {
            let (pos, was) = (glam::vec2(x, 600.0 - y), s.input.mouse[0]);
            s.input.mouse_prev = s.input.mouse;
            s.input.mouse[0] = down;
            s.input.mouse_pos = pos;
            if down && !was {
                s.input.press_pos = pos
            }
            s.input.text = text.into();
            s.tick(0.02);
            let l = s.scripts.log.drain(..).map(|l| l.1).collect::<Vec<_>>();
            (
                l,
                s.scripts
                    .live
                    .values()
                    .next()
                    .map(|i| i.this.to_string())
                    .unwrap(),
            )
        };
        assert!(go(50.0, 20.0, false, "").0.is_empty());
        assert_eq!(go(50.0, 20.0, true, "").0, ["fire"]);
        assert_eq!(go(50.0, 20.0, false, "").0, ["clicked"]);
        go(60.0, 70.0, true, "");
        assert!(go(60.0, 70.0, false, "").1.contains("5.0"));
        go(60.0, 110.0, true, "");
        assert!(go(60.0, 110.0, false, "hey!\u{8}").1.contains("hey"));
        go(15.0, 145.0, true, "");
        assert!(go(15.0, 145.0, false, "").1.contains("true"));
        assert_eq!(go(400.0, 300.0, false, "").0, ["enter"]);
        assert_eq!(go(400.0, 300.0, true, "").0, ["down", "fire"]);
        assert_eq!(go(400.0, 300.0, false, "").0, ["up"]);
        assert_eq!(go(700.0, 500.0, false, "").0, ["exit"]);
    }

    #[test]
    fn touching_messages_and_particles() {
        let mut s = sim(
            &[(
                "C",
                r#"fn OnCollisionEnter(o) { Debug.Log("in " + o.gameObject.name); } fn OnTriggerEnter(o) { Debug.Log("trigger " + o.name); } fn OnTriggerExit() { Debug.Log("out"); }"#,
            )],
            |s, p| {
                s.create_primitive(MeshKind::Plane);
                let t = s.create(
                    "Zone",
                    vec![Kind::collider(ColliderShape::Box {
                        size: glam::Vec3::ONE,
                    })],
                );
                s.get_mut(t).unwrap().collider_mut().unwrap().is_trigger = true;
                s.get_mut(t).unwrap().transform.position.y = 4.0;
                let b = s.create_primitive(MeshKind::Sphere);
                let o = s.get_mut(b).unwrap();
                o.transform.position.y = 6.0;
                o.add(Kind::rigidbody());
                o.add(Kind::script(&p("C")));
                s.create("Smoke", vec![Kind::particles()]);
            },
        );
        for _ in 0..100 {
            s.tick(0.02)
        }
        assert_eq!(logs(&s), ["trigger Zone", "out", "in Plane"]);
        let n = s
            .scene
            .objects
            .values()
            .find_map(|o| o.particles())
            .unwrap()
            .live
            .len();
        assert!((20..50).contains(&n), "{n} particles");
    }

    #[test]
    fn scenes_change_and_chosen_objects_stay() {
        let mut s = sim(
            &[
                (
                    "S",
                    "fn Start() { DontDestroyOnLoad(gameObject); Debug.Log(\"start\"); }",
                ),
                ("D", "fn OnDestroy() { Debug.Log(\"bye\"); }"),
            ],
            |s, p| {
                s.create("Keep", vec![Kind::script(&p("S"))]);
                s.create("Go", vec![Kind::script(&p("D"))]);
            },
        );
        s.tick(0.02);
        let f = std::env::temp_dir().join(format!("forge-next-{}.scene", std::process::id()));
        Scene::new_default().save(&f.to_string_lossy()).unwrap();
        s.scripts.load = Some(f.to_string_lossy().into_owned());
        for _ in 0..3 {
            s.tick(0.02)
        }
        std::fs::remove_file(f).ok();
        assert_eq!(logs(&s), ["start", "bye"]);
        assert_eq!(s.scene.objects.len(), 3);
        assert!(s.scene.find("Keep").is_some() && s.scene.main_camera().is_some());
    }
}
