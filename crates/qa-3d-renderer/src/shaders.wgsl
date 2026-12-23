// QuickAgent 建模工厂 — Modern PBR Renderer:
// 4× MSAA + Dual-Radius SSAO + Micro-Surface Bump Normals + Indoor Studio Window IBL
// + Warm Bounce Light + Botanical Subsurface Scattering + Imported GLB Image Texture Support.

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,      // .xyz = eye, .w = shading_mode (0=wire, 1=clay, 2=mat, 3=rendered)
    sky_top: vec4<f32>,         // .xyz = sky top, .w = ambient_intensity
    sky_horizon: vec4<f32>,     // .xyz = sky horizon, .w = light_count
    render_flags: vec4<f32>,    // .x = target_is_srgb, .y = inv_w, .z = inv_h
    light_pos_dir: array<vec4<f32>, 4>,
    light_color_int: array<vec4<f32>, 4>,
};

struct ObjectUniforms {
    model: mat4x4<f32>,
    normal_mat: mat4x4<f32>,
    base_color: vec4<f32>,
    pbr_params: vec4<f32>,      // .x = metallic, .y = roughness, .z = tex_id, .w = uv_scale
    emissive_sel: vec4<f32>,    // .xyz = emissive, .w = selected (0.0 or 1.0)
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var<storage, read> objects: array<ObjectUniforms>;
@group(0) @binding(2) var shadow_map: texture_depth_2d;
@group(0) @binding(3) var shadow_sampler: sampler_comparison;
@group(0) @binding(4) var ssao_tex: texture_2d<f32>;
@group(0) @binding(5) var ssao_sampler: sampler;

// Per-object imported GLB baseColor image texture (binds 1×1 white fallback when unused)
@group(1) @binding(0) var albedo_tex: texture_2d<f32>;
@group(1) @binding(1) var albedo_sampler: sampler;

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = clamped * 12.92;
    let hi = 1.055 * pow(clamped, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(hi, lo, clamped <= vec3<f32>(0.0031308));
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = clamped / 12.92;
    let hi = pow((clamped + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, clamped <= vec3<f32>(0.04045));
}

// ── 1. Sky Backdrop ──────────────────────────────────────────────────────────

struct SkyOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) vid: u32) -> SkyOut {
    var pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0)
    );
    let p = pts[vid];
    var out: SkyOut;
    out.clip_pos = vec4<f32>(p, 0.9999, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let mode = u32(frame.camera_pos.w + 0.5);
    if mode == 0u {
        return vec4<f32>(0.11, 0.13, 0.16, 1.0);
    }
    let t = clamp(1.0 - in.uv.y, 0.0, 1.0);
    let col = mix(frame.sky_horizon.xyz, frame.sky_top.xyz, pow(t, 0.85));
    return vec4<f32>(col, 1.0);
}

// ── 2. Shadow Map Depth Pass ─────────────────────────────────────────────────

struct VertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

@vertex
fn vs_shadow(in: VertexIn, @builtin(instance_index) inst: u32) -> @builtin(position) vec4<f32> {
    let obj = objects[inst];
    let world_pos = obj.model * vec4<f32>(in.pos, 1.0);
    return frame.light_view_proj * world_pos;
}

// ── 3. Main 4× MSAA Modern PBR Pass ──────────────────────────────────────────

struct MainOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) @interpolate(flat) obj_idx: u32,
};

@vertex
fn vs_main(in: VertexIn, @builtin(instance_index) inst: u32) -> MainOut {
    let obj = objects[inst];
    let wp = obj.model * vec4<f32>(in.pos, 1.0);
    let wn = normalize((obj.normal_mat * vec4<f32>(in.normal, 0.0)).xyz);
    var out: MainOut;
    out.clip_pos = frame.view_proj * wp;
    out.world_pos = wp.xyz;
    out.world_normal = wn;
    out.uv = in.uv;
    out.obj_idx = inst;
    return out;
}

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q += dot(q, q + 45.32);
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

