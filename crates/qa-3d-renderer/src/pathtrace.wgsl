// QuickAgent 建模工厂 — WGPU Compute Multi-Bounce BVH Path Tracer + GPU À-Trous Denoiser.
// Runs natively on Intel/AMD integrated GPUs, discrete GPUs, and Apple Silicon via standard
// Vulkan / DX12 / Metal compute shaders (zero RTX/OptiX vendor lock-in).

const PI: f32 = 3.14159265359;
const TAU: f32 = 6.28318530718;

struct GpuTri {
    v0_mat: vec4<f32>, // .xyz = v0, .w = bitcast<f32>(mat_idx)
    e1_u0: vec4<f32>,  // .xyz = e1, .w = uv0.x
    e2_v0: vec4<f32>,  // .xyz = e2, .w = uv0.y
    n0_u1: vec4<f32>,  // .xyz = n0, .w = uv1.x
    n1_v1: vec4<f32>,  // .xyz = n1, .w = uv1.y
    n2_u2: vec4<f32>,  // .xyz = n2, .w = uv2.x
    gn_v2: vec4<f32>,  // .xyz = geom_n, .w = uv2.y
};

struct GpuBvhNode {
    min_first: vec4<f32>, // .xyz = aabb min, .w = bitcast<f32>(first)
    max_count: vec4<f32>, // .xyz = aabb max, .w = bitcast<f32>(count)
};

struct GpuMaterial {
    base_color: vec4<f32>,      // sRGB rgba
    pbr: vec4<f32>,             // .x = metallic, .y = roughness, .z = tex_id, .w = uv_scale
    emissive_shadow: vec4<f32>, // .xyz = linear emissive, .w = cast_shadow (1.0 or 0.0)
    surface: vec4<f32>,         // .x = transmission, .y = ior, .z = sheen, .w = base_color_tex_idx (-1 if none)
    uv_xform: vec4<f32>,        // .xy = uv_offset, .z = cos(rot), .w = sin(rot)
    sheen_tint: vec4<f32>,      // .xyz = sheen_tint sRGB, .w = 0
    tex_maps: vec4<f32>,        // .x = normal, .y = metallic_roughness, .z = occlusion, .w = emissive (-1 if absent)
    tex_scales: vec4<f32>,      // .x = normal_scale, .y = occlusion_strength
};

struct GpuTexDesc {
    offset: u32,
    width: u32,
    height: u32,
    _pad: u32,
};

struct GpuLight {
    pos_dir_kind: vec4<f32>, // .xyz = pos or dir, .w = kind (0=dir, 1=point)
    color_int: vec4<f32>,    // .xyz = linear/srgb color, .w = intensity (>0 enabled)
    flags: vec4<f32>,        // .x = cast_shadows (1 or 0), .yzw = 0
};

struct TraceParams {
    dims: vec4<u32>,         // .x = width, .y = height, .z = total_samples, .w = max_bounces
    batch: vec4<u32>,        // .x = sample_offset, .y = sample_count, .z = seed_lo, .w = flags (bit0=transparent_bg, bit1=ortho)
    counts: vec4<u32>,       // .x = node_count, .y = light_count, .z = has_rect_light, .w = rect_shadows
    cam_eye: vec4<f32>,      // .xyz = eye, .w = lens_radius
    cam_fwd: vec4<f32>,      // .xyz = forward, .w = focus_distance
    cam_right: vec4<f32>,    // .xyz = right, .w = half_w
    cam_up: vec4<f32>,       // .xyz = up, .w = half_h
    sky_top: vec4<f32>,      // .xyz = sky_top sRGB, .w = ambient_intensity
    sky_hor: vec4<f32>,      // .xyz = sky_horizon sRGB, .w = sun_half_rad
    rect_pos: vec4<f32>,     // .xyz = rect center, .w = rect size.x
    rect_norm: vec4<f32>,    // .xyz = rect normal, .w = rect size.y
    rect_col: vec4<f32>,     // .xyz = rect color, .w = rect radiance
    env_info: vec4<f32>,     // .x = tex_pixels offset (-1 if none), .y = w, .z = h, .w = yaw_rad
    env_cdf: vec4<f32>,      // .x = cdf offset (-1 if none), .y = cdf_w, .z = cdf_h, .w = total_weight
    lights: array<GpuLight, 8>,
};

struct GpuGuideAov {
    albedo_depth: vec4<f32>, // .xyz = albedo sum (or avg), .w = depth sum (or avg)
    normal_hits: vec4<f32>,  // .xyz = normal sum (or avg), .w = hit_count
};

@group(0) @binding(0) var<uniform> params: TraceParams;
@group(0) @binding(1) var<storage, read> tris: array<GpuTri>;
@group(0) @binding(2) var<storage, read> bvh_nodes: array<GpuBvhNode>;
@group(0) @binding(3) var<storage, read> materials: array<GpuMaterial>;
@group(0) @binding(4) var<storage, read> tex_descs: array<GpuTexDesc>;
@group(0) @binding(5) var<storage, read> tex_pixels: array<u32>;

@group(1) @binding(0) var<storage, read_write> accum_hdr: array<vec4<f32>>;
@group(1) @binding(1) var<storage, read_write> guides: array<GpuGuideAov>;

// ── Deterministic PCG32 PRNG ──────────────────────────────────────────────────

fn pcg_hash(input: u32) -> u32 {
    var state = input * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn rng_init(seed: u32, pixel_id: u32, sample_idx: u32) -> u32 {
    return pcg_hash(seed ^ pcg_hash(pixel_id + 1u) ^ pcg_hash(sample_idx * 1664525u + 1013904223u));
}

fn rng_next(state: ptr<function, u32>) -> f32 {
    let s = pcg_hash(*state);
    *state = s;
    return f32(s >> 8u) * (1.0 / 16777216.0);
}

// ── Color & Procedural Textures ───────────────────────────────────────────────

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let cl = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = cl / 12.92;
    let hi = pow((cl + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, cl <= vec3<f32>(0.04045));
}

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q += dot(q, q + vec2<f32>(45.32));
    return fract(q.x * q.y);
}

fn noise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm2(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var v = 0.0;
    var amp = 0.5;
    for (var i = 0; i < 4; i++) {
        v += amp * noise2(p);
        p = p * 2.03 + vec2<f32>(17.1, 31.7);
        amp *= 0.5;
    }
    return v;
}

fn unpack_rgba8_raw(word: u32) -> vec3<f32> {
    let r = f32(word & 0xFFu) / 255.0;
    let g = f32((word >> 8u) & 0xFFu) / 255.0;
    let b = f32((word >> 16u) & 0xFFu) / 255.0;
    return vec3<f32>(r, g, b);
}

fn unpack_rgba8(word: u32) -> vec3<f32> {
    return srgb_to_linear(unpack_rgba8_raw(word));
}

