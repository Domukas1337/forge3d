//! Forge3D starts here: the editor, a built game, or one of the command-line tools (--check, --docs, --build).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")] // no console window behind the game
mod api;
mod audio;
mod bind;
mod build;
mod canvas;
mod complete;
mod dap;
mod debug;
mod editor;
mod game;
mod highlight;
mod inspector;
mod launcher;
mod mesh;
mod physics;
mod player;
mod project;
mod render;
mod scene;
mod script;
mod textkeys;
mod theme;
mod viewport;

use eframe::egui;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "--check") {
        let bad: Vec<String> = args[2..].iter().filter_map(|p| script::check(p).err()).collect();
        for b in &bad {
            println!("{b}")
        }
        std::process::exit(!bad.is_empty() as i32);
    }
    if let Some((info, dir)) = build::GameInfo::find() {
        return play(info, dir);
    }
    if args.get(1).is_some_and(|a| a == "--docs") {
        let to = args.get(2).map_or("docs/index.html", String::as_str);
        if let Some(d) = std::path::Path::new(to).parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = std::fs::write(to, api::page()) {
            eprintln!("Could not write {to}: {e}");
            std::process::exit(1)
        }
        println!("Wrote {to}");
        return Ok(());
    }
    // forge3d --build linux|windows PROJECT
    if args.get(1).is_some_and(|a| a == "--build") {
        let (Some(p), Some(dir)) = (args.get(2).and_then(|p| build::Platform::parse(p)), args.get(3)) else {
            eprintln!("Use: forge3d --build linux|windows PROJECT");
            std::process::exit(2)
        };
        let dir = project::folder(std::path::Path::new(dir));
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for t in rx {
                println!("{t}")
            }
        });
        match project::Project::load(&dir).and_then(|pr| build::build(&dir, &pr, p, &tx)) {
            Ok(to) => {
                println!("Built {}", to.display());
                return Ok(());
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        }
    }
    let value = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let full = |p: String| std::path::absolute(&p).map_or(p, |f| f.to_string_lossy().into_owned()); // opening a project changes folder
    let shot = value("--screenshot").map(full).map(|path| editor::Shot {
        path,
        play: args.iter().any(|a| a == "--play"),
        select: value("--select"),
        script: value("--script"),
        tab: value("--tab"),
        frames: 0,
    });
    // forge3d [PROJECT]. Without one, the start window asks.
    let start = args
        .get(1)
        .filter(|a| !a.starts_with("--"))
        .map(std::path::PathBuf::from);
    if shot.is_none() {
        project::remember_engine()
    }
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Forge3D")
            .with_app_id("forge3d")
            .with_inner_size(editor::START_SIZE),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "Forge3D",
        opts,
        Box::new(|cc| Ok(Box::new(editor::App::new(cc, start, shot)))),
    )
}
/// A built game has its data beside it, and runs without the editor.
fn play(info: build::GameInfo, dir: std::path::PathBuf) -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let shot = args
        .iter()
        .position(|a| a == "--screenshot")
        .and_then(|i| args.get(i + 1))
        .map(|p| std::path::absolute(p).map_or(p.clone(), |f| f.to_string_lossy().into_owned()));
    if let Err(e) = std::env::set_current_dir(&dir) {
        eprintln!("Could not open {}: {e}", dir.display());
        std::process::exit(1)
    }
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(&info.name)
            .with_app_id(&info.name)
            .with_inner_size([info.width as f32, info.height as f32])
            .with_fullscreen(info.fullscreen),
        renderer: eframe::Renderer::Wgpu,
        vsync: info.vsync,
        ..Default::default()
    };
    let name = info.name.clone();
    eframe::run_native(
        &name,
        opts,
        Box::new(|cc| Ok(Box::new(player::Player::new(cc, info, shot)))),
    )
}
