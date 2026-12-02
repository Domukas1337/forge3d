//! Built-in shapes and the OBJ loader.

use crate::scene::MeshKind;
use glam::*;
use std::f32::consts::{PI, TAU};

/// A corner of a triangle.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// A 3D shape made of triangles.
#[derive(Default)]
pub struct Mesh {
    pub verts: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn build(kind: &MeshKind) -> Result<Mesh, String> {
        let mut m = match kind {
            MeshKind::Cube => cube(),
            MeshKind::Sphere => lathe(&arc(0.0, -PI / 2.0, PI / 2.0, 20)),
            MeshKind::Capsule => {
                let mut p = arc(-0.5, -PI / 2.0, 0.0, 10);
                p.extend(arc(0.5, 0.0, PI / 2.0, 10));
                lathe(&p)
            }
            MeshKind::Cylinder => {
                let p = |r, y, nr, ny| (vec2(r, y), vec2(nr, ny));
                lathe(&[
                    p(0.0, -1.0, 0.0, -1.0),
                    p(0.5, -1.0, 0.0, -1.0),
                    p(0.5, -1.0, 1.0, 0.0),
                    p(0.5, 1.0, 1.0, 0.0),
                    p(0.5, 1.0, 0.0, 1.0),
                    p(0.0, 1.0, 0.0, 1.0),
                ])
            }
            MeshKind::Plane => {
                let mut m = Mesh::default();
                m.face(Vec3::ZERO, Vec3::X * 5.0, Vec3::Z * 5.0, Vec3::Y);
                m
            }
            MeshKind::Quad => {
                let mut m = Mesh::default();
                m.face(Vec3::ZERO, Vec3::X * 0.5, Vec3::Y * 0.5, -Vec3::Z);
                m
            }
            MeshKind::Asset(p) => obj(&std::fs::read_to_string(p).map_err(|e| e.to_string())?)?,
        };
        if !matches!(kind, MeshKind::Asset(_)) {
            m.fix_winding()
        }
        Ok(m)
    }

    fn face(&mut self, c: Vec3, u: Vec3, v: Vec3, n: Vec3) {
        let b = self.verts.len() as u32;
        for (p, uv) in [
            (c - u - v, [0.0, 1.0]),
            (c + u - v, [1.0, 1.0]),
            (c + u + v, [1.0, 0.0]),
            (c - u + v, [0.0, 0.0]),
        ] {
            self.verts.push(Vertex {
                pos: p.into(),
                normal: n.into(),
                uv,
            });
        }
        self.indices.extend([b, b + 1, b + 2, b, b + 2, b + 3]);
    }

    /// Make every triangle face the way its normals point.
    fn fix_winding(&mut self) {
        for t in self.indices.as_chunks_mut::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|i| self.verts[t[i] as usize]);
            let g = (Vec3::from(b.pos) - Vec3::from(a.pos))
                .cross(Vec3::from(c.pos) - Vec3::from(a.pos));
            if g.dot(Vec3::from(a.normal) + Vec3::from(b.normal) + Vec3::from(c.normal)) < 0.0 {
                t.swap(1, 2)
            }
        }
    }

    pub fn raycast(&self, o: Vec3, d: Vec3) -> Option<f32> {
        let mut best: Option<f32> = None;
        for t in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(self.verts[t[i] as usize].pos));
            let (e1, e2) = (b - a, c - a);
            let p = d.cross(e2);
            let det = e1.dot(p);
            if det.abs() < 1e-12 {
                continue;
            }
            let s = (o - a) / det;
            let u = s.dot(p);
            let q = s.cross(e1);
            let v = d.dot(q);
            let t = e2.dot(q);
            if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0 && best.is_none_or(|b| t < b) {
                best = Some(t)
            }
        }
        best
    }
}

fn cube() -> Mesh {
    let mut m = Mesh::default();
    for (n, u, v) in [
        (Vec3::X, Vec3::Y, Vec3::Z),
        (Vec3::Y, Vec3::Z, Vec3::X),
        (Vec3::Z, Vec3::X, Vec3::Y),
    ] {
        for s in [0.5, -0.5] {
            m.face(n * s, u * 0.5, v * 0.5, n * s.signum())
        }
    }
    m
}