fn sample_image_tex_linear(slot: u32, uv: vec2<f32>) -> vec3<f32> {
    let desc = tex_descs[slot];
    if desc.width == 0u || desc.height == 0u {
        return vec3<f32>(1.0);
    }
    let u = fract(uv.x);
    let v = fract(uv.y);
    let fx = u * f32(desc.width - 1u);
    let fy = v * f32(desc.height - 1u);
    let x0 = u32(floor(fx));
    let y0 = u32(floor(fy));
    let x1 = min(x0 + 1u, desc.width - 1u);
    let y1 = min(y0 + 1u, desc.height - 1u);
    let tx = fx - f32(x0);
    let ty = fy - f32(y0);
    let c00 = unpack_rgba8_raw(tex_pixels[desc.offset + y0 * desc.width + x0]);
    let c10 = unpack_rgba8_raw(tex_pixels[desc.offset + y0 * desc.width + x1]);
    let c01 = unpack_rgba8_raw(tex_pixels[desc.offset + y1 * desc.width + x0]);
    let c11 = unpack_rgba8_raw(tex_pixels[desc.offset + y1 * desc.width + x1]);
    return mix(mix(c00, c10, tx), mix(c01, c11, tx), ty);
}

fn sample_image_tex(slot: u32, uv: vec2<f32>) -> vec3<f32> {
    let desc = tex_descs[slot];
    if desc.width == 0u || desc.height == 0u {
        return vec3<f32>(1.0);
    }
    let u = fract(uv.x);
    let v = fract(uv.y);
    let fx = u * f32(desc.width - 1u);
    let fy = v * f32(desc.height - 1u);
    let x0 = u32(floor(fx));
    let y0 = u32(floor(fy));
    let x1 = min(x0 + 1u, desc.width - 1u);
    let y1 = min(y0 + 1u, desc.height - 1u);
    let tx = fx - f32(x0);
    let ty = fy - f32(y0);
    let c00 = unpack_rgba8(tex_pixels[desc.offset + y0 * desc.width + x0]);
    let c10 = unpack_rgba8(tex_pixels[desc.offset + y0 * desc.width + x1]);
    let c01 = unpack_rgba8(tex_pixels[desc.offset + y1 * desc.width + x0]);
    let c11 = unpack_rgba8(tex_pixels[desc.offset + y1 * desc.width + x1]);
    return mix(mix(c00, c10, tx), mix(c01, c11, tx), ty);
}

struct SurfResult {
    albedo: vec3<f32>,
    metallic: f32,
    roughness: f32,
    sheen: f32,
    emissive: vec3<f32>,
    ao: f32,
    uv: vec2<f32>,
};

