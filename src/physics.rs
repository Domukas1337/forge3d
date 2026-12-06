//! Connects the scene to the Rapier physics engine. Only runs in Play mode.

use crate::{mesh::Mesh, scene::*};
use glam::*;
use rapier3d::prelude as rp;
use rp::{nalgebra as na, RigidBodyHandle};
use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, OnceLock},
};

fn to_na(v: Vec3) -> na::Vector3<f32> {
    na::Vector3::new(v.x, v.y, v.z)
}

fn from_na(v: &na::Vector3<f32>) -> Vec3 {
    vec3(v.x, v.y, v.z)
}

fn iso(p: Vec3, q: Quat) -> na::Isometry3<f32> {
    na::Isometry3::from_parts(
        to_na(p).into(),
        na::UnitQuaternion::from_quaternion(na::Quaternion::new(q.w, q.x, q.y, q.z)),
    )
}

/// Settings that force a rebuild of the body when changed.
#[derive(PartialEq, Clone)]
struct Spec {
    collider: Option<Collider>,
    body: Option<Rigidbody>,
    character: Option<CharacterController>,
    mesh: Option<MeshKind>,
    scale: Vec3,
    groups: (u32, u32),
}

/// An object's body in the physics engine, and how it was when last copied.
struct Entry {
    body: RigidBodyHandle,
    spec: Spec,
    pos: Vec3,
    rot: Quat,
}

/// Whether a touch started, went on or ended.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Enter,
    Stay,
    Exit,
}

/// Two objects that started, kept or stopped touching.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Touch {
    pub a: Id,
    pub b: Id,
    pub trigger: bool,
    pub phase: Phase,
}

/// The collision shape of a collider at this scale. Shapes made from meshes are kept, since they
/// are slow to make.
fn shape(
    c: &Collider,
    scale: Vec3,
    mesh: Option<&MeshKind>,
    dynamic: bool,
) -> Option<rp::SharedShape> {
    let s = scale.abs().max(Vec3::splat(1e-4));
    Some(match c.shape {
        ColliderShape::Box { size } => {
            let h = (size.abs() * s * 0.5).max(Vec3::splat(1e-4));
            rp::SharedShape::cuboid(h.x, h.y, h.z)
        }
        ColliderShape::Sphere { radius } => {
            rp::SharedShape::ball((radius * s.max_element()).max(1e-4))
        }
        ColliderShape::Capsule { radius, height } => {
            let r = (radius * s.x.max(s.z)).max(1e-4);
            rp::SharedShape::capsule_y((height * s.y * 0.5 - r).max(1e-4), r)
        }
        ColliderShape::Mesh { convex } => {
            type Key = (MeshKind, [u32; 3], bool);
            static MADE: OnceLock<Mutex<HashMap<Key, Option<rp::SharedShape>>>> = OnceLock::new();
            // Only solid shapes can move by themselves.
            let key = (
                mesh?.clone(),
                scale.to_array().map(f32::to_bits),
                convex || dynamic,
            );
            let mut made = MADE
                .get_or_init(Default::default)
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(m) = made.get(&key) {
                return m.clone();
            }
            let m = Mesh::build(mesh?).ok().and_then(|m| {
                let pts: Vec<_> = m
                    .verts
                    .iter()
                    .map(|v| na::Point3::from(to_na(Vec3::from(v.pos) * scale)))
                    .collect();
                if key.2 {
                    return rp::SharedShape::convex_hull(&pts);
                }
                Some(rp::SharedShape::trimesh(
                    pts,
                    m.indices.as_chunks::<3>().0.to_vec(),
                ))
            });
            if made.len() > 500 {
                made.clear()
            }
            made.insert(key, m.clone());
            return m;
        }
    })
}

fn capsule(c: &CharacterController, scale: Vec3) -> rp::SharedShape {
    let s = scale.abs().max(Vec3::splat(1e-4));
    let r = (c.radius * s.x.max(s.z)).max(1e-3);
    rp::SharedShape::capsule_y((c.height * s.y * 0.5 - r).max(1e-3), r)
}

// ---- Questions scripts can ask about the world ----

/// Where a ray met a collider.
pub struct Hit {
    pub id: Id,
    pub point: Vec3,
    pub normal: Vec3,
    pub distance: f32,
}