fn arc(y0: f32, a: f32, b: f32, n: usize) -> Vec<(Vec2, Vec2)> {
    (0..=n)
        .map(|i| {
            let d = Vec2::from_angle(a + (b - a) * i as f32 / n as f32);
            (d * 0.5 + vec2(0.0, y0), d)
        })
        .collect()
}

/// Spin a (radius, height) outline around the Y axis.
fn lathe(profile: &[(Vec2, Vec2)]) -> Mesh {
    const SEG: u32 = 40;
    let mut m = Mesh::default();
    for s in 0..=SEG {
        let (sin, cos) = (s as f32 / SEG as f32 * TAU).sin_cos();
        for (i, (p, n)) in profile.iter().enumerate() {
            let uv = [
                s as f32 / SEG as f32,
                1.0 - i as f32 / (profile.len() - 1) as f32,
            ];
            m.verts.push(Vertex {
                pos: [p.x * cos, p.y, p.x * sin],
                normal: [n.x * cos, n.y, n.x * sin],
                uv,
            });
        }
    }
    let w = profile.len() as u32;
    for s in 0..SEG {
        for i in 0..w - 1 {
            let (a, b) = (s * w + i, (s + 1) * w + i);
            m.indices.extend([a, b, b + 1, a, b + 1, a + 1]);
        }
    }
    m
}

fn obj(text: &str) -> Result<Mesh, String> {
    let (mut ps, mut ns, mut ts, mut m) = (vec![], vec![], vec![], Mesh::default());
    for line in text.lines() {
        let mut w = line.split_whitespace();
        let tag = w.next().unwrap_or("");
        match tag {
            "v" | "vn" => {
                let v: Vec<f32> = w.take(3).filter_map(|x| x.parse().ok()).collect();
                if v.len() < 3 {
                    return Err(format!("bad line: {line}"));
                }

                // OBJ is right-handed and we are left-handed, so mirror X.
                let v = vec3(-v[0], v[1], v[2]);
                if tag == "v" {
                    ps.push(v)
                } else {
                    ns.push(v)
                }
            }
            "vt" => {
                let v: Vec<f32> = w.take(2).filter_map(|x| x.parse().ok()).collect();
                if v.len() < 2 {
                    return Err(format!("bad line: {line}"));
                }
                ts.push([v[0], 1.0 - v[1]]);
            }
            "f" => {
                let idx = |s: Option<&str>, len: usize| -> Option<usize> {
                    let i: i64 = s?.parse().ok()?;
                    let i = if i < 0 { len as i64 + i } else { i - 1 };
                    (0..len as i64).contains(&i).then_some(i as usize)
                };
                let mut poly = vec![];
                for c in w {
                    let mut parts = c.split('/');
                    let p = idx(parts.next(), ps.len()).ok_or(format!("bad face: {line}"))?;
                    let uv = idx(parts.next(), ts.len()).map_or([0.0; 2], |t| ts[t]);
                    poly.push((ps[p], idx(parts.next(), ns.len()).map(|n| ns[n]), uv));
                }
                for i in 1..poly.len().saturating_sub(1) {
                    let t = [poly[0], poly[i + 1], poly[i]]; // order flipped by the mirror
                    let flat = (t[1].0 - t[0].0)
                        .cross(t[2].0 - t[0].0)
                        .normalize_or(Vec3::Y);
                    for (p, n, uv) in t {
                        m.indices.push(m.verts.len() as u32);
                        m.verts.push(Vertex {
                            pos: p.into(),
                            normal: n.unwrap_or(flat).into(),
                            uv,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    if m.indices.is_empty() {
        return Err("no faces found".into());
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn primitives_are_hit_by_rays() {
        for k in MeshKind::PRIMITIVES {
            let m = Mesh::build(&k).unwrap();
            let (o, d) = if k == MeshKind::Plane {
                (vec3(0.1, 5.0, 0.1), -Vec3::Y)
            } else {
                (vec3(0.1, 0.1, -5.0), Vec3::Z)
            };
            assert!(m.raycast(o, d).is_some(), "{k:?}");
        }
        assert!(obj("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3").is_ok());
        assert!(obj("f 9 9 9").is_err());
    }
}