fn eval_surface(mat: GpuMaterial, uv_in: vec2<f32>, world_pos: vec3<f32>) -> SurfResult {
    let c = uv_in - vec2<f32>(0.5);
    let rot = vec2<f32>(
        c.x * mat.uv_xform.z - c.y * mat.uv_xform.w,
        c.x * mat.uv_xform.w + c.y * mat.uv_xform.z
    ) + vec2<f32>(0.5);
    let uv = rot * mat.pbr.w + mat.uv_xform.xy;

    var base = mat.base_color.xyz;
    var rough = mat.pbr.y;
    var sheen = mat.surface.z;
    let tex_id = u32(mat.pbr.z + 0.5);

    if tex_id == 1u {
        // WoodOak
        let p = vec2<f32>(world_pos.x * 2.3, world_pos.z * 13.0);
        let warp = fbm2(vec2<f32>(p.x * 1.35, p.y * 0.34)) * 2.15;
        let rings = 0.5 + 0.5 * sin(p.y * 2.85 + warp * 4.3);
        let pores = noise2(vec2<f32>(world_pos.x * 22.0, world_pos.z * 64.0));
        let plank_pos = (world_pos.z + 2.0) * 7.5;
        let plank = floor(plank_pos);
        let seam_dist = abs(fract(plank_pos + 0.5) - 0.5);
        let seam = select(1.0, 0.91, seam_dist < 0.03);
        let tint = (hash21(vec2<f32>(plank, 3.1)) - 0.5) * 0.06;
        let grain = (0.85 + 0.23 * (rings * 0.72 + pores * 0.28) + tint) * seam;
        base = clamp(base * grain, vec3<f32>(0.0), vec3<f32>(1.0));
        rough = clamp(rough + (0.08 - 0.14 * rings), 0.06, 0.98);
    } else if tex_id == 2u {
        // OfficeCarpet
        let p = world_pos.xz * 18.0;
        let broad = fbm2(p * 0.55);
        let tuft = noise2(p * 3.1 + vec2<f32>(4.1, 8.7)) * 0.55 + noise2(p * 7.6 + vec2<f32>(13.2, 2.9)) * 0.45;
        let fleck = mix(0.76, 1.24, broad * 0.38 + tuft * 0.62);
        base = clamp(base * fleck, vec3<f32>(0.0), vec3<f32>(1.0));
        rough = clamp(rough + 0.04, 0.15, 0.98);
        sheen = max(sheen, 0.20);
    } else if tex_id == 3u {
        // Terracotta
        let bands = 0.5 + 0.5 * sin(uv_in.y * 42.0);
        let mottle = fbm2(uv * 3.0);
        let speck = noise2(uv * 16.0);
        base = clamp(base * mix(0.90, 1.08, mottle * 0.68 + bands * 0.20 + speck * 0.12), vec3<f32>(0.0), vec3<f32>(1.0));
        sheen = max(sheen, 0.08);
    } else if tex_id == 4u {
        // LeafVein
        let cx = abs(uv_in.x - 0.5) * 2.0;
        let v = uv_in.y;
        let midrib = exp(-cx * 15.0) * (1.0 - v * 0.60);
        let lat_wave = abs(sin((v * 7.8 - cx * 3.4) * PI));
        let lat_vein = pow(1.0 - lat_wave, 5.5) * (1.0 - cx * 0.55) * smoothstep(0.04, 0.22, v);
        let vein = clamp(midrib * 0.80 + lat_vein * 0.45, 0.0, 1.0);
        let blade = base * mix(1.0, 0.72, smoothstep(0.58, 1.0, cx)) * (0.88 + 0.14 * fbm2(uv_in * 6.0));
        base = mix(blade, vec3<f32>(0.62, 0.80, 0.44), vein * 0.55);
    } else if tex_id == 7u {
        // BrushedMetal
        let brush = noise2(vec2<f32>(uv.x * 12.0, uv.y * 2.0));
        base = clamp(base * (0.96 + 0.08 * brush), vec3<f32>(0.0), vec3<f32>(1.0));
        rough = clamp(rough + (brush - 0.5) * 0.05, 0.06, 0.98);
    } else if tex_id == 8u {
        // Checkerboard
        let cx = i32(floor(uv.x)) & 1;
        let cy = i32(floor(uv.y)) & 1;
        let mult = select(0.72, 1.04, (cx ^ cy) == 0);
        base = clamp(base * mult, vec3<f32>(0.0), vec3<f32>(1.0));
    } else if tex_id == 9u {
        // MeshFabric
        let cell = fract(uv);
        let hole = smoothstep(0.18, 0.42, length(cell - vec2<f32>(0.5)));
        let weave = sin(uv.x * TAU) * sin(uv.y * TAU) * 0.5 + 0.5;
        base = clamp(base * (0.80 + 0.28 * (hole * 0.7 + weave * 0.3)), vec3<f32>(0.0), vec3<f32>(1.0));
        sheen = max(sheen, 0.28);
    } else if tex_id == 10u {
        // Plaster
        let p = vec2<f32>(world_pos.x + world_pos.z * 0.73, world_pos.y) * max(mat.pbr.w, 0.25);
        let trowel = fbm2(p * 2.4);
        let fine = noise2(p * 22.0);
        base = clamp(base * (0.93 + 0.12 * (trowel * 0.75 + fine * 0.25)), vec3<f32>(0.0), vec3<f32>(1.0));
        rough = clamp(rough + (0.5 - trowel) * 0.09, 0.15, 0.98);
    } else if tex_id == 11u {
        // Marble
        let p = vec2<f32>(world_pos.x + world_pos.z * 0.65, world_pos.y * 1.15) * 2.8 * max(mat.pbr.w, 0.25);
        let warp = fbm2(p * 1.4) * 3.2;
        let vein = pow(abs(sin(p.x * 2.1 + warp)), 0.32);
        let cloud = fbm2(p * 3.1 + vec2<f32>(5.2, 1.7));
        base = clamp(base * (0.80 + 0.24 * (vein * 0.68 + cloud * 0.32)), vec3<f32>(0.0), vec3<f32>(1.0));
        rough = clamp(rough + (1.0 - vein) * 0.12, 0.06, 0.95);
    } else if tex_id == 12u {
        // Leather
        let p = uv * 28.0;
        let cell = fbm2(p);
        let pebble = noise2(p * 2.7);
        base = clamp(base * (0.90 + 0.18 * (cell * 0.55 + pebble * 0.45)), vec3<f32>(0.0), vec3<f32>(1.0));
        rough = clamp(rough + (0.5 - pebble) * 0.14, 0.18, 0.92);
        sheen = max(sheen, 0.18);
    } else if tex_id == 5u {
        // ForestWallpaper
        let u = clamp(uv.x, 0.0, 1.0);
        let v = clamp(1.0 - uv.y, 0.0, 1.0);
        let sky = mix(vec3<f32>(0.94, 0.90, 0.72), vec3<f32>(0.50, 0.70, 0.88), clamp((v - 0.42) * 2.0, 0.0, 1.0));
        let canopy_n = fbm2(vec2<f32>(u * 14.0, v * 10.0));
        let foliage = mix(vec3<f32>(0.11, 0.24, 0.08), vec3<f32>(0.40, 0.50, 0.18), canopy_n);
        var col = mix(foliage, sky, smoothstep(0.45, 0.94, v) * (0.35 + 0.65 * noise2(vec2<f32>(u * 7.5, v * 5.0))));
        let trail_center = 0.52 + (0.35 - v) * 0.35;
        let on_trail = exp(-pow((u - trail_center) * 4.8, 2.0));
        let ground = mix(vec3<f32>(0.18, 0.25, 0.10), vec3<f32>(0.62, 0.46, 0.28), on_trail * 0.88);
        col = mix(ground, col, smoothstep(0.25, 0.40, v));
        for (var layer = 0; layer < 2; layer++) {
            let freq = select(9.0, 14.0, layer == 1);
            let phase = select(0.19, 0.63, layer == 1);
            let tg = fract(u * freq + phase);
            let tid = floor(u * freq + phase);
            let tw = select(0.085, 0.055, layer == 1) + hash21(vec2<f32>(tid, f32(layer) + 2.0)) * 0.06;
            let td = abs(tg - 0.5);
            let mask = (1.0 - smoothstep(tw - 0.03, tw + 0.03, td)) * smoothstep(0.18, 0.30, v);
            let tc = vec3<f32>(0.22, 0.16, 0.11) * (0.68 + 0.55 * hash21(vec2<f32>(tid, 7.0)));
            col = mix(col, tc, mask * select(0.84, 0.52, layer == 1));
        }
        let sun = exp(-length((vec2<f32>(u, v) - vec2<f32>(0.52, 0.68)) * vec2<f32>(2.2, 2.6)));
        base = clamp(col + vec3<f32>(0.42, 0.32, 0.14) * sun, vec3<f32>(0.0), vec3<f32>(1.0));
    } else if tex_id == 6u {
        // FrostedWindow
        let frost = fbm2(uv * 16.0);
        let grad = mix(vec3<f32>(0.84, 0.90, 0.96), vec3<f32>(0.98, 0.99, 1.0), clamp(uv.y, 0.0, 1.0));
        base = clamp(grad * (0.94 + 0.08 * frost), vec3<f32>(0.0), vec3<f32>(1.0));
        rough = max(rough, 0.32);
    } else if tex_id == 13u {
        // LinenWeave
        let p = uv * 36.0;
        let warp = sin(p.x * TAU) * 0.5 + 0.5;
        let weft = sin(p.y * TAU) * 0.5 + 0.5;
        let slub = noise2(vec2<f32>(p.x * 0.15, p.y * 0.85));
        let thread = warp * 0.45 + weft * 0.45 + slub * 0.10;
        base = clamp(base * (0.88 + 0.22 * thread), vec3<f32>(0.0), vec3<f32>(1.0));
        rough = clamp(rough + 0.05, 0.45, 0.98);
        sheen = max(sheen, 0.34);
    }

    var albedo = srgb_to_linear(base);
    if mat.surface.w >= 0.0 {
        let slot = u32(mat.surface.w + 0.5);
        albedo *= sample_image_tex(slot, uv);
    }
    var metallic = mat.pbr.x;
    if mat.tex_maps.y >= 0.0 {
        let mr = sample_image_tex_linear(u32(mat.tex_maps.y + 0.5), uv);
        rough *= mr.g;
        metallic *= mr.b;
    }
    var ao = 1.0;
    if mat.tex_maps.z >= 0.0 {
        let occ = sample_image_tex_linear(u32(mat.tex_maps.z + 0.5), uv).r;
        ao = 1.0 + mat.tex_scales.y * (occ - 1.0);
    }
    var emissive = mat.emissive_shadow.xyz;
    if mat.tex_maps.w >= 0.0 {
        emissive *= sample_image_tex(u32(mat.tex_maps.w + 0.5), uv);
    }
    return SurfResult(albedo, clamp(metallic, 0.0, 1.0), clamp(rough, 0.035, 0.99), clamp(sheen, 0.0, 1.0), emissive, clamp(ao, 0.0, 1.0), uv);
}

// ── BVH Ray Intersection ──────────────────────────────────────────────────────

