//! The scene: GameObjects in a parent/child tree, each with a Transform and Components.

use glam::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// The number that identifies an object.
pub type Id = u64;

/// Where an object is, how it is turned and how big it is.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Transform {
    pub position: Vec3,
    /// Degrees, applied in Unity's order (Z, then X, then Y).
    pub euler: Vec3,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            euler: Vec3::ZERO,
            scale: Vec3::ONE,
        }
    }
}

pub fn quat_from_euler(e: Vec3) -> Quat {
    Quat::from_euler(
        EulerRot::YXZ,
        e.y.to_radians(),
        e.x.to_radians(),
        e.z.to_radians(),
    )
}

pub fn euler_from_quat(q: Quat) -> Vec3 {
    let (y, x, z) = q.normalize().to_euler(EulerRot::YXZ);
    // Trim float noise so the Inspector shows 45 rather than 44.99999.
    let r = |v: f32| (v.to_degrees() * 1000.0).round() / 1000.0 + 0.0;
    vec3(r(x), r(y), r(z))
}

impl Transform {
    pub fn rotation(&self) -> Quat {
        quat_from_euler(self.euler)
    }

    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation(), self.position)
    }
}

/// Which shape to draw.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum MeshKind {
    Cube,
    Sphere,
    Capsule,
    Cylinder,
    Plane,
    Quad,
    Asset(String),
}

impl MeshKind {
    pub const PRIMITIVES: [MeshKind; 6] = [
        MeshKind::Cube,
        MeshKind::Sphere,
        MeshKind::Capsule,
        MeshKind::Cylinder,
        MeshKind::Plane,
        MeshKind::Quad,
    ];
    pub fn name(&self) -> String {
        match self {
            MeshKind::Asset(p) => file_stem(p),
            m => format!("{m:?}"),
        }
    }
}

pub fn file_stem(p: &str) -> String {
    std::path::Path::new(p)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Draws a shape.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct MeshRenderer {
    pub mesh: MeshKind,
    /// Colours are stored in linear space everywhere.
    pub color: [f32; 3],
    pub metallic: f32,
    pub smoothness: f32,
    pub emission: [f32; 3],
    pub cast_shadows: bool,
    /// An image file, or nothing for a plain colour.
    #[serde(default)]
    pub texture: Option<String>,
    #[serde(default = "one2")]
    pub tiling: [f32; 2],
    /// 1 is solid, 0 can't be seen.
    #[serde(default = "one")]
    pub alpha: f32,
}

fn one() -> f32 {
    1.0
}

fn one2() -> [f32; 2] {
    [1.0; 2]
}

fn ortho_size() -> f32 {
    5.0
}

/// How a light shines.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum LightKind {
    Directional,
    Point,
    Spot,
}

/// Lights up the scene.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Light {
    pub kind: LightKind,
    pub color: [f32; 3],
    pub intensity: f32,
    pub range: f32,
    pub spot_angle: f32,
    pub shadows: bool,
}

/// What the player sees through.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Camera {
    pub fov: f32,
    pub near: f32,
    pub far: f32,
    pub skybox: bool,
    pub background: [f32; 3],
    #[serde(default)]
    pub orthographic: bool,
    /// Half the height of the view when orthographic.
    #[serde(default = "ortho_size")]
    pub ortho_size: f32,
    /// The camera with the highest depth is the one the game shows.
    #[serde(default)]
    pub depth: f32,
}

/// Makes an object move with physics.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Rigidbody {
    pub mass: f32,
    pub drag: f32,
    pub angular_drag: f32,
    pub use_gravity: bool,
    pub is_kinematic: bool,
    pub freeze_rotation: bool,
    /// Axes the body may not move along.
    #[serde(default)]
    pub freeze_position: [bool; 3],
    #[serde(skip)]
    pub velocity: Vec3,
    #[serde(skip)]
    pub angular_velocity: Vec3,
    #[serde(skip)]
    pub pending_force: Vec3,
    #[serde(skip)]
    pub pending_impulse: Vec3,
    #[serde(skip)]
    pub pending_torque: Vec3,
    #[serde(skip)]
    pub pending_spin: Vec3,
}

/// The shape used for collisions.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum ColliderShape {
    Box { size: Vec3 },
    Sphere { radius: f32 },
    Capsule { radius: f32, height: f32 },
    Mesh { convex: bool },
}

/// Lets an object be touched.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Collider {
    pub shape: ColliderShape,
    pub center: Vec3,
    pub bounciness: f32,
    pub friction: f32,
    pub is_trigger: bool,
}

/// Plays a sound.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct AudioSource {
    pub clip: Option<String>,
    pub volume: f32,
    pub pitch: f32,
    pub looping: bool,
    pub play_on_awake: bool,
    pub mute: bool,
    /// 0 is equally loud everywhere, 1 gets quieter with distance.
    pub spatial: f32,
    pub min_distance: f32,
    pub max_distance: f32,
}

