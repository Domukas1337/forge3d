//! Draws a scene into a texture that the editor shows in the Scene and Game tabs.

use crate::{
    mesh::{Mesh, Vertex},
    scene::*,
};
use bytemuck::{Pod, Zeroable};
use eframe::{egui, egui_wgpu::RenderState};
use glam::*;
use std::collections::HashMap;
use wgpu::util::DeviceExt;

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;
const SHADOW_SIZE: u32 = 2048;
const MAX_LIGHTS: usize = 32;

/// Where we look from. Left-handed, +Z forward, like Unity.
#[derive(Clone, Copy)]
pub struct View {
    pub pos: Vec3,
    pub rot: Quat,
    pub fov: f32,
    pub near: f32,
    pub far: f32,
    pub background: Option<[f32; 3]>,
    pub ortho: Option<f32>,
}

impl View {
    pub fn matrix(&self, aspect: f32) -> Mat4 {
        let near = self.near.max(0.001);
        let look = Mat4::look_to_lh(self.pos, self.rot * Vec3::Z, self.rot * Vec3::Y);
        if let Some(h) = self.ortho {
            let h = h.max(0.001);
            return Mat4::orthographic_lh(
                -h * aspect,
                h * aspect,
                -h,
                h,
                near,
                self.far.max(near + 0.01),
            ) * look;
        }
        Mat4::perspective_lh(
            self.fov.clamp(1.0, 179.0).to_radians(),
            aspect,
            near,
            self.far.max(near + 0.01),
        ) * look
    }

    pub fn from_camera(scene: &Scene, id: Id) -> Option<Self> {
        let c = scene.get(id)?.camera()?;
        Some(View {
            pos: scene.world_position(id),
            rot: scene.world_rotation(id),
            fov: c.fov,
            near: c.near,
            far: c.far,
            ortho: c.orthographic.then_some(c.ortho_size),
            background: (!c.skybox).then_some(c.background),
        })
    }
}

/// A light, laid out the way the shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuLight {
    pos: Vec4,
    dir: Vec4,
    color: Vec4,
    spot: Vec4,
}

/// What is the same for the whole picture, laid out the way the shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    vp: Mat4,
    inv_vp: Mat4,
    shadow_vp: Mat4,
    cam: Vec4,
    sky: Vec4,
    horizon: Vec4,
    ground: Vec4,
    misc: Vec4,
    fog: Vec4,
    lights: [GpuLight; MAX_LIGHTS],
}

/// What is different for each object, laid out the way the shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Object {
    model: Mat4,
    normal: Mat4,
    color: Vec4,
    emission: Vec4,
    extra: Vec4,
}

/// One thing to draw.
struct Item {
    mesh: MeshKind,
    obj: Object,
    shadow: bool,
    marked: bool,
    clear: bool,
    texture: Option<String>,
    dist: f32,
}

/// A shape that was sent to the graphics card.
struct GpuMesh {
    cpu: Mesh,
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
}

/// A picture to draw into.
pub struct Target {
    pub size: [u32; 2],
    msaa: wgpu::TextureView,
    resolve: wgpu::TextureView,
    depth: wgpu::TextureView,
    pub tex: egui::TextureId,
}

/// Everything needed to draw scenes.
pub struct Renderer {
    pub rs: RenderState,
    meshes: HashMap<MeshKind, Option<GpuMesh>>,
    pub errors: Vec<String>,
    textures: HashMap<String, Option<wgpu::BindGroup>>,
    pictures: HashMap<String, Option<egui::TextureId>>,
    white: wgpu::BindGroup,
    bgl2: wgpu::BindGroupLayout,
    samp2: wgpu::Sampler,
    p_clear: wgpu::RenderPipeline,
    globals: wgpu::Buffer,
    objects: wgpu::Buffer,
    capacity: usize,
    bgl0: wgpu::BindGroupLayout,
    bg0: wgpu::BindGroup,
    bg1: wgpu::BindGroup,
    shadow_view: wgpu::TextureView,
    p_mesh: wgpu::RenderPipeline,
    p_marked: wgpu::RenderPipeline,
    p_shadow: wgpu::RenderPipeline,
    p_sky: wgpu::RenderPipeline,
    p_grid: wgpu::RenderPipeline,
    p_outline: wgpu::RenderPipeline,
}

