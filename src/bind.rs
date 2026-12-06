//! Every function and property scripts can use, named after Unity's. `api.txt` documents them.

use crate::{
    debug::{self, Dbg},
    physics::{self, Look},
    render::View,
    scene::*,
    script::*,
};
use glam::*;
use rhai::{
    Dynamic, Engine, EvalAltResult, FuncRegistration, ImmutableString, Map, NativeCallContext,
};
use std::sync::Arc;

// Handles: scripts hold ids, never the objects themselves.
/// Scripts hold this as `transform`.
#[derive(Clone, Copy)]
pub struct TransformH(pub Id);

/// Scripts hold this as `gameObject`.
#[derive(Clone, Copy)]
pub struct ObjH(pub Id);

/// Scripts hold this as `rigidbody`.
#[derive(Clone, Copy)]
pub struct BodyH(pub Id);

/// Scripts hold this as `light`.
#[derive(Clone, Copy)]
pub struct LightH(pub Id);

/// Scripts hold this as `renderer`.
#[derive(Clone, Copy)]
pub struct RendH(pub Id);

/// Scripts hold this as `collider`.
#[derive(Clone, Copy)]
pub struct ColH(pub Id);

/// Scripts hold this as `camera`.
#[derive(Clone, Copy)]
pub struct CamH(pub Id);

/// Scripts hold this as `audio`.
#[derive(Clone, Copy)]
pub struct AudioH(pub Id);

/// Scripts hold this as `controller`.
#[derive(Clone, Copy)]
pub struct CharH(pub Id);

/// Scripts hold this as `particles`.
#[derive(Clone, Copy)]
pub struct PartH(pub Id);

/// Scripts get this from GetComponent("Canvas").
#[derive(Clone, Copy)]
pub struct CanvasH(pub Id);

/// Scripts get this from GetComponent("RectTransform").
#[derive(Clone, Copy)]
pub struct RectH(pub Id);

/// Scripts get this from GetComponent("Image").
#[derive(Clone, Copy)]
pub struct ImageH(pub Id);

/// Scripts get this from GetComponent("Text").
#[derive(Clone, Copy)]
pub struct TextH(pub Id);

/// Scripts get this from GetComponent("Button").
#[derive(Clone, Copy)]
pub struct ButtonH(pub Id);

/// Scripts get this from GetComponent("Slider").
#[derive(Clone, Copy)]
pub struct SliderH(pub Id);

/// Scripts get this from GetComponent("Toggle").
#[derive(Clone, Copy)]
pub struct ToggleH(pub Id);

/// Scripts get this from GetComponent("InputField").
#[derive(Clone, Copy)]
pub struct InputFieldH(pub Id);

/// Another script on an object: the object, and the script's file.
#[derive(Clone)]
pub struct ScriptH(pub Id, pub String);

#[derive(Clone, Copy)]
struct InputNs;

#[derive(Clone, Copy)]
struct TimeNs;

#[derive(Clone, Copy)]
struct DebugNs;

#[derive(Clone, Copy)]
struct ObjNs;

#[derive(Clone, Copy)]
struct MathNs;

#[derive(Clone, Copy)]
struct RandNs;

#[derive(Clone, Copy)]
struct VecNs;

#[derive(Clone, Copy)]
struct QuatNs;

#[derive(Clone, Copy)]
struct ColorNs;

#[derive(Clone, Copy)]
struct PhysNs;

#[derive(Clone, Copy)]
struct SceneNs;

#[derive(Clone, Copy)]
struct AppNs;

#[derive(Clone, Copy)]
struct PrefsNs;

#[derive(Clone, Copy)]
struct ScreenNs;

#[derive(Clone, Copy)]
struct CursorNs;

#[derive(Clone, Copy)]
struct GuiNs;

#[derive(Clone, Copy)]
struct CamNs;

#[derive(Clone, Copy)]
struct AudioNs;

#[derive(Clone, Copy)]
struct EnvNs;

/// KeyCode.Space, ForceMode.Impulse and so on are just their own names.
#[derive(Clone, Copy)]
struct NamesNs;

/// What a function returns when it can fail with a script error.
type Res<T> = Result<T, Box<EvalAltResult>>;

fn num(d: &Dynamic) -> Res<f32> {
    num64(d).map(|f| f as f32)
}

fn num64(d: &Dynamic) -> Res<f64> {
    d.as_float()
        .or_else(|_| d.as_int().map(|i| i as f64))
        .map_err(|t| format!("expected a number, got {t}").into())
}

fn v3(x: Dynamic, y: Dynamic, z: Dynamic) -> Res<Vec3> {
    Ok(vec3(num(&x)?, num(&y)?, num(&z)?))
}

fn missing(what: &str) -> Box<EvalAltResult> {
    format!("This object has no {what} (or it was destroyed)").into()
}

fn with_obj<R>(id: Id, f: impl FnOnce(&mut GameObject) -> R) -> Res<R> {
    ctx(|c| {
        c.scene
            .get_mut(id)
            .map(f)
            .ok_or_else(|| missing("GameObject"))
    })
}

/// Makes the `with_...` functions, which change one component of an object.
macro_rules! with {
    ($($f:ident $get:ident $t:ty, $name:literal;)*) => {
        $(
            fn $f<R>(id: Id, f: impl FnOnce(&mut $t) -> R) -> Res<R> {
                ctx(|c| {
                    c.scene
                        .get_mut(id)
                        .and_then(|o| o.$get())
                        .map(f)
                        .ok_or_else(|| missing($name))
                })
            }
        )*
    };
}
with! {
    with_body rigidbody_mut Rigidbody, "Rigidbody";
    with_light light_mut Light, "Light";
    with_rend renderer_mut MeshRenderer, "Mesh Renderer";
    with_col collider_mut Collider, "Collider";
    with_cam camera_mut Camera, "Camera";
    with_audio audio_mut AudioSource, "Audio Source";
    with_char character_mut CharacterController, "Character Controller";
    with_part particles_mut ParticleSystem, "Particle System";
    with_canvas canvas_mut Canvas, "Canvas";
    with_rect rect_mut RectTransform, "Rect Transform";
    with_image image_mut UiImage, "Image";
    with_text text_mut UiText, "Text";
    with_button button_mut UiButton, "Button";
    with_slider slider_mut UiSlider, "Slider";
    with_toggle toggle_mut UiToggle, "Toggle";
    with_input_field input_field_mut UiInput, "Input Field";
}

/// The object behind any kind of handle, and what kind it is.
pub fn handle_of(d: &Dynamic) -> Option<(Id, String)> {
    macro_rules! look {
        ($($t:ident $n:literal,)*) => {
            $(
                if let Some(h) = d.clone().try_cast::<$t>() {
                    return Some((h.0, $n.into()));
                }
            )*
        };
    }
    look! {
        ObjH "GameObject",
        TransformH "Transform",
        BodyH "Rigidbody",
        LightH "Light",
        RendH "Renderer",
        ColH "Collider",
        CamH "Camera",
        AudioH "AudioSource",
        CharH "CharacterController",
        PartH "ParticleSystem",
        CanvasH "Canvas",
        RectH "RectTransform",
        ImageH "Image",
        TextH "Text",
        ButtonH "Button",
        SliderH "Slider",
        ToggleH "Toggle",
        InputFieldH "InputField",
    }
    d.clone()
        .try_cast::<ScriptH>()
        .map(|h| (h.0, file_stem(&h.1)))
}

fn id_of(d: &Dynamic) -> Res<Id> {
    handle_of(d)
        .map(|h| h.0)
        .ok_or_else(|| format!("expected an object, got {}", d.type_name()).into())
}

/// A setter that may be used on the engine-provided variables, which Rhai treats as constants.
macro_rules! set {
    ($e:expr, $name:literal, $f:expr) => {
        FuncRegistration::new_setter($name)
            .with_purity(true)
            .register_into_engine($e, $f);
    };
}
macro_rules! method {
    ($e:expr, $name:literal, $f:expr) => {
        FuncRegistration::new($name)
            .with_purity(true)
            .register_into_engine($e, $f);
    };
}

/// A property kept in a component: number, yes/no or vector.
macro_rules! prop {
    (num $e:expr, $name:literal, $h:ty, $with:ident, $($f:tt)+) => {
        $e.register_get($name, |h: &mut $h| $with(h.0, |x| x.$($f)+ as f64));
        set!($e, $name, |h: &mut $h, n: Dynamic| -> Res<()> {
            let n = num(&n)?;
            $with(h.0, |x| x.$($f)+ = n)
        });
    };
    (val $t:ty, $e:expr, $name:literal, $h:ty, $with:ident, $($f:tt)+) => {
        $e.register_get($name, |h: &mut $h| $with(h.0, |x| x.$($f)+));
        set!($e, $name, |h: &mut $h, v: $t| $with(h.0, |x| x.$($f)+ = v));
    };
    (col $e:expr, $name:literal, $h:ty, $with:ident, $($f:tt)+) => {
        $e.register_get($name, |h: &mut $h| $with(h.0, |x| Vec3::from(x.$($f)+)));
        set!($e, $name, |h: &mut $h, v: Vec3| $with(h.0, |x| x.$($f)+ = v.into()));
    };
}

/// A Mathf function of numbers.
macro_rules! math {
    ($e:expr, $n:literal, |$($a:ident),+| $x:expr) => {
        method!($e, $n, |_: &mut MathNs, $($a: Dynamic),+| -> Res<f64> {
            $(let $a = num64(&$a)?;)+
            Ok($x)
        });
    };
    (int $e:expr, $n:literal, |$($a:ident),+| $x:expr) => {
        method!($e, $n, |_: &mut MathNs, $($a: Dynamic),+| -> Res<i64> {
            $(let $a = num64(&$a)?;)+
            Ok($x)
        });
    };
}

/// Registers name(a, b), name(a, b, color) and name(a, b, color, seconds).
macro_rules! draw_fn {
    ($e:expr, $name:literal, $b:ty, $f:expr) => {
        method!($e, $name, |_: &mut DebugNs, a: Vec3, b: $b| -> Res<()> {
            draw(&$f(a, b)?, Vec3::ONE, 0.0);
            Ok(())
        });
        method!($e, $name, |_: &mut DebugNs,
                            a: Vec3,
                            b: $b,
                            c: Vec3|
         -> Res<()> {
            draw(&$f(a, b)?, c, 0.0);
            Ok(())
        });
        method!($e, $name, |_: &mut DebugNs,
                            a: Vec3,
                            b: $b,
                            c: Vec3,
                            t: Dynamic|
         -> Res<()> {
            draw(&$f(a, b)?, c, num(&t)?);
            Ok(())
        });
    };
}

fn rand01() -> f64 {
    ctx(|c| {
        c.rng ^= c.rng << 13;
        c.rng ^= c.rng >> 7;
        c.rng ^= c.rng << 17;
        (c.rng >> 11) as f64 / (1u64 << 53) as f64
    })
}

fn rand_dir() -> Vec3 {
    let (z, a) = (
        rand01() as f32 * 2.0 - 1.0,
        rand01() as f32 * std::f32::consts::TAU,
    );
    let r = (1.0 - z * z).max(0.0).sqrt();
    vec3(r * a.cos(), r * a.sin(), z)
}

pub fn look_rotation(forward: Vec3, up: Vec3) -> Quat {
    let Some(f) = forward.try_normalize() else {
        return Quat::IDENTITY;
    };
    let r = up
        .cross(f)
        .try_normalize()
        .unwrap_or_else(|| Vec3::Y.cross(f).try_normalize().unwrap_or(Vec3::X));
    Quat::from_mat3(&Mat3::from_cols(r, f.cross(r), f)).normalize()
}

fn toward(a: f64, b: f64, step: f64) -> f64 {
    if (b - a).abs() <= step {
        b
    } else {
        a + (b - a).signum() * step
    }
}

fn delta_angle(a: f64, b: f64) -> f64 {
    let d = (b - a).rem_euclid(360.0);
    if d > 180.0 {
        d - 360.0
    } else {
        d
    }
}

fn quat_toward(a: Quat, b: Quat, deg: f32) -> Quat {
    let full = a.angle_between(b).to_degrees();
    if full < 1e-4 {
        b
    } else {
        a.slerp(b, (deg / full).clamp(0.0, 1.0))
    }
}

/// Unity's SmoothDamp: where to be next, and how fast.
fn smooth_damp(cur: Vec3, target: Vec3, vel: Vec3, time: f32, dt: f32) -> (Vec3, Vec3) {
    let w = 2.0 / time.max(1e-4);
    let x = w * dt;
    let ex = 1.0 / (1.0 + x + 0.48 * x * x + 0.235 * x * x * x);
    let ch = cur - target;
    let t = (vel + w * ch) * dt;
    (target + (ch + t) * ex, (vel - w * t) * ex)
}

fn noise(x: f64, y: f64) -> f64 {
    let grad = |ix: i64, iy: i64, dx: f64, dy: f64| {
        let mut h = (ix
            .wrapping_mul(374_761_393)
            .wrapping_add(iy.wrapping_mul(668_265_263))) as u64;
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        let a = ((h ^ (h >> 16)) & 1023) as f64 / 1024.0 * std::f64::consts::TAU;
        a.cos() * dx + a.sin() * dy
    };
    let (ix, iy) = (x.floor() as i64, y.floor() as i64);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let s = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let mix = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let top = mix(grad(ix, iy, fx, fy), grad(ix + 1, iy, fx - 1.0, fy), s(fx));
    let low = mix(
        grad(ix, iy + 1, fx, fy - 1.0),
        grad(ix + 1, iy + 1, fx - 1.0, fy - 1.0),
        s(fx),
    );
    (mix(top, low, s(fy)) * std::f64::consts::FRAC_1_SQRT_2 + 0.5).clamp(0.0, 1.0)
}

/// Find a file by short name ("jump" or "jump.wav") in one of the assets folders, or take a full
/// path.
pub fn asset(folder: &str, name: &str) -> Option<String> {
    let safe =
        |p: &str| !p.split(['/', '\\']).any(|x| x == "..") && std::path::Path::new(p).is_relative();
    if name.contains('/') {
        return (safe(name) && std::path::Path::new(name).is_file()).then(|| name.into());
    }
    let dir = format!("assets/{folder}");
    let mut found: Vec<String> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|f| f == name || file_stem(f) == name)
        .collect();
    found.sort_by_key(|f| f != name);
    found.first().map(|f| format!("{dir}/{f}"))
}

fn need(folder: &str, name: &str) -> Res<String> {
    asset(folder, name)
        .ok_or_else(|| format!("There is no file '{name}' in assets/{folder}").into())
}

fn cam_matrix(c: &Ctx, id: Id) -> Option<(View, Mat4)> {
    let v = View::from_camera(&c.scene, id)?;
    let s = c.input.screen.max(Vec2::ONE);
    Some((v, v.matrix(s.x / s.y)))
}

/// The line from a camera through a point on the screen.
pub fn screen_ray(c: &Ctx, cam: Id, p: Vec2) -> Option<(Vec3, Vec3)> {
    let inv = cam_matrix(c, cam)?.1.inverse();
    let n = p / c.input.screen.max(Vec2::ONE) * 2.0 - 1.0;
    let (a, b) = (
        inv.project_point3(n.extend(0.0)),
        inv.project_point3(n.extend(1.0)),
    );
    Some((a, (b - a).try_normalize()?))
}

fn to_viewport(c: &Ctx, cam: Id, p: Vec3) -> Option<Vec3> {
    let (v, m) = cam_matrix(c, cam)?;
    let q = m * p.extend(1.0);
    let depth = (v.rot * Vec3::Z).dot(p - v.pos);
    let w = if q.w.abs() < 1e-6 { 1e-6 } else { q.w };
    Some(vec3(q.x / w * 0.5 + 0.5, q.y / w * 0.5 + 0.5, depth))
}

/// `z` is how far in front of the camera.
fn from_viewport(c: &Ctx, cam: Id, p: Vec3) -> Option<Vec3> {
    let (v, _) = cam_matrix(c, cam)?;
    let (o, d) = screen_ray(c, cam, p.truncate() * c.input.screen.max(Vec2::ONE))?;
    let f = v.rot * Vec3::Z;
    Some(o + d * ((p.z - f.dot(o - v.pos)) / f.dot(d)))
}