/// Walks, climbs steps and stops at walls, without being a Rigidbody.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct CharacterController {
    pub radius: f32,
    pub height: f32,
    pub center: Vec3,
    pub slope_limit: f32,
    pub step_offset: f32,
    #[serde(skip)]
    pub grounded: bool,
    #[serde(skip)]
    pub velocity: Vec3,
}

/// One small moving dot.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Particle {
    pub pos: Vec3,
    pub vel: Vec3,
    pub age: f32,
    pub life: f32,
}

/// Makes particles, such as smoke or sparks.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct ParticleSystem {
    pub play_on_awake: bool,
    pub looping: bool,
    pub duration: f32,
    /// New particles per second.
    pub rate: f32,
    /// How many appear at once when it starts.
    pub burst: u32,
    pub max: u32,
    pub lifetime: f32,
    pub speed: f32,
    /// How wide the cone is, in degrees. 180 is every direction.
    pub spread: f32,
    pub gravity: f32,
    pub size: f32,
    pub end_size: f32,
    pub color: [f32; 3],
    pub end_color: [f32; 3],
    #[serde(skip)]
    pub live: Vec<Particle>,
    #[serde(skip)]
    pub playing: bool,
    #[serde(skip)]
    pub started: bool,
    #[serde(skip)]
    pub time: f32,
    #[serde(skip)]
    pub due: f32,
    #[serde(skip)]
    pub seed: u64,
}

impl ParticleSystem {
    pub fn play(&mut self) {
        self.playing = true;
        self.started = true;
        self.time = 0.0;
        self.due = self.burst as f32
    }

    fn rand(&mut self) -> f32 {
        if self.seed == 0 {
            self.seed = 0x9E37_79B9_7F4A_7C15
        }
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn emit(&mut self, n: u32, pos: Vec3, rot: Quat) {
        for _ in 0..n {
            if self.live.len() >= self.max.min(5000) as usize {
                return;
            }
            let low = (self.spread.clamp(0.0, 180.0).to_radians()).cos();
            let y = low + (1.0 - low) * self.rand();
            let (sin, cos) = (self.rand() * std::f32::consts::TAU).sin_cos();
            let side = (1.0 - y * y).max(0.0).sqrt();
            let vel =
                rot * vec3(side * cos, y, side * sin) * self.speed * (0.8 + 0.4 * self.rand());
            let life = (self.lifetime * (0.8 + 0.4 * self.rand())).max(0.01);
            self.live.push(Particle {
                pos,
                vel,
                age: 0.0,
                life,
            });
        }
    }

    pub fn tick(&mut self, dt: f32, pos: Vec3, rot: Quat, gravity: Vec3) {
        if !self.started {
            self.started = true;
            if self.play_on_awake {
                self.play()
            }
        }
        if self.playing {
            self.time += dt;
            self.due += self.rate.max(0.0) * dt;
            let n = self.due as u32;
            self.due -= n as f32;
            self.emit(n, pos, rot);
            if self.time >= self.duration {
                if self.looping {
                    self.time = 0.0;
                    self.due += self.burst as f32
                } else {
                    self.playing = false;
                    self.due = 0.0
                }
            }
        }
        let pull = gravity * self.gravity * dt;
        for p in &mut self.live {
            p.age += dt;
            p.vel += pull;
            p.pos += p.vel * dt
        }
        self.live.retain(|p| p.age < p.life);
    }
}
// ---- UI, as in Unity's uGUI: a Canvas covers the screen and the elements under it are laid out by RectTransforms ----
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum ScaleMode {
    ConstantPixelSize,
    ScaleWithScreenSize,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Canvas {
    pub scale_mode: ScaleMode,
    /// Constant Pixel Size: how big one UI unit is.
    pub scale: f32,
    /// Scale With Screen Size: the screen size the layout was made for.
    pub reference: Vec2,
    /// 0 follows the width, 1 the height, in between a mix.
    pub match_height: f32,
    /// Canvases with a higher order are drawn on top.
    pub sort_order: i32,
}
/// Where a UI element sits inside its parent. All in UI units, with y going up, like Unity.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct RectTransform {
    /// Where the corners are pinned, as fractions of the parent: 0,0 is bottom left, 1,1 top right.
    pub anchor_min: Vec2,
    pub anchor_max: Vec2,
    /// The point of the element that `position` places, as a fraction of its size.
    pub pivot: Vec2,
    /// From the anchors to the pivot.
    pub position: Vec2,
    /// The size, on top of the space between the anchors.
    pub size: Vec2,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct UiImage {
    pub color: [f32; 3],
    pub alpha: f32,
    /// A picture to show, or nothing for a plain colour.
    pub texture: Option<String>,
    /// Does it catch clicks?
    pub raycast_target: bool,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct UiText {
    pub text: String,
    pub size: f32,
    pub color: [f32; 3],
    pub align: TextAlign,
    pub raycast_target: bool,
}
/// A function to call when a UI control is used: clicked, dragged, switched or typed in.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct OnClick {
    pub target: Option<Id>,
    pub function: String,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct UiButton {
    pub interactable: bool,
    /// How the button's Image is tinted in each state.
    pub normal: [f32; 3],
    pub highlighted: [f32; 3],
    pub pressed: [f32; 3],
    pub disabled: [f32; 3],
    pub on_click: Vec<OnClick>,
    #[serde(skip)]
    pub hovered: bool,
    #[serde(skip)]
    pub held: bool,
}
impl UiButton {
    /// The tint for the state it is in, and how see-through it is.
    pub fn tint(&self) -> ([f32; 3], f32) {
        if !self.interactable {
            (self.disabled, 0.5)
        } else if self.held && self.hovered {
            (self.pressed, 1.0)
        } else if self.hovered {
            (self.highlighted, 1.0)
        } else {
            (self.normal, 1.0)
        }
    }
}
/// A bar with a handle to drag, for a number between `min` and `max`.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct UiSlider {
    pub interactable: bool,
    pub min: f32,
    pub max: f32,
    pub value: f32,
    /// Only whole numbers: 0, 1, 2…
    pub whole_numbers: bool,
    pub background: [f32; 3],
    pub fill: [f32; 3],
    pub handle: [f32; 3],
    /// Called with the new value as it changes.
    pub on_value_changed: Vec<OnClick>,
    #[serde(skip)]
    pub hovered: bool,
    #[serde(skip)]
    pub held: bool,
}
/// A box that is ticked or not. Its label is a Text below it in the hierarchy.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct UiToggle {
    pub interactable: bool,
    pub is_on: bool,
    pub box_color: [f32; 3],
    pub check_color: [f32; 3],
    /// Called with true or false when it is switched.
    pub on_value_changed: Vec<OnClick>,
    #[serde(skip)]
    pub hovered: bool,
    #[serde(skip)]
    pub held: bool,
}
/// A box to type text into. Its background is an Image on the same object.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct UiInput {
    pub interactable: bool,
    pub text: String,
    /// Shown, faded, while the box is empty.
    pub placeholder: String,
    /// The most characters it takes; 0 for no limit.
    pub character_limit: u32,
    /// Show stars instead of the letters.
    pub password: bool,
    pub size: f32,
    pub color: [f32; 3],
    /// Called with the text each time it changes.
    pub on_value_changed: Vec<OnClick>,
    /// Called with the text when Enter is pressed or the box is left.
    pub on_end_edit: Vec<OnClick>,
    #[serde(skip)]
    pub focused: bool,
}