fn fbm(p_in: vec2<f32>) -> f32 {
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

struct SurfaceEval {
    albedo_srgb: vec3<f32>,
    roughness_delta: f32,
    height: f32,
    bump_strength: f32,
    sheen: f32,
    sss: f32,
};

fn eval_procedural_surface(
    tex_id: u32,
    base_col: vec3<f32>,
    uv_in: vec2<f32>,
    world_pos: vec3<f32>,
    uv_scale: f32
) -> SurfaceEval {
    let uv = uv_in * uv_scale;
    var out = SurfaceEval(base_col, 0.0, 0.0, 0.0, 0.0, 0.0);

    if tex_id == 1u {
        // WoodOak: fwidth-bandlimited oak cathedral grain & plank seams (zero shallow-angle aliasing)
        let p = vec2<f32>(world_pos.x * 2.3, world_pos.z * 13.0);
        let warp = fbm(vec2<f32>(p.x * 1.35, p.y * 0.34)) * 2.15;
        let rings = sin(p.y * 2.85 + warp * 4.3) * 0.5 + 0.5;
        let pores = noise2(vec2<f32>(world_pos.x * 22.0, world_pos.z * 64.0));
        let plank_pos = (world_pos.z + 2.0) * 7.5;
        let plank = floor(plank_pos);
        let fw_plank = max(fwidth(plank_pos) * 1.4, 0.045);
        let f_plank = fract(plank_pos);
        let seam = smoothstep(0.0, fw_plank, f_plank) * smoothstep(1.0, 1.0 - fw_plank, f_plank);
        let plank_tint = (hash21(vec2<f32>(plank, 3.1)) - 0.5) * 0.070;
        let grain = (mix(0.85, 1.08, rings * 0.72 + pores * 0.28) + plank_tint) * mix(0.91, 1.0, seam);
        out.albedo_srgb = clamp(base_col * grain, vec3<f32>(0.0), vec3<f32>(1.0));
        out.height = rings * 0.45 + pores * 0.35 + seam * 0.20;
        out.bump_strength = 0.005;
        out.roughness_delta = mix(0.08, -0.06, rings) + (1.0 - seam) * 0.14;
        return out;
    }
    if tex_id == 2u {
        // OfficeCarpet: dense multi-scale speckled salt-and-pepper office carpet + tactile bump + wool sheen
        let p = world_pos.xz * 18.0;
        let broad = fbm(p * 0.55);
        let tuft1 = noise2(p * 3.1 + vec2<f32>(4.1, 8.7));
        let tuft2 = noise2(p * 7.6 + vec2<f32>(13.2, 2.9));
        let dist_fade = clamp(1.0 - length(frame.camera_pos.xyz - world_pos) * 0.12, 0.30, 1.0);
        let grain = mix(0.5, tuft1 * 0.55 + tuft2 * 0.45, dist_fade);
        let fleck = mix(0.72, 1.28, broad * 0.38 + grain * 0.62);
        out.albedo_srgb = clamp(base_col * fleck, vec3<f32>(0.0), vec3<f32>(1.0));
        out.height = tuft1 * 0.6 + tuft2 * 0.4;
        out.bump_strength = 0.014 * dist_fade;
        out.roughness_delta = 0.04;
        out.sheen = 0.20;
        return out;
    }
    if tex_id == 3u {
        // Terracotta: warm wheel-thrown matte clay pot with soft mineral mottling & subtle rim relief
        let ribs = sin(uv_in.y * 42.0) * 0.5 + 0.5;
        let clay_mottle = fbm(uv_in * 7.5);
        let micro_sand = noise2(uv_in * 24.0);
        let dusty_rim = smoothstep(0.72, 0.94, uv_in.y) * 0.10;
        let belly_warm = smoothstep(0.0, 0.20, uv_in.y) * smoothstep(1.0, 0.85, uv_in.y);
        let shade = mix(0.86, 1.10, clay_mottle * 0.70 + micro_sand * 0.18 + ribs * 0.12) * mix(0.88, 1.04, belly_warm);
        out.albedo_srgb = clamp(mix(base_col * shade, vec3<f32>(0.80, 0.65, 0.52), dusty_rim), vec3<f32>(0.0), vec3<f32>(1.0));
        out.height = clay_mottle * 0.65 + ribs * 0.25 + micro_sand * 0.10;
        out.bump_strength = 0.008;
        out.roughness_delta = (1.0 - clay_mottle) * 0.10;
        out.sheen = 0.08;
        return out;
    }
    if tex_id == 4u {
        // LeafVein: glossy deep botanical leaves with delicate veins + waxy cuticle + translucent SSS
        let cx = abs(uv_in.x - 0.5) * 2.0;
        let v = uv_in.y;
        let midrib = exp(-cx * 15.0) * (1.0 - v * 0.60);
        let lat_wave = abs(sin((v * 7.8 - cx * 3.4) * 3.14159));
        let lat_vein = pow(1.0 - lat_wave, 5.5) * (1.0 - cx * 0.55) * smoothstep(0.04, 0.22, v);
        let vein = clamp(midrib * 0.80 + lat_vein * 0.45, 0.0, 1.0);
        let edge_dark = mix(1.0, 0.70, smoothstep(0.58, 1.0, cx));
        let blade = base_col * edge_dark * (0.86 + 0.16 * fbm(uv_in * 6.0));
        let vein_col = vec3<f32>(0.62, 0.80, 0.44);
        out.albedo_srgb = mix(blade, vein_col, vein * 0.62);
        out.height = vein * 0.80 + fbm(uv_in * 8.0) * 0.20;
        out.bump_strength = 0.005;
        out.roughness_delta = mix(-0.10, 0.08, vein);
        out.sss = 0.50;
        return out;
    }
    if tex_id == 5u {
        // ForestWallpaper: rich dappled golden pine woodland photo look
        let u = uv_in.x;
        let v = 1.0 - uv_in.y;
        let sky = mix(vec3<f32>(0.94, 0.90, 0.72), vec3<f32>(0.50, 0.70, 0.88), clamp((v - 0.42) * 2.0, 0.0, 1.0));
        let canopy_n = fbm(vec2<f32>(u * 14.0, v * 10.0));
        let foliage = mix(vec3<f32>(0.11, 0.24, 0.08), vec3<f32>(0.40, 0.50, 0.18), canopy_n);
        var col = mix(foliage, sky, smoothstep(0.45, 0.94, v) * (0.35 + 0.65 * noise2(vec2<f32>(u * 7.5, v * 5.0))));
        let trail_center = 0.52 + (0.35 - v) * 0.35;
        let on_trail = exp(-pow((u - trail_center) * 4.8, 2.0));
        let ground = mix(vec3<f32>(0.18, 0.25, 0.10), vec3<f32>(0.62, 0.46, 0.28), on_trail * 0.88);
        col = mix(ground, col, smoothstep(0.25, 0.40, v));
        // Multi-depth soft trunks (background + foreground)
        for (var layer = 0; layer < 2; layer++) {
            let freq = select(9.0, 14.0, layer == 1);
            let phase = select(0.19, 0.63, layer == 1);
            let tg = fract(u * freq + phase);
            let tid = floor(u * freq + phase);
            let tw = (select(0.085, 0.055, layer == 1)) + hash21(vec2<f32>(tid, f32(layer) + 2.0)) * 0.06;
            let td = abs(tg - 0.5);
            let mask = (1.0 - smoothstep(tw - 0.03, tw + 0.03, td)) * smoothstep(0.18, 0.30, v);
            let tc = vec3<f32>(0.22, 0.16, 0.11) * (0.68 + 0.55 * hash21(vec2<f32>(tid, 7.0)));
            col = mix(col, tc, mask * select(0.84, 0.52, layer == 1));
        }
        let sun = exp(-length((vec2<f32>(u, v) - vec2<f32>(0.52, 0.68)) * vec2<f32>(2.2, 2.6)));
        out.albedo_srgb = clamp(col + vec3<f32>(0.42, 0.32, 0.14) * sun, vec3<f32>(0.0), vec3<f32>(1.0));
        return out;
    }
    if tex_id == 6u {
        // FrostedWindow: luminous sunlit frosted glass with dreamy bokeh outdoor greenery
        let bokeh = fbm(vec2<f32>(world_pos.z * 0.85, world_pos.y * 0.85));
        let tree_tint = fbm(vec2<f32>(world_pos.z * 1.4 + 2.0, world_pos.y * 1.2));
        let leaf_blur = mix(vec3<f32>(0.80, 0.84, 0.77), vec3<f32>(1.0, 0.99, 0.96), smoothstep(0.22, 0.78, bokeh));
        let daylight = mix(leaf_blur, vec3<f32>(1.0, 0.99, 0.95), smoothstep(0.35, 0.85, tree_tint) * 0.65);
        let sun_glow = smoothstep(0.1, 2.5, world_pos.y) * 0.16;
        out.albedo_srgb = clamp(daylight + vec3<f32>(sun_glow), vec3<f32>(0.0), vec3<f32>(1.0));
        return out;
    }
    if tex_id == 7u {
        // BrushedMetal: ultra-clean silky brushed aluminum/chrome
        let brush = noise2(vec2<f32>(uv.x * 12.0, uv.y * 2.0));
        out.albedo_srgb = clamp(base_col * mix(0.96, 1.04, brush), vec3<f32>(0.0), vec3<f32>(1.0));
        out.roughness_delta = (brush - 0.5) * 0.05;
        return out;
    }
    if tex_id == 8u {
        // Anti-aliased Checkerboard
        let fw = max(fwidth(uv), vec2<f32>(0.002));
        let i = abs(fract(uv * 0.5 - 0.25) - 0.5) * 4.0 - 1.0;
        let check = smoothstep(-fw.x, fw.x, i.x) * smoothstep(-fw.y, fw.y, i.y)
            + (1.0 - smoothstep(-fw.x, fw.x, i.x)) * (1.0 - smoothstep(-fw.y, fw.y, i.y));
        out.albedo_srgb = mix(base_col * 0.74, base_col * 1.04, clamp(check, 0.0, 1.0));
        return out;
    }
    if tex_id == 9u {
        // MeshFabric: breathable ergonomic chair mesh weave with subtle micro-pores & soft sheen
        let cell = fract(uv);
        let hole = smoothstep(0.18, 0.42, length(cell - vec2<f32>(0.5)));
        let weave = sin(uv.x * 6.28318) * sin(uv.y * 6.28318) * 0.5 + 0.5;
        let dist_fade = clamp(1.0 - length(frame.camera_pos.xyz - world_pos) * 0.16, 0.25, 1.0);
        let shade = mix(0.76, 1.12, mix(0.5, hole * 0.7 + weave * 0.3, dist_fade));
        out.albedo_srgb = clamp(base_col * shade, vec3<f32>(0.0), vec3<f32>(1.0));
        out.height = hole * 0.65 + weave * 0.35;
        out.bump_strength = 0.009 * dist_fade;
        out.sheen = 0.28;
        return out;
    }
    return out;
}

// Physically-scaled screen-space derivative bump mapping (clamped to prevent aliasing sparkles)
fn perturb_normal_from_height(n: vec3<f32>, world_pos: vec3<f32>, height: f32, strength: f32) -> vec3<f32> {
    if strength <= 0.0001 {
        return n;
    }
    let dp1 = dpdx(world_pos);
    let dp2 = dpdy(world_pos);
    let dh1 = dpdx(height);
    let dh2 = dpdy(height);
    let r1 = cross(dp2, n);
    let r2 = cross(n, dp1);
    let det = dot(dp1, r1);
    if abs(det) < 1e-8 {
        return n;
    }
    let grad = (r1 * dh1 + r2 * dh2) * (strength / det);
    let g_len = length(grad);
    let max_tilt = 0.26;
    let clamped_grad = select(grad, grad * (max_tilt / g_len), g_len > max_tilt);
    return normalize(n - clamped_grad);
}

// Analytic Physical Indoor Studio & Tall Sunlit Window HDRI Environment Reflection (IBL)
fn sample_room_ibl(dir: vec3<f32>, roughness: f32) -> vec3<f32> {
    let d = normalize(dir);
    let sky_l = srgb_to_linear(frame.sky_top.xyz);
    let wall_l = srgb_to_linear(vec3<f32>(0.86, 0.86, 0.84));
    let floor_l = srgb_to_linear(vec3<f32>(0.24, 0.23, 0.22));
    let desk_bounce_l = srgb_to_linear(vec3<f32>(0.72, 0.54, 0.34));

    // Base vertical studio gradient (floor -> wall -> ceiling)
    var env = mix(floor_l, wall_l, smoothstep(-0.35, 0.15, d.y));
    env = mix(env, sky_l * 1.15, smoothstep(0.15, 0.78, d.y));

    // Tall sunlit frosted window panel on the -X side (bright HDR area reflection!)
    let win_sharp = mix(8.0, 1.4, roughness);
    let win_x = smoothstep(-0.15, -0.78, d.x);
    let win_y = smoothstep(-0.25, 0.15, d.y) * smoothstep(0.95, 0.35, d.y);
    let win_z = smoothstep(0.95, 0.15, abs(d.z));
    let win_mask = pow(clamp(win_x * win_y * win_z, 0.0, 1.0), 1.0 / max(roughness * 2.2 + 0.55, 0.55));
    // Subtle dark window mullion reflection strips on crisp chrome
    let mullion_ref = 1.0 - (1.0 - roughness) * 0.45 * exp(-pow((d.z + 0.18) * win_sharp, 2.0));
    env += vec3<f32>(2.4, 2.34, 2.18) * win_mask * mullion_ref * mix(1.0, 0.55, roughness);

    // Subtle warm bounce from the sunlit natural-oak desk below
    let bounce_mask = smoothstep(0.2, -0.65, d.y) * smoothstep(-0.8, 0.4, d.x);
    env = mix(env, desk_bounce_l * 0.72, bounce_mask * 0.38);

    // Overhead soft studio fill panel
    let top_panel = pow(max(d.y, 0.0), mix(12.0, 2.0, roughness));
    env += vec3<f32>(0.55, 0.58, 0.62) * top_panel * mix(0.85, 0.35, roughness);

    return env;
}

// 16-tap rotated Poisson disk PCF soft shadows
fn sample_shadow_pcf(world_pos: vec3<f32>, world_normal: vec3<f32>, light_dir: vec3<f32>, frag_xy: vec2<f32>) -> f32 {
    let ndotl = max(dot(world_normal, light_dir), 0.0);
    let bias_world = world_pos + world_normal * (0.005 + 0.014 * (1.0 - ndotl));
    let lp = frame.light_view_proj * vec4<f32>(bias_world, 1.0);
    let ndc = lp.xyz / lp.w;
    let suv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if suv.x < 0.01 || suv.x > 0.99 || suv.y < 0.01 || suv.y > 0.99 || ndc.z < 0.0 || ndc.z > 1.0 {
        return 1.0;
    }
    var disk = array<vec2<f32>, 16>(
        vec2<f32>(-0.94201624, -0.39906216), vec2<f32>(0.94558609, -0.76890725),
        vec2<f32>(-0.09418410, -0.92938870), vec2<f32>(0.34495938, 0.29387760),
        vec2<f32>(-0.91588581, 0.45771432), vec2<f32>(-0.81544232, -0.87912464),
        vec2<f32>(-0.38277543, 0.27676845), vec2<f32>(0.97484398, 0.75648379),
        vec2<f32>(0.44323325, -0.97511554), vec2<f32>(0.53742981, -0.47373420),
        vec2<f32>(-0.26496911, -0.41893023), vec2<f32>(0.79197514, 0.19090188),
        vec2<f32>(-0.24188840, 0.99706507), vec2<f32>(-0.81409955, 0.91437590),
        vec2<f32>(0.19984126, 0.78641367), vec2<f32>(0.14383161, -0.14100790)
    );
    let ang = fract(52.9829189 * fract(dot(frag_xy, vec2<f32>(0.06711056, 0.00583715)))) * 6.2831853;
    let ca = cos(ang);
    let sa = sin(ang);
    // Wider penumbra radius mimics a large sunlit window rather than a tiny pinhole laser
    let radius = 3.6 / 2048.0;
    var sum = 0.0;
    for (var i = 0; i < 16; i++) {
        let d = disk[i];
        let rot = vec2<f32>(d.x * ca - d.y * sa, d.x * sa + d.y * ca);
        sum += textureSampleCompare(shadow_map, shadow_sampler, suv + rot * radius, ndc.z - 0.0010);
    }
    return sum / 16.0;
}

fn distribution_ggx(ndoth: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    return a2 / max(3.14159265 * denom * denom, 0.0001);
}

fn geometry_smith(ndotv: f32, ndotl: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) / 8.0;
    let gv = ndotv / (ndotv * (1.0 - k) + k);
    let gl = ndotl / (ndotl * (1.0 - k) + k);
    return gv * gl;
}