struct Hit {
    hit: bool,
    t: f32,
    pos: vec3<f32>,
    normal: vec3<f32>,
    geom_n: vec3<f32>,
    uv: vec2<f32>,
    mat_idx: u32,
    front_face: bool,
    tri_idx: u32,
};

fn hit_aabb(bmin: vec3<f32>, bmax: vec3<f32>, orig: vec3<f32>, inv_dir: vec3<f32>, t_min: f32, t_max: f32) -> f32 {
    let t0 = (bmin - orig) * inv_dir;
    let t1 = (bmax - orig) * inv_dir;
    let tsmall = min(t0, t1);
    let tbig = max(t0, t1);
    let enter = max(t_min, max(tsmall.x, max(tsmall.y, tsmall.z)));
    let exit = min(t_max, min(tbig.x, min(tbig.y, tbig.z)));
    return select(-1.0, enter, exit >= enter);
}

fn intersect_scene(orig: vec3<f32>, dir: vec3<f32>, t_min: f32, t_max_in: f32) -> Hit {
    var res: Hit;
    res.hit = false;
    if params.counts.x == 0u {
        return res;
    }
    let inv_dir = vec3<f32>(
        select(sign(dir.x) * 1e12, 1.0 / dir.x, abs(dir.x) > 1e-12),
        select(sign(dir.y) * 1e12, 1.0 / dir.y, abs(dir.y) > 1e-12),
        select(sign(dir.z) * 1e12, 1.0 / dir.z, abs(dir.z) > 1e-12),
    );
    var stack: array<u32, 64>;
    var sp: u32 = 0u;
    var cur: u32 = 0u;
    var best_t = t_max_in;
    var best_ti: u32 = 0u;
    var best_u = 0.0;
    var best_v = 0.0;
    var found = false;

    loop {
        let node = bvh_nodes[cur];
        let first = bitcast<u32>(node.min_first.w);
        let count = bitcast<u32>(node.max_count.w);
        if count > 0u {
            for (var i = 0u; i < count; i++) {
                let ti = first + i;
                let tr = tris[ti];
                let pvec = cross(dir, tr.e2_v0.xyz);
                let det = dot(tr.e1_u0.xyz, pvec);
                if abs(det) < 1e-10 {
                    continue;
                }
                let inv_det = 1.0 / det;
                let tvec = orig - tr.v0_mat.xyz;
                let u = dot(tvec, pvec) * inv_det;
                if u < 0.0 || u > 1.0 {
                    continue;
                }
                let qvec = cross(tvec, tr.e1_u0.xyz);
                let v = dot(dir, qvec) * inv_det;
                if v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let t = dot(tr.e2_v0.xyz, qvec) * inv_det;
                if t >= t_min && t < best_t {
                    best_t = t;
                    best_ti = ti;
                    best_u = u;
                    best_v = v;
                    found = true;
                }
            }
            if sp == 0u {
                break;
            }
            sp -= 1u;
            cur = stack[sp];
        } else {
            let left = first;
            let right = left + 1u;
            let ln = bvh_nodes[left];
            let rn = bvh_nodes[right];
            let dl = hit_aabb(ln.min_first.xyz, ln.max_count.xyz, orig, inv_dir, t_min, best_t);
            let dr = hit_aabb(rn.min_first.xyz, rn.max_count.xyz, orig, inv_dir, t_min, best_t);
            if dl >= 0.0 && dr >= 0.0 {
                let near = select(right, left, dl <= dr);
                let far = select(left, right, dl <= dr);
                if sp < 64u {
                    stack[sp] = far;
                    sp += 1u;
                }
                cur = near;
            } else if dl >= 0.0 {
                cur = left;
            } else if dr >= 0.0 {
                cur = right;
            } else {
                if sp == 0u {
                    break;
                }
                sp -= 1u;
                cur = stack[sp];
            }
        }
    }

    if !found {
        return res;
    }
    let tr = tris[best_ti];
    let w = 1.0 - best_u - best_v;
    let raw_gn = tr.gn_v2.xyz;
    let interp_n = normalize(tr.n0_u1.xyz * w + tr.n1_v1.xyz * best_u + tr.n2_u2.xyz * best_v);
    let front_face = dot(raw_gn, dir) < 0.0;
    let geom_n = select(-raw_gn, raw_gn, front_face);
    let normal = select(-interp_n, interp_n, dot(interp_n, geom_n) >= 0.0);
    let uv0 = vec2<f32>(tr.e1_u0.w, tr.e2_v0.w);
    let uv1 = vec2<f32>(tr.n0_u1.w, tr.n1_v1.w);
    let uv2 = vec2<f32>(tr.n2_u2.w, tr.gn_v2.w);
    res.hit = true;
    res.t = best_t;
    res.pos = orig + dir * best_t;
    res.normal = normal;
    res.geom_n = geom_n;
    res.uv = uv0 * w + uv1 * best_u + uv2 * best_v;
    res.mat_idx = bitcast<u32>(tr.v0_mat.w);
    res.front_face = front_face;
    res.tri_idx = best_ti;
    return res;
}

fn perturb_hit_normal(hit: Hit, mat: GpuMaterial, uv: vec2<f32>) -> vec3<f32> {
    if mat.tex_maps.x < 0.0 || abs(mat.tex_scales.x) < 1e-4 {
        return hit.normal;
    }
    let tr = tris[hit.tri_idx];
    let uv0 = vec2<f32>(tr.e1_u0.w, tr.e2_v0.w);
    let uv1 = vec2<f32>(tr.n0_u1.w, tr.n1_v1.w);
    let uv2 = vec2<f32>(tr.n2_u2.w, tr.gn_v2.w);
    let du1 = uv1 - uv0;
    let du2 = uv2 - uv0;
    let det = du1.x * du2.y - du2.x * du1.y;
    if abs(det) < 1e-8 {
        return hit.normal;
    }
    let inv_det = 1.0 / det;
    let t_raw = (tr.e1_u0.xyz * du2.y - tr.e2_v0.xyz * du1.y) * inv_det;
    let b_raw = (tr.e2_v0.xyz * du1.x - tr.e1_u0.xyz * du2.x) * inv_det;
    let n = hit.normal;
    let t_proj = t_raw - n * dot(n, t_raw);
    if dot(t_proj, t_proj) < 1e-12 {
        return n;
    }
    let t = normalize(t_proj);
    let handed = select(-1.0, 1.0, dot(cross(n, t), b_raw) >= 0.0);
    let b = cross(n, t) * handed;
    let m = sample_image_tex_linear(u32(mat.tex_maps.x + 0.5), uv) * 2.0 - 1.0;
    let perturbed = (t * m.x + b * m.y) * mat.tex_scales.x + n * m.z;
    if dot(perturbed, perturbed) < 1e-8 {
        return n;
    }
    return normalize(perturbed);
}