/// Which colliders to look at: layers as bits, and whether triggers count.
#[derive(Clone, Copy)]
pub struct Look {
    pub mask: u32,
    pub triggers: bool,
    pub skip: Option<Id>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            mask: u32::MAX,
            triggers: true,
            skip: None,
        }
    }
}

fn solids(scene: &Scene, look: Look, mut f: impl FnMut(Id, &na::Isometry3<f32>, &dyn rp::Shape)) {
    for (&id, o) in &scene.objects {
        if look.skip == Some(id) || look.mask & (1 << (o.layer & 31)) == 0 {
            continue;
        }
        if o.collider().is_none() && o.character().is_none() || !scene.is_active(id) {
            continue;
        }
        let (scale, _, pos) = scene.world_matrix(id).to_scale_rotation_translation();
        let rot = scene.world_rotation(id);
        if let Some(c) = o.collider().filter(|c| look.triggers || !c.is_trigger) {
            if let Some(sh) = shape(
                c,
                scale,
                o.renderer().map(|r| &r.mesh),
                o.rigidbody().is_some_and(|r| !r.is_kinematic),
            ) {
                f(id, &iso(pos + rot * (c.center * scale), rot), &*sh)
            }
        }
        if let Some(c) = o.character() {
            f(
                id,
                &iso(pos + c.center * scale, Quat::IDENTITY),
                &*capsule(c, scale),
            )
        }
    }
}

/// Every collider a ray hits, nearest first.
pub fn raycast(scene: &Scene, o: Vec3, d: Vec3, max: f32, look: Look) -> Vec<Hit> {
    let Some(d) = d.try_normalize() else {
        return vec![];
    };
    let ray = rp::Ray::new(to_na(o).into(), to_na(d));
    let mut out = vec![];
    solids(scene, look, |id, at, sh| {
        if let Some(h) = sh.cast_ray_and_get_normal(at, &ray, max.min(1e6), true) {
            // A ray that starts inside something doesn't hit it, like in Unity.
            if h.time_of_impact > 0.0 {
                out.push(Hit {
                    id,
                    point: o + d * h.time_of_impact,
                    normal: from_na(&h.normal),
                    distance: h.time_of_impact,
                })
            }
        }
    });
    out.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    out
}

fn sweep(
    scene: &Scene,
    sh: &dyn rp::Shape,
    at: Vec3,
    d: Vec3,
    max: f32,
    look: Look,
) -> Option<Hit> {
    let dir = d.try_normalize()?;
    let opts = rapier3d::parry::query::ShapeCastOptions {
        max_time_of_impact: max.min(1e6),
        stop_at_penetration: false,
        compute_impact_geometry_on_penetration: true,
        ..Default::default()
    };
    let mut best: Option<Hit> = None;
    solids(scene, look, |id, there, other| {
        let cast = rapier3d::parry::query::cast_shapes(
            &iso(at, Quat::IDENTITY),
            &to_na(dir),
            sh,
            there,
            &na::Vector3::zeros(),
            other,
            opts,
        );
        let Ok(Some(h)) = cast else { return };
        let normal = from_na(&(there.rotation * h.normal2.into_inner()));
        if best.as_ref().is_none_or(|b| h.time_of_impact < b.distance) {
            best = Some(Hit {
                id,
                point: from_na(&(there * h.witness2).coords),
                normal,
                distance: h.time_of_impact,
            });
        }
    });
    best
}

pub fn spherecast(scene: &Scene, o: Vec3, r: f32, d: Vec3, max: f32, look: Look) -> Option<Hit> {
    sweep(scene, &*rp::SharedShape::ball(r.max(1e-4)), o, d, max, look)
}

fn overlap(scene: &Scene, sh: &dyn rp::Shape, at: na::Isometry3<f32>, look: Look) -> Vec<Id> {
    let mut v = vec![];
    solids(scene, look, |id, there, other| {
        if v.last() != Some(&id)
            && rapier3d::parry::query::intersection_test(&at, sh, there, other).unwrap_or(false)
        {
            v.push(id)
        }
    });
    v
}

pub fn overlap_sphere(scene: &Scene, c: Vec3, r: f32, look: Look) -> Vec<Id> {
    overlap(
        scene,
        &*rp::SharedShape::ball(r.max(1e-4)),
        iso(c, Quat::IDENTITY),
        look,
    )
}

