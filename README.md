# Forge3D

A small Unity-style 3D engine and editor, written in Rust.

    cargo run --release

This opens the start window. Pick a project, make a new one, or open a project's folder.
To skip the window: `cargo run --release -- path/to/project`.

> **Documentation:** there is a full manual with every scripting function. In the editor, open
> Help > Documentation, or download this project and open `docs/index.html` in your browser.

## Projects

The engine and your games are kept apart. This folder is the engine. A project is any other folder with a
`project.forge` file in it:

    My Game/
        project.forge     name of the project, and the scene to open
        assets/           Scenes, Scripts, Prefabs, Models, Textures and Audio
        .vscode/          lets you press F5 in VS Code

New projects go in `Documents/Forge3D` unless you pick another place. To switch, use File > Close Project.
The files for the sample game are in `templates/`.

## Basics

| To do this                         | Do that                                                                                           |
| ---------------------------------- | ------------------------------------------------------------------------------------------------- |
| Add an object                      | GameObject menu, or right-click in the Hierarchy                                                  |
| Move / rotate / scale              | W / E / R, then drag the handles (Ctrl snaps)                                                     |
| Look around                        | Hold right mouse, fly with WASD + Q/E. Scroll zooms, middle mouse pans                            |
| Focus on an object                 | F                                                                                                 |
| Attach a script                    | Drag it from Project onto an object, or use Add Component                                         |
| Make a child object                | Drag one object onto another in the Hierarchy                                                     |
| Add a light                        | GameObject > Light. Sky settings are in the Lighting tab                                          |
| Play / stop                        | Ctrl+P. Changes made while playing are undone when you stop, like in Unity                        |
| Copy / delete / undo / redo / save | Ctrl+D / Delete / Ctrl+Z / Ctrl+Y / Ctrl+S                                                        |
| Make UI                            | GameObject > UI: Canvas, Panel, Image, Text, Button, Slider, Toggle, Input Field                  |
| Arrange UI                         | In the Game tab: click an element, drag it, drag a corner to resize. Anchors are in the Inspector |
| Make it look right                 | Lighting tab: sky, fog, Exposure, Tone Mapping and the sun                                        |

### UI

UI works like Unity's. A **Canvas** covers the screen; everything under it is placed by its **Rect Transform**
(anchors, pivot, position and size). Buttons, Sliders, Toggles and Input Fields have event lists in the
Inspector: pick an object and one of its script's functions to call. Scripts on the control's own object also
get `OnClick()`, `OnValueChanged(value)` and `OnEndEdit(text)`. From a script, change it with
`GetComponent("Text").text = "Score: " + score;` and the like.

## Scripts

