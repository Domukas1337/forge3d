// Every shader the renderer uses: lit meshes and particles, their shadows, the sky, the grid and the selection outline.
// Colours are in linear space; the render target turns them into sRGB.

struct Light { pos: vec4f, dir: vec4f, color: vec4f, spot: vec4f }
struct Globals {
    vp: mat4x4f, inv_vp: mat4x4f, shadow_vp: mat4x4f,
    cam: vec4f,
    sky: vec4f,       // sky colour, exposure
    horizon: vec4f,   // horizon colour, 1 = tone mapping on
    ground: vec4f,    // ground colour, which light is the sun (index + 1, 0 = none)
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

// ---- Sky and sun ----

fn has_sun() -> bool { return g.ground.w > 0.5; }
fn sun() -> Light { return g.lights[u32(g.ground.w) - 1u]; }

fn sky_color(d: vec3f) -> vec3f {
    if (d.y >= 0.0) { return mix(g.horizon.rgb, g.sky.rgb, pow(clamp(d.y, 0.0, 1.0), 0.45)); }
    return mix(g.horizon.rgb, g.ground.rgb, smoothstep(0.0, 0.12, -d.y));
}

// The glow around the sun, and with `disk` the sun itself. Reflections leave the disk out,
// because the light's own highlight already draws it on shiny surfaces.
fn sun_light(d: vec3f, disk: bool) -> vec3f {
    if (!has_sun()) { return vec3f(0.0); }
    let s = sun();
    let c = max(dot(d, -s.dir.xyz), 0.0);
    var glow = pow(c, 64.0) * 0.5 + pow(c, 6.0) * 0.06;
    if (disk) { glow += smoothstep(0.99955, 0.9998, c) * 30.0 * smoothstep(-0.01, 0.02, d.y); }
    return s.color.rgb * glow;
}

// Fog lit by the sun: brighter when looking towards it.
fn fog_color(view_dir: vec3f) -> vec3f {
    if (!has_sun()) { return g.fog.rgb; }
    let s = sun();
    return g.fog.rgb + s.color.rgb * pow(max(dot(view_dir, -s.dir.xyz), 0.0), 8.0) * 0.5;
}

// ---- Turning light into screen colours ----

// Khronos PBR Neutral: colours stay as they were picked, only bright light is rolled off instead of clipping.
fn tone_map(c: vec3f) -> vec3f {
    let start = 0.76;
    let x = min(c.r, min(c.g, c.b));
    let offset = select(0.04, x - 6.25 * x * x, x < 0.08);
    let col = c - offset;
    let peak = max(col.r, max(col.g, col.b));
    if (peak < start) { return col; }
    let d = 1.0 - start;
    let new_peak = 1.0 - d * d / (peak + d - start);
    let faded = 1.0 - 1.0 / (0.15 * (peak - new_peak) + 1.0);
    return mix(col * (new_peak / peak), vec3f(new_peak), faded);
}
fn finish(c: vec3f) -> vec3f {
    let exposed = c * g.sky.w;
    if (g.horizon.w > 0.5) { return tone_map(exposed); }
    return exposed;
}
// ---- Lighting ----

// How much of the sun reaches this point: 0 in full shadow, 1 in full light.
// 25 filtered samples give soft edges; the samples near the middle count more.
fn shadow(world: vec3f, n: vec3f, l: vec3f) -> f32 {
    // Push the point out a little, more on surfaces that face away from the light, so they don't shadow themselves.
    let slope = 1.0 - clamp(dot(n, l), 0.0, 1.0);
    let c = g.shadow_vp * vec4f(world + n * (0.03 + 0.05 * slope) + l * 0.02, 1.0);
    let uv = c.xy * vec2f(0.5, -0.5) + 0.5;
    if (any(uv <= vec2f(0.003)) || any(uv >= vec2f(0.997)) || c.z >= 1.0) { return 1.0; }
    var lit = 0.0;
    var total = 0.0;
    for (var x = -2; x <= 2; x++) {
        for (var y = -2; y <= 2; y++) {
            let w = 1.0 / (1.0 + f32(x * x + y * y) * 0.35);
            let at = uv + vec2f(f32(x), f32(y)) * 0.75 / 2048.0;
            lit += w * textureSampleCompareLevel(shadow_map, shadow_samp, at, c.z - 0.0004);
            total += w;
        }
    }
    return lit / total;
}
// How much light a surface reflects at this angle (Schlick). f0 is how much it reflects head-on.
fn fresnel(c: f32, f0: vec3f) -> vec3f { return f0 + (1.0 - f0) * pow(clamp(1.0 - c, 0.0, 1.0), 5.0); }

// How much of the surroundings a surface reflects, averaged over its roughness (Karis' fit of the split-sum table).
fn env_brdf(f0: vec3f, rough: f32, nv: f32) -> vec3f {
    let r = rough * vec4f(-1.0, -0.0275, -0.572, 0.022) + vec4f(1.0, 0.0425, 1.04, -0.04);
    let a = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    let ab = vec2f(-1.04, 1.04) * a + r.zw;
    return f0 * ab.x + ab.y;
}

@fragment fn fs_mesh(i: VOut) -> @location(0) vec4f {
    let ob = objects[i.id];
    let tex = textureSample(albedo, albedo_samp, i.uv);
    let v = normalize(g.cam.xyz - i.world);
    let fog = 1.0 - exp(-pow(g.fog.w * distance(g.cam.xyz, i.world), 2.0));
    let fog_col = fog_color(-v);

    // Particles: a soft glowing dot.
    if (ob.extra.z > 0.5) {
        let soft = 1.0 - smoothstep(0.2, 1.0, length(i.uv - 0.5) * 2.0);
        return vec4f(finish(mix(ob.emission.rgb, fog_col, fog)), soft * ob.extra.w);
    }

    let n = normalize(i.normal);
    let base = ob.color.rgb * tex.rgb;
    let metal = ob.color.a;
    let rough = max(1.0 - ob.emission.a, 0.05);
    // Where the surface curves sharply within one pixel, blur the highlight so it doesn't sparkle.
    let curve = length(fwidth(n));
    let a = clamp(sqrt(rough * rough * rough * rough + curve * curve * 0.5), 0.0025, 1.0);
    let f0 = mix(vec3f(0.04), base, metal);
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
        // Cook-Torrance: D is how many tiny facets face the light, G how many aren't hidden, F how much they reflect.
        let h = normalize(l + v);
        let nh = max(dot(n, h), 0.0);
        let dd = nh * nh * (a * a - 1.0) + 1.0;
        let D = a * a / (3.14159 * dd * dd);
        let kk = (rough + 1.0) * (rough + 1.0) / 8.0;
        let G = 1.0 / ((nv * (1.0 - kk) + kk) * (nl * (1.0 - kk) + kk) * 4.0);
        let F = fresnel(max(dot(h, v), 0.0), f0);
        // Light that is reflected isn't also scattered. Both sides use Unity's scale, where diffuse has no 1/pi.
        let diffuse = base * (1.0 - metal) * (1.0 - F);
        let specular = D * G * F * 3.14159;
        col += (diffuse + specular) * li.color.rgb * nl * att;
    }

    // Light from the sky and the ground all around.
    let amb = mix(mix(g.ground.rgb, g.horizon.rgb, 0.4), mix(g.horizon.rgb, g.sky.rgb, 0.5), n.y * 0.5 + 0.5);
    let env = env_brdf(f0, rough, nv);
    // Reflections of the sky, blurrier on rough surfaces. A reflection that would point into the surface is hidden.
    let r = reflect(-v, n);
    let horizon = clamp(1.0 + dot(r, n), 0.0, 1.0);
    let refl = mix(sky_color(r) + sun_light(r, false), amb, rough * rough) * horizon * horizon;
    col += g.misc.y * (base * (1.0 - metal) * (1.0 - env) * amb + refl * env);
    return vec4f(finish(mix(col, fog_col, fog)), ob.extra.w * tex.a);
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
@fragment fn fs_sky(i: Full) -> @location(0) vec4f {
    let d = normalize(i.far - i.near);
    return vec4f(finish(sky_color(d) + sun_light(d, true)), 1.0);
}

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