fn ray_map(r: (Vec3, Vec3)) -> Map {
    Map::from([
        ("origin".into(), Dynamic::from(r.0)),
        ("direction".into(), Dynamic::from(r.1)),
    ])
}

fn hit_map(h: physics::Hit) -> Dynamic {
    let has = with_obj(h.id, |o| o.rigidbody().is_some()).unwrap_or(false);
    Map::from([
        ("point".into(), Dynamic::from(h.point)),
        ("normal".into(), Dynamic::from(h.normal)),
        ("distance".into(), (h.distance as f64).into()),
        ("gameObject".into(), Dynamic::from(ObjH(h.id))),
        ("transform".into(), Dynamic::from(TransformH(h.id))),
        ("collider".into(), Dynamic::from(ColH(h.id))),
        (
            "rigidbody".into(),
            if has {
                Dynamic::from(BodyH(h.id))
            } else {
                Dynamic::UNIT
            },
        ),
    ])
    .into()
}

fn hits(o: Vec3, d: Vec3, max: f32, mask: i64) -> Vec<physics::Hit> {
    ctx(|c| {
        physics::raycast(
            &c.scene,
            o,
            d,
            max,
            Look {
                mask: mask as u32,
                ..Default::default()
            },
        )
    })
}

fn ray_parts(r: &Map) -> Res<(Vec3, Vec3)> {
    let get = |k: &str| {
        r.get(k)
            .and_then(|v| v.clone().try_cast::<Vec3>())
            .ok_or_else(|| {
                Box::<EvalAltResult>::from("expected a ray with an origin and a direction")
            })
    };
    Ok((get("origin")?, get("direction")?))
}

fn first(mut v: Vec<physics::Hit>) -> Dynamic {
    if v.is_empty() {
        Dynamic::UNIT
    } else {
        hit_map(v.swap_remove(0))
    }
}

fn objects(v: Vec<Id>) -> rhai::Array {
    v.into_iter().map(|i| Dynamic::from(ObjH(i))).collect()
}

/// A component of this object, by name.
fn get_component(id: Id, name: &str) -> Dynamic {
    if name == "Transform" {
        return Dynamic::from(TransformH(id));
    }
    let kind = ctx(|c| {
        c.scene
            .get(id)
            .and_then(|o| o.components.iter().find(|k| k.kind.is(name)))
            .map(|k| k.kind.clone())
    });
    match kind {
        None => Dynamic::UNIT,
        Some(Kind::MeshRenderer(_)) => Dynamic::from(RendH(id)),
        Some(Kind::Light(_)) => Dynamic::from(LightH(id)),
        Some(Kind::Camera(_)) => Dynamic::from(CamH(id)),
        Some(Kind::Rigidbody(_)) => Dynamic::from(BodyH(id)),
        Some(Kind::Collider(_)) => Dynamic::from(ColH(id)),
        Some(Kind::AudioSource(_)) => Dynamic::from(AudioH(id)),
        Some(Kind::CharacterController(_)) => Dynamic::from(CharH(id)),
        Some(Kind::ParticleSystem(_)) => Dynamic::from(PartH(id)),
        Some(Kind::Canvas(_)) => Dynamic::from(CanvasH(id)),
        Some(Kind::RectTransform(_)) => Dynamic::from(RectH(id)),
        Some(Kind::Image(_)) => Dynamic::from(ImageH(id)),
        Some(Kind::Text(_)) => Dynamic::from(TextH(id)),
        Some(Kind::Button(_)) => Dynamic::from(ButtonH(id)),
        Some(Kind::Slider(_)) => Dynamic::from(SliderH(id)),
        Some(Kind::Toggle(_)) => Dynamic::from(ToggleH(id)),
        Some(Kind::InputField(_)) => Dynamic::from(InputFieldH(id)),
        Some(Kind::Script(s)) => {
            ensure_all(id);
            Dynamic::from(ScriptH(id, s.path))
        }
    }
}

fn add_component(id: Id, name: &str) -> Res<Dynamic> {
    let k = if let Some(k) = Kind::by_name(name) {
        k
    } else if name.ends_with(".rhai") {
        Kind::script(name)
    } else if let Some(p) = asset("Scripts", &format!("{name}.rhai")) {
        Kind::script(&p)
    } else {
        return Err(format!("Unknown component '{name}'").into());
    };
    let want = match &k {
        Kind::Script(s) => s.path.clone(),
        _ => name.into(),
    };
    with_obj(id, |o| {
        o.add(k);
    })?;
    Ok(get_component(id, &want))
}

fn find(name: &str) -> Dynamic {
    let obj = |i: Option<Id>| i.map_or(Dynamic::UNIT, |i| Dynamic::from(ObjH(i)));
    ctx(|c| {
        obj(c.scene.find(name).or_else(|| {
            // "Parent/Child"
            let mut parts = name.trim_start_matches('/').split('/');
            let mut id = c.scene.find(parts.next()?)?;
            for p in parts {
                id = c
                    .scene
                    .get(id)?
                    .children
                    .iter()
                    .copied()
                    .find(|k| c.scene.get(*k).is_some_and(|o| o.name == p))?
            }
            Some(id)
        }))
    })
}

fn tagged(tag: &str) -> Vec<Id> {
    ctx(|c| {
        c.scene
            .objects
            .values()
            .filter(|o| o.tag == tag && c.scene.is_active(o.id))
            .map(|o| o.id)
            .collect()
    })
}

/// Makes a copy of an object, or of a prefab given by name.
fn instantiate(what: &Dynamic, at: Option<Vec3>, rot: Option<Quat>) -> Res<ObjH> {
    let id = if what.is_string() {
        let name = what.to_string();
        let path = need("Prefabs", &name)?;
        let known = ctx(|c| c.st.prefabs.get(&path).cloned());
        let prefab = match known {
            Some(p) => p,
            None => {
                let p = Arc::new(Scene::load(&path)?);
                ctx(|c| c.st.prefabs.insert(path, p.clone()));
                p
            }
        };
        ctx(|c| c.scene.add_prefab(&prefab))
            .ok_or_else(|| format!("The prefab '{name}' is empty"))?
    } else {
        let id = id_of(what)?;
        ctx(|c| c.scene.duplicate(id)).ok_or_else(|| missing("GameObject"))?
    };
    ctx(|c| {
        if let Some(p) = at {
            c.scene.set_world_position(id, p)
        }
        if let Some(q) = rot {
            c.scene.set_world_rotation(id, q)
        }
        for i in c.scene.tree(id) {
            if let Some(b) = c.scene.get_mut(i).and_then(|o| o.rigidbody_mut()) {
                b.velocity = Vec3::ZERO;
                b.angular_velocity = Vec3::ZERO
            }
        }
    });
    for i in ctx(|c| c.scene.tree(id)) {
        ensure_all(i)
    }
    Ok(ObjH(id))
}

fn destroy(what: &Dynamic, delay: f32) -> Res<()> {
    if what.is_unit() {
        return Ok(()); // already gone
    }
    let (id, kind) = handle_of(what).ok_or("Destroy needs an object or a component")?;
    let part = match kind.as_str() {
        "GameObject" => Doomed::Object(id),
        "Transform" => {
            return Err("A Transform can't be destroyed. Destroy its gameObject instead.".into())
        }
        _ => Doomed::Part(id, what.clone().try_cast::<ScriptH>().map_or(kind, |s| s.1)),
    };
    ctx(|c| {
        let at = c.st.time + delay.max(0.0);
        c.st.doomed.push((part, at))
    });
    Ok(())
}

fn set_euler(id: Id, v: Vec3) {
    ctx(|c| match c.scene.get(id).map(|o| o.parent) {
        // Keep the numbers exactly as given when there is no parent to work around.
        Some(None) => {
            if let Some(o) = c.scene.get_mut(id) {
                o.transform.euler = v
            }
        }
        _ => c.scene.set_world_rotation(id, quat_from_euler(v)),
    })
}

fn get_euler(id: Id) -> Vec3 {
    ctx(|c| match c.scene.get(id) {
        Some(o) if o.parent.is_none() => o.transform.euler,
        _ => euler_from_quat(c.scene.world_rotation(id)),
    })
}

fn translate(t: &mut TransformH, v: Vec3, space: &str) {
    ctx(|c| {
        let d = if space == "World" {
            v
        } else {
            c.scene.world_rotation(t.0) * v
        };
        let p = c.scene.world_position(t.0) + d;
        c.scene.set_world_position(t.0, p)
    })
}

fn rotate(t: &mut TransformH, v: Vec3, space: &str) -> Res<()> {
    if space == "World" {
        ctx(|c| {
            let q = quat_from_euler(v) * c.scene.world_rotation(t.0);
            c.scene.set_world_rotation(t.0, q)
        });
        return Ok(());
    }
    with_obj(t.0, |o| {
        o.transform.euler = euler_from_quat(o.transform.rotation() * quat_from_euler(v))
    })
}

fn look_at(t: &mut TransformH, target: Vec3, up: Vec3) {
    ctx(|c| {
        let d = target - c.scene.world_position(t.0);
        if d.length_squared() > 1e-12 {
            c.scene.set_world_rotation(t.0, look_rotation(d, up))
        }
    })
}

fn find_child(id: Id, name: &str) -> Dynamic {
    ctx(|c| {
        let mut at = id;
        for part in name.split('/') {
            match c.scene.get(at).and_then(|o| {
                o.children
                    .iter()
                    .copied()
                    .find(|k| c.scene.get(*k).is_some_and(|o| o.name == part))
            }) {
                Some(k) => at = k,
                None => return Dynamic::UNIT,
            }
        }
        Dynamic::from(TransformH(at))
    })
}

fn add_force(id: Id, v: Vec3, mode: &str) -> Res<()> {
    with_body(id, |b| match mode {
        "Impulse" => b.pending_impulse += v,
        "VelocityChange" => b.pending_impulse += v * b.mass,
        "Acceleration" => b.pending_force += v * b.mass,
        _ => b.pending_force += v,
    })
}

fn add_torque(id: Id, v: Vec3, mode: &str) -> Res<()> {
    with_body(id, |b| match mode {
        "Impulse" => b.pending_spin += v,
        "VelocityChange" => b.angular_velocity += v,
        "Acceleration" => b.pending_torque += v * b.mass / 6.0,
        _ => b.pending_torque += v,
    })
}

fn force_at(id: Id, f: Vec3, at: Vec3, mode: &str) -> Res<()> {
    let arm = at - ctx(|c| c.scene.world_position(id));
    add_force(id, f, mode)?;
    add_torque(
        id,
        arm.cross(f),
        if mode == "Impulse" {
            "Impulse"
        } else {
            "Force"
        },
    )
}

fn world_rot(id: Id) -> Quat {
    ctx(|c| c.scene.world_rotation(id))
}

fn world_mat(id: Id) -> Mat4 {
    ctx(|c| c.scene.world_matrix(id))
}

// ---- GUI ----
fn inside(r: Vec4, p: Vec2) -> bool {
    p.x >= r.x && p.x <= r.x + r.z && p.y >= r.y && p.y <= r.y + r.w
}

/// The pointer, counted from the top like everything in the GUI, and where the press began.
fn gui_mouse(c: &Ctx) -> (Vec2, Vec2) {
    let h = c.input.screen.y;
    (
        vec2(c.input.mouse_pos.x, h - c.input.mouse_pos.y),
        vec2(c.input.press_pos.x, h - c.input.press_pos.y),
    )
}

fn gui<R>(f: impl FnOnce(&mut Ctx) -> R) -> Res<R> {
    ctx(|c| {
        if c.gui {
            Ok(f(c))
        } else {
            Err("GUI functions only work inside OnGUI".into())
        }
    })
}

fn put(c: &mut Ctx, d: Draw) {
    if c.st.draws.len() < 5000 {
        c.st.draws.push(d)
    }
}

fn text(c: &mut Ctx, at: Vec4, t: String, align: char) {
    let (size, color) = (c.st.style.size, c.st.style.color);
    put(
        c,
        Draw::Text {
            at,
            text: t,
            size,
            color,
            align,
        },
    )
}

fn fill(c: &mut Ctx, r: Vec4, glow: f32) {
    let (b, a) = (c.st.style.back + Vec3::splat(glow), c.st.style.alpha);
    put(c, Draw::Fill(r, b, a))
}

fn slider(c: &mut Ctx, r: Vec4, v: f64, lo: f64, hi: f64) -> f64 {
    let (m, p) = gui_mouse(c);
    let v = if c.input.mouse[0] && inside(r, p) {
        lo + (hi - lo) * ((m.x - r.x) / r.z.max(1.0)).clamp(0.0, 1.0) as f64
    } else {
        v
    };
    let t = if hi == lo {
        0.0
    } else {
        ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32
    };
    let mid = r.y + r.w * 0.5;
    fill(c, vec4(r.x, mid - 3.0, r.z, 6.0), 0.1);
    let col = c.st.style.color;
    put(c, Draw::Fill(vec4(r.x, mid - 3.0, r.z * t, 6.0), col, 0.8));
    put(
        c,
        Draw::Fill(vec4(r.x + r.z * t - 5.0, mid - 9.0, 10.0, 18.0), col, 1.0),
    );
    v
}

fn button(c: &mut Ctx, r: Vec4, t: String) -> bool {
    let (m, p) = gui_mouse(c);
    let hot = inside(r, m);
    let down = hot && c.input.mouse[0] && inside(r, p);
    fill(
        c,
        r,
        if down {
            0.25
        } else if hot {
            0.12
        } else {
            0.04
        },
    );
    let col = c.st.style.color;
    put(c, Draw::Frame(r, col * if hot { 0.8 } else { 0.4 }));
    text(c, r, t, 'c');
    hot && inside(r, p) && c.input.mouse_prev[0] && !c.input.mouse[0]
}

fn text_field(c: &mut Ctx, r: Vec4, mut t: String) -> String {
    let (m, _) = gui_mouse(c);
    if c.input.mouse[0] && !c.input.mouse_prev[0] {
        if inside(r, m) {
            c.st.gui_focus = Some(r)
        } else if c.st.gui_focus == Some(r) {
            c.st.gui_focus = None
        }
    }
    let on = c.st.gui_focus == Some(r);
    if on {
        for ch in c.input.text.chars() {
            if ch == '\u{8}' {
                t.pop();
            } else if !ch.is_control() {
                t.push(ch)
            }
        }
    }
    fill(c, r, if on { 0.08 } else { 0.02 });
    let col = c.st.style.color;
    put(c, Draw::Frame(r, col * if on { 0.9 } else { 0.4 }));
    let cursor = if on && c.st.unscaled % 1.0 < 0.5 {
        "|"
    } else {
        ""
    };
    text(
        c,
        vec4(r.x + 6.0, r.y, r.z - 12.0, r.w),
        format!("{t}{cursor}"),
        'l',
    );
    t
}

/// Every component called `name` on an object and everything inside it.
fn components_in_children(id: Id, name: &str) -> rhai::Array {
    ctx(|c| c.scene.tree(id))
        .into_iter()
        .map(|i| get_component(i, name))
        .filter(|d| !d.is_unit())
        .collect()
}

/// The first component called `name`, looking at the object and then everything inside it.
fn component_in_children(id: Id, name: &str) -> Dynamic {
    ctx(|c| c.scene.tree(id))
        .into_iter()
        .map(|i| get_component(i, name))
        .find(|d| !d.is_unit())
        .unwrap_or(Dynamic::UNIT)
}

/// The first component called `name`, looking at the object and then up through its parents.
fn component_in_parent(id: Id, name: &str) -> Dynamic {
    let mut at = Some(id);
    while let Some(i) = at {
        let found = get_component(i, name);
        if !found.is_unit() {
            return found;
        }
        at = ctx(|c| c.scene.get(i).and_then(|o| o.parent));
    }
    Dynamic::UNIT
}