pub fn overlap_box(scene: &Scene, c: Vec3, half: Vec3, rot: Quat, look: Look) -> Vec<Id> {
    let h = half.abs().max(Vec3::splat(1e-4));
    overlap(
        scene,
        &*rp::SharedShape::cuboid(h.x, h.y, h.z),
        iso(c, rot),
        look,
    )
}

/// The box around a collider, as its centre and size.
pub fn bounds(scene: &Scene, id: Id) -> Option<(Vec3, Vec3)> {
    let mut b = None;
    solids(scene, Look::default(), |i, at, sh| {
        if i == id && b.is_none() {
            let a = sh.compute_aabb(at);
            b = Some((from_na(&a.center().coords), from_na(&a.extents())))
        }
    });
    b
}

/// Walk a character: slide along walls, climb small steps and gentle slopes. Returns whether it
/// stands on something.
pub fn walk(scene: &mut Scene, id: Id, motion: Vec3) -> Option<bool> {
    const SKIN: f32 = 0.01;
    let o = scene.get(id)?;
    let c = o.character()?.clone();
    let (scale, _, start) = scene.world_matrix(id).to_scale_rotation_translation();
    let sh = capsule(&c, scale);
    // Ignored layers count for characters too.
    let look = Look {
        mask: !scene.ignore[(o.layer & 31) as usize],
        triggers: false,
        skip: Some(id),
    };
    let steep = c.slope_limit.clamp(0.0, 90.0).to_radians().cos();
    let mut p = start + c.center * scale;
    let cast = |p: Vec3, d: Vec3| sweep(scene, &*sh, p, d, d.length() + SKIN, look);
    let slide = |p: &mut Vec3, mut left: Vec3, level: bool| -> bool {
        let mut blocked = false;
        for _ in 0..5 {
            let len = left.length();
            if len < 1e-5 {
                break;
            }
            let Some(h) = cast(*p, left) else {
                *p += left;
                break;
            };
            let d = left / len;
            let go = (h.distance - SKIN).clamp(0.0, len);
            *p += d * go;
            left -= d * go;
            let mut n = h.normal;
            if n.dot(left) >= 0.0 {
                if go < 1e-6 {
                    *p += n * SKIN
                }
                continue;
            }

            // Too steep to walk up: treat it as a wall.
            if level && n.y < steep {
                if n.y > 0.0 {
                    n.y = 0.0;
                    n = n.normalize_or_zero()
                }
                blocked = true
            }
            left -= n * n.dot(left);
        }
        blocked
    };
    let (flat, up) = (vec3(motion.x, 0.0, motion.z), motion.y);
    if up > 0.0 {
        slide(&mut p, Vec3::Y * up, false);
    }
    let from = p;
    if slide(&mut p, flat, true) && c.step_offset > 0.0 && c.grounded {
        // Try again from a little higher up.
        let mut q = from;
        slide(&mut q, Vec3::Y * c.step_offset, false);
        let rise = q.y - from.y;
        slide(&mut q, flat, true);
        if let Some(h) = cast(q, Vec3::NEG_Y * rise) {
            q.y -= (h.distance - SKIN).clamp(0.0, rise);
            if h.normal.y >= steep && (q - from).dot(flat) > (p - from).dot(flat) + 1e-4 {
                p = q
            }
        }
    }
    if up <= 0.0 {
        // Stay on the ground when walking down slopes, and don't slide on gentle ones.
        let down = -up
            + if c.grounded {
                flat.length().min(c.step_offset)
            } else {
                0.0
            };
        match if down > 0.0 {
            cast(p, Vec3::NEG_Y * down)
        } else {
            None
        } {
            Some(h) if h.normal.y >= steep => p.y -= (h.distance - SKIN).clamp(-SKIN, down),
            _ => {
                slide(&mut p, Vec3::Y * up, false);
            }
        }
    }
    let grounded = up <= 0.0 && cast(p, Vec3::NEG_Y * 0.04).is_some_and(|h| h.normal.y >= steep);
    let end = p - c.center * scale;
    scene.set_world_position(id, end);
    let ch = scene.get_mut(id)?.character_mut()?;
    ch.grounded = grounded;
    ch.velocity = end - start;
    Some(grounded)
}