fn shadow_transmittance(orig_in: vec3<f32>, dir: vec3<f32>, t_max: f32) -> f32 {
    var orig = orig_in;
    var remaining = t_max;
    var trans = 1.0;
    for (var step = 0; step < 4; step++) {
        let h = intersect_scene(orig, dir, 1e-4, remaining);
        if !h.hit {
            return trans;
        }
        let mat = materials[h.mat_idx];
        if mat.emissive_shadow.w < 0.5 {
            remaining -= h.t + 2e-4;
            if remaining <= 1e-4 {
                return trans;
            }
            orig = h.pos + dir * 2e-4;
            continue;
        }
        if mat.surface.x <= 0.05 {
            return 0.0;
        }
        trans *= mat.surface.x * 0.88;
        if trans < 0.02 {
            return 0.0;
        }
        remaining -= h.t + 2e-4;
        if remaining <= 1e-4 {
            return trans;
        }
        orig = h.pos + dir * 2e-4;
    }
    return trans;
}

// ── Sampling & BRDF ───────────────────────────────────────────────────────────

fn ortho_basis(n: vec3<f32>) -> mat2x3<f32> {
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.92);
    let t = normalize(cross(up, n));
    let b = normalize(cross(n, t));
    return mat2x3<f32>(t, b);
}

fn sample_disk(rng: ptr<function, u32>) -> vec2<f32> {
    let r = sqrt(rng_next(rng));
    let theta = rng_next(rng) * TAU;
    return vec2<f32>(r * cos(theta), r * sin(theta));
}

fn sample_cosine_hemisphere(n: vec3<f32>, rng: ptr<function, u32>) -> vec3<f32> {
    let d = sample_disk(rng);
    let z = sqrt(max(1.0 - dot(d, d), 0.0));
    let tb = ortho_basis(n);
    return normalize(tb[0] * d.x + tb[1] * d.y + n * z);
}

fn sample_ggx_normal(n: vec3<f32>, roughness: f32, rng: ptr<function, u32>) -> vec3<f32> {
    let a = max(roughness * roughness, 0.002);
    let u1 = clamp(rng_next(rng), 1e-5, 0.99999);
    let u2 = rng_next(rng);
    let phi = TAU * u2;
    let cos_theta = sqrt((1.0 - u1) / (1.0 + (a * a - 1.0) * u1));
    let sin_theta = sqrt(max(1.0 - cos_theta * cos_theta, 0.0));
    let tb = ortho_basis(n);
    return normalize(tb[0] * (sin_theta * cos(phi)) + tb[1] * (sin_theta * sin(phi)) + n * cos_theta);
}

fn eval_brdf(
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    ndv: f32,
    ndl: f32,
    albedo: vec3<f32>,
    f0: vec3<f32>,
    mat: GpuMaterial,
    metallic: f32,
    roughness: f32,
    sheen: f32,
) -> vec3<f32> {
    let h = normalize(v + l);
    let ndh = max(dot(n, h), 0.0);
    let hdv = max(dot(h, v), 0.0);
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = ndh * ndh * (a2 - 1.0) + 1.0;
    let ndf = a2 / max(PI * denom * denom, 1e-5);
    let r = roughness + 1.0;
    let k = r * r * 0.125;
    let g = (ndv / (ndv * (1.0 - k) + k)) * (ndl / (ndl * (1.0 - k) + k));
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - hdv, 5.0);
    let spec = (ndf * g * fresnel) / max(4.0 * ndv * ndl, 1e-3);
    let kd = (vec3<f32>(1.0) - fresnel) * (1.0 - metallic) * (1.0 - mat.surface.x);
    var brdf = kd * albedo / PI + spec;
    if sheen > 0.01 {
        let inv_r = 1.0 / max(roughness * roughness, 0.08);
        let sin2h = max(1.0 - ndh * ndh, 0.008);
        let charlie = (2.0 + inv_r) * pow(sin2h, inv_r * 0.5) / TAU;
        brdf += srgb_to_linear(mat.sheen_tint.xyz) * charlie * sheen * 0.18;
    }
    return brdf;
}

fn pt_softbox(d: vec3<f32>, center: vec3<f32>, size: f32, sharpness: f32) -> f32 {
    let cd = dot(d, normalize(center));
    let ang = acos(clamp(cd, -1.0, 1.0));
    return pow(1.0 - smoothstep(size * 0.45, size, ang), sharpness);
}

fn unpack_rgbe(word: u32) -> vec3<f32> {
    let e = (word >> 24u) & 0xFFu;
    if e == 0u {
        return vec3<f32>(0.0);
    }
    let scale = exp2(f32(i32(e) - 128)) / 255.0;
    let r = f32(word & 0xFFu) * scale;
    let g = f32((word >> 8u) & 0xFFu) * scale;
    let b = f32((word >> 16u) & 0xFFu) * scale;
    return vec3<f32>(r, g, b);
}

fn sample_env_hdri(dir: vec3<f32>) -> vec3<f32> {
    let off = u32(params.env_info.x);
    let ew = u32(params.env_info.y);
    let eh = u32(params.env_info.z);
    let yaw = params.env_info.w;
    let cs = cos(yaw);
    let sn = sin(yaw);
    let d = normalize(dir);
    let r = vec3<f32>(d.x * cs - d.z * sn, d.y, d.z * cs + d.x * sn);
    let u = fract(atan2(r.z, r.x) / TAU + 0.5);
    let v = clamp(acos(clamp(r.y, -1.0, 1.0)) / PI, 0.0, 1.0);
    let fx = u * f32(ew);
    let fy = v * f32(eh - 1u);
    let x0 = u32(floor(fx)) % ew;
    let x1 = (x0 + 1u) % ew;
    let y0 = min(u32(floor(fy)), eh - 1u);
    let y1 = min(y0 + 1u, eh - 1u);
    let tx = fx - floor(fx);
    let ty = fy - floor(fy);
    let c00 = unpack_rgbe(tex_pixels[off + y0 * ew + x0]);
    let c10 = unpack_rgbe(tex_pixels[off + y0 * ew + x1]);
    let c01 = unpack_rgbe(tex_pixels[off + y1 * ew + x0]);
    let c11 = unpack_rgbe(tex_pixels[off + y1 * ew + x1]);
    return max(mix(mix(c00, c10, tx), mix(c01, c11, tx), ty), vec3<f32>(0.0));
}

fn env_cdf_f32(idx: u32) -> f32 {
    return bitcast<f32>(tex_pixels[idx]);
}

