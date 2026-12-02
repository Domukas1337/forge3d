struct Light { pos: vec4f, dir: vec4f, color: vec4f, spot: vec4f }
struct Globals {
    vp: mat4x4f, inv_vp: mat4x4f, shadow_vp: mat4x4f,
    cam: vec4f,
    sky: vec4f, horizon: vec4f, ground: vec4f,
    misc: vec4f,      // light count, ambient, outline width (NDC), aspect
    fog: vec4f,       // colour, density
    lights: array<Light, 32>,
}
struct Object { model: mat4x4f, normal: mat4x4f, color: vec4f, emission: vec4f, extra: vec4f }  // extra: tiling, kind (1 = particle), alpha

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> objects: array<Object>;
@group(1) @binding(0) var shadow_map: texture_depth_2d;
@group(1) @binding(1) var shadow_samp: sampler_comparison;
@group(2) @binding(0) var albedo: texture_2d<f32>;
@group(2) @binding(1) var albedo_samp: sampler;

struct VOut { @builtin(position) clip: vec4f, @location(0) world: vec3f, @location(1) normal: vec3f, @location(2) @interpolate(flat) id: u32, @location(3) uv: vec2f }

@vertex fn vs_mesh(@location(0) p: vec3f, @location(1) n: vec3f, @location(2) uv: vec2f, @builtin(instance_index) id: u32) -> VOut {
    var o: VOut;
    let w = objects[id].model * vec4f(p, 1.0);
    o.clip = g.vp * w;
    o.world = w.xyz;
    o.normal = (objects[id].normal * vec4f(n, 0.0)).xyz;
    o.id = id;
    o.uv = uv * objects[id].extra.xy;
    return o;
}
@vertex fn vs_shadow(@location(0) p: vec3f, @location(1) n: vec3f, @builtin(instance_index) id: u32) -> @builtin(position) vec4f {
    return g.shadow_vp * objects[id].model * vec4f(p, 1.0);
}

fn sky_color(d: vec3f) -> vec3f {
    if (d.y >= 0.0) { return mix(g.horizon.rgb, g.sky.rgb, pow(clamp(d.y, 0.0, 1.0), 0.45)); }
    return mix(g.horizon.rgb, g.ground.rgb, smoothstep(0.0, 0.12, -d.y));
}
fn shadow(world: vec3f, n: vec3f, l: vec3f) -> f32 {
    let c = g.shadow_vp * vec4f(world + n * 0.04 + l * 0.02, 1.0);
    let uv = c.xy * vec2f(0.5, -0.5) + 0.5;
    if (any(uv <= vec2f(0.002)) || any(uv >= vec2f(0.998)) || c.z >= 1.0) { return 1.0; }
    var s = 0.0;
    for (var x = -1; x <= 1; x++) { for (var y = -1; y <= 1; y++) {
        s += textureSampleCompareLevel(shadow_map, shadow_samp, uv + vec2f(f32(x), f32(y)) / 2048.0, c.z - 0.0004);
    } }
    return s / 9.0;
}
fn fresnel(c: f32, f0: vec3f) -> vec3f { return f0 + (1.0 - f0) * pow(clamp(1.0 - c, 0.0, 1.0), 5.0); }

@fragment fn fs_mesh(i: VOut) -> @location(0) vec4f {
    let ob = objects[i.id];
    let tex = textureSample(albedo, albedo_samp, i.uv);
    let fog = 1.0 - exp(-pow(g.fog.w * distance(g.cam.xyz, i.world), 2.0));
    if (ob.extra.z > 0.5) {
        let soft = 1.0 - smoothstep(0.2, 1.0, length(i.uv - 0.5) * 2.0);
        return vec4f(mix(ob.emission.rgb, g.fog.rgb, fog), soft * ob.extra.w);
    }
    let n = normalize(i.normal);
    let v = normalize(g.cam.xyz - i.world);
    let base = ob.color.rgb * tex.rgb;
    let metal = ob.color.a;
    let rough = max(1.0 - ob.emission.a, 0.05);
    let a = rough * rough;
    let f0 = mix(vec3f(0.04), base, metal);
    let diff = base * (1.0 - metal);
    let nv = max(dot(n, v), 1e-3);
    var col = ob.emission.rgb;
    for (var k = 0u; k < u32(g.misc.x); k++) {
        let li = g.lights[k];
        var l = -li.dir.xyz;
        var att = 1.0;
        if (li.pos.w > 0.5) {
            let d = li.pos.xyz - i.world;
            let dist = length(d);
            l = d / max(dist, 1e-4);
            let r = dist / max(li.dir.w, 1e-3);
            let win = clamp(1.0 - r * r * r * r, 0.0, 1.0);
            att = win * win / (1.0 + dist * dist * 0.5);
            if (li.pos.w > 1.5) { att *= smoothstep(li.spot.x, li.spot.y, dot(-l, li.dir.xyz)); }
        }
        let nl = dot(n, l);
        if (nl <= 0.0 || att <= 0.0) { continue; }
        if (li.spot.z > 0.5) { att *= shadow(i.world, n, l); }
        let h = normalize(l + v);
        let nh = max(dot(n, h), 0.0);
        let dd = nh * nh * (a * a - 1.0) + 1.0;
        let D = a * a / (3.14159 * dd * dd);
        let kk = (rough + 1.0) * (rough + 1.0) / 8.0;
        let G = 1.0 / ((nv * (1.0 - kk) + kk) * (nl * (1.0 - kk) + kk) * 4.0);
        col += (diff + D * G * fresnel(max(dot(h, v), 0.0), f0)) * li.color.rgb * nl * att;
    }
    // Ambient light and soft sky reflections.
    let amb = mix(mix(g.ground.rgb, g.horizon.rgb, 0.4), mix(g.horizon.rgb, g.sky.rgb, 0.5), n.y * 0.5 + 0.5);
    let r = reflect(-v, n);
    let refl = mix(sky_color(r), amb, rough);
    col += g.misc.y * (diff * amb + refl * fresnel(nv, f0) * (1.0 - rough * 0.8));
    return vec4f(mix(col, g.fog.rgb, fog), ob.extra.w * tex.a);
}