/// The physics engine, and which body belongs to which object.
pub struct Physics {
    pipeline: rp::PhysicsPipeline,
    params: rp::IntegrationParameters,
    islands: rp::IslandManager,
    broad: rp::DefaultBroadPhase,
    narrow: rp::NarrowPhase,
    bodies: rp::RigidBodySet,
    colliders: rp::ColliderSet,
    joints: rp::ImpulseJointSet,
    mjoints: rp::MultibodyJointSet,
    ccd: rp::CCDSolver,
    map: HashMap<Id, Entry>,
    touching: HashMap<(Id, Id), bool>,
}

impl Physics {
    pub const STEP: f32 = 0.02;
    pub fn new() -> Self {
        Self {
            pipeline: rp::PhysicsPipeline::new(),
            params: rp::IntegrationParameters {
                dt: Self::STEP,
                ..Default::default()
            },
            islands: rp::IslandManager::new(),
            broad: rp::DefaultBroadPhase::new(),
            narrow: rp::NarrowPhase::new(),
            bodies: rp::RigidBodySet::new(),
            colliders: rp::ColliderSet::new(),
            joints: rp::ImpulseJointSet::new(),
            mjoints: rp::MultibodyJointSet::new(),
            ccd: rp::CCDSolver::new(),
            map: HashMap::new(),
            touching: HashMap::new(),
        }
    }

    fn remove(&mut self, id: Id) {
        if let Some(e) = self.map.remove(&id) {
            self.bodies.remove(
                e.body,
                &mut self.islands,
                &mut self.colliders,
                &mut self.joints,
                &mut self.mjoints,
                true,
            );
        }
    }

    fn insert(&mut self, id: Id, spec: Spec, pos: Vec3, rot: Quat) {
        let b = match &spec.body {
            None if spec.character.is_some() => rp::RigidBodyBuilder::kinematic_position_based(),
            None => rp::RigidBodyBuilder::fixed(),
            Some(r) if r.is_kinematic => rp::RigidBodyBuilder::kinematic_position_based(),
            Some(r) => {
                let b = rp::RigidBodyBuilder::dynamic()
                    .linear_damping(r.drag)
                    .angular_damping(r.angular_drag)
                    .gravity_scale(if r.use_gravity { 1.0 } else { 0.0 })
                    .ccd_enabled(true);
                let b = if r.freeze_rotation {
                    b.lock_rotations()
                } else {
                    b
                };
                let f = r.freeze_position;
                b.enabled_translations(!f[0], !f[1], !f[2])
            }
        };
        let body = self
            .bodies
            .insert(b.position(iso(pos, rot)).user_data(id as u128));
        let mass = spec.body.as_ref().map_or(1.0, |r| r.mass.max(1e-4));
        let moves = spec.body.as_ref().is_some_and(|r| !r.is_kinematic);
        // Let triggers notice every kind of body that moves.
        let pairs = rp::ActiveCollisionTypes::default()
            | rp::ActiveCollisionTypes::KINEMATIC_FIXED
            | rp::ActiveCollisionTypes::KINEMATIC_KINEMATIC;
        let groups = rp::InteractionGroups::new(spec.groups.0.into(), spec.groups.1.into());
        let built = spec
            .collider
            .as_ref()
            .and_then(|c| Some((c, shape(c, spec.scale, spec.mesh.as_ref(), moves)?)));
        if let Some((c, sh)) = &built {
            let cb = rp::ColliderBuilder::new(sh.clone())
                .translation(to_na(c.center * spec.scale))
                .friction(c.friction)
                .restitution(c.bounciness)
                .restitution_combine_rule(rp::CoefficientCombineRule::Max)
                .sensor(c.is_trigger)
                .mass(mass)
                .user_data(id as u128)
                .active_collision_types(pairs)
                .collision_groups(groups);
            self.colliders
                .insert_with_parent(cb, body, &mut self.bodies);
        }
        if let Some(c) = &spec.character {
            let cb = rp::ColliderBuilder::new(capsule(c, spec.scale))
                .translation(to_na(c.center * spec.scale))
                .user_data(id as u128)
                .active_collision_types(pairs)
                .collision_groups(groups);
            self.colliders
                .insert_with_parent(cb, body, &mut self.bodies);
        }
        if built.is_none() {
            let i = na::Vector3::repeat(mass / 6.0);
            self.bodies[body].set_additional_mass_properties(
                rp::MassProperties::new(na::Point3::origin(), mass, i),
                true,
            );
        }
        self.map.insert(
            id,
            Entry {
                body,
                spec,
                pos,
                rot,
            },
        );
    }