/// Calls a function on every script of an object and everything inside it.
fn broadcast(engine: &Engine, id: Id, function: &str, args: &[Dynamic]) {
    for i in ctx(|c| c.scene.tree(id)) {
        message(engine, i, function, args)
    }
}

/// Things every component (and GameObject) can do: reach its object, read its name and tag,
/// find other components and send messages.
macro_rules! common {
    ($e:expr, $($h:ty),*) => {
        $(
            $e.register_get("gameObject", |h: &mut $h| ObjH(h.0));
            $e.register_get("transform", |h: &mut $h| TransformH(h.0));
            $e.register_get("name", |h: &mut $h| with_obj(h.0, |o| o.name.clone()));
            set!($e, "name", |h: &mut $h, n: &str| with_obj(h.0, |o| o.name = n.into()));
            $e.register_get("tag", |h: &mut $h| with_obj(h.0, |o| o.tag.clone()));
            set!($e, "tag", |h: &mut $h, n: &str| with_obj(h.0, |o| o.tag = n.into()));
            method!($e, "CompareTag", |h: &mut $h, t: &str| with_obj(h.0, |o| o.tag == t));

            method!($e, "GetComponent", |h: &mut $h, n: &str| get_component(h.0, n));
            method!($e, "GetComponentInChildren", |h: &mut $h, n: &str| {
                component_in_children(h.0, n)
            });
            method!($e, "GetComponentInParent", |h: &mut $h, n: &str| {
                component_in_parent(h.0, n)
            });
            method!($e, "GetComponentsInChildren", |h: &mut $h, n: &str| {
                components_in_children(h.0, n)
            });

            method!($e, "SendMessage", |n: NativeCallContext, h: &mut $h, f: &str| {
                message(n.engine(), h.0, f, &[])
            });
            method!($e, "SendMessage", |n: NativeCallContext, h: &mut $h, f: &str, a: Dynamic| {
                message(n.engine(), h.0, f, &[a])
            });
            method!($e, "BroadcastMessage", |n: NativeCallContext, h: &mut $h, f: &str| {
                broadcast(n.engine(), h.0, f, &[])
            });
            method!($e, "BroadcastMessage", |n: NativeCallContext, h: &mut $h, f: &str, a: Dynamic| {
                broadcast(n.engine(), h.0, f, &[a])
            });

            $e.register_fn("==", |a: $h, b: $h| a.0 == b.0);
            $e.register_fn("!=", |a: $h, b: $h| a.0 != b.0);
            $e.register_fn("to_string", |h: &mut $h| show(&Dynamic::from(h.clone())));
            $e.register_fn("to_debug", |h: &mut $h| show(&Dynamic::from(h.clone())));
        )*
    };
}

/// The `enabled` property, for components that can be switched on and off.
macro_rules! switch {
    ($e:expr, $($h:ty, $n:literal);* $(;)?) => {
        $(
            $e.register_get("enabled", |h: &mut $h| {
                with_obj(h.0, |o| {
                    let part = o.components.iter().find(|c| c.kind.is($n));
                    part.is_some_and(|c| c.enabled)
                })
            });
            set!($e, "enabled", |h: &mut $h, on: bool| {
                with_obj(h.0, |o| {
                    if let Some(c) = o.components.iter_mut().find(|c| c.kind.is($n)) {
                        c.enabled = on
                    }
                })
            });
        )*
    };
}

/// What an engine word such as `transform` means in the script that is running.
fn word(name: &str) -> Option<Dynamic> {
    let id = ctx(|c| c.cur);
    Some(match name {
        "transform" => Dynamic::from(TransformH(id)),
        "gameObject" => Dynamic::from(ObjH(id)),
        "rigidbody" => Dynamic::from(BodyH(id)),
        "light" => Dynamic::from(LightH(id)),
        "renderer" => Dynamic::from(RendH(id)),
        "collider" => Dynamic::from(ColH(id)),
        "camera" => Dynamic::from(CamH(id)),
        "audio" => Dynamic::from(AudioH(id)),
        "controller" => Dynamic::from(CharH(id)),
        "particles" => Dynamic::from(PartH(id)),
        "Input" => Dynamic::from(InputNs),
        "Time" => Dynamic::from(TimeNs),
        "Debug" => Dynamic::from(DebugNs),
        "GameObject" => Dynamic::from(ObjNs),
        "Mathf" => Dynamic::from(MathNs),
        "Random" => Dynamic::from(RandNs),
        "Vector3" => Dynamic::from(VecNs),
        "Quaternion" => Dynamic::from(QuatNs),
        "Color" => Dynamic::from(ColorNs),
        "Physics" => Dynamic::from(PhysNs),
        "SceneManager" => Dynamic::from(SceneNs),
        "Application" => Dynamic::from(AppNs),
        "PlayerPrefs" => Dynamic::from(PrefsNs),
        "Screen" => Dynamic::from(ScreenNs),
        "Cursor" => Dynamic::from(CursorNs),
        "GUI" => Dynamic::from(GuiNs),
        "Camera" => Dynamic::from(CamNs),
        "AudioSource" => Dynamic::from(AudioNs),
        "RenderSettings" => Dynamic::from(EnvNs),
        "KeyCode" | "ForceMode" | "Space" | "CursorLockMode" | "PrimitiveType" | "LightType" => {
            Dynamic::from(NamesNs)
        }
        _ => return None,
    })
}

pub fn build_engine(dbg: Arc<Dbg>) -> Engine {
    let mut en = Engine::new();
    let e = &mut en;
    e.set_max_expr_depths(256, 128);
    e.set_max_operations(10_000_000); // stops endless loops from freezing the editor
    e.on_print(|s| log(Level::Info, s.into(), None));
    e.on_debug(|s, src, pos| {
        log(
            Level::Info,
            s.into(),
            src.zip(pos.line()).map(|(p, l)| debug::Loc {
                path: p.into(),
                line: l as u32,
            }),
        )
    });
    debug::install(
        e,
        dbg.clone(),
        debug::Info {
            describe,
            object: describe_object,
            scene: || ctx(|c| c.scene.clone()),
        },
    );
    #[allow(deprecated)]
    e.on_var(|name, _, c| {
        if c.scope().contains(name) {
            Ok(None)
        } else {
            Ok(word(name))
        }
    });
    vectors(e);
    quaternions(e);
    mathf(e);
    transforms(e);
    game_objects(e);
    ui_components(e);
    components(e);
    bodies(e);
    statics(e, dbg);
    worlds(e);
    guis(e);
    en
}

fn vectors(e: &mut Engine) {
    e.register_type_with_name::<Vec3>("Vector3");
    e.register_fn("Vector3", v3).register_fn("Color", v3);
    e.register_fn("Vector3", |x: Dynamic, y: Dynamic| -> Res<Vec3> {
        v3(x, y, 0.into())
    });
    e.register_fn("Vector2", |x: Dynamic, y: Dynamic| -> Res<Vec3> {
        v3(x, y, 0.into())
    });
    e.register_get("x", |v: &mut Vec3| v.x as f64)
        .register_get("y", |v: &mut Vec3| v.y as f64)
        .register_get("z", |v: &mut Vec3| v.z as f64);
    e.register_set("x", |v: &mut Vec3, n: Dynamic| -> Res<()> {
        v.x = num(&n)?;
        Ok(())
    });
    e.register_set("y", |v: &mut Vec3, n: Dynamic| -> Res<()> {
        v.y = num(&n)?;
        Ok(())
    });
    e.register_set("z", |v: &mut Vec3, n: Dynamic| -> Res<()> {
        v.z = num(&n)?;
        Ok(())
    });
    // A colour is three numbers too.
    e.register_get("r", |v: &mut Vec3| v.x as f64)
        .register_get("g", |v: &mut Vec3| v.y as f64)
        .register_get("b", |v: &mut Vec3| v.z as f64);
    e.register_set("r", |v: &mut Vec3, n: Dynamic| -> Res<()> {
        v.x = num(&n)?;
        Ok(())
    });
    e.register_set("g", |v: &mut Vec3, n: Dynamic| -> Res<()> {
        v.y = num(&n)?;
        Ok(())
    });
    e.register_set("b", |v: &mut Vec3, n: Dynamic| -> Res<()> {
        v.z = num(&n)?;
        Ok(())
    });
    e.register_get("magnitude", |v: &mut Vec3| v.length() as f64);
    e.register_get("sqrMagnitude", |v: &mut Vec3| v.length_squared() as f64);
    e.register_get("normalized", |v: &mut Vec3| v.normalize_or_zero());
    e.register_fn("Normalize", |v: &mut Vec3| *v = v.normalize_or_zero());
    e.register_fn(
        "Set",
        |v: &mut Vec3, x: Dynamic, y: Dynamic, z: Dynamic| -> Res<()> {
            *v = v3(x, y, z)?;
            Ok(())
        },
    );
    e.register_fn("+", |a: Vec3, b: Vec3| a + b)
        .register_fn("-", |a: Vec3, b: Vec3| a - b)
        .register_fn("-", |a: Vec3| -a);
    e.register_fn("*", |a: Vec3, b: f64| a * b as f32)
        .register_fn("*", |b: f64, a: Vec3| a * b as f32);
    e.register_fn("*", |a: Vec3, b: i64| a * b as f32)
        .register_fn("*", |b: i64, a: Vec3| a * b as f32);
    e.register_fn("/", |a: Vec3, b: f64| a / b as f32)
        .register_fn("/", |a: Vec3, b: i64| a / b as f32);
    e.register_fn("==", |a: Vec3, b: Vec3| a.abs_diff_eq(b, 1e-5))
        .register_fn("!=", |a: Vec3, b: Vec3| !a.abs_diff_eq(b, 1e-5));
    e.register_fn("to_string", |v: &mut Vec3| {
        format!("({:.2}, {:.2}, {:.2})", v.x, v.y, v.z)
    });
    e.register_fn("to_debug", |v: &mut Vec3| {
        format!("({:.2}, {:.2}, {:.2})", v.x, v.y, v.z)
    });
    macro_rules! consts {
        ($ns:ty, $($n:literal $v:expr,)*) => {
            $( e.register_get($n, |_: &mut $ns| $v); )*
        };
    }
    consts! {
        VecNs,
        "zero" Vec3::ZERO,
        "one" Vec3::ONE,
        "up" Vec3::Y,
        "down" -Vec3::Y,
        "right" Vec3::X,
        "left" -Vec3::X,
        "forward" Vec3::Z,
        "back" -Vec3::Z,
    }
    consts! {
        ColorNs,
        "white" Vec3::ONE,
        "black" Vec3::ZERO,
        "red" Vec3::X,
        "green" Vec3::Y,
        "blue" Vec3::Z,
        "yellow" vec3(1.0, 0.92, 0.016),
        "cyan" vec3(0.0, 1.0, 1.0),
        "magenta" vec3(1.0, 0.0, 1.0),
        "gray" Vec3::splat(0.5),
        "orange" vec3(1.0, 0.4, 0.0),
    }
    method!(
        e,
        "Distance",
        |_: &mut VecNs, a: Vec3, b: Vec3| a.distance(b) as f64
    );
    method!(e, "Dot", |_: &mut VecNs, a: Vec3, b: Vec3| a.dot(b) as f64);
    method!(e, "Cross", |_: &mut VecNs, a: Vec3, b: Vec3| a.cross(b));
    method!(e, "Scale", |_: &mut VecNs, a: Vec3, b: Vec3| a * b);
    method!(e, "Min", |_: &mut VecNs, a: Vec3, b: Vec3| a.min(b));
    method!(e, "Max", |_: &mut VecNs, a: Vec3, b: Vec3| a.max(b));
    method!(e, "Normalize", |_: &mut VecNs, a: Vec3| a
        .normalize_or_zero());
    fn angle(a: Vec3, b: Vec3) -> f32 {
        if a.length_squared() * b.length_squared() < 1e-15 {
            0.0
        } else {
            a.angle_between(b).to_degrees()
        }
    }
    method!(e, "Angle", |_: &mut VecNs, a: Vec3, b: Vec3| angle(a, b)
        as f64);
    method!(
        e,
        "SignedAngle",
        |_: &mut VecNs, a: Vec3, b: Vec3, axis: Vec3| (angle(a, b)
            * if axis.dot(a.cross(b)) < 0.0 {
                -1.0
            } else {
                1.0
            }) as f64
    );
    method!(
        e,
        "Project",
        |_: &mut VecNs, a: Vec3, n: Vec3| if n.length_squared() < 1e-15 {
            Vec3::ZERO
        } else {
            a.project_onto(n)
        }
    );
    method!(
        e,
        "ProjectOnPlane",
        |_: &mut VecNs, a: Vec3, n: Vec3| if n.length_squared() < 1e-15 {
            a
        } else {
            a.reject_from(n)
        }
    );
    method!(e, "Reflect", |_: &mut VecNs, a: Vec3, n: Vec3| a - 2.0
        * a.dot(n)
        * n);
    method!(e, "ClampMagnitude", |_: &mut VecNs,
                                  a: Vec3,
                                  m: Dynamic|
     -> Res<Vec3> {
        Ok(a.clamp_length_max(num(&m)?.max(0.0)))
    });
    method!(e, "Lerp", |_: &mut VecNs,
                        a: Vec3,
                        b: Vec3,
                        t: Dynamic|
     -> Res<Vec3> {
        Ok(a.lerp(b, num(&t)?.clamp(0.0, 1.0)))
    });
    method!(e, "LerpUnclamped", |_: &mut VecNs,
                                 a: Vec3,
                                 b: Vec3,
                                 t: Dynamic|
     -> Res<Vec3> {
        Ok(a.lerp(b, num(&t)?))
    });
    method!(e, "Slerp", |_: &mut VecNs,
                         a: Vec3,
                         b: Vec3,
                         t: Dynamic|
     -> Res<Vec3> {
        let t = num(&t)?.clamp(0.0, 1.0);
        let (Some(x), Some(y)) = (a.try_normalize(), b.try_normalize()) else {
            return Ok(a.lerp(b, t));
        };
        Ok(Quat::IDENTITY.slerp(Quat::from_rotation_arc(x, y), t)
            * x
            * (a.length() + (b.length() - a.length()) * t))
    });
    method!(e, "MoveTowards", |_: &mut VecNs,
                               a: Vec3,
                               b: Vec3,
                               s: Dynamic|
     -> Res<Vec3> {
        Ok(a.move_towards(b, num(&s)?))
    });
    method!(e, "RotateTowards", |_: &mut VecNs,
                                 a: Vec3,
                                 b: Vec3,
                                 rad: Dynamic,
                                 mag: Dynamic|
     -> Res<Vec3> {
        let (Some(x), Some(y)) = (a.try_normalize(), b.try_normalize()) else {
            return Ok(a.move_towards(b, num(&mag)?));
        };
        let len = toward(a.length() as f64, b.length() as f64, num64(&mag)?) as f32;
        Ok(quat_toward(
            Quat::IDENTITY,
            Quat::from_rotation_arc(x, y),
            num(&rad)?.to_degrees(),
        ) * x
            * len)
    });
    method!(e, "SmoothDamp", |_: &mut VecNs,
                              a: Vec3,
                              b: Vec3,
                              v: Vec3,
                              t: Dynamic|
     -> Res<Map> {
        let (value, vel) = smooth_damp(a, b, v, num(&t)?, ctx(|c| c.dt));
        Ok(Map::from([
            ("value".into(), Dynamic::from(value)),
            ("velocity".into(), Dynamic::from(vel)),
        ]))
    });
    method!(e, "Lerp", |_: &mut ColorNs,
                        a: Vec3,
                        b: Vec3,
                        t: Dynamic|
     -> Res<Vec3> {
        Ok(a.lerp(b, num(&t)?.clamp(0.0, 1.0)))
    });
    method!(e, "HSVToRGB", |_: &mut ColorNs,
                            h: Dynamic,
                            s: Dynamic,
                            v: Dynamic|
     -> Res<Vec3> {
        Ok(hsv(num(&h)?, num(&s)?, num(&v)?))
    });
    e.register_type_with_name::<Vec4>("Rect");
    e.register_fn(
        "Rect",
        |x: Dynamic, y: Dynamic, w: Dynamic, h: Dynamic| -> Res<Vec4> {
            Ok(vec4(num(&x)?, num(&y)?, num(&w)?, num(&h)?))
        },
    );
    e.register_get("x", |v: &mut Vec4| v.x as f64)
        .register_get("y", |v: &mut Vec4| v.y as f64)
        .register_get("width", |v: &mut Vec4| v.z as f64)
        .register_get("height", |v: &mut Vec4| v.w as f64);
    e.register_set("x", |v: &mut Vec4, n: Dynamic| -> Res<()> {
        v.x = num(&n)?;
        Ok(())
    })
    .register_set("y", |v: &mut Vec4, n: Dynamic| -> Res<()> {
        v.y = num(&n)?;
        Ok(())
    });
    e.register_set("width", |v: &mut Vec4, n: Dynamic| -> Res<()> {
        v.z = num(&n)?;
        Ok(())
    })
    .register_set("height", |v: &mut Vec4, n: Dynamic| -> Res<()> {
        v.w = num(&n)?;
        Ok(())
    });
    e.register_fn("Contains", |r: &mut Vec4, p: Vec3| inside(*r, p.truncate()));
}