fn env_pdf_dir(dir: vec3<f32>) -> f32 {
    if params.env_cdf.x < 0.0 || params.env_cdf.w <= 1e-6 {
        return 0.0;
    }
    let off = u32(params.env_cdf.x);
    let cw = u32(params.env_cdf.y);
    let ch = u32(params.env_cdf.z);
    let yaw = params.env_info.w;
    let cs = cos(yaw);
    let sn = sin(yaw);
    let d = normalize(dir);
    let r = vec3<f32>(d.x * cs - d.z * sn, d.y, d.z * cs + d.x * sn);
    let u = fract(atan2(r.z, r.x) / TAU + 0.5);
    let theta = acos(clamp(r.y, -1.0, 1.0));
    let v = clamp(theta / PI, 0.0, 1.0);
    let x = min(u32(floor(u * f32(cw))), cw - 1u);
    let y = min(u32(floor(v * f32(ch))), ch - 1u);
    let r_cur = env_cdf_f32(off + y);
    let r_prev = select(env_cdf_f32(off + y - 1u), 0.0, y == 0u);
    let row_p = max(r_cur - r_prev, 0.0);
    let c_base = off + ch + y * cw;
    let c_cur = env_cdf_f32(c_base + x);
    let c_prev = select(env_cdf_f32(c_base + x - 1u), 0.0, x == 0u);
    let col_p = max(c_cur - c_prev, 0.0);
    let sin_t = max(sin(theta), 1e-4);
    return (row_p * col_p) * f32(cw * ch) / (2.0 * PI * PI * sin_t);
}

struct EnvSample {
    dir: vec3<f32>,
    rad: vec3<f32>,
    pdf: f32,
};

fn sample_env_importance(u1_in: f32, u2_in: f32) -> EnvSample {
    let off = u32(params.env_cdf.x);
    let cw = u32(params.env_cdf.y);
    let ch = u32(params.env_cdf.z);
    let u1 = clamp(u1_in, 0.0, 0.999999);
    let u2 = clamp(u2_in, 0.0, 0.999999);
    // Binary search row CDF
    var lo = 0u;
    var hi = ch - 1u;
    for (var i = 0; i < 8; i++) {
        if lo >= hi { break; }
        let mid = (lo + hi) >> 1u;
        if env_cdf_f32(off + mid) < u2 { lo = mid + 1u; } else { hi = mid; }
    }
    let y = lo;
    // Binary search column CDF for row y
    let c_base = off + ch + y * cw;
    lo = 0u;
    hi = cw - 1u;
    for (var i = 0; i < 9; i++) {
        if lo >= hi { break; }
        let mid = (lo + hi) >> 1u;
        if env_cdf_f32(c_base + mid) < u1 { lo = mid + 1u; } else { hi = mid; }
    }
    let x = lo;
    let u = (f32(x) + 0.5) / f32(cw);
    let v = (f32(y) + 0.5) / f32(ch);
    let theta = PI * v;
    let phi = (u - 0.5) * TAU;
    let sy = sin(theta);
    let local_d = vec3<f32>(cos(phi) * sy, cos(theta), sin(phi) * sy);
    let yaw = -params.env_info.w;
    let cs = cos(yaw);
    let sn = sin(yaw);
    let dir = normalize(vec3<f32>(local_d.x * cs - local_d.z * sn, local_d.y, local_d.z * cs + local_d.x * sn));
    let rad = sample_env_hdri(dir);
    let pdf = env_pdf_dir(dir);
    return EnvSample(dir, rad, pdf);
}

fn eval_sky(dir: vec3<f32>, primary: bool) -> vec3<f32> {
    if params.env_info.x >= 0.0 && params.env_info.y > 0.0 {
        let rad = sample_env_hdri(dir);
        let scale = select(
            max(params.sky_top.w, 0.0),
            select(max(params.sky_top.w, 0.85), 0.0, params.sky_top.w <= 0.001),
            primary
        );
        return rad * scale;
    }
    let top = srgb_to_linear(params.sky_top.xyz);
    let hor = srgb_to_linear(params.sky_hor.xyz);
    let t = pow(clamp(dir.y, 0.0, 1.0), 0.75);
    var base = mix(hor, top, t);
    if primary {
        return base;
    }
    let d = normalize(dir);
    let floor_l = vec3<f32>(0.08, 0.08, 0.09);
    var env = mix(floor_l, base, smoothstep(-0.35, 0.12, d.y));
    env += vec3<f32>(2.4, 2.25, 2.0) * pt_softbox(d, vec3<f32>(-0.72, 0.38, 0.58), 0.58, 2.0);
    env += vec3<f32>(1.55, 1.75, 2.10) * pt_softbox(d, vec3<f32>(0.78, 0.28, 0.54), 0.50, 2.0);
    env += vec3<f32>(1.35, 1.40, 1.50) * pt_softbox(d, vec3<f32>(0.0, 0.92, 0.15), 0.65, 2.2);
    env += vec3<f32>(1.25, 1.20, 1.12) * pt_softbox(d, vec3<f32>(0.42, 0.45, -0.78), 0.52, 2.0);
    return env * (0.45 + max(params.sky_top.w, 0.0) * 1.15);
}