struct Full { @builtin(position) clip: vec4f, @location(0) near: vec3f, @location(1) far: vec3f }
@vertex fn vs_full(@builtin(vertex_index) i: u32) -> Full {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    var o: Full;
    o.clip = vec4f(p, 1.0, 1.0);
    let a = g.inv_vp * vec4f(p, 0.0, 1.0);
    let b = g.inv_vp * vec4f(p, 1.0, 1.0);
    o.near = a.xyz / a.w;
    o.far = b.xyz / b.w;
    return o;
}
@fragment fn fs_sky(i: Full) -> @location(0) vec4f { return vec4f(sky_color(normalize(i.far - i.near)), 1.0); }

struct GOut { @location(0) color: vec4f, @builtin(frag_depth) depth: f32 }
fn grid_lines(p: vec2f, size: f32) -> f32 {
    let c = p / size;
    let w = max(fwidth(c), vec2f(1e-6));
    let d = abs(fract(c - 0.5) - 0.5) / w;
    return (1.0 - min(min(d.x, d.y), 1.0)) * clamp(1.0 - max(w.x, w.y) * 2.0, 0.0, 1.0);
}
@fragment fn fs_grid(i: Full) -> GOut {
    let d = i.far - i.near;
    let t = -i.near.y / d.y;
    let p = i.near + d * t;
    let small = grid_lines(p.xz, 1.0);
    let big = grid_lines(p.xz, 10.0);
    let wx = fwidth(p.xz);
    var o: GOut;
    if (t <= 0.0 || t >= 1.0) { discard; }
    let fade = 1.0 - smoothstep(30.0, 160.0, distance(p, g.cam.xyz));
    var c = vec4f(vec3f(0.75), max(small * 0.16, big * 0.34) * fade);
    if (abs(p.z) < wx.y * 1.2) { c = vec4f(0.75, 0.05, 0.03, 0.8 * fade); }
    if (abs(p.x) < wx.x * 1.2) { c = vec4f(0.03, 0.13, 0.8, 0.8 * fade); }
    let clip = g.vp * vec4f(p, 1.0);
    o.color = c;
    o.depth = clip.z / clip.w;
    return o;
}

// Selection outline: a slightly bigger copy, drawn only where the object itself isn't.
@vertex fn vs_outline(@location(0) p: vec3f, @location(1) n: vec3f, @builtin(instance_index) id: u32) -> @builtin(position) vec4f {
    var c = g.vp * objects[id].model * vec4f(p, 1.0);
    let centre = g.vp * objects[id].model * vec4f(0.0, 0.0, 0.0, 1.0);
    // Cube corners have split normals; pushing along the position as well closes the gaps.
    let dir = normalize(n) + normalize(p + vec3f(1e-5)) * 0.8;
    let nc = g.vp * vec4f((objects[id].normal * vec4f(dir, 0.0)).xyz, 0.0);
    var s = vec2f(nc.x * g.misc.w, nc.y);
    s = s / max(length(s), 1e-5);
    c.x += s.x / g.misc.w * g.misc.z * c.w;
    c.y += s.y * g.misc.z * c.w;
    return c;
}
@fragment fn fs_outline() -> @location(0) vec4f { return vec4f(1.0, 0.13, 0.0, 1.0); }
