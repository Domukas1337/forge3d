//! A project is a folder with a `project.forge` file in it. The engine can live anywhere else.

use crate::scene::Scene;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{absolute, Path, PathBuf},
};

pub const FILE: &str = "project.forge";

/// What is saved in `project.forge`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Project {
    pub name: String,
    /// The engine version that made it.
    #[serde(default)]
    pub engine: String,
    /// The scene that was open last.
    #[serde(default)]
    pub scene: Option<String>,
    #[serde(default)]
    pub build: crate::build::Settings,
}

/// What a new project starts with.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Template {
    Empty,
    Sample,
}

impl Template {
    pub const ALL: [Template; 2] = [Template::Empty, Template::Sample];
    pub fn label(self) -> &'static str {
        match self {
            Template::Empty => "Empty: a camera and a light",
            Template::Sample => "Sample game: a ball you can roll around",
        }
    }
}

const SAMPLE: [(&str, &str); 5] = [
    (
        "Scenes/SampleScene.scene",
        include_str!("../templates/sample/Scenes/SampleScene.scene"),
    ),
    (
        "Scripts/CameraFollow.rhai",
        include_str!("../templates/sample/Scripts/CameraFollow.rhai"),
    ),
    (
        "Scripts/LightPulse.rhai",
        include_str!("../templates/sample/Scripts/LightPulse.rhai"),
    ),
    (
        "Scripts/PlayerController.rhai",
        include_str!("../templates/sample/Scripts/PlayerController.rhai"),
    ),
    (
        "Scripts/Rotator.rhai",
        include_str!("../templates/sample/Scripts/Rotator.rhai"),
    ),
];
const LAUNCH: &str = r#"{
  "version": "0.2.0",
  "configurations": [
    { "name": "Play game (debug scripts)", "type": "forge3d", "request": "launch" },
    { "name": "Attach to open editor", "type": "forge3d", "request": "attach" }
  ]
}
"#;
const SETTINGS: &str =
    "{\n  \"files.associations\": { \"*.scene\": \"json\", \"*.forge\": \"json\" }\n}\n";

impl Project {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let file = dir.join(FILE);
        if !file.is_file() {
            return Err(format!(
                "{} is not a Forge3D project (it has no {FILE} file)",
                dir.display()
            ));
        }
        let text = fs::read_to_string(&file)
            .map_err(|e| format!("Could not read {}: {e}", file.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{} is damaged: {e}", file.display()))
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        replace(&dir.join(FILE), &text)
    }

    /// Make a new project folder inside `parent`. Never touches a folder that is already there.
    pub fn create(parent: &Path, name: &str, template: Template) -> Result<PathBuf, String> {
        let name = name.trim();
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || " _-".contains(c))
        {
            return Err("In the name, use only letters, numbers, spaces, - and _".into());
        }
        if !parent.is_absolute() {
            return Err("The location must be a full path, such as /home/me/Games".into());
        }
        let dir = parent.join(name);
        fs::create_dir_all(parent)
            .map_err(|e| format!("Could not make {}: {e}", parent.display()))?;
        fs::create_dir(&dir).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                "That folder already exists. Pick another name.".into()
            } else {
                format!("Could not make {}: {e}", dir.display())
            }
        })?;
        let put = |path: &str, text: &str| {
            let p = dir.join(path);
            fs::create_dir_all(p.parent().unwrap())
                .and_then(|_| fs::write(&p, text))
                .map_err(|e| format!("Could not write {}: {e}", p.display()))
        };
        for d in [
            "Scenes", "Scripts", "Models", "Textures", "Audio", "Prefabs",
        ] {
            fs::create_dir_all(dir.join("assets").join(d)).map_err(|e| e.to_string())?
        }
        put(".vscode/launch.json", LAUNCH)?;
        put(".vscode/settings.json", SETTINGS)?;
        let scene = match template {
            Template::Empty => {
                let s = "assets/Scenes/Main.scene";
                Scene::new_default().save(&dir.join(s).to_string_lossy())?;
                s
            }
            Template::Sample => {
                for (p, text) in SAMPLE {
                    put(&format!("assets/{p}"), text)?
                }
                "assets/Scenes/SampleScene.scene"
            }
        };

        // Last, so a half-made folder is never mistaken for a project.
        Project {
            name: name.into(),
            engine: env!("CARGO_PKG_VERSION").into(),
            scene: Some(scene.into()),
            build: Default::default(),
        }
        .save(&dir)?;
        Ok(dir)
    }
}