fn eval_direct_lights(
    pos: vec3<f32>,
    n: vec3<f32>,
    geom_n: vec3<f32>,
    v: vec3<f32>,
    albedo: vec3<f32>,
    mat: GpuMaterial,
    metallic: f32,
    roughness: f32,
    sheen: f32,
    rng: ptr<function, u32>,
) -> vec3<f32> {
    var out = vec3<f32>(0.0);
    let ndv = max(dot(n, v), 1e-4);
    let ior = clamp(mat.surface.y, 1.0, 2.5);
    let f0_d = pow((ior - 1.0) / (ior + 1.0), 2.0);
    let f0 = mix(vec3<f32>(f0_d), albedo, metallic);
    let sun_half_rad = params.sky_hor.w;

    let n_lights = min(params.counts.y, 8u);
    for (var i = 0u; i < n_lights; i++) {
        let lgt = params.lights[i];
        if lgt.color_int.w <= 0.0 {
            continue;
        }
        var l_dir = vec3<f32>(0.0, 1.0, 0.0);
        var dist = 1e4;
        var atten = 1.0;
        if lgt.pos_dir_kind.w < 0.5 {
            if dot(lgt.pos_dir_kind.xyz, lgt.pos_dir_kind.xyz) < 1e-10 {
                continue;
            }
            let base_d = normalize(lgt.pos_dir_kind.xyz);
            if i == 0u && sun_half_rad > 1e-4 {
                let d = sample_disk(rng);
                let tb = ortho_basis(base_d);
                l_dir = normalize(base_d + (tb[0] * d.x + tb[1] * d.y) * sun_half_rad);
            } else {
                l_dir = base_d;
            }
        } else {
            let to_l = lgt.pos_dir_kind.xyz - pos;
            dist = max(length(to_l), 0.05);
            l_dir = to_l / dist;
            atten = 1.0 / (1.0 + 0.35 * dist * dist);
        }
        let ndl = dot(n, l_dir);
        if ndl <= 0.0 {
            continue;
        }
        var vis = 1.0;
        if lgt.flags.x > 0.5 {
            vis = shadow_transmittance(pos + geom_n * 3e-4, l_dir, dist - 2e-3);
        }
        if vis <= 0.0 {
            continue;
        }
        let li = lgt.color_int.xyz * lgt.color_int.w * atten * vis;
        out += eval_brdf(n, v, l_dir, ndv, ndl, albedo, f0, mat, metallic, roughness, sheen) * li * ndl;
    }

    // Rectangular area softbox light
    if params.counts.z > 0u && params.rect_col.w > 0.0 {
        let p_norm = params.rect_norm.xyz;
        let tb = ortho_basis(p_norm);
        let sx = (rng_next(rng) - 0.5) * params.rect_pos.w;
        let sy = (rng_next(rng) - 0.5) * params.rect_norm.w;
        let sample_pt = params.rect_pos.xyz + tb[0] * sx + tb[1] * sy;
        let to_l = sample_pt - pos;
        let dist = max(length(to_l), 0.05);
        let l_dir = to_l / dist;
        let ndl = dot(n, l_dir);
        let facing = dot(p_norm, -l_dir);
        if ndl > 0.0 && facing > 0.0 {
            var vis = 1.0;
            if params.counts.w > 0u {
                vis = shadow_transmittance(pos + geom_n * 3e-4, l_dir, dist - 2e-3);
            }
            if vis > 0.0 {
                let area = params.rect_pos.w * params.rect_norm.w;
                let atten = facing * area / max(dist * dist, 0.01);
                let li = params.rect_col.xyz * params.rect_col.w * atten * vis;
                out += eval_brdf(n, v, l_dir, ndv, ndl, albedo, f0, mat, metallic, roughness, sheen) * li * ndl;
            }
        }
    }

    // HDRI Environment Next-Event Estimation with Power Heuristic MIS
    if params.env_cdf.x >= 0.0 && params.env_info.x >= 0.0 && params.sky_top.w > 0.001 {
        let u1 = rng_next(rng);
        let u2 = rng_next(rng);
        let es = sample_env_importance(u1, u2);
        let ndl = dot(n, es.dir);
        if ndl > 0.0 && es.pdf > 1e-5 {
            let vis = shadow_transmittance(pos + geom_n * 3e-4, es.dir, 1e4);
            if vis > 0.0 {
                let h = normalize(v + es.dir);
                let ndh = max(dot(n, h), 0.0);
                let hdv = max(dot(h, v), 1e-4);
                let a = roughness * roughness;
                let a2 = a * a;
                let denom = ndh * ndh * (a2 - 1.0) + 1.0;
                let ndf = a2 / max(PI * denom * denom, 1e-5);
                let spec_w = max(f0.x, max(f0.y, f0.z)) * (1.0 - roughness * 0.55);
                let diff_w = (1.0 - metallic) * max(max(albedo.x, max(albedo.y, albedo.z)), 0.05);
                let sp = max(clamp(spec_w / max(spec_w + diff_w, 1e-4), 0.08, 0.85), metallic * 0.9);
                let pdf_bsdf = sp * ndf * ndh / (4.0 * hdv) + (1.0 - sp) * ndl / PI;
                let pe2 = es.pdf * es.pdf;
                let mis = pe2 / max(pe2 + pdf_bsdf * pdf_bsdf, 1e-8);
                let li = es.rad * params.sky_top.w * vis;
                let contrib = eval_brdf(n, v, es.dir, ndv, ndl, albedo, f0, mat, metallic, roughness, sheen) * li * ndl * (mis / es.pdf);
                let peak = max(contrib.x, max(contrib.y, contrib.z));
                out += select(contrib, contrib * (12.0 / peak), peak > 12.0);
            }
        }
    }
    return out;
}

// ── Main Path Tracing Compute Kernel ──────────────────────────────────────────