// ACES Narkowicz with crisp photographic highlight roll-off
fn aces_tonemap(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: MainOut) -> @location(0) vec4<f32> {
    let obj = objects[in.obj_idx];
    let mode = u32(frame.camera_pos.w + 0.5);
    let geom_n = normalize(in.world_normal);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let geom_ndotv = max(dot(geom_n, v), 0.001);

    if mode == 0u {
        let rim = pow(1.0 - geom_ndotv, 2.0);
        var col = vec3<f32>(0.14, 0.16, 0.20) + vec3<f32>(0.10) * rim;
        if obj.emissive_sel.w > 0.5 {
            col = mix(col, vec3<f32>(0.98, 0.56, 0.14), 0.35);
        }
        return vec4<f32>(col, 1.0);
    }

    // Sample screen-space blurred dual-radius SSAO
    let screen_uv = clamp(in.clip_pos.xy * vec2<f32>(frame.render_flags.y, frame.render_flags.z), vec2<f32>(0.001), vec2<f32>(0.999));
    let ssao = textureSample(ssao_tex, ssao_sampler, screen_uv).r;

    // Combine base color with imported GLB image texture (1×1 white when unused) & procedural surface
    let tex_sample = textureSample(albedo_tex, albedo_sampler, in.uv * obj.pbr_params.w);
    let base_rgb = obj.base_color.xyz * tex_sample.rgb;
    let tex_id = u32(obj.pbr_params.z + 0.5);
    let surf = eval_procedural_surface(tex_id, base_rgb, in.uv, in.world_pos, obj.pbr_params.w);

    let albedo_srgb = select(surf.albedo_srgb, vec3<f32>(0.76, 0.77, 0.79), mode == 1u);
    let albedo = srgb_to_linear(albedo_srgb);

    if mode == 2u {
        let hemi = mix(0.55, 1.0, geom_n.y * 0.5 + 0.5) * mix(0.55, 1.0, ssao);
        var col = albedo * hemi + obj.emissive_sel.xyz;
        if obj.emissive_sel.w > 0.5 {
            let rim = pow(1.0 - geom_ndotv, 2.6);
            col = mix(col, vec3<f32>(1.0, 0.52, 0.08), rim * 0.85);
        }
        return vec4<f32>(linear_to_srgb(aces_tonemap(col)), 1.0);
    }

    // Perturb shading normal with procedural micro-surface bump map (disabled in clay mode)
    let n = select(
        perturb_normal_from_height(geom_n, in.world_pos, surf.height, surf.bump_strength),
        geom_n,
        mode == 1u
    );
    let ndotv = max(dot(n, v), 0.001);

    // Specular anti-aliasing floor
    let dndx = dpdx(geom_n);
    let dndy = dpdy(geom_n);
    let geom_var = clamp(dot(dndx, dndx) + dot(dndy, dndy), 0.0, 0.22);
    let metallic = select(obj.pbr_params.x, 0.0, mode == 1u);
    let base_rough = select(clamp(obj.pbr_params.y + surf.roughness_delta, 0.06, 0.98), 0.62, mode == 1u);
    let roughness = clamp(sqrt(base_rough * base_rough + geom_var * 0.30), 0.06, 0.99);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);

    let light_count = min(u32(frame.sky_horizon.w + 0.5), 4u);
    var lo = vec3<f32>(0.0);

    for (var i = 0u; i < light_count; i++) {
        let l_pd = frame.light_pos_dir[i];
        let l_ci = frame.light_color_int[i];
        var l_dir = normalize(l_pd.xyz);
        var atten = 1.0;
        if l_pd.w > 0.5 {
            let to_l = l_pd.xyz - in.world_pos;
            let dist = max(length(to_l), 0.1);
            l_dir = to_l / dist;
            atten = 1.0 / (1.0 + 0.35 * dist * dist);
        }
        let ndotl = max(dot(n, l_dir), 0.0);
        let radiance = l_ci.xyz * l_ci.w * atten;

        // Translucent botanical Subsurface Scattering (SSS) when sunlight backlights leaves
        if surf.sss > 0.01 && mode != 1u && i == 0u {
            let back_light = pow(clamp(dot(v, -l_dir + n * 0.35), 0.0, 1.0), 2.5) * 0.55 + max(dot(-n, l_dir), 0.0) * 0.35;
            lo += albedo * vec3<f32>(1.15, 1.30, 0.55) * radiance * back_light * surf.sss * 0.45;
        }

        if ndotl <= 0.0 {
            continue;
        }
        var shadow = 1.0;
        if i == 0u && l_pd.w < 0.5 {
            shadow = sample_shadow_pcf(in.world_pos, geom_n, l_dir, in.clip_pos.xy);
        }

        let h = normalize(v + l_dir);
        let ndoth = max(dot(n, h), 0.0);
        let hdotv = max(dot(h, v), 0.0);
        let ndf = distribution_ggx(ndoth, roughness);
        let g = geometry_smith(ndotv, ndotl, roughness);
        let fresnel = f0 + (1.0 - f0) * pow(1.0 - hdotv, 5.0);
        let spec = (ndf * g * fresnel) / max(4.0 * ndotv * ndotl, 0.001);
        let kd = (vec3<f32>(1.0) - fresnel) * (1.0 - metallic);
        // Micro-shadowing from SSAO softly attenuates direct light inside tight crevices
        let micro_shadow = mix(0.65, 1.0, ssao);
        lo += (kd * albedo / 3.14159265 + spec) * radiance * ndotl * mix(0.20, 1.0, shadow) * micro_shadow;
    }

    // Physical Indoor Studio Window IBL (Diffuse Irradiance + Glossy Specular Reflection)
    let refl_dir = reflect(-v, n);
    let fresnel_ibl = f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(1.0 - ndotv, 5.0);
    let kd_ibl = (vec3<f32>(1.0) - fresnel_ibl) * (1.0 - metallic);

    let irr_env = sample_room_ibl(n, 0.92);
    let spec_env = sample_room_ibl(refl_dir, roughness);
    // Specular occlusion (Lagarde formula) prevents glossy corners from glowing unrealistically
    let spec_ao = clamp(pow(ndotv + ssao, exp2(-16.0 * roughness - 1.0)) - 1.0 + ssao, 0.0, 1.0);

    // Subtle velvet/fabric grazing sheen for carpet, mesh backrest, and terracotta
    let sheen_col = vec3<f32>(0.90, 0.92, 0.95) * pow(1.0 - ndotv, 4.0) * surf.sheen * ssao * 0.35;

    let ibl_diffuse = kd_ibl * albedo * irr_env * ssao * (frame.sky_top.w * 1.18);
    let ibl_spec = fresnel_ibl * spec_env * spec_ao * mix(0.95, 0.25, roughness);

    // Warm indirect oak desk bounce onto nearby back wall / monitor / props
    let desk_prox = exp(-length(in.world_pos - vec3<f32>(0.0, 0.80, -0.34)) * 1.15);
    let bounce_warm = vec3<f32>(0.24, 0.16, 0.08) * desk_prox * max(dot(n, normalize(vec3<f32>(0.0, -0.7, 0.7))), 0.0) * ssao * 0.45;

    let screen_glow = select(vec3<f32>(0.0), albedo * 0.92, tex_id == 5u && mode != 1u);
    var color = ibl_diffuse + ibl_spec + sheen_col + bounce_warm * albedo + lo + obj.emissive_sel.xyz + screen_glow;

    if obj.emissive_sel.w > 0.5 {
        let rim = pow(1.0 - geom_ndotv, 2.5);
        color = mix(color, vec3<f32>(1.0, 0.48, 0.06) * 1.30, rim * 0.72);
    }

    return vec4<f32>(linear_to_srgb(aces_tonemap(color)), obj.base_color.w);
}

// ── 4. 3D Grid, Wireframe & Transform Gizmo Line Pass (4× MSAA) ──────────────

struct LineIn {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct LineOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_line(in: LineIn) -> LineOut {
    var out: LineOut;
    out.clip_pos = frame.view_proj * vec4<f32>(in.pos, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    return in.color;
}
