//! The list of everything scripts can use.
//! Suggestions and the documentation page both come from `docs/api.txt`.

use std::sync::OnceLock;

/// One function or property scripts can use.
pub struct Entry {
    pub sig: &'static str,
    pub text: &'static str,
}

impl Entry {
    pub fn name(&self) -> &'static str {
        self.sig.split('(').next().unwrap_or(self.sig)
    }

    /// None for a property. For a function, whether it takes anything.
    pub fn params(&self) -> Option<bool> {
        self.sig.split_once('(').map(|p| p.1 != ")")
    }
}

/// A group of entries, such as everything on `Input`.
pub struct Section {
    pub owner: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    pub text: &'static str,
    pub entries: Vec<Entry>,
}

pub fn sections() -> &'static [Section] {
    static S: OnceLock<Vec<Section>> = OnceLock::new();
    S.get_or_init(|| {
        let mut v: Vec<Section> = vec![];
        for l in include_str!("docs/api.txt")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
        {
            if let Some(h) = l.strip_prefix('#') {
                let p: Vec<&str> = h.split('|').map(str::trim).collect();
                v.push(Section {
                    owner: p[0],
                    title: p[1],
                    group: p[2],
                    text: p[3],
                    entries: vec![],
                });
            } else if let (Some((sig, text)), Some(s)) = (l.split_once(" ~ "), v.last_mut()) {
                s.entries.push(Entry { sig, text })
            }
        }
        v
    })
}

pub fn owner(name: &str) -> &'static [Entry] {
    sections()
        .iter()
        .find(|s| s.owner == name)
        .map_or(&[], |s| &s.entries)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Escaped text, with `code` marked.
fn rich(s: &str) -> String {
    esc(s)
        .split('`')
        .enumerate()
        .map(|(i, p)| {
            if i % 2 == 1 {
                format!("<code>{p}</code>")
            } else {
                p.into()
            }
        })
        .collect()
}

/// The content of the documentation page.
pub fn content() -> String {
    let (mut nav, mut body, mut group) = (String::new(), String::new(), "");
    let count: usize = sections().iter().map(|s| s.entries.len()).sum();
    for s in sections() {
        let id: String = s
            .title
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '-' })
            .collect::<String>()
            .trim_matches('-')
            .replace("--", "-");
        if s.group != group {
            if !group.is_empty() {
                nav += "</ul>"
            }
            group = s.group;
            nav += &format!("<h3>{}</h3><ul>", esc(group));
        }
        nav += &format!("<li><a href=\"#{id}\">{}</a></li>", esc(s.title));
        // What to write before the dot. The Other scripts and vector sections have no fixed name.
        let before = match s.owner {
            "" | "fn" | "vector" | "quaternion" | "script" => String::new(),
            o => format!("{o}."),
        };
        body += &format!(
            "<section class=\"api\" id=\"{id}\"><h3>{}</h3><p>{}</p><dl>",
            esc(s.title),
            rich(s.text)
        );
        for e in &s.entries {
            let args = e.sig.split_once('(').map_or(String::new(), |a| {
                format!("<span class=\"a\">({}</span>", esc(a.1))
            });
            let search = esc(&format!("{before}{}", e.name()).to_lowercase());
            let name = esc(e.name());
            let text = rich(e.text);
            body += &format!(
                "<div data-n=\"{search}\"><dt><span class=\"o\">{before}</span>{name}{args}</dt>\
<dd>{text}</dd></div>"
            );
        }
        body += "</dl></section>";
    }
    nav += "</ul>";
    include_str!("docs/page.html")
        .replace("<!--NAV-->", &nav)
        .replace("<!--API-->", &body)
        .replace("<!--COUNT-->", &count.to_string())
        .replace("<!--VERSION-->", env!("CARGO_PKG_VERSION"))
}