/// A script variable that can be changed in the Inspector.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum FieldValue {
    Float(f64),
    Int(i64),
    Bool(bool),
    Str(String),
    Vec3(Vec3),
}

/// A script on an object.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Script {
    pub path: String,
    /// Values changed in the Inspector; anything else uses the script's default.
    pub fields: BTreeMap<String, FieldValue>,
}

/// All the kinds of component.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Kind {
    MeshRenderer(MeshRenderer),
    Light(Light),
    Camera(Camera),
    Rigidbody(Rigidbody),
    Collider(Collider),
    Script(Script),
    AudioSource(AudioSource),
    CharacterController(CharacterController),
    ParticleSystem(ParticleSystem),
    Canvas(Canvas),
    RectTransform(RectTransform),
    Image(UiImage),
    Text(UiText),
    Button(UiButton),
    Slider(UiSlider),
    Toggle(UiToggle),
    InputField(UiInput),
}

/// A part of an object that gives it an ability.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Component {
    pub enabled: bool,
    pub kind: Kind,
}

impl From<Kind> for Component {
    fn from(kind: Kind) -> Self {
        Self {
            enabled: true,
            kind,
        }
    }
}

impl Kind {
    pub fn mesh(mesh: MeshKind) -> Self {
        Kind::MeshRenderer(MeshRenderer {
            mesh,
            color: [0.8; 3],
            metallic: 0.0,
            smoothness: 0.5,
            emission: [0.0; 3],
            cast_shadows: true,
            texture: None,
            tiling: [1.0; 2],
            alpha: 1.0,
        })
    }

    pub fn light(kind: LightKind) -> Self {
        Kind::Light(Light {
            kind,
            color: if kind == LightKind::Directional {
                [1.0, 0.904, 0.672]
            } else {
                [1.0; 3]
            },
            intensity: if kind == LightKind::Directional {
                1.0
            } else {
                3.0
            },
            range: 10.0,
            spot_angle: 45.0,
            shadows: kind == LightKind::Directional,
        })
    }

    pub fn camera() -> Self {
        Kind::Camera(Camera {
            fov: 60.0,
            near: 0.1,
            far: 500.0,
            skybox: true,
            background: [0.03, 0.08, 0.19],
            orthographic: false,
            ortho_size: 5.0,
            depth: 0.0,
        })
    }

    pub fn rigidbody() -> Self {
        Kind::Rigidbody(Rigidbody {
            mass: 1.0,
            drag: 0.0,
            angular_drag: 0.05,
            use_gravity: true,
            is_kinematic: false,
            freeze_rotation: false,
            freeze_position: [false; 3],
            velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            pending_force: Vec3::ZERO,
            pending_impulse: Vec3::ZERO,
            pending_torque: Vec3::ZERO,
            pending_spin: Vec3::ZERO,
        })
    }