@compute @workgroup_size(8, 8, 1)
fn cs_trace(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = params.dims.x;
    let h = params.dims.y;
    if gid.x >= w || gid.y >= h {
        return;
    }
    let pixel_id = gid.y * w + gid.x;
    let sample_offset = params.batch.x;
    let sample_count = params.batch.y;
    let max_bounces = params.dims.w;
    let transparent_bg = (params.batch.w & 1u) != 0u;
    let ortho = (params.batch.w & 2u) != 0u;

    var hdr_sum = select(accum_hdr[pixel_id], vec4<f32>(0.0), sample_offset == 0u);
    var g_ad = select(guides[pixel_id].albedo_depth, vec4<f32>(0.0), sample_offset == 0u);
    var g_nh = select(guides[pixel_id].normal_hits, vec4<f32>(0.0), sample_offset == 0u);

    for (var s = 0u; s < sample_count; s++) {
        let smp = sample_offset + s;
        var rng = rng_init(params.batch.z, pixel_id, smp);

        let u = ((f32(gid.x) + rng_next(&rng)) / f32(w)) * 2.0 - 1.0;
        let v = 1.0 - ((f32(gid.y) + rng_next(&rng)) / f32(h)) * 2.0;

        var orig: vec3<f32>;
        var dir: vec3<f32>;
        if ortho {
            orig = params.cam_eye.xyz
                + params.cam_right.xyz * (u * params.cam_right.w)
                + params.cam_up.xyz * (v * params.cam_up.w);
            dir = params.cam_fwd.xyz;
        } else {
            orig = params.cam_eye.xyz;
            dir = normalize(
                params.cam_fwd.xyz
                    + params.cam_right.xyz * (u * params.cam_right.w)
                    + params.cam_up.xyz * (v * params.cam_up.w)
            );
        }
        if params.cam_eye.w > 0.0 {
            let d = sample_disk(&rng);
            let focus_pt = orig + dir * (params.cam_fwd.w / max(dot(dir, params.cam_fwd.xyz), 0.1));
            orig += params.cam_right.xyz * (d.x * params.cam_eye.w)
                + params.cam_up.xyz * (d.y * params.cam_eye.w);
            dir = normalize(focus_pt - orig);
        }

        var throughput = vec3<f32>(1.0);
        var radiance = vec3<f32>(0.0);
        var hit_alpha = 0.0;
        var prev_bsdf_pdf = 0.0;
        var prev_specular = false;

        for (var bounce = 0u; bounce <= max_bounces; bounce++) {
            let hit = intersect_scene(orig, dir, 1e-4, 1e4);
            if !hit.hit {
                if bounce == 0u {
                    if transparent_bg {
                        hit_alpha = 0.0;
                    } else {
                        hit_alpha = 1.0;
                        radiance += throughput * eval_sky(dir, true);
                    }
                } else {
                    var mis = 1.0;
                    if !prev_specular && prev_bsdf_pdf > 0.0 && params.env_cdf.x >= 0.0 {
                        let pdf_env = env_pdf_dir(dir);
                        let a = prev_bsdf_pdf * prev_bsdf_pdf;
                        mis = a / max(a + pdf_env * pdf_env, 1e-8);
                    }
                    radiance += throughput * eval_sky(dir, false) * mis;
                }
                break;
            }

            let mat = materials[hit.mat_idx];
            let surf = eval_surface(mat, hit.uv, hit.pos);
            let n = perturb_hit_normal(hit, mat, surf.uv);

            if bounce == 0u {
                if !transparent_bg {
                    hit_alpha = 1.0;
                } else if mat.surface.x > 0.01 {
                    let ior = clamp(mat.surface.y, 1.0, 2.5);
                    let f0_g = pow((ior - 1.0) / (ior + 1.0), 2.0);
                    let ndv_g = clamp(dot(n, -dir), 0.0, 1.0);
                    let fr = f0_g + (1.0 - f0_g) * pow(1.0 - ndv_g, 5.0);
                    hit_alpha = clamp(max(1.0 - mat.surface.x, fr * 0.85 + 0.18), 0.12, 1.0);
                } else {
                    hit_alpha = clamp(mat.base_color.w, 0.0, 1.0);
                }
                g_ad += vec4<f32>(surf.albedo + surf.emissive, hit.t);
                g_nh += vec4<f32>(n, 1.0);
            } else if transparent_bg && mat.surface.x < 0.01 {
                hit_alpha = max(hit_alpha, clamp(mat.base_color.w, 0.0, 1.0));
            }

            if dot(surf.emissive, surf.emissive) > 0.0 {
                radiance += throughput * surf.emissive;
            }

            let view_dir = -dir;
            let ndv = max(dot(n, view_dir), 1e-4);

            if mat.surface.x < 0.85 || surf.roughness > 0.12 {
                let direct = eval_direct_lights(
                    hit.pos, n, hit.geom_n, view_dir, surf.albedo, mat, surf.metallic, surf.roughness, surf.sheen, &rng
                );
                radiance += throughput * direct;
            }

            if bounce == max_bounces {
                break;
            }

            if bounce >= 2u {
                let p_survive = clamp(max(throughput.x, max(throughput.y, throughput.z)), 0.12, 0.95);
                if rng_next(&rng) > p_survive {
                    break;
                }
                throughput /= p_survive;
            }

            // Glass dielectric refraction/reflection
            if mat.surface.x > 0.01 && rng_next(&rng) < mat.surface.x {
                let ior = clamp(mat.surface.y, 1.0, 2.5);
                let eta = select(ior, 1.0 / ior, hit.front_face);
                let f0_d = pow((ior - 1.0) / (ior + 1.0), 2.0);
                let fresnel = f0_d + (1.0 - f0_d) * pow(1.0 - ndv, 5.0);
                let cos_i = min(ndv, 1.0);
                let sin2_t = eta * eta * (1.0 - cos_i * cos_i);
                let micro_n = sample_ggx_normal(n, surf.roughness * 0.5, &rng);
                prev_specular = true;
                prev_bsdf_pdf = 0.0;
                if sin2_t > 1.0 || rng_next(&rng) < fresnel {
                    orig = hit.pos + hit.geom_n * 3e-4;
                    dir = normalize(reflect(dir, micro_n));
                } else {
                    let refr = refract(dir, micro_n, eta);
                    if dot(refr, refr) < 1e-6 {
                        orig = hit.pos + hit.geom_n * 3e-4;
                        dir = normalize(reflect(dir, micro_n));
                    } else {
                        orig = hit.pos - hit.geom_n * 3e-4;
                        dir = normalize(refr);
                        throughput *= mix(vec3<f32>(1.0), surf.albedo, 0.25);
                    }
                }
                continue;
            }

            let ior = clamp(mat.surface.y, 1.0, 2.5);
            let f0_d = pow((ior - 1.0) / (ior + 1.0), 2.0);
            let f0 = mix(vec3<f32>(f0_d), surf.albedo, surf.metallic);
            let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - ndv, 5.0);
            let spec_w = max(fresnel.x, max(fresnel.y, fresnel.z)) * (1.0 - surf.roughness * 0.55);
            let diff_w = (1.0 - surf.metallic) * max(max(surf.albedo.x, max(surf.albedo.y, surf.albedo.z)), 0.05);
            let spec_prob = max(clamp(spec_w / max(spec_w + diff_w, 1e-4), 0.08, 0.85), surf.metallic * 0.9);

            if rng_next(&rng) < spec_prob {
                let half_n = sample_ggx_normal(n, surf.roughness, &rng);
                let next_dir = normalize(reflect(dir, half_n));
                if dot(next_dir, hit.geom_n) <= 0.0 {
                    break;
                }
                let ndh = max(dot(n, half_n), 0.0);
                let hdv = max(dot(half_n, view_dir), 1e-4);
                let a = surf.roughness * surf.roughness;
                let a2 = a * a;
                let denom = ndh * ndh * (a2 - 1.0) + 1.0;
                let ndf = a2 / max(PI * denom * denom, 1e-5);
                prev_bsdf_pdf = max(spec_prob * ndf * ndh / (4.0 * hdv), 1e-4);
                prev_specular = surf.roughness < 0.06;
                throughput *= (fresnel * mix(1.0, surf.ao, 0.45)) / spec_prob;
                orig = hit.pos + hit.geom_n * 3e-4;
                dir = next_dir;
            } else {
                let next_dir = sample_cosine_hemisphere(n, &rng);
                let kd = (vec3<f32>(1.0) - fresnel) * (1.0 - surf.metallic);
                var sheen_boost = vec3<f32>(0.0);
                if surf.sheen > 0.01 {
                    let s_f = pow(1.0 - ndv, 4.0) * surf.sheen * 0.10 * (1.0 - surf.metallic);
                    sheen_boost = mix(surf.albedo, srgb_to_linear(mat.sheen_tint.xyz), 0.5) * s_f;
                }
                prev_bsdf_pdf = max((1.0 - spec_prob) * max(dot(next_dir, n), 0.0) / PI, 1e-4);
                prev_specular = false;
                throughput *= ((kd * surf.albedo + sheen_boost) * surf.ao) / max(1.0 - spec_prob, 0.15);
                orig = hit.pos + hit.geom_n * 3e-4;
                dir = next_dir;
            }
        }

        let peak = max(radiance.x, max(radiance.y, radiance.z));
        let clamped = select(radiance, radiance * (18.0 / peak), peak > 18.0);
        hdr_sum += vec4<f32>(clamped, hit_alpha);
    }

    // On the final batch, normalize accumulated sums to per-pixel averages for denoise / readback
    if sample_offset + sample_count >= params.dims.z {
        let inv_s = 1.0 / f32(max(params.dims.z, 1u));
        hdr_sum = vec4<f32>(hdr_sum.xyz * inv_s, clamp(hdr_sum.w * inv_s, 0.0, 1.0));
        if g_nh.w > 0.5 {
            let inv_h = 1.0 / g_nh.w;
            g_ad = g_ad * inv_h;
            let avg_n = g_nh.xyz * inv_h;
            g_nh = vec4<f32>(select(vec3<f32>(0.0, 1.0, 0.0), normalize(avg_n), dot(avg_n, avg_n) > 1e-6), 1.0);
        }
    }

    accum_hdr[pixel_id] = hdr_sum;
    guides[pixel_id] = GpuGuideAov(g_ad, g_nh);
}
