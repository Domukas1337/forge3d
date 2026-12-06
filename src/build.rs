//! Makes a game other people can run: an engine file and the project's assets, side by side.

use crate::{
    project::{self, Project},
    scene::Scene,
    script::{self, About},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
};

/// The system a game is built for.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Platform {
    Linux,
    Windows,
}

impl Platform {
    pub const ALL: [Platform; 2] = [Platform::Linux, Platform::Windows];
    pub fn here() -> Self {
        if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|p| format!("{p:?}").eq_ignore_ascii_case(s))
    }

    fn exe(self, name: &str) -> String {
        if self == Platform::Windows {
            format!("{name}.exe")
        } else {
            name.into()
        }
    }
}

/// Build Settings, kept in the project file.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub scenes: Vec<String>,
    pub version: String,
    pub company: String,
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    pub vsync: bool,
    pub out: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scenes: vec![],
            version: "1.0".into(),
            company: String::new(),
            width: 1280,
            height: 720,
            fullscreen: false,
            vsync: true,
            out: "Builds".into(),
        }
    }
}

/// What a built game knows about itself. Its presence is what makes the engine start as a game.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct GameInfo {
    pub name: String,
    pub version: String,
    pub company: String,
    pub engine: String,
    pub scenes: Vec<String>,
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    pub vsync: bool,
}

impl GameInfo {
    pub fn about(&self) -> About {
        About {
            name: self.name.clone(),
            version: self.version.clone(),
            company: self.company.clone(),
            editor: false,
            scenes: self.scenes.clone(),
        }
    }

    /// Is this the engine file of a built game? Then here is its data folder.
    pub fn find() -> Option<(GameInfo, PathBuf)> {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?.join(DATA);
        let info = serde_json::from_str(&fs::read_to_string(dir.join(INFO)).ok()?).ok()?;
        Some((info, dir))
    }
}

const DATA: &str = "data";
const INFO: &str = "game.json";
/// Only these are copied from each folder, so notes and backups stay private.
const KINDS: [(&str, &[&str]); 5] = [
    ("Scripts", &["rhai"]),
    ("Models", &["obj"]),
    ("Textures", &["png", "jpg", "jpeg"]),
    ("Audio", &["wav", "ogg", "mp3"]),
    ("Prefabs", &["prefab"]),
];