    pub fn collider(shape: ColliderShape) -> Self {
        Kind::Collider(Collider {
            shape,
            center: Vec3::ZERO,
            bounciness: 0.0,
            friction: 0.6,
            is_trigger: false,
        })
    }

    pub fn script(path: &str) -> Self {
        Kind::Script(Script {
            path: path.into(),
            fields: BTreeMap::new(),
        })
    }

    pub fn audio() -> Self {
        Kind::AudioSource(AudioSource {
            clip: None,
            volume: 1.0,
            pitch: 1.0,
            looping: false,
            play_on_awake: true,
            mute: false,
            spatial: 0.0,
            min_distance: 1.0,
            max_distance: 50.0,
        })
    }

    pub fn character() -> Self {
        Kind::CharacterController(CharacterController {
            radius: 0.5,
            height: 2.0,
            center: Vec3::ZERO,
            slope_limit: 45.0,
            step_offset: 0.3,
            grounded: false,
            velocity: Vec3::ZERO,
        })
    }

    pub fn particles() -> Self {
        Kind::ParticleSystem(ParticleSystem {
            play_on_awake: true,
            looping: true,
            duration: 5.0,
            rate: 20.0,
            burst: 0,
            max: 500,
            lifetime: 2.0,
            speed: 3.0,
            spread: 25.0,
            gravity: 0.0,
            size: 0.25,
            end_size: 0.05,
            color: [1.0, 0.75, 0.3],
            end_color: [1.0, 0.1, 0.02],
            live: vec![],
            playing: false,
            started: false,
            time: 0.0,
            due: 0.0,
            seed: 0,
        })
    }
    pub fn canvas() -> Self {
        Kind::Canvas(Canvas {
            scale_mode: ScaleMode::ConstantPixelSize,
            scale: 1.0,
            reference: vec2(800.0, 600.0),
            match_height: 0.5,
            sort_order: 0,
        })
    }
    /// Centred in its parent, this big.
    pub fn rect(w: f32, h: f32) -> Self {
        Kind::RectTransform(RectTransform {
            anchor_min: Vec2::splat(0.5),
            anchor_max: Vec2::splat(0.5),
            pivot: Vec2::splat(0.5),
            position: Vec2::ZERO,
            size: vec2(w, h),
        })
    }
    /// Covering its whole parent.
    pub fn rect_stretched() -> Self {
        Kind::RectTransform(RectTransform {
            anchor_min: Vec2::ZERO,
            anchor_max: Vec2::ONE,
            pivot: Vec2::splat(0.5),
            position: Vec2::ZERO,
            size: Vec2::ZERO,
        })
    }
    pub fn image() -> Self {
        Kind::Image(UiImage {
            color: [1.0; 3],
            alpha: 1.0,
            texture: None,
            raycast_target: true,
        })
    }
    pub fn text(t: &str) -> Self {
        Kind::Text(UiText {
            text: t.into(),
            size: 14.0,
            color: [0.032; 3],
            align: TextAlign::Center,
            raycast_target: true,
        })
    }
    pub fn button() -> Self {
        Kind::Button(UiButton {
            interactable: true,
            normal: [1.0; 3],
            highlighted: [0.91; 3],
            pressed: [0.58; 3],
            disabled: [0.58; 3],
            on_click: vec![],
            hovered: false,
            held: false,
        })
    }
    pub fn slider() -> Self {
        Kind::Slider(UiSlider {
            interactable: true,
            min: 0.0,
            max: 1.0,
            value: 0.0,
            whole_numbers: false,
            background: [0.32; 3],
            fill: [0.85; 3],
            handle: [1.0; 3],
            on_value_changed: vec![],
            hovered: false,
            held: false,
        })
    }
    pub fn toggle() -> Self {
        Kind::Toggle(UiToggle {
            interactable: true,
            is_on: true,
            box_color: [1.0; 3],
            check_color: [0.032; 3],
            on_value_changed: vec![],
            hovered: false,
            held: false,
        })
    }
    pub fn input_field() -> Self {
        Kind::InputField(UiInput {
            interactable: true,
            text: String::new(),
            placeholder: "Enter text...".into(),
            character_limit: 0,
            password: false,
            size: 14.0,
            color: [0.032; 3],
            on_value_changed: vec![],
            on_end_edit: vec![],
            focused: false,
        })
    }
    /// A component by the name scripts use for it.
    pub fn by_name(name: &str) -> Option<Self> {
        Some(match name {
            "Rigidbody" => Kind::rigidbody(),
            "Light" => Kind::light(LightKind::Point),
            "Camera" => Kind::camera(),
            "MeshRenderer" | "Renderer" => Kind::mesh(MeshKind::Cube),
            "BoxCollider" => Kind::collider(ColliderShape::Box { size: Vec3::ONE }),
            "SphereCollider" => Kind::collider(ColliderShape::Sphere { radius: 0.5 }),
            "CapsuleCollider" => Kind::collider(ColliderShape::Capsule {
                radius: 0.5,
                height: 2.0,
            }),
            "MeshCollider" => Kind::collider(ColliderShape::Mesh { convex: false }),
            "AudioSource" => Kind::audio(),
            "CharacterController" => Kind::character(),
            "ParticleSystem" => Kind::particles(),
            "Canvas" => Kind::canvas(),
            "RectTransform" => Kind::rect(100.0, 100.0),
            "Image" => Kind::image(),
            "Text" => Kind::text("New Text"),
            "Button" => Kind::button(),
            "Slider" => Kind::slider(),
            "Toggle" => Kind::toggle(),
            "InputField" => Kind::input_field(),
            _ => return None,
        })
    }