Scripts use [Rhai](https://rhai.rs), a small language made for Rust programs. They live in the project's
`assets/Scripts` and reload when saved.

    let speed = 90.0;              // shows up in the Inspector

    fn Start() { Debug.Log("Hi"); }
    fn Update() { transform.Rotate(0, this.speed * Time.deltaTime, 0); }
    fn FixedUpdate() { rigidbody.AddForce(Vector3.up * 5); }
    fn OnCollisionEnter(other) { Destroy(other); }

Use `this.name` for your own variables inside functions.

The full list of functions is in the manual: Help > Documentation in the editor, or `docs/index.html`.
It is made from `src/docs/api.txt`. After changing that file, run `cargo run --release -- --docs`.

## Building a game

Press Ctrl+B (File > Build Settings), list your scenes, then pick Linux or Windows. The game goes in the
project's `Builds` folder. Give people the whole folder. From a terminal:

    cargo run --release -- --build linux path/to/project
    cargo run --release -- --build windows path/to/project

To make Windows games on Linux, run `tools/setup-windows.sh` once.

## Suggestions

While you type in the Script Editor, a box suggests your variables, your functions and the engine's own names.
Tab or Enter uses the marked one, the up and down keys move, Esc closes the box, and Ctrl+Space opens it.

## Debugging

Functions for scripts (color and seconds can be left out):

| Function                                           | What it does                                                      |
| -------------------------------------------------- | ----------------------------------------------------------------- |
| `Debug.Log(x)`, `LogWarning`, `LogError`           | Write to the Console. Click the file name there to open that line |
| `Debug.Assert(ok, message)`                        | Log an error if `ok` is false                                     |
| `Debug.Watch(name, value)`                         | Show a live value in the Debug tab                                |
| `Debug.Break()`                                    | Pause the game                                                    |
| `Debug.DrawLine(a, b, color, seconds)`             | Draw a line in the world                                          |
| `Debug.DrawRay(start, direction, color, seconds)`  | Draw a line from a point                                          |
| `Debug.DrawSphere(center, radius, color, seconds)` | Draw a wire sphere                                                |
| `Debug.DrawBox(center, size, color, seconds)`      | Draw a wire box                                                   |

In the editor:

- **Breakpoints**: click beside a line number in the Script Editor. F5 continues, F10 steps over, F11 steps in, Shift+F11 steps out.
- **Debug tab**: variables, call stack, watches, and a box to work out expressions.
- **Game tab**: Stats, Colliders, and game Speed. **Console**: Error Pause.

## VS Code

    ./vscode/install.sh

Start Forge3D once so VS Code knows where it is. Then open a project's folder in VS Code and press F5. It opens the
project, presses Play, and stops at
breakpoints in `.rhai` files. Conditional breakpoints and logpoints work too. "Attach to open editor" connects without
pressing Play. To work on the engine itself, open this folder instead. "Debug the engine (Rust)" needs the CodeLLDB extension.

The editor listens on port 7707, reachable from this computer only.

## How the code is laid out

Everything is in `src/`. Each file starts with a comment that says what it is for.

| File                                         | What it does                                                                                   |
| -------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| `main.rs`                                    | Starts the editor, a built game, or a command-line tool                                        |
| `launcher.rs`                                | The start window: pick or make a project                                                       |
| `project.rs`                                 | Project folders and their `project.forge` file                                                 |
| `editor.rs`                                  | The editor window: menus, tabs, play mode, undo, the Script Editor tab                         |
| `inspector.rs`                               | The Inspector and Lighting tabs                                                                |
| `viewport.rs`                                | The Scene tab: camera, picking and move/rotate/scale handles                                   |
| `theme.rs`                                   | The editor's colours and fonts                                                                 |
| `scene.rs`                                   | The data: GameObjects, Transforms and every component, saved as JSON                           |
| `render.rs`, `shader.wgsl`                   | Drawing the scene with wgpu: lights, shadows, sky, fog, tone mapping                           |
| `mesh.rs`                                    | Built-in shapes and the OBJ loader                                                             |
| `physics.rs`                                 | Rigidbodies and colliders, through Rapier                                                      |
| `audio.rs`                                   | Sound, through rodio                                                                           |
| `canvas.rs`                                  | The UI: layout, drawing and input for Canvas, Image, Text, Button, Slider, Toggle, Input Field |
| `game.rs`                                    | One running game, shared by Play mode and built games                                          |
| `player.rs`                                  | A built game: the engine without the editor                                                    |
| `build.rs`                                   | Packs a project into a game for Linux or Windows                                               |
| `script.rs`                                  | Runs the Rhai scripts and calls Start, Update and friends                                      |
| `bind.rs`                                    | Everything scripts can use, named after Unity's API                                            |
| `api.rs`, `docs/api.txt`                     | The list of that API, for suggestions and the documentation page                               |
| `complete.rs`, `highlight.rs`, `textkeys.rs` | The Script Editor: suggestions, colours, keyboard commands                                     |
| `debug.rs`, `dap.rs`                         | The script debugger, and VS Code's connection to it                                            |

## Formatting

    cargo fmt                      # Rust, set up in rustfmt.toml
    npx prettier@3 --write .       # JavaScript, JSON, HTML and Markdown, set up in .prettierrc

Before sending a change, also run `cargo clippy` and `cargo test`.

## License

[MIT](LICENSE)