/// Everything wrong with the project that would spoil the game.
pub fn problems(dir: &Path, s: &Settings) -> Vec<String> {
    let mut v = vec![];
    if s.scenes.is_empty() {
        v.push("Add at least one scene to the list.".into())
    }
    for p in &s.scenes {
        match Scene::load(&dir.join(p).to_string_lossy()) {
            Err(e) => v.push(format!("{p}: {e}")),
            Ok(sc) => {
                if sc.main_camera().is_none() {
                    v.push(format!("{p} has no camera, so nothing would be seen."))
                }
                for o in sc.objects.values() {
                    for c in &o.components {
                        if let crate::scene::Kind::Script(x) = &c.kind {
                            if !dir.join(&x.path).is_file() {
                                v.push(format!(
                                    "{p}: '{}' uses {}, which is missing.",
                                    o.name, x.path
                                ))
                            }
                        }
                    }
                }
            }
        }
    }
    for e in fs::read_dir(dir.join("assets/Scripts"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if e.path().extension().is_some_and(|x| x == "rhai") {
            if let Err(m) = script::check(&e.path().to_string_lossy()) {
                v.push(m)
            }
        }
    }
    v.sort();
    v.dedup();
    v
}

/// The scenes to build: the chosen ones, or every scene if none were chosen (the open one first).
pub fn with_scenes(project: &Project, dir: &Path) -> Settings {
    let mut s = project.build.clone();
    if s.scenes.is_empty() {
        let mut all: Vec<String> = fs::read_dir(dir.join("assets/Scenes"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| format!("assets/Scenes/{}", e.file_name().to_string_lossy()))
            .filter(|p| p.ends_with(".scene"))
            .collect();
        all.sort_by_key(|p| (project.scene.as_ref() != Some(p), p.clone()));
        s.scenes = all;
    }
    s
}

fn say(tx: &mpsc::Sender<String>, t: impl Into<String>) {
    let _ = tx.send(t.into());
}

fn io<T>(what: &str, path: &Path, r: std::io::Result<T>) -> Result<T, String> {
    r.map_err(|e| format!("Could not {what} {}: {e}", path.display()))
}

/// Build the game. Returns the folder it was put in. Progress goes to `tx`.
pub fn build(
    dir: &Path,
    project: &Project,
    platform: Platform,
    tx: &mpsc::Sender<String>,
) -> Result<PathBuf, String> {
    let s = with_scenes(project, dir);
    let wrong = problems(dir, &s);
    if !wrong.is_empty() {
        return Err(format!("Fix these first:\n{}", wrong.join("\n")));
    }
    let name: String = project
        .name
        .chars()
        .filter(|c| c.is_alphanumeric() || " _-".contains(*c))
        .collect();
    let name = if name.trim().is_empty() {
        "Game".into()
    } else {
        name.trim().to_string()
    };
    let engine = engine_for(platform, tx)?;
    let out = dir
        .join(&s.out)
        .join(format!("{name}-{}", format!("{platform:?}").to_lowercase()));
    say(tx, format!("Copying files to {}", out.display()));
    // Make the new build next to the old one, then swap, so a failed build never breaks a good one.
    let fresh = out.with_file_name(format!(".{name}-new-{}", std::process::id()));
    if fresh.exists() {
        io("clear", &fresh, fs::remove_dir_all(&fresh))?
    }
    let made = fill(dir, &s, project, &name, platform, &engine, &fresh);
    if let Err(e) = made {
        let _ = fs::remove_dir_all(&fresh);
        return Err(e);
    }
    if out.exists() {
        // Never delete a folder this builder didn't make.
        if !out.join(DATA).join(INFO).is_file() {
            let _ = fs::remove_dir_all(&fresh);
            return Err(format!(
                "{} already exists and is not a build. Move it, or pick another folder.",
                out.display()
            ));
        }
        io("replace", &out, fs::remove_dir_all(&out))?;
    }
    io("make", &out, fs::rename(&fresh, &out))?;
    Ok(out)
}

fn fill(
    dir: &Path,
    s: &Settings,
    project: &Project,
    name: &str,
    platform: Platform,
    engine: &Path,
    to: &Path,
) -> Result<(), String> {
    let data = to.join(DATA);
    for p in &s.scenes {
        let t = data.join(p);
        io("make", &t, fs::create_dir_all(t.parent().unwrap_or(&data)))?;
        io("copy", &t, fs::copy(dir.join(p), &t))?;
    }
    for (folder, kinds) in KINDS {
        let (from, t) = (
            dir.join("assets").join(folder),
            data.join("assets").join(folder),
        );
        io("make", &t, fs::create_dir_all(&t))?;
        for e in fs::read_dir(&from).into_iter().flatten().flatten() {
            let p = e.path();
            let ok = p.is_file()
                && p.extension()
                    .is_some_and(|x| kinds.iter().any(|k| x.eq_ignore_ascii_case(k)));
            if ok {
                let t = t.join(e.file_name());
                io("copy", &t, fs::copy(&p, &t))?;
            }
        }
    }
    let info = GameInfo {
        name: project.name.clone(),
        version: s.version.clone(),
        company: s.company.clone(),
        engine: env!("CARGO_PKG_VERSION").into(),
        scenes: s.scenes.clone(),
        width: s.width,
        height: s.height,
        fullscreen: s.fullscreen,
        vsync: s.vsync,
    };
    let t = data.join(INFO);
    io(
        "write",
        &t,
        fs::write(
            &t,
            serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?,
        ),
    )?;
    let exe = to.join(platform.exe(name));
    io("copy", &exe, fs::copy(engine, &exe))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        io(
            "mark",
            &exe,
            fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)),
        )?;
    }
    Ok(())
}

// ---- The engine file for each system ----
const SOURCE: &str = env!("CARGO_MANIFEST_DIR");
/// Where tools and finished engine files are kept.
pub fn store() -> PathBuf {
    let var = |n| {
        std::env::var_os(n)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        var("LOCALAPPDATA")
    } else {
        var("XDG_DATA_HOME")
    }
    .unwrap_or_else(|| project::home().join(".local/share"))
    .join("forge3d")
}

fn engine_for(platform: Platform, tx: &mpsc::Sender<String>) -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let name = platform.exe("forge3d");
    if platform == Platform::here() {
        // On Linux a running file that was rebuilt is reported as deleted.
        if me.is_file() && !cfg!(debug_assertions) {
            return Ok(me);
        }
        return compile(platform, "", tx).or_else(|e| {
            if me.is_file() {
                say(
                    tx,
                    format!("{e}\nUsing the engine that is running, which is slower."),
                );
                Ok(me)
            } else {
                Err(e)
            }
        });
    }
    let ready = [
        me.with_file_name("engines").join(&name),
        store().join("engines").join(&name),
    ];
    if Path::new(SOURCE).join("Cargo.toml").is_file() {
        let target = if platform == Platform::Windows {
            WINDOWS
        } else {
            "x86_64-unknown-linux-gnu"
        };
        return compile(platform, target, tx);
    }
    ready.into_iter().find(|p| p.is_file()).ok_or_else(|| {
        format!(
            "This computer can't make {platform:?} games yet: put {name} in {}",
            store().join("engines").display()
        )
    })
}