    /// Is this what a script means by `name`?
    pub fn is(&self, name: &str) -> bool {
        match self {
            Kind::Script(s) => name == s.path || name == file_stem(&s.path),
            Kind::Collider(_) if name == "Collider" => true,
            Kind::MeshRenderer(_) if name == "Renderer" => true,
            k => k.name().replace(' ', "") == name,
        }
    }

    pub fn name(&self) -> String {
        match self {
            Kind::AudioSource(_) => "Audio Source".into(),
            Kind::CharacterController(_) => "Character Controller".into(),
            Kind::ParticleSystem(_) => "Particle System".into(),
            Kind::MeshRenderer(_) => "Mesh Renderer".into(),
            Kind::Light(_) => "Light".into(),
            Kind::Camera(_) => "Camera".into(),
            Kind::Rigidbody(_) => "Rigidbody".into(),
            Kind::Collider(c) => match c.shape {
                ColliderShape::Box { .. } => "Box Collider".into(),
                ColliderShape::Sphere { .. } => "Sphere Collider".into(),
                ColliderShape::Capsule { .. } => "Capsule Collider".into(),
                ColliderShape::Mesh { .. } => "Mesh Collider".into(),
            },
            Kind::Script(s) => format!("{} (Script)", file_stem(&s.path)),
            Kind::Canvas(_) => "Canvas".into(),
            Kind::RectTransform(_) => "Rect Transform".into(),
            Kind::Image(_) => "Image".into(),
            Kind::Text(_) => "Text".into(),
            Kind::Button(_) => "Button".into(),
            Kind::Slider(_) => "Slider".into(),
            Kind::Toggle(_) => "Toggle".into(),
            Kind::InputField(_) => "Input Field".into(),
        }
    }

    /// Two components with the same slot can't live on one object.
    fn slot(&self) -> String {
        match self {
            Kind::Collider(_) => "Collider".into(),
            // Like Unity, one object draws one thing.
            Kind::Image(_) | Kind::Text(_) => "Graphic".into(),
            // And one control.
            Kind::Button(_) | Kind::Slider(_) | Kind::Toggle(_) | Kind::InputField(_) => {
                "Selectable".into()
            }
            Kind::Script(s) => format!("script:{}", s.path),
            k => k.name(),
        }
    }
}

/// One thing in the scene.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct GameObject {
    pub id: Id,
    pub name: String,
    pub active: bool,
    pub parent: Option<Id>,
    pub children: Vec<Id>,
    pub transform: Transform,
    pub components: Vec<Component>,
    #[serde(default = "untagged")]
    pub tag: String,
    #[serde(default)]
    pub layer: u8,
    /// Stays when another scene is loaded.
    #[serde(skip)]
    pub keep: bool,
}

fn untagged() -> String {
    "Untagged".into()
}

/// Makes a pair of functions for each component: one to read it, one to change it.
macro_rules! getters {
    ($($f:ident $fm:ident $v:ident $t:ty;)*) => { $(
        pub fn $f(&self) -> Option<&$t> {
            self.components.iter().find_map(|c| match &c.kind {
                Kind::$v(x) if c.enabled => Some(x),
                _ => None,
            })
        }

        #[allow(dead_code)]
        pub fn $fm(&mut self) -> Option<&mut $t> {
            self.components.iter_mut().find_map(|c| match &mut c.kind {
                Kind::$v(x) => Some(x),
                _ => None,
            })
        }
    )* };
}

impl GameObject {
    getters! {
        renderer renderer_mut MeshRenderer MeshRenderer;
        light light_mut Light Light;
        camera camera_mut Camera Camera;
        rigidbody rigidbody_mut Rigidbody Rigidbody;
        collider collider_mut Collider Collider;
        audio audio_mut AudioSource AudioSource;
        character character_mut CharacterController CharacterController;
        particles particles_mut ParticleSystem ParticleSystem;
        canvas canvas_mut Canvas Canvas;
        rect rect_mut RectTransform RectTransform;
        image image_mut Image UiImage;
        text text_mut Text UiText;
        button button_mut Button UiButton;
        slider slider_mut Slider UiSlider;
        toggle toggle_mut Toggle UiToggle;
        input_field input_field_mut InputField UiInput;
    }