/// The whole page, ready to open in a browser.
pub fn page() -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<style>body{{margin:0}}[hidden]{{display:none!important}}</style></head><body>\n\
{}\n</body></html>\n",
        content()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    #[test]
    fn everything_documented_is_real() {
        let code = concat!(
            include_str!("bind.rs"),
            include_str!("script.rs"),
            include_str!("game.rs"),
            include_str!("canvas.rs")
        );
        for s in sections() {
            assert!(!s.entries.is_empty(), "{}", s.title);
            let mut seen = HashSet::new();
            for e in &s.entries {
                assert!(
                    seen.insert(e.name()),
                    "{} is listed twice under {}",
                    e.name(),
                    s.title
                );
                assert!(
                    e.name() == "print"
                        || code.contains(&format!("\"{}\"", e.name()))
                        || s.owner == "fn" && code.contains(e.name()),
                    "{} under {} is not in the engine",
                    e.name(),
                    s.title
                );
            }
        }
    }

    #[test]
    fn examples_in_the_documentation_run() {
        use crate::{scene::*, script::*};
        let page = include_str!("docs/page.html");
        let mut n = 0;
        for block in page
            .split("<pre><code>")
            .skip(1)
            .map(|b| b.split("</code></pre>").next().unwrap())
        {
            if !block.contains("fn ") {
                continue;
            }
            let src = block
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&");
            let p = std::env::temp_dir().join(format!("forge-doc-{}-{n}.rhai", std::process::id()));
            std::fs::write(&p, &src).unwrap();
            let (mut sc, mut h) = (Scene::default(), ScriptHost::new());
            let id = sc.create(
                "Player",
                vec![Kind::character(), Kind::script(&p.to_string_lossy())],
            );
            let cam = sc.create("Camera", vec![Kind::camera()]);
            sc.set_parent(cam, Some(id));
            let input = Input {
                screen: glam::vec2(100.0, 100.0),
                mouse_delta: glam::vec2(5.0, 5.0),
                mouse: [true, false, false],
                ..Default::default()
            };
            for f in ["Update", "LateUpdate", "OnGUI"] {
                h.run(f, &mut sc, &input, 0.02)
            }
            std::fs::remove_file(p).ok();
            assert!(
                h.log.iter().all(|l| l.0 != Level::Error),
                "{src}\n{:?}",
                h.log
            );
            if src.contains("localEulerAngles") {
                assert!(sc.get(cam).unwrap().transform.euler.x != 0.0)
            }
            n += 1;
        }
        assert!(n >= 5);
    }

    #[test]
    fn properties_can_be_read_in_a_script() {
        // Reads every property, so a wrong name in the list is caught.
        let mut src = String::from("fn Update() { let vector = Vector3(1, 2, 3); let quaternion = Quaternion.identity; let script = gameObject.GetComponent(gameObject.GetComponent(\"Transform\").name);\n");
        src += "let ui = GameObject.Find(\"UI\"); let text = GameObject.Find(\"Label\").GetComponent(\"Text\"); let image = ui.GetComponent(\"Image\"); let button = ui.GetComponent(\"Button\"); let rectTransform = ui.GetComponent(\"RectTransform\"); let canvas = GameObject.Find(\"Canvas\").GetComponent(\"Canvas\"); let slider = GameObject.Find(\"Slider\").GetComponent(\"Slider\"); let toggle = GameObject.Find(\"Toggle\").GetComponent(\"Toggle\"); let inputField = GameObject.Find(\"Field\").GetComponent(\"InputField\");\n";
        for s in sections()
            .iter()
            .filter(|s| !matches!(s.owner, "" | "fn" | "script"))
        {
            for e in s
                .entries
                .iter()
                .filter(|e| e.params().is_none() && e.name() != "fullScreen")
            {
                src += &format!(
                    "try {{ let v = {}.{}; }} catch(e) {{ Debug.Log(\"{}.{}: \" + e); }}\n",
                    s.owner,
                    e.name(),
                    s.owner,
                    e.name()
                )
            }
        }
        src += "}";
        use crate::{scene::*, script::*};
        let p = std::env::temp_dir().join(format!("forge-api-{}.rhai", std::process::id()));
        std::fs::write(&p, src).unwrap();
        let (mut sc, mut h) = (Scene::default(), ScriptHost::new());
        let id = sc.create_primitive(MeshKind::Cube);
        for k in [
            Kind::rigidbody(),
            Kind::light(LightKind::Point),
            Kind::camera(),
            Kind::audio(),
            Kind::character(),
            Kind::particles(),
            Kind::script(&p.to_string_lossy()),
        ] {
            sc.get_mut(id).unwrap().add(k);
        }
        let canvas = sc.create("Canvas", vec![Kind::canvas()]);
        let ui = sc.create(
            "UI",
            vec![Kind::rect(100.0, 30.0), Kind::image(), Kind::button()],
        );
        let label = sc.create("Label", vec![Kind::rect_stretched(), Kind::text("Hi")]);
        sc.set_parent(ui, Some(canvas));
        sc.set_parent(label, Some(ui));
        for (name, k) in [
            ("Slider", Kind::slider()),
            ("Toggle", Kind::toggle()),
            ("Field", Kind::input_field()),
        ] {
            let c = sc.create(name, vec![Kind::rect(100.0, 20.0), k]);
            sc.set_parent(c, Some(canvas));
        }
        h.run(
            "Update",
            &mut sc,
            &Input {
                screen: glam::vec2(100.0, 100.0),
                ..Default::default()
            },
            0.02,
        );
        std::fs::remove_file(p).ok();
        assert!(
            h.log.is_empty(),
            "{:#?}",
            h.log.iter().map(|l| &l.1).collect::<Vec<_>>()
        );
    }
}
