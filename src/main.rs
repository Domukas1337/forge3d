//! Forge3D: a small 3D game engine and editor. This file reads the command line.

// No console window behind the game.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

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
use std::{
    fmt::Display,
    path::{Path, PathBuf},
};

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let command = args.get(1).map(String::as_str);
    // Checking a script comes before looking for game data.
    if command == Some("--check") {
        check_scripts(&args[2..]);
    }
    if let Some((info, dir)) = build::GameInfo::find() {
        return play(info, dir);
    }
    match command {
        Some("--docs") => write_docs(args.get(2).map_or("docs/index.html", String::as_str)),
        Some("--build") => build_game(&args[2..]),
        _ => return open_editor(&args),
    }
    Ok(())
}

/// Prints a message and ends the program with an error code.
fn fail(message: impl Display, code: i32) -> ! {
    eprintln!("{message}");
    std::process::exit(code)
}

/// The value written after `flag`, as in `--screenshot picture.png`.
fn value_of(args: &[String], flag: &str) -> Option<String> {
    let at = args.iter().position(|a| a == flag)?;
    args.get(at + 1).cloned()
}

/// Opening a project changes the current folder, so paths are made full first.
fn full_path(path: String) -> String {
    std::path::absolute(&path).map_or(path, |p| p.to_string_lossy().into_owned())
}

/// `forge3d --check SCRIPT...` prints the mistakes in scripts.
fn check_scripts(paths: &[String]) -> ! {
    let mistakes: Vec<String> = paths
        .iter()
        .filter_map(|p| script::check(p).err())
        .collect();
    for mistake in &mistakes {
        println!("{mistake}")
    }
    std::process::exit(!mistakes.is_empty() as i32)
}

/// `forge3d --docs [FILE]` writes the documentation page.
fn write_docs(to: &str) {
    if let Some(dir) = Path::new(to).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(to, api::page()) {
        fail(format!("Could not write {to}: {e}"), 1)
    }
    println!("Wrote {to}");
}

/// `forge3d --build linux|windows PROJECT` makes a game other people can run.
fn build_game(args: &[String]) {
    let platform = args.first().and_then(|p| build::Platform::parse(p));
    let (Some(platform), Some(dir)) = (platform, args.get(1)) else {
        fail("Use: forge3d --build linux|windows PROJECT", 2)
    };
    let dir = project::folder(Path::new(dir));
    let (progress, messages) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for message in messages {
            println!("{message}")
        }
    });
    let built = project::Project::load(&dir)
        .and_then(|project| build::build(&dir, &project, platform, &progress));
    match built {
        Ok(to) => println!("Built {}", to.display()),
        Err(e) => fail(e, 1),
    }
}

/// `forge3d [PROJECT]`. Without a project, the start window asks.
fn open_editor(args: &[String]) -> eframe::Result {
    let shot = value_of(args, "--screenshot").map(|path| editor::Shot {
        path: full_path(path),
        play: args.iter().any(|a| a == "--play"),
        select: value_of(args, "--select"),
        script: value_of(args, "--script"),
        tab: value_of(args, "--tab"),
        frames: 0,
    });
    let project = args
        .get(1)
        .filter(|a| !a.starts_with("--"))
        .map(PathBuf::from);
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
        Box::new(|cc| Ok(Box::new(editor::App::new(cc, project, shot)))),
    )
}

/// A built game has its data beside it, and runs without the editor.
fn play(info: build::GameInfo, dir: PathBuf) -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let shot = value_of(&args, "--screenshot").map(full_path);
    if let Err(e) = std::env::set_current_dir(&dir) {
        fail(format!("Could not open {}: {e}", dir.display()), 1)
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