    /// Advance one fixed step. Returns who is touching whom.
    pub fn step(&mut self, scene: &mut Scene) -> Vec<Touch> {
        let mut seen = HashSet::new();
        for (&id, o) in &scene.objects {
            if (o.collider().is_none() && o.rigidbody().is_none() && o.character().is_none())
                || !scene.is_active(id)
            {
                continue;
            }
            seen.insert(id);
            let (scale, _, pos) = scene.world_matrix(id).to_scale_rotation_translation();
            // Characters always stand upright.
            let rot =
                if o.character().is_some() && o.rigidbody().is_none() && o.collider().is_none() {
                    Quat::IDENTITY
                } else {
                    scene.world_rotation(id)
                };
            let layer = (o.layer & 31) as usize;
            let live = o.rigidbody().cloned();
            let spec = Spec {
                collider: o.collider().cloned(),
                body: live.clone().map(|mut r| {
                    (
                        r.velocity,
                        r.angular_velocity,
                        r.pending_force,
                        r.pending_impulse,
                    ) = Default::default();
                    (r.pending_torque, r.pending_spin) = Default::default();
                    r
                }),
                character: o.character().cloned().map(|c| CharacterController {
                    grounded: false,
                    velocity: Vec3::ZERO,
                    ..c
                }),
                mesh: o
                    .renderer()
                    .filter(|_| {
                        matches!(
                            o.collider(),
                            Some(Collider {
                                shape: ColliderShape::Mesh { .. },
                                ..
                            })
                        )
                    })
                    .map(|r| r.mesh.clone()),
                scale,
                groups: (1 << layer, !scene.ignore[layer]),
            };
            let same = self.map.get(&id).is_some_and(|e| {
                e.spec.collider == spec.collider
                    && e.spec.body == spec.body
                    && e.spec.character == spec.character
                    && e.spec.mesh == spec.mesh
                    && e.spec.groups == spec.groups
                    && e.spec.scale.abs_diff_eq(spec.scale, 1e-3)
            });
            if !same {
                self.remove(id);
                self.insert(id, spec, pos, rot);
            }
            let e = self.map.get_mut(&id).unwrap();
            let b = &mut self.bodies[e.body];
            // Moved by a script or the Inspector since the last step?
            if !pos.abs_diff_eq(e.pos, 1e-5) || rot.dot(e.rot).abs() < 0.999_999 {
                if b.is_kinematic() {
                    b.set_next_kinematic_position(iso(pos, rot))
                } else {
                    b.set_position(iso(pos, rot), true)
                }
                (e.pos, e.rot) = (pos, rot);
            }
            if let (Some(r), true) = (live, b.is_dynamic()) {
                b.reset_forces(false);
                b.reset_torques(false);
                if r.velocity != from_na(b.linvel()) {
                    b.set_linvel(to_na(r.velocity), true)
                }
                if r.angular_velocity != from_na(b.angvel()) {
                    b.set_angvel(to_na(r.angular_velocity), true)
                }
                if r.pending_force != Vec3::ZERO {
                    b.add_force(to_na(r.pending_force), true)
                }
                if r.pending_impulse != Vec3::ZERO {
                    b.apply_impulse(to_na(r.pending_impulse), true)
                }
                if r.pending_torque != Vec3::ZERO {
                    b.add_torque(to_na(r.pending_torque), true)
                }
                if r.pending_spin != Vec3::ZERO {
                    b.apply_torque_impulse(to_na(r.pending_spin), true)
                }
            }
        }
        for id in self
            .map
            .keys()
            .filter(|k| !seen.contains(k))
            .copied()
            .collect::<Vec<_>>()
        {
            self.remove(id)
        }

        self.pipeline.step(
            &to_na(scene.gravity),
            &self.params,
            &mut self.islands,
            &mut self.broad,
            &mut self.narrow,
            &mut self.bodies,
            &mut self.colliders,
            &mut self.joints,
            &mut self.mjoints,
            &mut self.ccd,
            None,
            &(),
            &(),
        );

        for (&id, e) in &mut self.map {
            let b = &self.bodies[e.body];
            if !b.is_dynamic() {
                continue;
            }
            let (p, q) = (from_na(b.translation()), b.rotation());
            let q = quat(q.i, q.j, q.k, q.w);
            if !p.is_finite() {
                continue;
            }
            if p != e.pos {
                scene.set_world_position(id, p)
            }
            if q != e.rot {
                scene.set_world_rotation(id, q)
            }
            (e.pos, e.rot) = (p, q);
            if let Some(r) = scene.get_mut(id).and_then(|o| o.rigidbody_mut()) {
                r.velocity = from_na(b.linvel());
                r.angular_velocity = from_na(b.angvel());
                r.pending_force = Vec3::ZERO;
                r.pending_impulse = Vec3::ZERO;
                r.pending_torque = Vec3::ZERO;
                r.pending_spin = Vec3::ZERO;
            }
        }

        // Parents may have carried children along: remember where they really ended up.
        for (&id, e) in &mut self.map {
            if self.bodies[e.body].is_dynamic() {
                e.pos = scene.world_position(id);
                e.rot = scene.world_rotation(id)
            }
        }

        let owner = |h: rp::ColliderHandle| self.colliders.get(h).map(|c| c.user_data as Id);
        let hits = self
            .narrow
            .contact_pairs()
            .filter(|p| p.has_any_active_contact)
            .map(|p| (p.collider1, p.collider2, false))
            .chain(
                self.narrow
                    .intersection_pairs()
                    .filter(|p| p.2)
                    .map(|p| (p.0, p.1, true)),
            );
        let now: HashMap<(Id, Id), bool> = hits
            .filter_map(|(a, b, t)| {
                let (a, b) = (owner(a)?, owner(b)?);
                Some(((a.min(b), a.max(b)), t))
            })
            .filter(|p| p.0 .0 != p.0 .1)
            .collect();
        let mut out: Vec<Touch> = now
            .iter()
            .map(|(&(a, b), &trigger)| Touch {
                a,
                b,
                trigger,
                phase: if self.touching.contains_key(&(a, b)) {
                    Phase::Stay
                } else {
                    Phase::Enter
                },
            })
            .collect();
        out.extend(
            self.touching
                .iter()
                .filter(|(k, _)| !now.contains_key(k))
                .map(|(&(a, b), &trigger)| Touch {
                    a,
                    b,
                    trigger,
                    phase: Phase::Exit,
                }),
        );
        // The same order every time, whatever order the tables are in.
        out.sort_by_key(|t| (t.a, t.b));
        self.touching = now;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ball_falls_and_lands_on_plane() {
        let mut s = Scene::default();
        s.create_primitive(MeshKind::Plane);
        let b = s.create_primitive(MeshKind::Sphere);
        let o = s.get_mut(b).unwrap();
        o.transform.position.y = 3.0;
        o.add(Kind::rigidbody());
        let mut p = Physics::new();
        let mut hits = 0;
        for _ in 0..200 {
            hits += p.step(&mut s).len()
        }
        let y = s.world_position(b).y;
        assert!((y - 0.51).abs() < 0.05, "y = {y}");
        assert!(hits >= 1);
        s.get_mut(b)
            .unwrap()
            .rigidbody_mut()
            .unwrap()
            .pending_impulse = Vec3::Y * 5.0;
        for _ in 0..10 {
            p.step(&mut s);
        }
        assert!(s.world_position(b).y > 0.9);
    }

    #[test]
    fn rays_layers_and_triggers() {
        let mut s = Scene::default();
        let floor = s.create_primitive(MeshKind::Plane);
        let h = raycast(&s, vec3(0.0, 5.0, 0.0), -Vec3::Y, 100.0, Look::default());
        assert!(
            h.len() == 1
                && h[0].id == floor
                && (h[0].distance - 4.99).abs() < 1e-3
                && h[0].normal.y > 0.99
        );
        s.get_mut(floor).unwrap().layer = 3;
        assert!(raycast(
            &s,
            vec3(0.0, 5.0, 0.0),
            -Vec3::Y,
            100.0,
            Look {
                mask: !(1 << 3),
                ..Default::default()
            }
        )
        .is_empty());
        assert!(spherecast(
            &s,
            vec3(0.0, 5.0, 0.0),
            1.0,
            -Vec3::Y,
            100.0,
            Look::default()
        )
        .is_some_and(|h| (h.distance - 3.99).abs() < 0.01));
        assert_eq!(
            overlap_sphere(&s, Vec3::ZERO, 1.0, Look::default()),
            [floor]
        );
        assert!(overlap_box(
            &s,
            Vec3::Y * 5.0,
            Vec3::ONE,
            Quat::IDENTITY,
            Look::default()
        )
        .is_empty());
        // A ball falls through a trigger and a layer it ignores.
        s.get_mut(floor).unwrap().collider_mut().unwrap().is_trigger = true;
        let b = s.create_primitive(MeshKind::Sphere);
        s.get_mut(b).unwrap().transform.position.y = 2.0;
        s.get_mut(b).unwrap().add(Kind::rigidbody());
        let mut p = Physics::new();
        let all: Vec<Touch> = (0..100).flat_map(|_| p.step(&mut s)).collect();
        assert_eq!(
            all.first().map(|t| (t.phase, t.trigger)),
            Some((Phase::Enter, true))
        );
        assert_eq!(all.last().map(|t| t.phase), Some(Phase::Exit));
        assert!(all.iter().any(|t| t.phase == Phase::Stay));
        s.get_mut(floor).unwrap().collider_mut().unwrap().is_trigger = false;
        s.set_world_position(b, Vec3::Y * 2.0);
        s.ignore[0] = 1 << 3;
        s.ignore[3] = 1;
        for _ in 0..100 {
            p.step(&mut s);
        }
        assert!(s.world_position(b).y < -1.0);
    }

    #[test]
    fn mesh_colliders_hold_things_up() {
        let mut s = Scene::default();
        let f = s.create(
            "Floor",
            vec![
                Kind::mesh(MeshKind::Plane),
                Kind::collider(ColliderShape::Mesh { convex: false }),
            ],
        );
        let b = s.create(
            "Ball",
            vec![
                Kind::mesh(MeshKind::Cube),
                Kind::collider(ColliderShape::Mesh { convex: false }),
                Kind::rigidbody(),
            ],
        );
        s.get_mut(b).unwrap().transform.position.y = 2.0;
        let mut p = Physics::new();
        for _ in 0..150 {
            p.step(&mut s);
        }
        assert!(
            (s.world_position(b).y - 0.5).abs() < 0.1,
            "{}",
            s.world_position(b)
        );
        assert!(bounds(&s, f).is_some_and(|b| (b.1.x - 10.0).abs() < 0.01));
    }

    #[test]
    fn characters_walk_climb_and_stop_at_walls() {
        let mut s = Scene::default();
        s.create_primitive(MeshKind::Plane);
        let c = s.create("Hero", vec![Kind::character()]);
        s.get_mut(c).unwrap().transform.position.y = 3.0;
        let put = |s: &mut Scene, at: Vec3, size: Vec3| {
            let i = s.create_primitive(MeshKind::Cube);
            let t = &mut s.get_mut(i).unwrap().transform;
            (t.position, t.scale) = (at, size)
        };
        for _ in 0..100 {
            walk(&mut s, c, vec3(0.0, -0.05, 0.0));
        }
        assert!(
            (s.world_position(c).y - 1.02).abs() < 0.03,
            "{}",
            s.world_position(c)
        );
        assert!(s.get(c).unwrap().character().unwrap().grounded);
        put(&mut s, vec3(0.0, 0.1, 2.0), vec3(4.0, 0.2, 1.0)); // a step
        put(&mut s, vec3(0.0, 1.0, 4.0), vec3(20.0, 4.0, 0.5)); // a wall
        for _ in 0..100 {
            walk(&mut s, c, vec3(0.0, -0.05, 0.05));
        }
        let p = s.world_position(c);
        assert!((p.z - 3.24).abs() < 0.05, "{p}");
        for _ in 0..20 {
            walk(&mut s, c, vec3(0.05, -0.05, 0.05));
        }
        assert!(
            (s.world_position(c).x - 1.0).abs() < 0.05,
            "slides along the wall: {}",
            s.world_position(c)
        );
        for _ in 0..10 {
            walk(&mut s, c, vec3(0.0, 0.1, 0.0));
        }
        assert!(s.world_position(c).y > 1.9 && !s.get(c).unwrap().character().unwrap().grounded);
    }
}