    /// Returns false if an equivalent component is already attached.
    pub fn add(&mut self, kind: Kind) -> bool {
        if self.components.iter().any(|c| c.kind.slot() == kind.slot()) {
            return false;
        }
        self.components.push(kind.into());
        true
    }
}

/// The sky, background light and fog of a scene.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Environment {
    pub sky: [f32; 3],
    pub horizon: [f32; 3],
    pub ground: [f32; 3],
    pub ambient: f32,
    #[serde(default)]
    pub fog: bool,
    #[serde(default)]
    pub fog_color: [f32; 3],
    #[serde(default)]
    pub fog_density: f32,
    /// Brightness of the whole picture.
    #[serde(default = "one")]
    pub exposure: f32,
    /// Roll off very bright light smoothly instead of clipping it to white.
    #[serde(default = "yes")]
    pub tone_mapping: bool,
    /// Draw the sun and its glow in the sky, in the direction of the main directional light.
    #[serde(default = "yes")]
    pub sun: bool,
}
fn yes() -> bool {
    true
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            sky: [0.09, 0.2, 0.43],
            horizon: [0.52, 0.64, 0.75],
            ground: [0.12, 0.11, 0.1],
            ambient: 0.55,
            fog: false,
            fog_color: [0.52, 0.64, 0.75],
            fog_density: 0.02,
            exposure: 1.0,
            tone_mapping: true,
            sun: true,
        }
    }
}

/// Every object, and the settings they share.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Scene {
    pub objects: BTreeMap<Id, GameObject>,
    pub roots: Vec<Id>,
    next_id: Id,
    pub env: Environment,
    #[serde(default = "gravity")]
    pub gravity: Vec3,
    /// For each layer, the layers it passes through. Set by Physics.IgnoreLayerCollision.
    #[serde(skip)]
    pub ignore: [u32; 32],
}

fn gravity() -> Vec3 {
    vec3(0.0, -9.81, 0.0)
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            objects: BTreeMap::new(),
            roots: vec![],
            next_id: 0,
            env: Environment::default(),
            gravity: gravity(),
            ignore: [0; 32],
        }
    }
}

impl Scene {
    pub fn get(&self, id: Id) -> Option<&GameObject> {
        self.objects.get(&id)
    }
    /// The Canvas this object is on or under, if any.
    pub fn canvas_of(&self, id: Id) -> Option<Id> {
        let mut at = Some(id);
        while let Some(i) = at {
            let o = self.get(i)?;
            if o.components
                .iter()
                .any(|c| matches!(c.kind, Kind::Canvas(_)))
            {
                return Some(i);
            }
            at = o.parent;
        }
        None
    }
    pub fn get_mut(&mut self, id: Id) -> Option<&mut GameObject> {
        self.objects.get_mut(&id)
    }

    pub fn create(&mut self, name: &str, kinds: Vec<Kind>) -> Id {
        self.next_id += 1;
        let id = self.next_id;
        self.objects.insert(
            id,
            GameObject {
                id,
                name: name.into(),
                active: true,
                parent: None,
                children: vec![],
                transform: Transform::default(),
                components: kinds.into_iter().map(Into::into).collect(),
                tag: untagged(),
                layer: 0,
                keep: false,
            },
        );
        self.roots.push(id);
        id
    }

    pub fn create_primitive(&mut self, mesh: MeshKind) -> Id {
        let shape = match mesh {
            MeshKind::Sphere => ColliderShape::Sphere { radius: 0.5 },
            MeshKind::Capsule | MeshKind::Cylinder => ColliderShape::Capsule {
                radius: 0.5,
                height: 2.0,
            },
            MeshKind::Plane => ColliderShape::Box {
                size: vec3(10.0, 0.02, 10.0),
            },
            MeshKind::Quad => ColliderShape::Box {
                size: vec3(1.0, 1.0, 0.02),
            },
            _ => ColliderShape::Box { size: Vec3::ONE },
        };
        let name = mesh.name();
        self.create(&name, vec![Kind::mesh(mesh), Kind::collider(shape)])
    }

    pub fn new_default() -> Self {
        let mut s = Scene::default();
        let c = s.create("Main Camera", vec![Kind::camera()]);
        s.get_mut(c).unwrap().transform.position = vec3(0.0, 1.0, -10.0);
        s.get_mut(c).unwrap().tag = "MainCamera".into();
        let l = s.create(
            "Directional Light",
            vec![Kind::light(LightKind::Directional)],
        );
        let t = &mut s.get_mut(l).unwrap().transform;
        t.position = vec3(0.0, 3.0, 0.0);
        t.euler = vec3(50.0, -30.0, 0.0);
        s
    }