fn object_buffer(d: &wgpu::Device, n: usize) -> wgpu::Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("objects"),
        size: (n * size_of::<Object>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn bind0(
    d: &wgpu::Device,
    l: &wgpu::BindGroupLayout,
    g: &wgpu::Buffer,
    o: &wgpu::Buffer,
) -> wgpu::BindGroup {
    d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: l,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: g.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: o.as_entire_binding(),
            },
        ],
    })
}

impl Renderer {
    pub fn new(rs: RenderState) -> Self {
        let d = &rs.device;
        let sh = d.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let buf = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: both,
            count: None,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        };
        let bgl0 = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                buf(0, wgpu::BufferBindingType::Uniform),
                buf(1, wgpu::BufferBindingType::Storage { read_only: true }),
            ],
        });
        let frag = wgpu::ShaderStages::FRAGMENT;
        let bgl1 = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: frag,
                    count: None,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: frag,
                    count: None,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                },
            ],
        });
        let globals = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let objects = object_buffer(d, 256);
        let bg0 = bind0(d, &bgl0, &globals, &objects);
        let shadow_view = d
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("shadow"),
                size: wgpu::Extent3d {
                    width: SHADOW_SIZE,
                    height: SHADOW_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let samp = d.create_sampler(&wgpu::SamplerDescriptor {
            compare: Some(wgpu::CompareFunction::LessEqual),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bg1 = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl1,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&samp),
                },
            ],
        });
        let bgl2 = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: frag,
                    count: None,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: frag,
                    count: None,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                },
            ],
        });
        let wrap = wgpu::AddressMode::Repeat;
        let line = wgpu::FilterMode::Linear;
        let samp2 = d.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wrap,
            address_mode_v: wrap,
            mag_filter: line,
            min_filter: line,
            mipmap_filter: line,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let white = texture_group(
            &rs,
            &bgl2,
            &samp2,
            &image::RgbaImage::from_pixel(1, 1, image::Rgba([255; 4])),
        );
        let l_full = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&bgl0, &bgl1, &bgl2],
            push_constant_ranges: &[],
        });
        let l_shadow = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&bgl0],
            push_constant_ranges: &[],
        });

        use wgpu::{CompareFunction as Cmp, Face, StencilOperation as Op};
        let vbl = wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
        };
        let stencil = |compare, pass| {
            let f = wgpu::StencilFaceState {
                compare,
                fail_op: Op::Keep,
                depth_fail_op: Op::Keep,
                pass_op: pass,
            };
            wgpu::StencilState {
                front: f,
                back: f,
                read_mask: 255,
                write_mask: 255,
            }
        };
        let make = |vs: &str,
                    fs: Option<&str>,
                    mesh: bool,
                    cull: Option<Face>,
                    write: bool,
                    cmp: Cmp,
                    st: wgpu::StencilState| {
            let shadow = fs.is_none();
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vs),
                layout: Some(if shadow { &l_shadow } else { &l_full }),
                vertex: wgpu::VertexState {
                    module: &sh,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: if mesh {
                        std::slice::from_ref(&vbl)
                    } else {
                        &[]
                    },
                },
                // Outward faces look clockwise because the view is left-handed.
                primitive: wgpu::PrimitiveState {
                    front_face: wgpu::FrontFace::Cw,
                    cull_mode: cull,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: if shadow {
                        wgpu::TextureFormat::Depth32Float
                    } else {
                        DEPTH
                    },
                    depth_write_enabled: write,
                    depth_compare: cmp,
                    stencil: st,
                    bias: if shadow {
                        wgpu::DepthBiasState {
                            constant: 2,
                            slope_scale: 2.0,
                            clamp: 0.0,
                        }
                    } else {
                        Default::default()
                    },
                }),
                multisample: wgpu::MultisampleState {
                    count: if shadow { 1 } else { 4 },
                    ..Default::default()
                },
                fragment: fs.map(|fs| wgpu::FragmentState {
                    module: &sh,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                }),
                multiview: None,
                cache: None,
            })
        };
        let none = wgpu::StencilState::default;
        let p_mesh = make(
            "vs_mesh",
            Some("fs_mesh"),
            true,
            Some(Face::Back),
            true,
            Cmp::Less,
            none(),
        );
        let p_clear = make(
            "vs_mesh",
            Some("fs_mesh"),
            true,
            None,
            false,
            Cmp::Less,
            none(),
        );
        let p_marked = make(
            "vs_mesh",
            Some("fs_mesh"),
            true,
            Some(Face::Back),
            true,
            Cmp::Less,
            stencil(Cmp::Always, Op::Replace),
        );
        let p_shadow = make("vs_shadow", None, true, None, true, Cmp::Less, none());
        let p_sky = make(
            "vs_full",
            Some("fs_sky"),
            false,
            None,
            false,
            Cmp::Always,
            none(),
        );
        let p_grid = make(
            "vs_full",
            Some("fs_grid"),
            false,
            None,
            false,
            Cmp::Less,
            none(),
        );
        let p_outline = make(
            "vs_outline",
            Some("fs_outline"),
            true,
            None,
            false,
            Cmp::Always,
            stencil(Cmp::NotEqual, Op::Keep),
        );
        Self {
            meshes: HashMap::new(),
            textures: HashMap::new(),
            pictures: HashMap::new(),
            white,
            bgl2,
            samp2,
            p_clear,
            errors: vec![],
            globals,
            objects,
            capacity: 256,
            bgl0,
            bg0,
            bg1,
            shadow_view,
            p_mesh,
            p_marked,
            p_shadow,
            p_sky,
            p_grid,
            p_outline,
            rs,
        }
    }

    fn gpu_mesh(&mut self, kind: &MeshKind) -> Option<&GpuMesh> {
        if !self.meshes.contains_key(kind) {
            let m = match Mesh::build(kind) {
                Ok(cpu) => {
                    let mk = |usage, contents: &[u8]| {
                        self.rs
                            .device
                            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: None,
                                contents,
                                usage,
                            })
                    };
                    Some(GpuMesh {
                        vb: mk(wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(&cpu.verts)),
                        ib: mk(
                            wgpu::BufferUsages::INDEX,
                            bytemuck::cast_slice(&cpu.indices),
                        ),
                        cpu,
                    })
                }
                Err(e) => {
                    self.errors
                        .push(format!("Could not load mesh {}: {e}", kind.name()));
                    None
                }
            };
            self.meshes.insert(kind.clone(), m);
        }
        self.meshes[kind].as_ref()
    }

    fn load_image(&mut self, path: &str) -> Option<image::RgbaImage> {
        match image::open(path) {
            Ok(i) => {
                let i = i.into_rgba8();
                // Very large pictures are shrunk to what every graphics card can hold.
                let big = i.width().max(i.height());
                if big <= 4096 {
                    return Some(i);
                }
                let k = 4096.0 / big as f32;
                Some(image::imageops::resize(
                    &i,
                    ((i.width() as f32 * k) as u32).max(1),
                    ((i.height() as f32 * k) as u32).max(1),
                    image::imageops::FilterType::Triangle,
                ))
            }
            Err(e) => {
                self.errors
                    .push(format!("Could not load the picture {path}: {e}"));
                None
            }
        }
    }

    fn texture(&mut self, path: &str) {
        if self.textures.contains_key(path) {
            return;
        }
        let g = self
            .load_image(path)
            .map(|i| texture_group(&self.rs, &self.bgl2, &self.samp2, &i));
        self.textures.insert(path.into(), g);
    }

    /// A picture for GUI.DrawTexture.
    pub fn picture(&mut self, path: &str) -> Option<egui::TextureId> {
        if let Some(p) = self.pictures.get(path) {
            return *p;
        }
        let id = self.load_image(path).map(|i| {
            let view = upload(&self.rs, &i, 1).create_view(&wgpu::TextureViewDescriptor {
                format: Some(wgpu::TextureFormat::Rgba8UnormSrgb),
                ..Default::default()
            });
            self.rs.renderer.write().register_native_texture(
                &self.rs.device,
                &view,
                wgpu::FilterMode::Linear,
            )
        });
        self.pictures.insert(path.into(), id);
        id
    }

    /// Which object does this ray hit first?
    pub fn pick(&mut self, scene: &Scene, o: Vec3, d: Vec3) -> Option<Id> {
        let mut best: Option<(f32, Id)> = None;
        for (&id, ob) in &scene.objects {
            let Some(r) = ob.renderer() else { continue };
            if !scene.is_active(id) {
                continue;
            }
            let inv = scene.world_matrix(id).inverse();
            if !inv.is_finite() {
                continue;
            }
            let Some(m) = self.gpu_mesh(&r.mesh) else {
                continue;
            };
            if let Some(t) = m
                .cpu
                .raycast(inv.transform_point3(o), inv.transform_vector3(d))
            {
                if best.is_none_or(|b| t < b.0) {
                    best = Some((t, id))
                }
            }
        }
        best.map(|b| b.1)
    }

    fn ensure_target(&self, t: &mut Option<Target>, size: [u32; 2]) {
        if t.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let mk = |samples, format, usage| {
            self.rs
                .device
                .create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let ra = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let resolve = mk(1, COLOR, ra | wgpu::TextureUsages::TEXTURE_BINDING);
        let mut r = self.rs.renderer.write();
        let tex = match t.as_ref() {
            Some(old) => {
                r.update_egui_texture_from_wgpu_texture(
                    &self.rs.device,
                    &resolve,
                    wgpu::FilterMode::Linear,
                    old.tex,
                );
                old.tex
            }
            None => r.register_native_texture(&self.rs.device, &resolve, wgpu::FilterMode::Linear),
        };
        *t = Some(Target {
            size,
            msaa: mk(4, COLOR, ra),
            depth: mk(4, DEPTH, ra),
            resolve,
            tex,
        });
    }

    pub fn free(&self, t: Option<Target>) {
        if let Some(t) = t {
            self.rs.renderer.write().free_texture(&t.tex)
        }
    }

    pub fn render(
        &mut self,
        target: &mut Option<Target>,
        size: [u32; 2],
        scene: &Scene,
        view: &View,
        grid: bool,
        selected: Option<Id>,
    ) -> egui::TextureId {
        let size = size.map(|s| s.clamp(1, 8192));
        self.ensure_target(target, size);
        let aspect = size[0] as f32 / size[1] as f32;
        let vp = view.matrix(aspect);

        // Gather objects, grouped by mesh.
        let mut list: Vec<Item> = vec![];
        let ahead = view.rot * Vec3::Z;
        for (&id, o) in &scene.objects {
            let Some(r) = o.renderer() else { continue };
            if !scene.is_active(id) {
                continue;
            }
            let model = scene.world_matrix(id);
            let inv = model.inverse();
            let normal = if inv.is_finite() {
                inv.transpose()
            } else {
                Mat4::IDENTITY
            };
            let obj = Object {
                model,
                normal,
                color: Vec3::from(r.color).extend(r.metallic),
                emission: Vec3::from(r.emission).extend(r.smoothness),
                extra: vec4(r.tiling[0], r.tiling[1], 0.0, r.alpha.clamp(0.0, 1.0)),
            };
            if let Some(t) = &r.texture {
                self.texture(t)
            }
            let marked = selected.is_some_and(|s| scene.is_ancestor(s, id));
            list.push(Item {
                mesh: r.mesh.clone(),
                obj,
                shadow: r.cast_shadows,
                marked,
                clear: r.alpha < 1.0,
                texture: r.texture.clone(),
                dist: ahead.dot(model.w_axis.truncate() - view.pos),
            });
        }

        // Particles are small squares that always face the camera.
        for (&id, o) in &scene.objects {
            let Some(s) = o.particles().filter(|s| !s.live.is_empty()) else {
                continue;
            };
            if !scene.is_active(id) {
                continue;
            }
            for p in &s.live {
                let t = (p.age / p.life).clamp(0.0, 1.0);
                let size = s.size + (s.end_size - s.size) * t;
                let col = Vec3::from(s.color).lerp(Vec3::from(s.end_color), t);
                let model =
                    Mat4::from_scale_rotation_translation(Vec3::splat(size), view.rot, p.pos);
                let fade = ((1.0 - t) * 4.0).min(1.0);
                let obj = Object {
                    model,
                    normal: Mat4::IDENTITY,
                    color: Vec4::ZERO,
                    emission: col.extend(0.0),
                    extra: vec4(1.0, 1.0, 1.0, fade),
                };
                list.push(Item {
                    mesh: MeshKind::Quad,
                    obj,
                    shadow: false,
                    marked: false,
                    clear: true,
                    texture: None,
                    dist: ahead.dot(p.pos - view.pos),
                });
            }
        }
        list.retain(|l| self.gpu_mesh(&l.mesh).is_some());
        // See-through things go last, farthest first. Opaque things are grouped, so fewer switches
        // are needed.
        list.sort_by(|a, b| {
            a.clear.cmp(&b.clear).then_with(|| {
                if a.clear {
                    b.dist.total_cmp(&a.dist)
                } else {
                    a.texture.cmp(&b.texture)
                }
            })
        });
        if list.len() > self.capacity {
            self.capacity = list.len().next_power_of_two();
            self.objects = object_buffer(&self.rs.device, self.capacity);
            self.bg0 = bind0(&self.rs.device, &self.bgl0, &self.globals, &self.objects);
        }
        let data: Vec<Object> = list.iter().map(|l| l.obj).collect();

        // Gather lights. The first shadow-casting directional light owns the shadow map.
        let mut g = Globals::zeroed();
        let mut n = 0;
        let mut has_shadow = false;
        // The sun drawn in the sky: the shadow-casting directional light, or else the first directional one.
        let mut sun: Option<usize> = None;
        for (&id, o) in &scene.objects {
            let Some(l) = o.light() else { continue };
            if n == MAX_LIGHTS || !scene.is_active(id) {
                continue;
            }
            let dir = scene.world_rotation(id) * Vec3::Z;
            let kind = match l.kind {
                LightKind::Directional => 0.0,
                LightKind::Point => 1.0,
                LightKind::Spot => 2.0,
            };
            let half = (l.spot_angle.clamp(1.0, 179.0) * 0.5).to_radians();
            let shadow = l.kind == LightKind::Directional && l.shadows && !has_shadow;
            if l.kind == LightKind::Directional && (sun.is_none() || shadow) {
                sun = Some(n)
            }
            if shadow {
                has_shadow = true;
                g.shadow_vp = shadow_matrix(view, dir);
            }
            g.lights[n] = GpuLight {
                pos: scene.world_position(id).extend(kind),
                dir: dir.extend(l.range),
                color: (Vec3::from(l.color) * l.intensity).extend(0.0),
                spot: vec4(half.cos(), (half * 0.8).cos(), shadow as u32 as f32, 0.0),
            };
            n += 1;
        }
        g.vp = vp;
        g.inv_vp = vp.inverse();
        g.cam = view.pos.extend(1.0);
        g.sky = Vec3::from(scene.env.sky).extend(scene.env.exposure.max(0.0));
        g.horizon = Vec3::from(scene.env.horizon).extend(scene.env.tone_mapping as u32 as f32);
        g.ground = Vec3::from(scene.env.ground).extend(if scene.env.sun {
            sun.map_or(0.0, |i| i as f32 + 1.0)
        } else {
            0.0
        });
        g.misc = vec4(n as f32, scene.env.ambient, 5.0 / size[1] as f32, aspect);
        g.fog = Vec3::from(scene.env.fog_color).extend(if scene.env.fog {
            scene.env.fog_density.max(0.0)
        } else {
            0.0
        });
        self.rs
            .queue
            .write_buffer(&self.globals, 0, bytemuck::bytes_of(&g));
        if !data.is_empty() {
            self.rs
                .queue
                .write_buffer(&self.objects, 0, bytemuck::cast_slice(&data))
        }

        let t = target.as_ref().unwrap();
        let mut enc = self.rs.device.create_command_encoder(&Default::default());
        let draw = |pass: &mut wgpu::RenderPass, textured: bool, keep: &dyn Fn(&Item) -> bool| {
            for (i, l) in list.iter().enumerate().filter(|(_, l)| keep(l)) {
                let m = self.meshes[&l.mesh].as_ref().unwrap();
                if textured {
                    pass.set_bind_group(
                        2,
                        l.texture
                            .as_ref()
                            .and_then(|t| self.textures.get(t)?.as_ref())
                            .unwrap_or(&self.white),
                        &[],
                    )
                }
                pass.set_vertex_buffer(0, m.vb.slice(..));
                pass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..m.cpu.indices.len() as u32, 0, i as u32..i as u32 + 1);
            }
        };
        {
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            if has_shadow {
                p.set_pipeline(&self.p_shadow);
                p.set_bind_group(0, &self.bg0, &[]);
                draw(&mut p, false, &|l| l.shadow && !l.clear);
            }
        }
        {
            let c = view.background.unwrap_or([0.0; 3]).map(|x| x as f64);
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.msaa,
                    resolve_target: Some(&t.resolve),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: c[0],
                            g: c[1],
                            b: c[2],
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Discard,
                    }),
                }),
                ..Default::default()
            });
            p.set_bind_group(0, &self.bg0, &[]);
            p.set_bind_group(1, &self.bg1, &[]);
            p.set_bind_group(2, &self.white, &[]);
            if view.background.is_none() {
                p.set_pipeline(&self.p_sky);
                p.draw(0..3, 0..1);
            }
            p.set_pipeline(&self.p_mesh);
            draw(&mut p, true, &|l| !l.marked && !l.clear);
            p.set_stencil_reference(1);
            p.set_pipeline(&self.p_marked);
            draw(&mut p, true, &|l| l.marked && !l.clear);
            p.set_pipeline(&self.p_clear);
            draw(&mut p, true, &|l| l.clear);
            p.set_bind_group(2, &self.white, &[]);
            if grid {
                p.set_pipeline(&self.p_grid);
                p.draw(0..3, 0..1);
            }
            p.set_pipeline(&self.p_outline);
            draw(&mut p, false, &|l| l.marked && !l.clear);
        }
        self.rs.queue.submit([enc.finish()]);
        t.tex
    }

    pub fn forget_assets(&mut self) {
        self.meshes.retain(|k, _| !matches!(k, MeshKind::Asset(_)));
        self.textures.clear();
        let mut r = self.rs.renderer.write();
        for id in self.pictures.drain().filter_map(|p| p.1) {
            r.free_texture(&id)
        }
    }
}