const WINDOWS: &str = "x86_64-pc-windows-gnullvm";
/// Make the engine itself, in release mode.
fn compile(platform: Platform, target: &str, tx: &mpsc::Sender<String>) -> Result<PathBuf, String> {
    let src = Path::new(SOURCE);
    if !src.join("Cargo.toml").is_file() {
        return Err(format!(
            "The engine's source code is not in {SOURCE}, so it can't be compiled."
        ));
    }
    say(
        tx,
        format!("Compiling the engine for {platform:?}. The first time takes a few minutes."),
    );
    let mut c = Command::new("cargo");
    c.args(["build", "--release", "--quiet", "--manifest-path"])
        .arg(src.join("Cargo.toml"))
        .stdin(std::process::Stdio::null());
    let mut folder = src.join("target");
    // Always the usual folder, whatever the settings around us say.
    c.env("CARGO_TARGET_DIR", &folder).current_dir(src);
    if !target.is_empty() {
        c.args(["--target", target]);
        folder = folder.join(target);
        if platform == Platform::Windows {
            let tools = store().join("llvm-mingw/bin");
            let clang = tools.join("x86_64-w64-mingw32-clang");
            if !clang.is_file() {
                return Err(format!(
                    "Windows games need the llvm-mingw compiler. \
Run {}/tools/setup-windows.sh once.",
                    src.display()
                ));
            }

            // Everything is built in, so the game needs no extra DLL files.
            c.env("CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER", &clang)
                .env(
                    "CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUSTFLAGS",
                    "-C target-feature=+crt-static -C link-arg=-static",
                );
            c.env("CC_x86_64_pc_windows_gnullvm", &clang)
                .env("AR_x86_64_pc_windows_gnullvm", tools.join("llvm-ar"));
            let path = std::env::var_os("PATH").unwrap_or_default();
            let all = std::iter::once(tools).chain(std::env::split_paths(&path));
            if let Ok(p) = std::env::join_paths(all) {
                c.env("PATH", p);
            }
        }
    }
    let out = c
        .output()
        .map_err(|e| format!("Could not start cargo: {e}"))?;
    if !out.status.success() {
        let text = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = text.lines().rev().take(15).collect();
        return Err(format!(
            "The engine could not be compiled:\n{}",
            tail.into_iter().rev().collect::<Vec<_>>().join("\n")
        ));
    }
    let exe = folder.join("release").join(platform.exe("forge3d"));
    if exe.is_file() {
        Ok(exe)
    } else {
        Err(format!("{} was not made", exe.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Template;
    #[test]
    fn a_build_has_what_the_game_needs_and_nothing_else() {
        let parent = std::env::temp_dir().join(format!("forge-build-{}", std::process::id()));
        let _ = fs::remove_dir_all(&parent);
        let dir = Project::create(&parent, "My Game", Template::Sample).unwrap();
        let p = Project::load(&dir).unwrap();
        fs::write(dir.join("assets/Scripts/notes.txt"), "secret").unwrap();
        let s = with_scenes(&p, &dir);
        assert_eq!(s.scenes, ["assets/Scenes/SampleScene.scene"]);
        assert!(problems(&dir, &s).is_empty(), "{:?}", problems(&dir, &s));
        let engine = parent.join("engine");
        fs::write(&engine, "x").unwrap();
        for pl in Platform::ALL {
            let to = parent.join(format!("{pl:?}"));
            fill(&dir, &s, &p, "My Game", pl, &engine, &to).unwrap();
            assert!(
                to.join(pl.exe("My Game")).is_file()
                    && to.join("data/assets/Scripts/Rotator.rhai").is_file()
                    && to.join("data/assets/Scenes/SampleScene.scene").is_file()
            );
            assert!(!to.join("data/assets/Scripts/notes.txt").exists());
            let i: GameInfo =
                serde_json::from_str(&fs::read_to_string(to.join("data/game.json")).unwrap())
                    .unwrap();
            assert_eq!((i.name.as_str(), i.scenes), ("My Game", s.scenes.clone()));
        }

        // Mistakes are found before anything is made.
        fs::write(dir.join("assets/Scripts/Rotator.rhai"), "fn Update( {").unwrap();
        fs::remove_file(dir.join("assets/Scripts/LightPulse.rhai")).unwrap();
        assert_eq!(problems(&dir, &s).len(), 2);
        assert!(build(&dir, &p, Platform::here(), &mpsc::channel().0).is_err());
        assert!(!dir.join("Builds").exists());
        fs::remove_dir_all(parent).unwrap();
    }
}