fn hsv(h: f32, s: f32, v: f32) -> Vec3 {
    let f = |n: f32| {
        let k = (n + h.rem_euclid(1.0) * 6.0) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    vec3(f(5.0), f(3.0), f(1.0))
}

fn quaternions(e: &mut Engine) {
    e.register_type_with_name::<Quat>("Quaternion");
    e.register_fn(
        "Quaternion",
        |x: Dynamic, y: Dynamic, z: Dynamic, w: Dynamic| -> Res<Quat> {
            Ok(quat(num(&x)?, num(&y)?, num(&z)?, num(&w)?))
        },
    );
    e.register_get("x", |q: &mut Quat| q.x as f64)
        .register_get("y", |q: &mut Quat| q.y as f64)
        .register_get("z", |q: &mut Quat| q.z as f64)
        .register_get("w", |q: &mut Quat| q.w as f64);
    e.register_get("eulerAngles", |q: &mut Quat| euler_from_quat(*q))
        .register_get("normalized", |q: &mut Quat| q.normalize());
    e.register_set("eulerAngles", |q: &mut Quat, v: Vec3| {
        *q = quat_from_euler(v)
    });
    e.register_fn("*", |a: Quat, b: Quat| a * b)
        .register_fn("*", |a: Quat, v: Vec3| a * v);
    e.register_fn("==", |a: Quat, b: Quat| a.dot(b) > 0.999999)
        .register_fn("!=", |a: Quat, b: Quat| a.dot(b) <= 0.999999);
    e.register_fn("to_string", |q: &mut Quat| show(&Dynamic::from(*q)))
        .register_fn("to_debug", |q: &mut Quat| show(&Dynamic::from(*q)));
    e.register_get("identity", |_: &mut QuatNs| Quat::IDENTITY);
    method!(e, "Euler", |_: &mut QuatNs,
                         x: Dynamic,
                         y: Dynamic,
                         z: Dynamic|
     -> Res<Quat> {
        Ok(quat_from_euler(v3(x, y, z)?))
    });
    method!(e, "Euler", |_: &mut QuatNs, v: Vec3| quat_from_euler(v));
    method!(e, "AngleAxis", |_: &mut QuatNs,
                             a: Dynamic,
                             axis: Vec3|
     -> Res<Quat> {
        Ok(axis.try_normalize().map_or(Quat::IDENTITY, |x| {
            Quat::from_axis_angle(x, num(&a).unwrap_or(0.0).to_radians())
        }))
    });
    method!(e, "LookRotation", |_: &mut QuatNs, f: Vec3| look_rotation(
        f,
        Vec3::Y
    ));
    method!(e, "LookRotation", |_: &mut QuatNs, f: Vec3, up: Vec3| {
        look_rotation(f, up)
    });
    method!(
        e,
        "FromToRotation",
        |_: &mut QuatNs, a: Vec3, b: Vec3| match (a.try_normalize(), b.try_normalize()) {
            (Some(a), Some(b)) => Quat::from_rotation_arc(a, b),
            _ => Quat::IDENTITY,
        }
    );
    method!(e, "Inverse", |_: &mut QuatNs, q: Quat| q.inverse());
    method!(
        e,
        "Angle",
        |_: &mut QuatNs, a: Quat, b: Quat| a.angle_between(b).to_degrees() as f64
    );
    method!(e, "Dot", |_: &mut QuatNs, a: Quat, b: Quat| a.dot(b) as f64);
    method!(e, "Slerp", |_: &mut QuatNs,
                         a: Quat,
                         b: Quat,
                         t: Dynamic|
     -> Res<Quat> {
        Ok(a.slerp(b, num(&t)?.clamp(0.0, 1.0)))
    });
    method!(e, "Lerp", |_: &mut QuatNs,
                        a: Quat,
                        b: Quat,
                        t: Dynamic|
     -> Res<Quat> {
        Ok(a.lerp(b, num(&t)?.clamp(0.0, 1.0)))
    });
    method!(e, "RotateTowards", |_: &mut QuatNs,
                                 a: Quat,
                                 b: Quat,
                                 deg: Dynamic|
     -> Res<Quat> {
        Ok(quat_toward(a, b, num(&deg)?))
    });
}

fn mathf(e: &mut Engine) {
    e.register_get("PI", |_: &mut MathNs| std::f64::consts::PI)
        .register_get("Deg2Rad", |_: &mut MathNs| 1f64.to_radians())
        .register_get("Rad2Deg", |_: &mut MathNs| 1f64.to_degrees());
    e.register_get("Infinity", |_: &mut MathNs| f64::INFINITY)
        .register_get("NegativeInfinity", |_: &mut MathNs| f64::NEG_INFINITY)
        .register_get("Epsilon", |_: &mut MathNs| f32::EPSILON as f64);
    math!(e, "Sin", |v| v.sin());
    math!(e, "Cos", |v| v.cos());
    math!(e, "Tan", |v| v.tan());
    math!(e, "Asin", |v| v.asin());
    math!(e, "Acos", |v| v.acos());
    math!(e, "Atan", |v| v.atan());
    math!(e, "Atan2", |y, x| y.atan2(x));
    math!(e, "Sqrt", |v| v.sqrt());
    math!(e, "Pow", |a, b| a.powf(b));
    math!(e, "Exp", |v| v.exp());
    math!(e, "Log", |v| v.ln());
    math!(e, "Log", |v, b| v.log(b));
    math!(e, "Log10", |v| v.log10());
    math!(e, "Floor", |v| v.floor());
    math!(e, "Ceil", |v| v.ceil());
    math!(e, "Round", |v| v.round_ties_even());
    math!(int e, "FloorToInt", |v| v.floor() as i64);
    math!(int e, "CeilToInt", |v| v.ceil() as i64);
    math!(int e, "RoundToInt", |v| v.round_ties_even() as i64);
    math!(e, "Sign", |v| if v < 0.0 { -1.0 } else { 1.0 });
    math!(e, "Clamp01", |v| v.clamp(0.0, 1.0));
    math!(e, "Lerp", |a, b, t| a + (b - a) * t.clamp(0.0, 1.0));
    math!(e, "LerpUnclamped", |a, b, t| a + (b - a) * t);
    math!(e, "InverseLerp", |a, b, v| if a == b {
        0.0
    } else {
        ((v - a) / (b - a)).clamp(0.0, 1.0)
    });
    math!(e, "LerpAngle", |a, b, t| a + delta_angle(a, b)
        * t.clamp(0.0, 1.0));
    math!(e, "DeltaAngle", |a, b| delta_angle(a, b));
    math!(e, "MoveTowards", |a, b, s| toward(a, b, s));
    math!(e, "MoveTowardsAngle", |a, b, s| {
        let d = delta_angle(a, b);
        if d.abs() <= s {
            b
        } else {
            a + d.signum() * s
        }
    });
    math!(e, "SmoothStep", |a, b, t| {
        let t = t.clamp(0.0, 1.0);
        a + (b - a) * t * t * (3.0 - 2.0 * t)
    });
    math!(e, "Repeat", |t, n| if n == 0.0 {
        0.0
    } else {
        t.rem_euclid(n)
    });
    math!(e, "PingPong", |t, n| if n == 0.0 {
        0.0
    } else {
        n - (t.rem_euclid(n * 2.0) - n).abs()
    });
    math!(e, "PerlinNoise", |x, y| noise(x, y));
    method!(e, "Approximately", |_: &mut MathNs,
                                 a: Dynamic,
                                 b: Dynamic|
     -> Res<bool> {
        let (a, b) = (num64(&a)?, num64(&b)?);
        Ok((a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0))
    });
    method!(e, "SmoothDamp", |_: &mut MathNs,
                              a: Dynamic,
                              b: Dynamic,
                              v: Dynamic,
                              t: Dynamic|
     -> Res<Map> {
        let (value, vel) = smooth_damp(
            Vec3::X * num(&a)?,
            Vec3::X * num(&b)?,
            Vec3::X * num(&v)?,
            num(&t)?,
            ctx(|c| c.dt),
        );
        Ok(Map::from([
            ("value".into(), (value.x as f64).into()),
            ("velocity".into(), (vel.x as f64).into()),
        ]))
    });
    // These stay whole numbers when given whole numbers.
    fn pick(a: Dynamic, b: Dynamic, high: bool) -> Res<Dynamic> {
        if let (Ok(x), Ok(y)) = (a.as_int(), b.as_int()) {
            return Ok(if high { x.max(y) } else { x.min(y) }.into());
        }
        let (x, y) = (num64(&a)?, num64(&b)?);
        Ok(if high { x.max(y) } else { x.min(y) }.into())
    }
    method!(e, "Min", |_: &mut MathNs, a: Dynamic, b: Dynamic| pick(
        a, b, false
    ));
    method!(e, "Max", |_: &mut MathNs, a: Dynamic, b: Dynamic| pick(
        a, b, true
    ));
    method!(e, "Clamp", |_: &mut MathNs,
                         v: Dynamic,
                         a: Dynamic,
                         b: Dynamic| pick(
        pick(v, a, true)?,
        b,
        false
    ));
    method!(e, "Abs", |_: &mut MathNs, v: Dynamic| -> Res<Dynamic> {
        match v.as_int() {
            Ok(i) => Ok(i.saturating_abs().into()),
            Err(_) => Ok(num64(&v)?.abs().into()),
        }
    });

    e.register_get("value", |_: &mut RandNs| rand01());
    method!(e, "Range", |_: &mut RandNs,
                         a: Dynamic,
                         b: Dynamic|
     -> Res<Dynamic> {
        if let (Ok(a), Ok(b)) = (a.as_int(), b.as_int()) {
            return Ok(if b <= a {
                a
            } else {
                a + (rand01() * (b - a) as f64) as i64
            }
            .into());
        }
        let (a, b) = (num64(&a)?, num64(&b)?);
        Ok((a + (b - a) * rand01()).into())
    });
    e.register_get("onUnitSphere", |_: &mut RandNs| rand_dir());
    e.register_get("insideUnitSphere", |_: &mut RandNs| {
        rand_dir() * (rand01() as f32).cbrt()
    });
    e.register_get("insideUnitCircle", |_: &mut RandNs| {
        let a = rand01() as f32 * std::f32::consts::TAU;
        vec3(a.cos(), a.sin(), 0.0) * (rand01() as f32).sqrt()
    });
    e.register_get("rotation", |_: &mut RandNs| {
        let t = std::f32::consts::TAU;
        let (u, a, b) = (rand01() as f32, rand01() as f32 * t, rand01() as f32 * t);
        let (p, q) = ((1.0 - u).sqrt(), u.sqrt());
        quat(p * a.sin(), p * a.cos(), q * b.sin(), q * b.cos())
    });
    method!(e, "ColorHSV", |_: &mut RandNs| hsv(
        rand01() as f32,
        rand01() as f32,
        rand01() as f32
    ));
    method!(e, "InitState", |_: &mut RandNs, s: i64| ctx(
        |c| c.rng = (s as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1
    ));
}

fn transforms(e: &mut Engine) {
    e.register_get("position", |t: &mut TransformH| {
        ctx(|c| c.scene.world_position(t.0))
    });
    set!(e, "position", |t: &mut TransformH, v: Vec3| ctx(|c| c
        .scene
        .set_world_position(t.0, v)));
    e.register_get("localPosition", |t: &mut TransformH| {
        with_obj(t.0, |o| o.transform.position)
    });
    set!(e, "localPosition", |t: &mut TransformH, v: Vec3| with_obj(
        t.0,
        |o| o.transform.position = v
    ));
    e.register_get("eulerAngles", |t: &mut TransformH| get_euler(t.0));
    set!(e, "eulerAngles", |t: &mut TransformH, v: Vec3| set_euler(
        t.0, v
    ));
    e.register_get("localEulerAngles", |t: &mut TransformH| {
        with_obj(t.0, |o| o.transform.euler)
    });
    set!(e, "localEulerAngles", |t: &mut TransformH, v: Vec3| {
        with_obj(t.0, |o| o.transform.euler = v)
    });
    e.register_get("rotation", |t: &mut TransformH| world_rot(t.0));
    set!(e, "rotation", |t: &mut TransformH, q: Quat| ctx(|c| c
        .scene
        .set_world_rotation(t.0, q)));
    e.register_get("localRotation", |t: &mut TransformH| {
        with_obj(t.0, |o| o.transform.rotation())
    });
    set!(e, "localRotation", |t: &mut TransformH, q: Quat| with_obj(
        t.0,
        |o| o.transform.euler = euler_from_quat(q)
    ));
    e.register_get("localScale", |t: &mut TransformH| {
        with_obj(t.0, |o| o.transform.scale)
    });
    set!(e, "localScale", |t: &mut TransformH, v: Vec3| with_obj(
        t.0,
        |o| o.transform.scale = v
    ));
    e.register_get("lossyScale", |t: &mut TransformH| {
        world_mat(t.0).to_scale_rotation_translation().0
    });
    e.register_get("forward", |t: &mut TransformH| world_rot(t.0) * Vec3::Z)
        .register_get("right", |t: &mut TransformH| world_rot(t.0) * Vec3::X)
        .register_get("up", |t: &mut TransformH| world_rot(t.0) * Vec3::Y);
    set!(e, "forward", |t: &mut TransformH, v: Vec3| ctx(|c| c
        .scene
        .set_world_rotation(t.0, look_rotation(v, Vec3::Y))));
    e.register_get("parent", |t: &mut TransformH| {
        with_obj(t.0, |o| {
            o.parent
                .map_or(Dynamic::UNIT, |p| Dynamic::from(TransformH(p)))
        })
    });
    set!(e, "parent", |t: &mut TransformH, p: Dynamic| -> Res<()> {
        let p = if p.is_unit() { None } else { Some(id_of(&p)?) };
        ctx(|c| c.scene.set_parent(t.0, p));
        Ok(())
    });
    e.register_get("root", |t: &mut TransformH| {
        ctx(|c| {
            let mut i = t.0;
            while let Some(p) = c.scene.get(i).and_then(|o| o.parent) {
                i = p
            }
            TransformH(i)
        })
    });
    e.register_get("childCount", |t: &mut TransformH| {
        with_obj(t.0, |o| o.children.len() as i64)
    });
    method!(e, "GetChild", |t: &mut TransformH,
                            i: i64|
     -> Res<TransformH> {
        with_obj(t.0, |o| o.children.get(i as usize).copied())?
            .map(TransformH)
            .ok_or_else(|| format!("There is no child number {i}").into())
    });
    method!(e, "Find", |t: &mut TransformH, n: &str| find_child(t.0, n));
    method!(e, "IsChildOf", |t: &mut TransformH, p: TransformH| ctx(
        |c| c.scene.is_ancestor(p.0, t.0)
    ));
    method!(e, "DetachChildren", |t: &mut TransformH| ctx(|c| {
        for k in c.scene.get(t.0).map_or(vec![], |o| o.children.clone()) {
            c.scene.set_parent(k, None)
        }
    }));
    method!(e, "GetSiblingIndex", |t: &mut TransformH| ctx(|c| c
        .scene
        .siblings(t.0)
        .and_then(|s| s.iter().position(|i| *i == t.0))
        .map_or(0, |i| i as i64)));
    method!(e, "SetSiblingIndex", |t: &mut TransformH, i: i64| ctx(
        |c| {
            if let Some(s) = c.scene.siblings(t.0) {
                s.retain(|x| *x != t.0);
                let i = (i.max(0) as usize).min(s.len());
                s.insert(i, t.0)
            }
        }
    ));
    method!(e, "Translate", |t: &mut TransformH, v: Vec3| translate(
        t, v, "Self"
    ));
    method!(e, "Translate", |t: &mut TransformH, v: Vec3, s: &str| {
        translate(t, v, s)
    });
    method!(e, "Translate", |t: &mut TransformH,
                             x: Dynamic,
                             y: Dynamic,
                             z: Dynamic|
     -> Res<()> {
        translate(t, v3(x, y, z)?, "Self");
        Ok(())
    });
    method!(e, "Translate", |t: &mut TransformH,
                             x: Dynamic,
                             y: Dynamic,
                             z: Dynamic,
                             s: &str|
     -> Res<()> {
        translate(t, v3(x, y, z)?, s);
        Ok(())
    });
    method!(e, "Rotate", |t: &mut TransformH, v: Vec3| rotate(
        t, v, "Self"
    ));
    method!(e, "Rotate", |t: &mut TransformH, v: Vec3, s: &str| rotate(
        t, v, s
    ));
    method!(e, "Rotate", |t: &mut TransformH,
                          v: Vec3,
                          a: Dynamic|
     -> Res<()> {
        let q = Quat::from_axis_angle(v.normalize_or(Vec3::Y), num(&a)?.to_radians());
        with_obj(t.0, |o| {
            o.transform.euler = euler_from_quat(o.transform.rotation() * q)
        })
    });
    method!(e, "Rotate", |t: &mut TransformH,
                          x: Dynamic,
                          y: Dynamic,
                          z: Dynamic|
     -> Res<()> {
        rotate(t, v3(x, y, z)?, "Self")
    });
    method!(e, "Rotate", |t: &mut TransformH,
                          x: Dynamic,
                          y: Dynamic,
                          z: Dynamic,
                          s: &str|
     -> Res<()> { rotate(t, v3(x, y, z)?, s) });
    method!(e, "RotateAround", |t: &mut TransformH,
                                p: Vec3,
                                axis: Vec3,
                                a: Dynamic|
     -> Res<()> {
        let q = Quat::from_axis_angle(axis.normalize_or(Vec3::Y), num(&a)?.to_radians());
        ctx(|c| {
            let (w, r) = (c.scene.world_position(t.0), c.scene.world_rotation(t.0));
            c.scene.set_world_position(t.0, p + q * (w - p));
            c.scene.set_world_rotation(t.0, q * r)
        });
        Ok(())
    });
    method!(e, "LookAt", |t: &mut TransformH, p: Vec3| look_at(
        t,
        p,
        Vec3::Y
    ));
    method!(e, "LookAt", |t: &mut TransformH, p: TransformH| {
        let p = ctx(|c| c.scene.world_position(p.0));
        look_at(t, p, Vec3::Y)
    });
    method!(
        e,
        "LookAt",
        |t: &mut TransformH, p: Vec3, up: Vec3| look_at(t, p, up)
    );
    fn parent_to(t: &TransformH, p: &Dynamic, stay: bool) -> Res<()> {
        let p = if p.is_unit() { None } else { Some(id_of(p)?) };
        let local = with_obj(t.0, |o| o.transform)?;
        ctx(|c| c.scene.set_parent(t.0, p));
        if !stay {
            with_obj(t.0, |o| o.transform = local)?
        }
        Ok(())
    }
    method!(e, "SetParent", |t: &mut TransformH, p: Dynamic| parent_to(
        t, &p, true
    ));
    method!(e, "SetParent", |t: &mut TransformH,
                             p: Dynamic,
                             stay: bool| {
        parent_to(t, &p, stay)
    });
    method!(
        e,
        "SetPositionAndRotation",
        |t: &mut TransformH, p: Vec3, q: Quat| ctx(|c| {
            c.scene.set_world_position(t.0, p);
            c.scene.set_world_rotation(t.0, q)
        })
    );
    method!(e, "TransformPoint", |t: &mut TransformH, v: Vec3| {
        world_mat(t.0).transform_point3(v)
    });
    method!(e, "InverseTransformPoint", |t: &mut TransformH, v: Vec3| {
        world_mat(t.0).inverse().transform_point3(v)
    });
    method!(
        e,
        "TransformDirection",
        |t: &mut TransformH, v: Vec3| world_rot(t.0) * v
    );
    method!(
        e,
        "InverseTransformDirection",
        |t: &mut TransformH, v: Vec3| world_rot(t.0).inverse() * v
    );
    method!(e, "TransformVector", |t: &mut TransformH, v: Vec3| {
        world_mat(t.0).transform_vector3(v)
    });
    method!(
        e,
        "InverseTransformVector",
        |t: &mut TransformH, v: Vec3| world_mat(t.0).inverse().transform_vector3(v)
    );
}

fn game_objects(e: &mut Engine) {
    common!(
        e,
        ObjH,
        TransformH,
        BodyH,
        LightH,
        RendH,
        ColH,
        CamH,
        AudioH,
        CharH,
        PartH,
        CanvasH,
        RectH,
        ImageH,
        TextH,
        ButtonH,
        SliderH,
        ToggleH,
        InputFieldH,
        ScriptH
    );
    switch! {
        e,
        BodyH, "Rigidbody";
        LightH, "Light";
        RendH, "Renderer";
        ColH, "Collider";
        CamH, "Camera";
        AudioH, "AudioSource";
        CharH, "CharacterController";
        PartH, "ParticleSystem";
        CanvasH, "Canvas";
        ImageH, "Image";
        TextH, "Text";
        ButtonH, "Button";
        SliderH, "Slider";
        ToggleH, "Toggle";
        InputFieldH, "InputField";
    }
    e.register_get("activeSelf", |o: &mut ObjH| with_obj(o.0, |o| o.active));
    e.register_get("activeInHierarchy", |o: &mut ObjH| {
        ctx(|c| c.scene.is_active(o.0))
    });
    e.register_get("layer", |o: &mut ObjH| with_obj(o.0, |o| o.layer as i64));
    set!(e, "layer", |o: &mut ObjH, n: i64| with_obj(o.0, |o| o
        .layer =
        n.clamp(0, 31) as u8));
    e.register_get("rigidbody", |o: &mut ObjH| BodyH(o.0))
        .register_get("light", |o: &mut ObjH| LightH(o.0))
        .register_get("renderer", |o: &mut ObjH| RendH(o.0))
        .register_get("collider", |o: &mut ObjH| ColH(o.0));
    e.register_get("camera", |o: &mut ObjH| CamH(o.0))
        .register_get("audio", |o: &mut ObjH| AudioH(o.0))
        .register_get("controller", |o: &mut ObjH| CharH(o.0))
        .register_get("particles", |o: &mut ObjH| PartH(o.0));
    method!(e, "SetActive", |o: &mut ObjH, a: bool| with_obj(o.0, |o| {
        o.active = a
    }));
    method!(e, "AddComponent", |o: &mut ObjH, name: &str| add_component(
        o.0, name
    ));
    e.register_fn("GameObject", |n: &str| {
        ObjH(ctx(|c| c.scene.create(n, vec![])))
    });
    e.register_fn("GameObject", || {
        ObjH(ctx(|c| c.scene.create("GameObject", vec![])))
    });
    method!(e, "Find", |_: &mut ObjNs, n: &str| find(n));
    method!(e, "FindWithTag", |_: &mut ObjNs, t: &str| tagged(t)
        .first()
        .map_or(Dynamic::UNIT, |i| Dynamic::from(ObjH(*i))));
    method!(e, "FindGameObjectsWithTag", |_: &mut ObjNs, t: &str| {
        objects(tagged(t))
    });
    method!(e, "FindObjectsOfType", |_: &mut ObjNs,
                                     n: &str|
     -> rhai::Array {
        let ids: Vec<Id> = ctx(|c| {
            c.scene
                .objects
                .keys()
                .copied()
                .filter(|i| c.scene.is_active(*i))
                .collect()
        });
        ids.into_iter()
            .map(|i| get_component(i, n))
            .filter(|d| !d.is_unit())
            .collect()
    });
    method!(e, "CreatePrimitive", |_: &mut ObjNs,
                                   n: &str|
     -> Res<ObjH> {
        let k = MeshKind::PRIMITIVES
            .into_iter()
            .find(|k| k.name() == n)
            .ok_or_else(|| format!("Unknown primitive '{n}'"))?;
        Ok(ObjH(ctx(|c| c.scene.create_primitive(k))))
    });
    e.register_fn("Destroy", |o: Dynamic| destroy(&o, 0.0))
        .register_fn("Destroy", |o: Dynamic, t: Dynamic| -> Res<()> {
            destroy(&o, num(&t)?)
        });
    e.register_fn("DontDestroyOnLoad", |o: Dynamic| -> Res<()> {
        let id = id_of(&o)?;
        with_obj(id, |o| o.keep = true)
    });
    e.register_fn("Exists", |o: Dynamic| {
        handle_of(&o).is_some_and(|(id, kind)| {
            ctx(|c| {
                c.scene.get(id).is_some_and(|g| {
                    matches!(kind.as_str(), "GameObject" | "Transform")
                        || g.components.iter().any(|k| k.kind.is(&kind))
                })
            })
        })
    });
    e.register_fn("Instantiate", |o: Dynamic| instantiate(&o, None, None));
    e.register_fn("Instantiate", |o: Dynamic, p: Vec3| {
        instantiate(&o, Some(p), None)
    });
    e.register_fn("Instantiate", |o: Dynamic, p: Vec3, q: Quat| {
        instantiate(&o, Some(p), Some(q))
    });
    e.register_fn("Instantiate", |o: Dynamic, t: TransformH| -> Res<ObjH> {
        let n = instantiate(&o, None, None)?;
        ctx(|c| {
            let local = c.scene.get(n.0).map(|o| o.transform);
            c.scene.set_parent(n.0, Some(t.0));
            if let (Some(o), Some(l)) = (c.scene.get_mut(n.0), local) {
                o.transform = l
            }
        });
        Ok(n)
    });
    // Timers of the script that is running.
    fn invoke(name: &str, wait: f32, every: Option<f32>) {
        ctx(|c| {
            let t = Timer {
                key: (c.cur, c.path.clone()),
                name: name.into(),
                at: c.st.time + wait.max(0.0),
                every,
            };
            if c.st.timers.len() < 10_000 {
                c.st.timers.push(t)
            }
        })
    }
    e.register_fn("Invoke", |n: &str, t: Dynamic| -> Res<()> {
        invoke(n, num(&t)?, None);
        Ok(())
    });
    e.register_fn(
        "InvokeRepeating",
        |n: &str, t: Dynamic, r: Dynamic| -> Res<()> {
            invoke(n, num(&t)?, Some(num(&r)?));
            Ok(())
        },
    );
    e.register_fn("CancelInvoke", || {
        ctx(|c| {
            let k = (c.cur, c.path.clone());
            c.st.timers.retain(|t| t.key != k)
        })
    });
    e.register_fn("CancelInvoke", |n: &str| {
        ctx(|c| {
            let k = (c.cur, c.path.clone());
            c.st.timers.retain(|t| t.key != k || t.name != n)
        })
    });
    e.register_fn("IsInvoking", |n: &str| {
        ctx(|c| {
            c.st.timers
                .iter()
                .any(|t| t.key == (c.cur, c.path.clone()) && t.name == n)
        })
    });
    // Another script's variables and functions.
    fn field(h: &ScriptH) -> Res<()> {
        ensure_all(h.0);
        ctx(|c| match c.st.live.get(&(h.0, h.1.clone())) {
            None => Err(missing(&file_stem(&h.1))),
            Some(i) if i.busy => Err(format!(
                "{} is in the middle of a function. \
Inside a script, use this.name for its own variables.",
                file_stem(&h.1)
            )
            .into()),
            _ => Ok(()),
        })
    }
    e.register_indexer_get(|h: &mut ScriptH, k: ImmutableString| -> Res<Dynamic> {
        field(h)?;
        if k == "enabled" {
            return with_obj(h.0, |o| {
                o.components
                    .iter()
                    .find(|c| c.kind.is(&h.1))
                    .is_some_and(|c| c.enabled)
                    .into()
            });
        }
        Ok(ctx(|c| {
            c.st.live[&(h.0, h.1.clone())]
                .this
                .read_lock::<Map>()
                .and_then(|m| m.get(k.as_str()).cloned())
                .unwrap_or(Dynamic::UNIT)
        }))
    });
    FuncRegistration::new_index_setter()
        .with_purity(true)
        .register_into_engine(
            e,
            |h: &mut ScriptH, k: ImmutableString, v: Dynamic| -> Res<()> {
                if k == "enabled" {
                    let on = v.as_bool().unwrap_or(true);
                    return with_obj(h.0, |o| {
                        if let Some(c) = o.components.iter_mut().find(|c| c.kind.is(&h.1)) {
                            c.enabled = on
                        }
                    });
                }
                field(h)?;
                ctx(|c| {
                    if let Some(i) = c.st.live.get_mut(&(h.0, h.1.clone())) {
                        if let Some(mut m) = i.this.write_lock::<Map>() {
                            m.insert(k.as_str().into(), v);
                        }
                    }
                });
                Ok(())
            },
        );
    fn call(n: &NativeCallContext, h: &ScriptH, f: &str, a: Vec<Dynamic>) -> Res<Dynamic> {
        ensure_all(h.0);
        match run_fn(n.engine(), None, &(h.0, h.1.clone()), f, a, true) {
            Called::Done(v) => Ok(v),
            Called::Failed(e) => Err(e),
            Called::Busy => Err(format!(
                "{}.{f} can't be called while that script is in the middle of another function. \
Use SendMessage, which waits.",
                file_stem(&h.1)
            )
            .into()),
            Called::No => Err(format!("{} has no function {f}", file_stem(&h.1)).into()),
        }
    }
    method!(e, "Call", |n: NativeCallContext,
                        h: &mut ScriptH,
                        f: &str| call(
        &n,
        h,
        f,
        vec![]
    ));
    method!(e, "Call", |n: NativeCallContext,
                        h: &mut ScriptH,
                        f: &str,
                        a: Dynamic| call(
        &n,
        h,
        f,
        vec![a]
    ));
    method!(e, "Call", |n: NativeCallContext,
                        h: &mut ScriptH,
                        f: &str,
                        a: Dynamic,
                        b: Dynamic| call(
        &n,
        h,
        f,
        vec![a, b]
    ));
    e.register_indexer_get(|_: &mut NamesNs, k: ImmutableString| k);
}

fn components(e: &mut Engine) {
    // Light
    prop!(num e, "intensity", LightH, with_light, intensity);
    prop!(num e, "range", LightH, with_light, range);
    prop!(num e, "spotAngle", LightH, with_light, spot_angle);
    prop!(col e, "color", LightH, with_light, color);
    prop!(val bool, e, "shadows", LightH, with_light, shadows);
    e.register_get("type", |l: &mut LightH| {
        with_light(l.0, |l| format!("{:?}", l.kind))
    });
    set!(e, "type", |l: &mut LightH, k: &str| with_light(l.0, |l| {
        l.kind = match k {
            "Directional" => LightKind::Directional,
            "Spot" => LightKind::Spot,
            _ => LightKind::Point,
        }
    }));
    // Renderer
    prop!(col e, "color", RendH, with_rend, color);
    prop!(col e, "emission", RendH, with_rend, emission);
    prop!(num e, "alpha", RendH, with_rend, alpha);
    prop!(num e, "metallic", RendH, with_rend, metallic);
    prop!(num e, "smoothness", RendH, with_rend, smoothness);
    prop!(val bool, e, "castShadows", RendH, with_rend, cast_shadows);
    e.register_get("tiling", |r: &mut RendH| {
        with_rend(r.0, |r| vec3(r.tiling[0], r.tiling[1], 0.0))
    });
    set!(e, "tiling", |r: &mut RendH, v: Vec3| with_rend(r.0, |r| {
        r.tiling = [v.x, v.y]
    }));
    e.register_get("texture", |r: &mut RendH| {
        with_rend(r.0, |r| r.texture.clone().unwrap_or_default())
    });
    set!(e, "texture", |r: &mut RendH, n: &str| -> Res<()> {
        let t = if n.is_empty() {
            None
        } else {
            Some(need("Textures", n)?)
        };
        with_rend(r.0, |r| r.texture = t)
    });
    e.register_get("mesh", |r: &mut RendH| with_rend(r.0, |r| r.mesh.name()));
    set!(e, "mesh", |r: &mut RendH, n: &str| -> Res<()> {
        let k = match MeshKind::PRIMITIVES.into_iter().find(|k| k.name() == n) {
            Some(k) => k,
            None => MeshKind::Asset(need("Models", n)?),
        };
        with_rend(r.0, |r| r.mesh = k)
    });
    // Collider
    prop!(val bool, e, "isTrigger", ColH, with_col, is_trigger);
    prop!(val Vec3, e, "center", ColH, with_col, center);
    prop!(num e, "bounciness", ColH, with_col, bounciness);
    prop!(num e, "friction", ColH, with_col, friction);
    e.register_get("size", |h: &mut ColH| {
        with_col(h.0, |c| match c.shape {
            ColliderShape::Box { size } => size,
            _ => Vec3::ONE,
        })
    });
    set!(e, "size", |h: &mut ColH, v: Vec3| with_col(h.0, |c| {
        if let ColliderShape::Box { size } = &mut c.shape {
            *size = v
        }
    }));
    e.register_get("radius", |h: &mut ColH| {
        with_col(h.0, |c| match c.shape {
            ColliderShape::Sphere { radius } | ColliderShape::Capsule { radius, .. } => {
                radius as f64
            }
            _ => 0.5,
        })
    });
    set!(e, "radius", |h: &mut ColH, v: Dynamic| -> Res<()> {
        let v = num(&v)?;
        with_col(h.0, |c| {
            if let ColliderShape::Sphere { radius } | ColliderShape::Capsule { radius, .. } =
                &mut c.shape
            {
                *radius = v
            }
        })
    });
    e.register_get("bounds", |h: &mut ColH| -> Res<Map> {
        let (c, s) = ctx(|c| physics::bounds(&c.scene, h.0)).ok_or_else(|| missing("Collider"))?;
        Ok(Map::from([
            ("center".into(), Dynamic::from(c)),
            ("size".into(), Dynamic::from(s)),
            ("min".into(), Dynamic::from(c - s * 0.5)),
            ("max".into(), Dynamic::from(c + s * 0.5)),
        ]))
    });
    // Camera
    prop!(num e, "fieldOfView", CamH, with_cam, fov);
    prop!(num e, "nearClipPlane", CamH, with_cam, near);
    prop!(num e, "farClipPlane", CamH, with_cam, far);
    prop!(num e, "orthographicSize", CamH, with_cam, ortho_size);
    prop!(num e, "depth", CamH, with_cam, depth);
    prop!(val bool, e, "orthographic", CamH, with_cam, orthographic);
    prop!(val bool, e, "skybox", CamH, with_cam, skybox);
    prop!(col e, "backgroundColor", CamH, with_cam, background);
    e.register_get("aspect", |_: &mut CamH| {
        ctx(|c| {
            let s = c.input.screen.max(Vec2::ONE);
            (s.x / s.y) as f64
        })
    });
    e.register_get("main", |_: &mut CamNs| {
        ctx(|c| c.scene.main_camera()).map_or(Dynamic::UNIT, |i| Dynamic::from(CamH(i)))
    });
    fn cam<R>(_: &CamH, f: impl FnOnce(&Ctx) -> Option<R>) -> Res<R> {
        ctx(|c| f(c).ok_or_else(|| missing("Camera")))
    }
    method!(e, "ScreenPointToRay", |h: &mut CamH, p: Vec3| -> Res<Map> {
        cam(h, |c| screen_ray(c, h.0, p.truncate())).map(ray_map)
    });
    method!(e, "ViewportPointToRay", |h: &mut CamH,
                                      p: Vec3|
     -> Res<Map> {
        cam(h, |c| screen_ray(c, h.0, p.truncate() * c.input.screen)).map(ray_map)
    });
    method!(e, "WorldToScreenPoint", |h: &mut CamH, p: Vec3| cam(
        h,
        |c| { to_viewport(c, h.0, p).map(|v| (v.truncate() * c.input.screen).extend(v.z)) }
    ));
    method!(e, "WorldToViewportPoint", |h: &mut CamH, p: Vec3| cam(
        h,
        |c| { to_viewport(c, h.0, p) }
    ));
    method!(e, "ScreenToWorldPoint", |h: &mut CamH, p: Vec3| cam(
        h,
        |c| {
            from_viewport(
                c,
                h.0,
                (p.truncate() / c.input.screen.max(Vec2::ONE)).extend(p.z),
            )
        }
    ));
    method!(e, "ViewportToWorldPoint", |h: &mut CamH, p: Vec3| cam(
        h,
        |c| { from_viewport(c, h.0, p) }
    ));
    // Audio
    prop!(num e, "volume", AudioH, with_audio, volume);
    prop!(num e, "pitch", AudioH, with_audio, pitch);
    prop!(num e, "spatialBlend", AudioH, with_audio, spatial);
    prop!(num e, "minDistance", AudioH, with_audio, min_distance);
    prop!(num e, "maxDistance", AudioH, with_audio, max_distance);
    prop!(val bool, e, "isLooping", AudioH, with_audio, looping);
    prop!(val bool, e, "mute", AudioH, with_audio, mute);
    prop!(val bool, e, "playOnAwake", AudioH, with_audio, play_on_awake);
    e.register_get("clip", |h: &mut AudioH| {
        with_audio(h.0, |a| a.clip.clone().unwrap_or_default())
    });
    set!(e, "clip", |h: &mut AudioH, n: &str| -> Res<()> {
        let p = need("Audio", n)?;
        with_audio(h.0, |a| a.clip = Some(p))
    });
    e.register_get("isPlaying", |h: &mut AudioH| {
        ctx(|c| c.st.playing.contains(&h.0))
    });
    fn sound(id: Id, s: Sound, playing: Option<bool>) -> Res<()> {
        with_audio(id, |_| ())?;
        ctx(|c| {
            c.st.sounds.push(s);
            match playing {
                Some(true) => {
                    c.st.playing.insert(id);
                }
                Some(false) => {
                    c.st.playing.remove(&id);
                }
                None => {}
            }
        });
        Ok(())
    }
    method!(e, "Play", |h: &mut AudioH| sound(
        h.0,
        Sound::Play(h.0),
        Some(true)
    ));
    method!(e, "Stop", |h: &mut AudioH| sound(
        h.0,
        Sound::Stop(h.0),
        Some(false)
    ));
    method!(e, "Pause", |h: &mut AudioH| sound(
        h.0,
        Sound::Pause(h.0),
        Some(false)
    ));
    method!(e, "UnPause", |h: &mut AudioH| sound(
        h.0,
        Sound::UnPause(h.0),
        Some(true)
    ));
    fn one_shot(h: &AudioH, n: &str, v: f32) -> Res<()> {
        let (clip, a) = (need("Audio", n)?, with_audio(h.0, |a| a.clone())?);
        if a.mute {
            return Ok(());
        }
        let at = if a.spatial > 0.0 {
            Some(ctx(|c| c.scene.world_position(h.0)))
        } else {
            None
        };
        sound(
            h.0,
            Sound::Shot {
                clip,
                volume: v * a.volume,
                pitch: a.pitch,
                at,
            },
            None,
        )
    }
    method!(e, "PlayOneShot", |h: &mut AudioH, n: &str| one_shot(
        h, n, 1.0
    ));
    method!(e, "PlayOneShot", |h: &mut AudioH,
                               n: &str,
                               v: Dynamic|
     -> Res<()> {
        one_shot(h, n, num(&v)?)
    });
    fn at_point(n: &str, p: Vec3, v: f32) -> Res<()> {
        let clip = need("Audio", n)?;
        ctx(|c| {
            c.st.sounds.push(Sound::Shot {
                clip,
                volume: v,
                pitch: 1.0,
                at: Some(p),
            })
        });
        Ok(())
    }
    method!(e, "PlayClipAtPoint", |_: &mut AudioNs, n: &str, p: Vec3| {
        at_point(n, p, 1.0)
    });
    method!(e, "PlayClipAtPoint", |_: &mut AudioNs,
                                   n: &str,
                                   p: Vec3,
                                   v: Dynamic|
     -> Res<()> {
        at_point(n, p, num(&v)?)
    });
    // Character controller
    prop!(num e, "radius", CharH, with_char, radius);
    prop!(num e, "height", CharH, with_char, height);
    prop!(num e, "slopeLimit", CharH, with_char, slope_limit);
    prop!(num e, "stepOffset", CharH, with_char, step_offset);
    prop!(val Vec3, e, "center", CharH, with_char, center);
    e.register_get("isGrounded", |h: &mut CharH| with_char(h.0, |c| c.grounded));
    e.register_get("velocity", |h: &mut CharH| -> Res<Vec3> {
        let dt = ctx(|c| c.dt);
        with_char(h.0, |c| {
            if dt > 0.0 {
                c.velocity / dt
            } else {
                Vec3::ZERO
            }
        })
    });
    method!(e, "Move", |h: &mut CharH, v: Vec3| -> Res<bool> {
        ctx(|c| physics::walk(&mut c.scene, h.0, v)).ok_or_else(|| missing("Character Controller"))
    });
    method!(e, "SimpleMove", |h: &mut CharH, v: Vec3| -> Res<bool> {
        // Like Move, but per second, and gravity is added.
        ctx(|c| {
            let dt = c.dt;
            let ch = c.scene.get(h.0)?.character()?;
            let fall = if ch.grounded {
                0.0
            } else if dt > 0.0 {
                (ch.velocity.y / dt).min(0.0)
            } else {
                0.0
            } + c.scene.gravity.y * dt;
            physics::walk(&mut c.scene, h.0, vec3(v.x, fall, v.z) * dt)
        })
        .ok_or_else(|| missing("Character Controller"))
    });
    // Particles
    prop!(num e, "rate", PartH, with_part, rate);
    prop!(num e, "lifetime", PartH, with_part, lifetime);
    prop!(num e, "speed", PartH, with_part, speed);
    prop!(num e, "spread", PartH, with_part, spread);
    prop!(num e, "gravity", PartH, with_part, gravity);
    prop!(num e, "size", PartH, with_part, size);
    prop!(num e, "endSize", PartH, with_part, end_size);
    prop!(num e, "duration", PartH, with_part, duration);
    prop!(col e, "color", PartH, with_part, color);
    prop!(col e, "endColor", PartH, with_part, end_color);
    prop!(val bool, e, "isLooping", PartH, with_part, looping);
    e.register_get("isPlaying", |h: &mut PartH| with_part(h.0, |p| p.playing))
        .register_get("particleCount", |h: &mut PartH| {
            with_part(h.0, |p| p.live.len() as i64)
        });
    method!(e, "Play", |h: &mut PartH| with_part(h.0, |p| p.play()));
    method!(e, "Stop", |h: &mut PartH| with_part(h.0, |p| {
        p.playing = false;
        p.started = true
    }));
    method!(e, "Clear", |h: &mut PartH| with_part(h.0, |p| p
        .live
        .clear()));
    method!(e, "Emit", |h: &mut PartH, n: i64| -> Res<()> {
        let (p, q) = ctx(|c| (c.scene.world_position(h.0), c.scene.world_rotation(h.0)));
        with_part(h.0, |s| s.emit(n.clamp(0, 5000) as u32, p, q))
    });
}
fn ui_components(e: &mut Engine) {
    // Rect Transform. Unity's Vector2s are Vector3s here, with z left at 0.
    macro_rules! v2 { ($($n:literal $f:ident),*) => { $(
        e.register_get($n, |h: &mut RectH| with_rect(h.0, |r| r.$f.extend(0.0)));
        set!(e, $n, |h: &mut RectH, v: Vec3| with_rect(h.0, |r| r.$f = v.truncate()));
    )* } }
    v2!("anchoredPosition" position, "sizeDelta" size, "anchorMin" anchor_min, "anchorMax" anchor_max, "pivot" pivot);
    e.register_get("rect", |h: &mut RectH| -> Res<Vec4> {
        let r = ctx(|c| {
            let p = crate::canvas::layout(&c.scene, c.input.screen);
            p.into_iter()
                .find(|p| p.id == h.0)
                .map(|p| p.rect / p.scale)
        });
        r.ok_or_else(|| missing("Rect Transform on a Canvas"))
    });
    // Image
    prop!(col e, "color", ImageH, with_image, color);
    prop!(num e, "alpha", ImageH, with_image, alpha);
    prop!(val bool, e, "raycastTarget", ImageH, with_image, raycast_target);
    e.register_get("sprite", |h: &mut ImageH| {
        with_image(h.0, |i| {
            i.texture.clone().map_or(Dynamic::UNIT, Dynamic::from)
        })
    });
    set!(e, "sprite", |h: &mut ImageH, v: Dynamic| -> Res<()> {
        let pic = if v.is_unit() {
            None
        } else {
            let n = v.to_string();
            Some(asset("Textures", &n).unwrap_or(n))
        };
        with_image(h.0, |i| i.texture = pic)
    });
    // Text. Anything can be shown, so `text.text = score;` works without a conversion.
    e.register_get("text", |h: &mut TextH| with_text(h.0, |t| t.text.clone()));
    set!(e, "text", |h: &mut TextH, v: Dynamic| {
        let v = show(&v);
        with_text(h.0, |t| t.text = v)
    });
    prop!(num e, "fontSize", TextH, with_text, size);
    prop!(col e, "color", TextH, with_text, color);
    prop!(val bool, e, "raycastTarget", TextH, with_text, raycast_target);
    e.register_get("alignment", |h: &mut TextH| {
        with_text(h.0, |t| format!("{:?}", t.align))
    });
    set!(e, "alignment", |h: &mut TextH, v: &str| -> Res<()> {
        let a = match v {
            "Left" => TextAlign::Left,
            "Center" => TextAlign::Center,
            "Right" => TextAlign::Right,
            _ => return Err("alignment is \"Left\", \"Center\" or \"Right\"".into()),
        };
        with_text(h.0, |t| t.align = a)
    });
    // Button and Canvas
    prop!(val bool, e, "interactable", ButtonH, with_button, interactable);
    e.register_get("isHovered", |h: &mut ButtonH| {
        with_button(h.0, |b| b.hovered)
    });
    // Slider. Setting the value from a script doesn't call On Value Changed, so scripts can't loop on it.
    prop!(num e, "value", SliderH, with_slider, value);
    prop!(num e, "minValue", SliderH, with_slider, min);
    prop!(num e, "maxValue", SliderH, with_slider, max);
    prop!(val bool, e, "wholeNumbers", SliderH, with_slider, whole_numbers);
    prop!(val bool, e, "interactable", SliderH, with_slider, interactable);
    e.register_get("normalizedValue", |h: &mut SliderH| {
        with_slider(h.0, |s| {
            if s.max == s.min {
                0.0
            } else {
                ((s.value - s.min) / (s.max - s.min)) as f64
            }
        })
    });
    // Toggle
    prop!(val bool, e, "isOn", ToggleH, with_toggle, is_on);
    prop!(val bool, e, "interactable", ToggleH, with_toggle, interactable);
    // Input Field
    e.register_get("text", |h: &mut InputFieldH| {
        with_input_field(h.0, |f| f.text.clone())
    });
    set!(e, "text", |h: &mut InputFieldH, v: Dynamic| {
        let v = show(&v);
        with_input_field(h.0, |f| f.text = v)
    });
    e.register_get("placeholder", |h: &mut InputFieldH| {
        with_input_field(h.0, |f| f.placeholder.clone())
    });
    set!(e, "placeholder", |h: &mut InputFieldH, v: Dynamic| {
        let v = show(&v);
        with_input_field(h.0, |f| f.placeholder = v)
    });
    e.register_get("characterLimit", |h: &mut InputFieldH| {
        with_input_field(h.0, |f| f.character_limit as i64)
    });
    set!(e, "characterLimit", |h: &mut InputFieldH, n: i64| {
        with_input_field(h.0, |f| f.character_limit = n.max(0) as u32)
    });
    prop!(val bool, e, "interactable", InputFieldH, with_input_field, interactable);
    e.register_get("isFocused", |h: &mut InputFieldH| {
        with_input_field(h.0, |f| f.focused)
    });
    method!(e, "ActivateInputField", |h: &mut InputFieldH| {
        with_input_field(h.0, |f| f.focused = true)
    });
    method!(e, "DeactivateInputField", |h: &mut InputFieldH| {
        with_input_field(h.0, |f| f.focused = false)
    });
    prop!(num e, "scaleFactor", CanvasH, with_canvas, scale);
    e.register_get("sortingOrder", |h: &mut CanvasH| {
        with_canvas(h.0, |c| c.sort_order as i64)
    });
    set!(e, "sortingOrder", |h: &mut CanvasH, n: i64| with_canvas(
        h.0,
        |c| c.sort_order = n as i32
    ));
}
fn bodies(e: &mut Engine) {
    for n in ["velocity", "linearVelocity"] {
        e.register_get(n, |b: &mut BodyH| with_body(b.0, |b| b.velocity));
        FuncRegistration::new_setter(n)
            .with_purity(true)
            .register_into_engine(e, |b: &mut BodyH, v: Vec3| {
                with_body(b.0, |b| b.velocity = v)
            });
    }
    prop!(val Vec3, e, "angularVelocity", BodyH, with_body, angular_velocity);
    prop!(val bool, e, "useGravity", BodyH, with_body, use_gravity);
    prop!(val bool, e, "isKinematic", BodyH, with_body, is_kinematic);
    prop!(val bool, e, "freezeRotation", BodyH, with_body, freeze_rotation);
    prop!(num e, "mass", BodyH, with_body, mass);
    prop!(num e, "drag", BodyH, with_body, drag);
    prop!(num e, "linearDamping", BodyH, with_body, drag);
    prop!(num e, "angularDrag", BodyH, with_body, angular_drag);
    prop!(num e, "angularDamping", BodyH, with_body, angular_drag);
    e.register_get("position", |b: &mut BodyH| {
        ctx(|c| c.scene.world_position(b.0))
    });
    set!(e, "position", |b: &mut BodyH, v: Vec3| ctx(|c| c
        .scene
        .set_world_position(b.0, v)));
    e.register_get("rotation", |b: &mut BodyH| world_rot(b.0));
    set!(e, "rotation", |b: &mut BodyH, q: Quat| ctx(|c| c
        .scene
        .set_world_rotation(b.0, q)));
    method!(e, "AddForce", |b: &mut BodyH, v: Vec3| add_force(
        b.0, v, "Force"
    ));
    method!(e, "AddForce", |b: &mut BodyH, v: Vec3, m: &str| add_force(
        b.0, v, m
    ));
    method!(e, "AddForce", |b: &mut BodyH,
                            x: Dynamic,
                            y: Dynamic,
                            z: Dynamic|
     -> Res<()> {
        add_force(b.0, v3(x, y, z)?, "Force")
    });
    method!(e, "AddImpulse", |b: &mut BodyH, v: Vec3| add_force(
        b.0, v, "Impulse"
    ));
    method!(e, "AddRelativeForce", |b: &mut BodyH, v: Vec3| add_force(
        b.0,
        world_rot(b.0) * v,
        "Force"
    ));
    method!(e, "AddRelativeForce", |b: &mut BodyH, v: Vec3, m: &str| {
        add_force(b.0, world_rot(b.0) * v, m)
    });
    method!(e, "AddTorque", |b: &mut BodyH, v: Vec3| add_torque(
        b.0, v, "Force"
    ));
    method!(
        e,
        "AddTorque",
        |b: &mut BodyH, v: Vec3, m: &str| add_torque(b.0, v, m)
    );
    method!(e, "AddRelativeTorque", |b: &mut BodyH, v: Vec3| add_torque(
        b.0,
        world_rot(b.0) * v,
        "Force"
    ));
    method!(e, "AddRelativeTorque", |b: &mut BodyH, v: Vec3, m: &str| {
        add_torque(b.0, world_rot(b.0) * v, m)
    });
    method!(
        e,
        "AddForceAtPosition",
        |b: &mut BodyH, f: Vec3, p: Vec3| force_at(b.0, f, p, "Force")
    );
    method!(
        e,
        "AddForceAtPosition",
        |b: &mut BodyH, f: Vec3, p: Vec3, m: &str| { force_at(b.0, f, p, m) }
    );
    fn explode(id: Id, force: f32, at: Vec3, radius: f32, up: f32) -> Res<()> {
        let d = ctx(|c| c.scene.world_position(id)) - at;
        let dist = d.length();
        let fade = if radius > 0.0 {
            (1.0 - dist / radius).max(0.0)
        } else {
            1.0
        };
        add_force(
            id,
            (d + Vec3::Y * up).normalize_or(Vec3::Y) * force * fade,
            "Impulse",
        )
    }
    method!(e, "AddExplosionForce", |b: &mut BodyH,
                                     f: Dynamic,
                                     p: Vec3,
                                     r: Dynamic|
     -> Res<()> {
        explode(b.0, num(&f)?, p, num(&r)?, 0.0)
    });
    method!(e, "AddExplosionForce", |b: &mut BodyH,
                                     f: Dynamic,
                                     p: Vec3,
                                     r: Dynamic,
                                     up: Dynamic|
     -> Res<()> {
        explode(b.0, num(&f)?, p, num(&r)?, num(&up)?)
    });
    method!(e, "MovePosition", |b: &mut BodyH, v: Vec3| ctx(|c| c
        .scene
        .set_world_position(b.0, v)));
    method!(e, "MoveRotation", |b: &mut BodyH, q: Quat| ctx(|c| c
        .scene
        .set_world_rotation(b.0, q)));
    method!(e, "GetPointVelocity", |b: &mut BodyH,
                                    p: Vec3|
     -> Res<Vec3> {
        let arm = p - ctx(|c| c.scene.world_position(b.0));
        with_body(b.0, |b| b.velocity + b.angular_velocity.cross(arm))
    });
    e.register_get("freezePosition", |b: &mut BodyH| {
        with_body(b.0, |b| {
            Vec3::from(b.freeze_position.map(|f| f as i32 as f32))
        })
    });
    set!(e, "freezePosition", |b: &mut BodyH, v: Vec3| with_body(
        b.0,
        |b| b.freeze_position = [v.x != 0.0, v.y != 0.0, v.z != 0.0]
    ));
    // Physics
    e.register_get("gravity", |_: &mut PhysNs| ctx(|c| c.scene.gravity));
    set!(e, "gravity", |_: &mut PhysNs, v: Vec3| ctx(|c| c
        .scene
        .gravity =
        v));
    method!(
        e,
        "IgnoreLayerCollision",
        |_: &mut PhysNs, a: i64, b: i64| ignore(a, b, true)
    );
    method!(
        e,
        "IgnoreLayerCollision",
        |_: &mut PhysNs, a: i64, b: i64, on: bool| { ignore(a, b, on) }
    );
    fn ignore(a: i64, b: i64, on: bool) {
        let (a, b) = (a.clamp(0, 31) as usize, b.clamp(0, 31) as usize);
        ctx(|c| {
            for (x, y) in [(a, b), (b, a)] {
                if on {
                    c.scene.ignore[x] |= 1 << y
                } else {
                    c.scene.ignore[x] &= !(1 << y)
                }
            }
        })
    }

    const FAR: f32 = 1e6;
    method!(e, "Raycast", |_: &mut PhysNs, o: Vec3, d: Vec3| first(
        hits(o, d, FAR, -1)
    ));
    method!(e, "Raycast", |_: &mut PhysNs,
                           o: Vec3,
                           d: Vec3,
                           m: Dynamic|
     -> Res<Dynamic> {
        Ok(first(hits(o, d, num(&m)?, -1)))
    });
    method!(e, "Raycast", |_: &mut PhysNs,
                           o: Vec3,
                           d: Vec3,
                           m: Dynamic,
                           mask: i64|
     -> Res<Dynamic> {
        Ok(first(hits(o, d, num(&m)?, mask)))
    });
    method!(e, "Raycast", |_: &mut PhysNs, r: Map| -> Res<Dynamic> {
        let (o, d) = ray_parts(&r)?;
        Ok(first(hits(o, d, FAR, -1)))
    });
    method!(e, "Raycast", |_: &mut PhysNs,
                           r: Map,
                           m: Dynamic|
     -> Res<Dynamic> {
        let (o, d) = ray_parts(&r)?;
        Ok(first(hits(o, d, num(&m)?, -1)))
    });
    method!(e, "Raycast", |_: &mut PhysNs,
                           r: Map,
                           m: Dynamic,
                           mask: i64|
     -> Res<Dynamic> {
        let (o, d) = ray_parts(&r)?;
        Ok(first(hits(o, d, num(&m)?, mask)))
    });
    method!(e, "RaycastAll", |_: &mut PhysNs,
                              o: Vec3,
                              d: Vec3|
     -> rhai::Array {
        hits(o, d, FAR, -1).into_iter().map(hit_map).collect()
    });
    method!(e, "RaycastAll", |_: &mut PhysNs,
                              o: Vec3,
                              d: Vec3,
                              m: Dynamic|
     -> Res<rhai::Array> {
        Ok(hits(o, d, num(&m)?, -1).into_iter().map(hit_map).collect())
    });
    method!(e, "Linecast", |_: &mut PhysNs, a: Vec3, b: Vec3| first(
        hits(a, b - a, a.distance(b), -1)
    ));
    method!(e, "SphereCast", |_: &mut PhysNs,
                              o: Vec3,
                              r: Dynamic,
                              d: Vec3,
                              m: Dynamic|
     -> Res<Dynamic> {
        let (r, m) = (num(&r)?, num(&m)?);
        Ok(
            ctx(|c| physics::spherecast(&c.scene, o, r, d, m, Look::default()))
                .map_or(Dynamic::UNIT, hit_map),
        )
    });
    method!(e, "OverlapSphere", |_: &mut PhysNs,
                                 p: Vec3,
                                 r: Dynamic|
     -> Res<rhai::Array> {
        let r = num(&r)?;
        Ok(objects(ctx(|c| {
            physics::overlap_sphere(&c.scene, p, r, Look::default())
        })))
    });
    method!(e, "OverlapSphere", |_: &mut PhysNs,
                                 p: Vec3,
                                 r: Dynamic,
                                 mask: i64|
     -> Res<rhai::Array> {
        let r = num(&r)?;
        Ok(objects(ctx(|c| {
            physics::overlap_sphere(
                &c.scene,
                p,
                r,
                Look {
                    mask: mask as u32,
                    ..Default::default()
                },
            )
        })))
    });
    method!(e, "CheckSphere", |_: &mut PhysNs,
                               p: Vec3,
                               r: Dynamic|
     -> Res<bool> {
        let r = num(&r)?;
        Ok(ctx(|c| {
            !physics::overlap_sphere(&c.scene, p, r, Look::default()).is_empty()
        }))
    });
    method!(e, "CheckSphere", |_: &mut PhysNs,
                               p: Vec3,
                               r: Dynamic,
                               mask: i64|
     -> Res<bool> {
        let r = num(&r)?;
        Ok(ctx(|c| {
            !physics::overlap_sphere(
                &c.scene,
                p,
                r,
                Look {
                    mask: mask as u32,
                    ..Default::default()
                },
            )
            .is_empty()
        }))
    });
    method!(e, "OverlapBox", |_: &mut PhysNs, p: Vec3, h: Vec3| objects(
        ctx(|c| { physics::overlap_box(&c.scene, p, h, Quat::IDENTITY, Look::default()) })
    ));
    method!(e, "OverlapBox", |_: &mut PhysNs,
                              p: Vec3,
                              h: Vec3,
                              q: Quat| {
        objects(ctx(|c| {
            physics::overlap_box(&c.scene, p, h, q, Look::default())
        }))
    });
    method!(e, "CheckBox", |_: &mut PhysNs, p: Vec3, h: Vec3| ctx(|c| {
        !physics::overlap_box(&c.scene, p, h, Quat::IDENTITY, Look::default()).is_empty()
    }));
}

fn statics(e: &mut Engine, dbg: Arc<Dbg>) {
    // Input
    fn key(k: &str) -> (bool, bool) {
        let k = key_name(k);
        ctx(|c| c.input.held(&k))
    }
    method!(e, "GetKey", |_: &mut InputNs, k: &str| key(k).0);
    method!(e, "GetKeyDown", |_: &mut InputNs, k: &str| key(k)
        == (true, false));
    method!(e, "GetKeyUp", |_: &mut InputNs, k: &str| key(k)
        == (false, true));
    /// Unity's default buttons. Any of these keys presses it.
    fn named(b: &str) -> Res<(bool, bool)> {
        let keys: &[&str] = match b {
            "Jump" => &["space"],
            "Fire1" => &["mouse0", "ctrl"],
            "Fire2" => &["mouse1", "alt"],
            "Fire3" => &["mouse2", "shift"],
            "Submit" => &["enter", "space"],
            "Cancel" => &["escape"],
            _ => {
                return Err(format!(
                    "There is no button '{b}'. Use Jump, Fire1, Fire2, Fire3, Submit or Cancel."
                )
                .into())
            }
        };
        Ok(ctx(|c| {
            keys.iter()
                .map(|k| c.input.held(k))
                .fold((false, false), |a, b| (a.0 | b.0, a.1 | b.1))
        }))
    }
    method!(e, "GetButton", |_: &mut InputNs, b: &str| named(b)
        .map(|h| h.0));
    method!(e, "GetButtonDown", |_: &mut InputNs, b: &str| named(b)
        .map(|h| h == (true, false)));
    method!(e, "GetButtonUp", |_: &mut InputNs, b: &str| named(b)
        .map(|h| h == (false, true)));
    method!(e, "GetAxis", |_: &mut InputNs, k: &str| ctx(|c| c
        .input
        .axis(k, false)));
    method!(e, "GetAxisRaw", |_: &mut InputNs, k: &str| ctx(|c| c
        .input
        .axis(k, true)));
    fn mouse(b: i64) -> (bool, bool) {
        ctx(|c| c.input.held(&format!("mouse{b}")))
    }
    method!(e, "GetMouseButton", |_: &mut InputNs, b: i64| mouse(b).0);
    method!(e, "GetMouseButtonDown", |_: &mut InputNs, b: i64| mouse(b)
        == (true, false));
    method!(e, "GetMouseButtonUp", |_: &mut InputNs, b: i64| mouse(b)
        == (false, true));
    e.register_get("mousePosition", |_: &mut InputNs| {
        ctx(|c| c.input.mouse_pos.extend(0.0))
    });
    e.register_get("mousePositionDelta", |_: &mut InputNs| {
        ctx(|c| vec3(c.input.mouse_delta.x, -c.input.mouse_delta.y, 0.0))
    });
    e.register_get("mouseScrollDelta", |_: &mut InputNs| {
        ctx(|c| vec3(0.0, c.input.scroll, 0.0))
    });
    e.register_get("anyKey", |_: &mut InputNs| {
        ctx(|c| !c.input.keys.is_empty() || c.input.mouse.contains(&true))
    });
    e.register_get("anyKeyDown", |_: &mut InputNs| {
        ctx(|c| {
            c.input.keys.iter().any(|k| !c.input.prev.contains(k))
                || (0..3).any(|i| c.input.mouse[i] && !c.input.mouse_prev[i])
        })
    });
    e.register_get("inputString", |_: &mut InputNs| {
        ctx(|c| c.input.text.clone())
    });
    // Time
    e.register_get("deltaTime", |_: &mut TimeNs| ctx(|c| c.dt as f64))
        .register_get("time", |_: &mut TimeNs| ctx(|c| c.st.time as f64));
    e.register_get("unscaledDeltaTime", |_: &mut TimeNs| {
        ctx(|c| c.st.unscaled_dt as f64)
    })
    .register_get("unscaledTime", |_: &mut TimeNs| {
        ctx(|c| c.st.unscaled as f64)
    });
    e.register_get("realtimeSinceStartup", |_: &mut TimeNs| {
        ctx(|c| c.st.unscaled as f64)
    })
    .register_get("timeSinceLevelLoad", |_: &mut TimeNs| {
        ctx(|c| (c.st.time - c.st.level_start) as f64)
    });
    e.register_get("fixedDeltaTime", |_: &mut TimeNs| {
        physics::Physics::STEP as f64
    })
    .register_get("frameCount", |_: &mut TimeNs| ctx(|c| c.st.frame as i64));
    e.register_get("timeScale", |_: &mut TimeNs| {
        ctx(|c| c.st.time_scale.unwrap_or(1.0) as f64)
    });
    set!(e, "timeScale", |_: &mut TimeNs, n: Dynamic| -> Res<()> {
        let n = num(&n)?.clamp(0.0, 100.0);
        ctx(|c| c.st.time_scale = Some(n));
        Ok(())
    });
    // Debug
    method!(e, "Log", |n: NativeCallContext,
                       _: &mut DebugNs,
                       v: Dynamic| log(
        Level::Info,
        show(&v),
        here(&n)
    ));
    method!(e, "LogWarning", |n: NativeCallContext,
                              _: &mut DebugNs,
                              v: Dynamic| {
        log(Level::Warn, show(&v), here(&n))
    });
    method!(e, "LogError", |n: NativeCallContext,
                            _: &mut DebugNs,
                            v: Dynamic| log(
        Level::Error,
        show(&v),
        here(&n)
    ));
    method!(e, "Assert", |n: NativeCallContext,
                          _: &mut DebugNs,
                          ok: bool| if !ok {
        log(Level::Error, "Assertion failed".into(), here(&n))
    });
    method!(e, "Assert", |n: NativeCallContext,
                          _: &mut DebugNs,
                          ok: bool,
                          m: Dynamic| if !ok {
        log(
            Level::Error,
            format!("Assertion failed: {}", show(&m)),
            here(&n),
        )
    });
    method!(e, "Watch", |_: &mut DebugNs, name: &str, v: Dynamic| {
        let v = show(&v);
        ctx(|c| {
            let k = format!(
                "{}: {name}",
                c.scene.get(c.cur).map_or("", |o| o.name.as_str())
            );
            match c.st.watches.iter().position(|w| w.0 == k) {
                Some(i) => c.st.watches[i].1 = v,
                None if c.st.watches.len() < 500 => c.st.watches.push((k, v)),
                None => {}
            }
        })
    });
    // With VS Code attached this stops on the spot. Otherwise the game pauses after this frame.
    method!(
        e,
        "Break",
        move |_: &mut DebugNs| if debug::can_stop() && dbg.active() {
            dbg.pause()
        } else {
            ctx(|c| c.st.pause = true)
        }
    );
    draw_fn!(e, "DrawLine", Vec3, |a: Vec3, b: Vec3| -> Res<_> {
        Ok([(a, b)])
    });
    draw_fn!(e, "DrawRay", Vec3, |a: Vec3, d: Vec3| -> Res<_> {
        Ok([(a, a + d)])
    });
    draw_fn!(e, "DrawSphere", Dynamic, |c: Vec3, r: Dynamic| -> Res<_> {
        Ok(sphere_lines(c, num(&r)?))
    });
    draw_fn!(e, "DrawBox", Vec3, |c: Vec3, s: Vec3| -> Res<_> {
        Ok(box_lines(c, s))
    });
}

fn worlds(e: &mut Engine) {
    // Scenes
    fn load(name: String) -> Res<()> {
        let path = if let Some(p) = asset("Scenes", &format!("{name}.scene")) {
            p
        } else {
            need("Scenes", &name)?
        };
        ctx(|c| c.st.load = Some(path));
        Ok(())
    }

    fn nth(i: i64) -> Res<String> {
        ctx(|c| {
            usize::try_from(i)
                .ok()
                .and_then(|i| c.st.about.scenes.get(i).cloned())
        })
        .ok_or_else(|| format!("There is no scene number {i} in Build Settings").into())
    }
    method!(e, "LoadScene", |_: &mut SceneNs, n: &str| load(n.into()));
    method!(e, "LoadScene", |_: &mut SceneNs, i: i64| -> Res<()> {
        load(nth(i)?)
    });
    method!(e, "ReloadScene", |_: &mut SceneNs| -> Res<()> {
        load(ctx(|c| c.st.scene_name.clone()))
    });
    method!(e, "GetActiveScene", |_: &mut SceneNs| ctx(|c| Map::from([
        ("name".into(), c.st.scene_name.clone().into()),
        (
            "buildIndex".into(),
            c.st.about
                .scenes
                .iter()
                .position(|s| file_stem(s) == c.st.scene_name)
                .map_or(-1, |i| i as i64)
                .into()
        ),
    ])));
    e.register_get("sceneCountInBuildSettings", |_: &mut SceneNs| {
        ctx(|c| c.st.about.scenes.len() as i64)
    });
    // Application
    method!(e, "Quit", |_: &mut AppNs| ctx(|c| c.st.quit = true));
    method!(e, "OpenURL", |_: &mut AppNs, u: &str| -> Res<()> {
        if !u.starts_with("https://") && !u.starts_with("http://") {
            return Err("OpenURL only opens http and https addresses".into());
        }
        ctx(|c| c.st.urls.push(u.into()));
        Ok(())
    });
    e.register_get("isEditor", |_: &mut AppNs| ctx(|c| c.st.about.editor))
        .register_get("isPlaying", |_: &mut AppNs| true);
    e.register_get("productName", |_: &mut AppNs| {
        ctx(|c| c.st.about.name.clone())
    })
    .register_get("companyName", |_: &mut AppNs| {
        ctx(|c| c.st.about.company.clone())
    })
    .register_get("version", |_: &mut AppNs| {
        ctx(|c| c.st.about.version.clone())
    });
    e.register_get("platform", |_: &mut AppNs| {
        format!(
            "{}{}",
            if cfg!(windows) { "Windows" } else { "Linux" },
            if ctx(|c| c.st.about.editor) {
                "Editor"
            } else {
                "Player"
            }
        )
    });
    e.register_get("persistentDataPath", |_: &mut AppNs| {
        ctx(|c| c.st.about.folder()).map_or(String::new(), |p| p.to_string_lossy().into_owned())
    });
    // PlayerPrefs
    fn pref(k: &str) -> Option<FieldValue> {
        ctx(|c| c.st.prefs().get(k).cloned())
    }

    fn store(k: &str, v: FieldValue) {
        ctx(|c| {
            c.st.prefs_changed = true;
            c.st.prefs().insert(k.into(), v);
        })
    }

    fn int(k: &str, d: i64) -> i64 {
        match pref(k) {
            Some(FieldValue::Int(i)) => i,
            Some(FieldValue::Float(f)) => f as i64,
            _ => d,
        }
    }

    fn float(k: &str, d: f64) -> f64 {
        match pref(k) {
            Some(FieldValue::Int(i)) => i as f64,
            Some(FieldValue::Float(f)) => f,
            _ => d,
        }
    }

    fn string(k: &str, d: &str) -> String {
        match pref(k) {
            Some(FieldValue::Str(s)) => s,
            _ => d.into(),
        }
    }
    method!(e, "SetInt", |_: &mut PrefsNs, k: &str, v: i64| store(
        k,
        FieldValue::Int(v)
    ));
    method!(e, "SetFloat", |_: &mut PrefsNs,
                            k: &str,
                            v: Dynamic|
     -> Res<()> {
        store(k, FieldValue::Float(num64(&v)?));
        Ok(())
    });
    method!(e, "SetString", |_: &mut PrefsNs, k: &str, v: &str| store(
        k,
        FieldValue::Str(v.into())
    ));
    method!(e, "GetInt", |_: &mut PrefsNs, k: &str| int(k, 0));
    method!(e, "GetInt", |_: &mut PrefsNs, k: &str, d: i64| int(k, d));
    method!(e, "GetFloat", |_: &mut PrefsNs, k: &str| float(k, 0.0));
    method!(e, "GetFloat", |_: &mut PrefsNs,
                            k: &str,
                            d: Dynamic|
     -> Res<f64> { Ok(float(k, num64(&d)?)) });
    method!(e, "GetString", |_: &mut PrefsNs, k: &str| string(k, ""));
    method!(e, "GetString", |_: &mut PrefsNs, k: &str, d: &str| string(
        k, d
    ));
    method!(e, "HasKey", |_: &mut PrefsNs, k: &str| pref(k).is_some());
    method!(e, "DeleteKey", |_: &mut PrefsNs, k: &str| ctx(|c| {
        c.st.prefs_changed = true;
        c.st.prefs().remove(k);
    }));
    method!(e, "DeleteAll", |_: &mut PrefsNs| ctx(|c| {
        c.st.prefs_changed = true;
        c.st.prefs().clear()
    }));
    method!(e, "Save", |_: &mut PrefsNs| -> Res<()> {
        Ok(ctx(|c| c.st.save_prefs())?)
    });
    // Screen and cursor
    e.register_get("width", |_: &mut ScreenNs| ctx(|c| c.input.screen.x as f64))
        .register_get("height", |_: &mut ScreenNs| {
            ctx(|c| c.input.screen.y as f64)
        });
    set!(e, "fullScreen", |_: &mut ScreenNs, on: bool| ctx(|c| c
        .st
        .fullscreen =
        Some(on)));
    e.register_get("visible", |_: &mut CursorNs| ctx(|c| !c.st.hidden));
    set!(e, "visible", |_: &mut CursorNs, on: bool| ctx(|c| c
        .st
        .hidden =
        !on));
    e.register_get("lockState", |_: &mut CursorNs| {
        ctx(|c| if c.st.locked { "Locked" } else { "None" })
    });
    set!(e, "lockState", |_: &mut CursorNs, s: &str| ctx(|c| c
        .st
        .locked =
        s == "Locked"));
    // Sky and fog
    macro_rules! env {
        ($($n:literal $f:ident),*) => {
            $(
                e.register_get($n, |_: &mut EnvNs| ctx(|c| Vec3::from(c.scene.env.$f)));
                set!(e, $n, |_: &mut EnvNs, v: Vec3| ctx(|c| c.scene.env.$f = v.into()));
            )*
        };
    }
    env!("skyColor" sky, "horizonColor" horizon, "groundColor" ground, "fogColor" fog_color);
    e.register_get("ambientIntensity", |_: &mut EnvNs| {
        ctx(|c| c.scene.env.ambient as f64)
    })
    .register_get("fogDensity", |_: &mut EnvNs| {
        ctx(|c| c.scene.env.fog_density as f64)
    })
    .register_get("fog", |_: &mut EnvNs| ctx(|c| c.scene.env.fog));
    set!(e, "ambientIntensity", |_: &mut EnvNs,
                                 n: Dynamic|
     -> Res<()> {
        let n = num(&n)?;
        ctx(|c| c.scene.env.ambient = n);
        Ok(())
    });
    set!(e, "fogDensity", |_: &mut EnvNs, n: Dynamic| -> Res<()> {
        let n = num(&n)?;
        ctx(|c| c.scene.env.fog_density = n);
        Ok(())
    });
    set!(e, "fog", |_: &mut EnvNs, on: bool| ctx(|c| c
        .scene
        .env
        .fog = on));
}

fn guis(e: &mut Engine) {
    method!(e, "Label", |_: &mut GuiNs, r: Vec4, t: Dynamic| {
        let t = show(&t);
        gui(|c| {
            let a = c.st.style.align;
            text(c, r, t, a)
        })
    });
    method!(e, "Box", |_: &mut GuiNs, r: Vec4, t: Dynamic| {
        let t = show(&t);
        gui(|c| {
            fill(c, r, 0.0);
            let top = vec4(r.x, r.y + 4.0, r.z, c.st.style.size * 1.4);
            text(c, top, t, 'c')
        })
    });
    method!(e, "Button", |_: &mut GuiNs, r: Vec4, t: Dynamic| {
        let t = show(&t);
        gui(|c| button(c, r, t))
    });
    method!(e, "Toggle", |_: &mut GuiNs,
                          r: Vec4,
                          on: bool,
                          t: Dynamic| {
        let t = show(&t);
        gui(|c| {
            let side = r.w.min(22.0);
            let hit = button(
                c,
                vec4(r.x, r.y, side, side),
                if on { "x".into() } else { String::new() },
            );
            text(
                c,
                vec4(r.x + side + 8.0, r.y, r.z - side - 8.0, side),
                t,
                'l',
            );
            on != hit
        })
    });
    method!(e, "HorizontalSlider", |_: &mut GuiNs,
                                    r: Vec4,
                                    v: Dynamic,
                                    lo: Dynamic,
                                    hi: Dynamic|
     -> Res<f64> {
        let (v, lo, hi) = (num64(&v)?, num64(&lo)?, num64(&hi)?);
        gui(|c| slider(c, r, v, lo, hi))
    });
    method!(e, "TextField", |_: &mut GuiNs, r: Vec4, t: &str| gui(|c| {
        text_field(c, r, t.into())
    }));
    method!(e, "DrawTexture", |_: &mut GuiNs,
                               r: Vec4,
                               n: &str|
     -> Res<()> {
        let p = need("Textures", n)?;
        gui(|c| {
            let col = c.st.style.color;
            put(c, Draw::Image(r, p, col, 1.0))
        })
    });
    method!(e, "DrawRect", |_: &mut GuiNs, r: Vec4, col: Vec3| gui(
        |c| put(c, Draw::Fill(r, col, 1.0))
    ));
    method!(e, "DrawRect", |_: &mut GuiNs,
                            r: Vec4,
                            col: Vec3,
                            a: Dynamic|
     -> Res<()> {
        let a = num(&a)?;
        gui(|c| put(c, Draw::Fill(r, col, a)))
    });
    e.register_get("color", |_: &mut GuiNs| ctx(|c| c.st.style.color))
        .register_get("backgroundColor", |_: &mut GuiNs| ctx(|c| c.st.style.back));
    e.register_get("fontSize", |_: &mut GuiNs| ctx(|c| c.st.style.size as f64))
        .register_get("backgroundAlpha", |_: &mut GuiNs| {
            ctx(|c| c.st.style.alpha as f64)
        });
    set!(e, "color", |_: &mut GuiNs, v: Vec3| ctx(|c| c
        .st
        .style
        .color = v));
    set!(e, "backgroundColor", |_: &mut GuiNs, v: Vec3| ctx(|c| c
        .st
        .style
        .back =
        v));
    set!(e, "backgroundAlpha", |_: &mut GuiNs,
                                n: Dynamic|
     -> Res<()> {
        let n = num(&n)?;
        ctx(|c| c.st.style.alpha = n);
        Ok(())
    });
    set!(e, "fontSize", |_: &mut GuiNs, n: Dynamic| -> Res<()> {
        let n = num(&n)?.clamp(4.0, 200.0);
        ctx(|c| c.st.style.size = n);
        Ok(())
    });
    e.register_get("alignment", |_: &mut GuiNs| {
        ctx(|c| match c.st.style.align {
            'c' => "Center",
            'r' => "Right",
            _ => "Left",
        })
    });
    set!(e, "alignment", |_: &mut GuiNs, a: &str| ctx(|c| c
        .st
        .style
        .align = match a {
        "Center" => 'c',
        "Right" => 'r',
        _ => 'l',
    }));
}