fn upload(rs: &RenderState, img: &image::RgbaImage, levels: u32) -> wgpu::Texture {
    let (w, h) = img.dimensions();
    let t = rs.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: COLOR,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    // Each level is half the size of the one before, for surfaces far away.
    let mut small = img.clone();
    for level in 0..levels {
        let (w, h) = small.dimensions();
        rs.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &small,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        if level + 1 < levels {
            small = image::imageops::resize(
                &small,
                (w / 2).max(1),
                (h / 2).max(1),
                image::imageops::FilterType::Triangle,
            )
        }
    }
    t
}

fn texture_group(
    rs: &RenderState,
    layout: &wgpu::BindGroupLayout,
    samp: &wgpu::Sampler,
    img: &image::RgbaImage,
) -> wgpu::BindGroup {
    let levels = 32 - img.width().max(img.height()).leading_zeros();
    let view = upload(rs, img, levels).create_view(&Default::default());
    rs.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(samp),
            },
        ],
    })
}

fn shadow_matrix(view: &View, dir: Vec3) -> Mat4 {
    const R: f32 = 28.0;
    let up = if dir.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let look = Mat4::look_to_lh(Vec3::ZERO, dir, up);
    // Snap to whole shadow pixels so edges don't shimmer as the camera moves.
    let mut c = look.transform_point3(view.pos + view.rot * Vec3::Z * R * 0.7);
    let texel = 2.0 * R / SHADOW_SIZE as f32;
    c.x = (c.x / texel).floor() * texel;
    c.y = (c.y / texel).floor() * texel;
    Mat4::orthographic_lh(c.x - R, c.x + R, c.y - R, c.y + R, c.z - 80.0, c.z + 80.0) * look
}