/// A folder or its `project.forge` file, as a full path to the folder.
pub fn folder(path: &Path) -> PathBuf {
    let p = if path.file_name().is_some_and(|n| n == FILE) {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    let p = if p.as_os_str().is_empty() {
        Path::new(".")
    } else {
        p
    };
    fs::canonicalize(p)
        .or_else(|_| absolute(p))
        .unwrap_or_else(|_| p.into())
}

pub fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// Where new projects go unless the person picks another place.
pub fn default_parent() -> PathBuf {
    let docs = home().join("Documents");
    if docs.is_dir() {
        docs.join("Forge3D")
    } else {
        home().join("Forge3D")
    }
}

// ---- Settings that belong to the engine, not to a project ----
fn config() -> PathBuf {
    let var = |n| {
        std::env::var_os(n)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        var("APPDATA")
    } else {
        var("XDG_CONFIG_HOME")
    };
    base.unwrap_or_else(|| home().join(".config"))
        .join("forge3d")
}

fn replace(path: &Path, text: &str) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    fs::write(&tmp, text)
        .and_then(|_| fs::rename(&tmp, path))
        .map_err(|e| format!("Could not save {}: {e}", path.display()))
}

fn store(name: &str, text: &str) {
    let dir = config();
    if let Err(e) = fs::create_dir_all(&dir)
        .map_err(|e| e.to_string())
        .and_then(|_| replace(&dir.join(name), text))
    {
        eprintln!("{e}")
    }
}

/// Lets VS Code find the engine, which is not in the project's folder.
pub fn remember_engine() {
    if let Ok(p) = std::env::current_exe() {
        store("engine", &p.to_string_lossy())
    }
}

/// Projects opened before, newest first.
pub fn recent() -> Vec<PathBuf> {
    fs::read_to_string(config().join("recent.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn remember(dir: &Path) {
    let mut v = recent();
    v.retain(|p| p != dir);
    v.insert(0, dir.into());
    v.truncate(30);
    store("recent.json", &serde_json::to_string_pretty(&v).unwrap());
}

/// Takes it off the list. The project's files stay.
pub fn forget(dir: &Path) {
    let mut v = recent();
    v.retain(|p| p != dir);
    store("recent.json", &serde_json::to_string_pretty(&v).unwrap());
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("forge-project-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn new_projects_open_and_never_overwrite() {
        let parent = temp("new");
        for t in Template::ALL {
            let dir = Project::create(&parent, &format!("My {t:?}"), t).unwrap();
            let p = Project::load(&dir).unwrap();
            assert_eq!(p.name, format!("My {t:?}"));
            let scene = dir.join(p.scene.unwrap());
            Scene::load(&scene.to_string_lossy()).unwrap();
            // The folder and the file inside it mean the same project.
            assert_eq!(folder(&dir.join(FILE)), folder(&dir));
            assert!(Project::create(&parent, &p.name, t).is_err());
        }
        for bad in ["", "  ", "../up", "a/b"] {
            assert!(Project::create(&parent, bad, Template::Empty).is_err())
        }
        assert!(Project::load(&parent).is_err());
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn sample_plays_without_script_errors() {
        use crate::{physics::Physics, script::*};
        // Tests run in the engine's folder, so read the scripts from the template.
        let text = SAMPLE[0]
            .1
            .replace("assets/Scripts/", "templates/sample/Scripts/");
        let mut s: Scene = serde_json::from_str(&text).unwrap();
        let (mut h, mut p, i) = (ScriptHost::new(), Physics::new(), Input::default());
        for _ in 0..100 {
            h.run("FixedUpdate", &mut s, &i, 0.02);
            let hits = p.step(&mut s);
            h.collisions(&hits, &mut s, &i, 0.02);
            h.run("Update", &mut s, &i, 0.02);
        }
        assert!(
            h.log.iter().all(|l| l.0 != Level::Error),
            "{:?}",
            h.log.iter().map(|l| &l.1).collect::<Vec<_>>()
        );
    }
}