    pub fn world_matrix(&self, id: Id) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        let mut cur = Some(id);
        while let Some(o) = cur.and_then(|c| self.get(c)) {
            m = o.transform.matrix() * m;
            cur = o.parent;
        }
        m
    }

    pub fn world_rotation(&self, id: Id) -> Quat {
        let mut q = Quat::IDENTITY;
        let mut cur = Some(id);
        while let Some(o) = cur.and_then(|c| self.get(c)) {
            q = o.transform.rotation() * q;
            cur = o.parent;
        }
        q.normalize()
    }

    pub fn world_position(&self, id: Id) -> Vec3 {
        self.world_matrix(id).w_axis.truncate()
    }

    pub fn set_world_position(&mut self, id: Id, p: Vec3) {
        let local = match self.get(id).and_then(|o| o.parent) {
            Some(par) => {
                let l = self.world_matrix(par).inverse().transform_point3(p);
                if !l.is_finite() {
                    return;
                } // parent scaled to zero
                l
            }
            None => p,
        };
        if let Some(o) = self.get_mut(id) {
            o.transform.position = local
        }
    }

    pub fn set_world_rotation(&mut self, id: Id, q: Quat) {
        let pq = self
            .get(id)
            .and_then(|o| o.parent)
            .map_or(Quat::IDENTITY, |p| self.world_rotation(p));
        if let Some(o) = self.get_mut(id) {
            o.transform.euler = euler_from_quat(pq.inverse() * q)
        }
    }

    pub fn is_active(&self, id: Id) -> bool {
        let mut cur = Some(id);
        while let Some(c) = cur {
            match self.get(c) {
                Some(o) if o.active => cur = o.parent,
                _ => return false,
            }
        }
        true
    }

    pub fn is_ancestor(&self, ancestor: Id, id: Id) -> bool {
        let mut cur = Some(id);
        while let Some(c) = cur {
            if c == ancestor {
                return true;
            }
            cur = self.get(c).and_then(|o| o.parent);
        }
        false
    }

    fn detach(&mut self, id: Id) {
        match self.get(id).and_then(|o| o.parent) {
            Some(p) => {
                if let Some(p) = self.get_mut(p) {
                    p.children.retain(|c| *c != id)
                }
            }
            None => self.roots.retain(|c| *c != id),
        }
    }

    /// Re-parents while keeping the object where it is in the world.
    pub fn set_parent(&mut self, id: Id, parent: Option<Id>) {
        if self.get(id).is_none()
            || parent.is_some_and(|p| self.get(p).is_none() || self.is_ancestor(id, p))
        {
            return;
        }
        let world = self.world_matrix(id);
        self.detach(id);
        match parent {
            Some(p) => self.get_mut(p).unwrap().children.push(id),
            None => self.roots.push(id),
        }
        let local = parent
            .map_or(Mat4::IDENTITY, |p| self.world_matrix(p))
            .inverse()
            * world;
        let o = self.get_mut(id).unwrap();
        o.parent = parent;
        let (s, r, t) = local.to_scale_rotation_translation();
        if t.is_finite() && s.is_finite() && r.is_finite() {
            o.transform = Transform {
                position: t,
                euler: euler_from_quat(r),
                scale: s,
            };
        }
    }

    pub fn delete(&mut self, id: Id) {
        if self.get(id).is_none() {
            return;
        }
        self.detach(id);
        let mut stack = vec![id];
        while let Some(i) = stack.pop() {
            if let Some(o) = self.objects.remove(&i) {
                stack.extend(o.children)
            }
        }
    }

    pub fn duplicate(&mut self, id: Id) -> Option<Id> {
        let src = self.get(id)?;
        let parent = src.parent;
        let name = self.unique_name(&src.name.clone());
        let new = self.copy_tree(id, parent);
        self.get_mut(new)?.name = name;
        match parent {
            Some(p) => self.get_mut(p)?.children.push(new),
            None => self.roots.push(new),
        }
        Some(new)
    }

    /// An object and everything inside it.
    pub fn tree(&self, id: Id) -> Vec<Id> {
        let (mut out, mut stack) = (vec![], vec![id]);
        while let Some(i) = stack.pop() {
            if let Some(o) = self.get(i) {
                out.push(i);
                stack.extend(o.children.iter().rev())
            }
        }
        out
    }

    /// The list an object sits in: its parent's children, or the top level.
    pub fn siblings(&mut self, id: Id) -> Option<&mut Vec<Id>> {
        match self.get(id)?.parent {
            Some(p) => self.get_mut(p).map(|o| &mut o.children),
            None => Some(&mut self.roots),
        }
    }

    /// Bring in every object of another scene. Ids are changed so they can't clash. Returns the new
    /// top-level objects.
    pub fn absorb(&mut self, other: Scene) -> Vec<Id> {
        let shift = self.next_id;
        let top: Vec<Id> = other.roots.iter().map(|i| i + shift).collect();
        for (id, mut o) in other.objects {
            o.id += shift;
            o.parent = o.parent.map(|p| p + shift);
            for c in &mut o.children {
                *c += shift
            }
            self.objects.insert(id + shift, o);
        }
        self.roots.extend(&top);
        self.next_id += other.next_id;
        top
    }

    /// Change to another scene, keeping only objects marked to stay.
    pub fn replace_with(&mut self, next: Scene) {
        let gone: Vec<Id> = self
            .roots
            .iter()
            .copied()
            .filter(|r| !self.get(*r).is_some_and(|o| o.keep))
            .collect();
        for g in gone {
            self.delete(g)
        }
        self.env = next.env.clone();
        self.gravity = next.gravity;
        self.absorb(next);
    }

    /// Save one object, and everything inside it, as a prefab.
    pub fn save_prefab(&self, id: Id, path: &str) -> Result<(), String> {
        let mut s = self.clone();
        s.set_parent(id, None);
        for r in s.roots.clone() {
            if r != id {
                s.delete(r)
            }
        }
        if let Some(o) = s.get_mut(id) {
            o.active = true
        }
        s.save(path)
    }

    /// Put a copy of a prefab in the scene.
    pub fn add_prefab(&mut self, prefab: &Scene) -> Option<Id> {
        let id = self.absorb(prefab.clone()).first().copied()?;
        Some(id)
    }

    fn copy_tree(&mut self, id: Id, parent: Option<Id>) -> Id {
        let mut o = self.objects[&id].clone();
        self.next_id += 1;
        let new = self.next_id;
        o.id = new;
        o.parent = parent;
        let kids = std::mem::take(&mut o.children);
        self.objects.insert(new, o);
        let kids = kids
            .into_iter()
            .map(|k| self.copy_tree(k, Some(new)))
            .collect();
        self.objects.get_mut(&new).unwrap().children = kids;
        new
    }

    pub fn unique_name(&self, base: &str) -> String {
        let names: HashSet<&str> = self.objects.values().map(|o| o.name.as_str()).collect();
        if !names.contains(base) {
            return base.into();
        }
        let stem = match base.rfind(" (") {
            Some(i)
                if base.ends_with(')') && base[i + 2..base.len() - 1].parse::<u32>().is_ok() =>
            {
                &base[..i]
            }
            _ => base,
        };
        (1..)
            .map(|i| format!("{stem} ({i})"))
            .find(|n| !names.contains(n.as_str()))
            .unwrap()
    }

    pub fn find(&self, name: &str) -> Option<Id> {
        self.objects
            .values()
            .find(|o| o.name == name && self.is_active(o.id))
            .map(|o| o.id)
    }

    pub fn main_camera(&self) -> Option<Id> {
        let mut best: Option<(f32, Id)> = None;
        for o in self.objects.values() {
            let Some(c) = o.camera() else { continue };
            if best.is_none_or(|b| c.depth > b.0) && self.is_active(o.id) {
                best = Some((c.depth, o.id))
            }
        }
        best.map(|b| b.1)
    }

    pub fn save(&self, path: &str) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        // Write to a side file first so a crash can't leave a half-written scene.
        let tmp = format!("{path}.tmp");
        std::fs::write(&tmp, json)
            .and_then(|_| std::fs::rename(&tmp, path))
            .map_err(|e| e.to_string())
    }

    pub fn load(path: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parenting_keeps_world_position() {
        let mut s = Scene::default();
        let a = s.create_primitive(MeshKind::Cube);
        let b = s.create_primitive(MeshKind::Cube);
        s.get_mut(a).unwrap().transform = Transform {
            position: vec3(1.0, 2.0, 3.0),
            euler: vec3(0.0, 90.0, 0.0),
            scale: Vec3::splat(2.0),
        };
        s.get_mut(b).unwrap().transform.position = vec3(5.0, 0.0, 0.0);
        s.set_parent(b, Some(a));
        assert!((s.world_position(b) - vec3(5.0, 0.0, 0.0)).length() < 1e-3);
        s.set_parent(a, Some(b)); // would make a loop: ignored
        assert_eq!(s.get(a).unwrap().parent, None);
        let c = s.duplicate(a).unwrap();
        assert_eq!(s.objects.len(), 4);
        assert_eq!(s.get(c).unwrap().name, "Cube (1)");
        s.delete(a);
        assert_eq!(s.objects.len(), 2);
    }

    #[test]
    fn prefabs_and_scene_changes_never_mix_up_ids() {
        let mut s = Scene::new_default();
        let a = s.create_primitive(MeshKind::Cube);
        let b = s.create_primitive(MeshKind::Sphere);
        s.set_parent(b, Some(a));
        let f = std::env::temp_dir().join(format!("forge-prefab-{}.prefab", std::process::id()));
        let f = f.to_string_lossy();
        s.save_prefab(a, &f).unwrap();
        let p = Scene::load(&f).unwrap();
        assert_eq!(p.objects.len(), 2);
        let n = s.add_prefab(&p).unwrap();
        assert_eq!(s.objects.len(), 6);
        assert_eq!(s.tree(n).len(), 2);
        s.get_mut(n).unwrap().keep = true;
        s.replace_with(Scene::new_default());
        assert_eq!(s.objects.len(), 4);
        assert!(s.get(n).is_some() && s.get(a).is_none());
        std::fs::remove_file(&*f).ok();
    }

    #[test]
    fn save_load_roundtrip() {
        let s = Scene::new_default();
        let t = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Scene>(&t).unwrap(), s);
    }
}
