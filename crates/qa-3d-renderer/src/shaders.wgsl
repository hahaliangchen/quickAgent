// QuickAgent 建模工厂 — Modern PBR Renderer:
// 4× MSAA + Dual-Radius SSAO + Micro-Surface Bump Normals + Indoor Studio Window IBL
// + Botanical Subsurface Scattering + Imported GLB Image Texture Support.

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,      // .xyz = eye, .w = shading_mode (0=wire, 1=clay, 2=mat, 3=rendered)
    sky_top: vec4<f32>,         // .xyz = sky top, .w = ambient_intensity
    sky_horizon: vec4<f32>,     // .xyz = sky horizon, .w = light_count
    render_flags: vec4<f32>,    // .x = target_is_srgb, .y = inv_w, .z = inv_h
    light_pos_dir: array<vec4<f32>, 8>,
    light_color_int: array<vec4<f32>, 8>,
    shadow_params: vec4<f32>, // light index + 1 (0 = disabled), texel size, depth span, texel / span
    inv_vp: mat4x4<f32>,
    env: vec4<f32>, // cos, sin, last mip (negative if absent), bounce strength
    irradiance: array<vec4<f32>, 9>,
    panel_vp: mat4x4<f32>,
    panel_center: vec4<f32>,
    panel_normal: vec4<f32>,
    panel_emission: vec4<f32>,
    photo_flags: vec4<f32>, // .x = transparent_bg, .y = exposure_mul, .z = tone_mapping, .w = shadow_catcher_enabled
    catcher: vec4<f32>,     // .x = ground_y, .y = scene_radius, .zw = reserved
};

struct ObjectUniforms {
    model: mat4x4<f32>,
    normal_mat: mat4x4<f32>,
    base_color: vec4<f32>,
    pbr_params: vec4<f32>,      // .x = metallic, .y = roughness, .z = tex_id, .w = uv_scale
    emissive_sel: vec4<f32>,    // .xyz = emissive, .w = selected (0.0 or 1.0)
    map_params: vec4<f32>,      // normal scale (0 if absent), AO strength, presence bits, alpha_cutoff
    surface_params: vec4<f32>,  // .x = transmission, .y = ior, .z = anisotropy, .w = sheen
    uv_xform: vec4<f32>,        // .xy = uv_offset, .z = cos(rot), .w = sin(rot)
    sheen_aniso: vec4<f32>,     // .xyz = sheen_tint, .w = aniso_rot_rad
    coat_params: vec4<f32>,     // .x = clearcoat, .y = clearcoat_roughness, .zw = reserved
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var<storage, read> objects: array<ObjectUniforms>;
@group(0) @binding(2) var shadow_map: texture_depth_2d;
@group(0) @binding(3) var shadow_sampler: sampler_comparison;
@group(0) @binding(4) var ssao_tex: texture_2d<f32>;
@group(0) @binding(5) var ssao_sampler: sampler;

// Hardware decodes base color and emission from sRGB. ORM and normals are UNORM.
@group(1) @binding(0) var albedo_tex: texture_2d<f32>;
@group(1) @binding(1) var normal_tex: texture_2d<f32>;
@group(1) @binding(2) var metallic_roughness_tex: texture_2d<f32>;
@group(1) @binding(3) var occlusion_tex: texture_2d<f32>;
@group(1) @binding(4) var emissive_tex: texture_2d<f32>;
@group(1) @binding(5) var albedo_sampler: sampler;

@group(0) @binding(6) var panorama: texture_2d<f32>;
@group(0) @binding(7) var longitude: sampler;
@group(0) @binding(8) var panel_depth: texture_depth_2d;

fn rotated(d: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(d.x*frame.env.x - d.z*frame.env.y, d.y, d.z*frame.env.x + d.x*frame.env.y);
}

fn hdr(d: vec3<f32>, roughness: f32) -> vec3<f32> {
    let r = rotated(d);
    let uv = vec2<f32>(atan2(r.z, r.x) / 6.2831853 + 0.5, acos(clamp(r.y,-1.0,1.0)) / 3.14159265);
    return textureSampleLevel(panorama, longitude, uv, roughness * frame.env.z).rgb;
}

fn diffuse_hdr(normal: vec3<f32>) -> vec3<f32> {
    let n = rotated(normal);
    let s = frame.irradiance;
    let c = s[0] + s[1]*n.x + s[2]*n.y + s[3]*n.z + s[4]*n.x*n.y + s[5]*n.y*n.z
        + s[6]*n.z*n.x + s[7]*(n.x*n.x-n.z*n.z) + s[8]*(3.0*n.y*n.y-1.0);
    return max(c.rgb, vec3<f32>(0.0));
}

fn panel_visibility(pos: vec3<f32>, normal: vec3<f32>, l: vec3<f32>) -> f32 {
    if frame.panel_normal.w < 0.5 { return 1.0; }
    let slope = 1.0 - clamp(dot(normal,l),0.0,1.0);
    let p = frame.panel_vp * vec4<f32>(pos + normal * (0.00045 + 0.002 * slope), 1.0);
    if p.w <= 0.0 { return 0.0; }
    let ndc = p.xyz / p.w;
    if any(abs(ndc.xy) > vec2<f32>(1.0)) || ndc.z < 0.0 || ndc.z > 1.0 { return 1.0; }
    let uv = ndc.xy * vec2<f32>(0.5,-0.5) + 0.5;
    return textureSampleCompareLevel(panel_depth, shadow_sampler, uv, ndc.z);
}

// Bound the influence of a tiny HDR highlight on a partially covered pixel.
// Inverted in sample_ssaa after both the hardware and spatial resolves. Use
// a single weight for RGB to preserve hue, never average sRGB bytes.
fn pack_radiance(rgb: vec3<f32>) -> vec3<f32> {
    let peak = max(max(rgb.r, rgb.g), rgb.b);
    return rgb / (1.0 + 6.0 * peak);
}

// The sky, wireframe and editor overlays are specified in display sRGB.
// Match the active tone-mapping curve (0=ACES, 1=AgX, 2=PBR Neutral).
fn display_to_scene(srgb: vec3<f32>) -> vec3<f32> {
    let y = srgb_to_linear(srgb);
    let tm = u32(frame.photo_flags.z + 0.5);
    let exp_mul = max(frame.photo_flags.y, 1e-4);
    var lin = y;
    if tm == 0u {
        let a = 2.51 - 2.43 * y;
        let b = 0.03 - 0.59 * y;
        lin = (sqrt(max(b * b + 0.56 * a * y, vec3<f32>(0.0))) - b) / max(2.0 * a, vec3<f32>(1e-4));
    } else if tm == 2u {
        // Approximate inverse of Khronos PBR Neutral for display colors below shoulder
        lin = y + vec3<f32>(0.04) * smoothstep(vec3<f32>(0.0), vec3<f32>(0.12), y);
    }
    return pack_radiance(max(lin / exp_mul, vec3<f32>(0.0)));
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
    if frame.photo_flags.x > 0.5 {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let mode = u32(frame.camera_pos.w + 0.5);
    if mode == 0u {
        return vec4<f32>(display_to_scene(vec3<f32>(0.11, 0.13, 0.16)), 1.0);
    }
    let ndc = in.uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    let a = frame.inv_vp * vec4<f32>(ndc, 0.0, 1.0);
    let b = frame.inv_vp * vec4<f32>(ndc, 1.0, 1.0);
    let ray_o = a.xyz / a.w;
    let ray_d = normalize(b.xyz / b.w - ray_o);
    var bg_col: vec3<f32>;
    if frame.env.z >= 0.0 && mode == 3u {
        let bg_scale = select(max(frame.sky_top.w, 0.85), 0.0, frame.sky_top.w <= 0.001);
        bg_col = pack_radiance(hdr(ray_d, 0.08) * bg_scale);
    } else {
        let t = clamp(1.0 - in.uv.y, 0.0, 1.0);
        let col = mix(frame.sky_horizon.xyz, frame.sky_top.xyz, pow(t, 0.85));
        bg_col = display_to_scene(col);
    }
    // Optional infinite studio shadow-catcher ground plane beneath scene bounds.
    if frame.photo_flags.w > 0.5 && mode != 0u && ray_d.y < -0.001 {
        let t_hit = (frame.catcher.x - ray_o.y) / ray_d.y;
        if t_hit > 0.0 && t_hit < 60.0 {
            let gp = ray_o + ray_d * t_hit;
            let rad = max(frame.catcher.y * 3.8, 2.5);
            let dist_xz = length(gp.xz);
            let fade = 1.0 - smoothstep(rad * 0.35, rad, dist_xz);
            if fade > 0.002 {
                var vis = 1.0;
                if frame.shadow_params.x > 0.5 {
                    let s_idx = u32(frame.shadow_params.x - 0.5);
                    if s_idx < 8u {
                        let l_d = normalize(frame.light_pos_dir[s_idx].xyz);
                        let s_ndc = (frame.light_view_proj * vec4<f32>(gp, 1.0)).xyz;
                        let s_uv = s_ndc.xy * vec2<f32>(0.5, -0.5) + 0.5;
                        let edge_uv = min(min(s_uv.x, 1.0 - s_uv.x), min(s_uv.y, 1.0 - s_uv.y));
                        let edge_z = min(s_ndc.z, 1.0 - s_ndc.z);
                        let shadow_fade = smoothstep(0.0, 0.08, edge_uv) * smoothstep(0.0, 0.05, edge_z);
                        if shadow_fade > 0.002 {
                            let raw_vis = sample_shadow_pcf(gp, vec3<f32>(0.0, 1.0, 0.0), l_d);
                            vis = mix(1.0, raw_vis, shadow_fade);
                        }
                    }
                }
                let base_lin = bg_col / max(1.0 - 6.0 * max(max(bg_col.r, bg_col.g), bg_col.b), 0.001);
                let contact = exp(-dist_xz * dist_xz / max(frame.catcher.y * frame.catcher.y * 0.85, 0.25)) * 0.22;
                let shadow_mul = mix(0.42, 1.0, vis) * (1.0 - contact * 0.65);
                let floored = base_lin * mix(1.0, shadow_mul, fade);
                return vec4<f32>(pack_radiance(floored), 1.0);
            }
        }
    }
    return vec4<f32>(bg_col, 1.0);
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

struct MainVertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tangent: vec4<f32>,
    @location(4) uv1: vec2<f32>,
};

struct MainOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) @interpolate(perspective, centroid) world_normal: vec3<f32>,
    @location(2) @interpolate(perspective, centroid) uv: vec2<f32>,
    @location(3) @interpolate(flat) obj_idx: u32,
    @location(4) @interpolate(perspective, centroid) world_tangent: vec4<f32>,
    @location(5) @interpolate(perspective, centroid) uv1: vec2<f32>,
};

@vertex
fn vs_main(in: MainVertexIn, @builtin(instance_index) inst: u32) -> MainOut {
    let obj = objects[inst];
    let wp = obj.model * vec4<f32>(in.pos, 1.0);
    let wn = normalize((obj.normal_mat * vec4<f32>(in.normal, 0.0)).xyz);
    let wt_raw = (obj.model * vec4<f32>(in.tangent.xyz, 0.0)).xyz;
    let wt = select(vec3<f32>(0.0), normalize(wt_raw), dot(wt_raw, wt_raw) > 1e-8 && dot(in.tangent.xyz, in.tangent.xyz) > 0.25);
    var out: MainOut;
    out.clip_pos = frame.view_proj * wp;
    out.world_pos = wp.xyz;
    out.world_normal = wn;
    out.uv = in.uv;
    out.obj_idx = inst;
    out.world_tangent = vec4<f32>(wt, in.tangent.w);
    out.uv1 = in.uv1;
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

// Fade unresolved frequencies toward their mean, not black. Apply the same
// filtering to height and color so a vanishing texture cannot leave sparkles.
fn filtered_noise(p: vec2<f32>) -> f32 {
    let footprint = max(length(dpdx(p)), length(dpdy(p)));
    return mix(noise2(p), 0.5, smoothstep(0.35, 1.2, footprint));
}

fn fbm(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var v = 0.0;
    var amp = 0.5;
    for (var i = 0; i < 4; i++) {
        v += amp * filtered_noise(p);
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
        // Filter oak grain and keep subpixel plank seams energy-bounded.
        let p = vec2<f32>(world_pos.x * 2.3, world_pos.z * 13.0);
        let warp = fbm(vec2<f32>(p.x * 1.35, p.y * 0.34)) * 2.15;
        let phase = p.y * 2.85 + warp * 4.3;
        let rings = 0.5 + 0.5 * sin(phase) * (1.0 - smoothstep(1.6, 4.0, fwidth(phase)));
        let pores = filtered_noise(world_pos.xz * vec2<f32>(22.0, 64.0));
        let plank_pos = (world_pos.z + 2.0) * 7.5;
        let plank = floor(plank_pos);
        let footprint = fwidth(plank_pos);
        let seam_width = max(footprint, 0.045);
        let seam_dist = abs(fract(plank_pos + 0.5) - 0.5);
        let seam = 1.0 - (1.0 - smoothstep(0.0, seam_width, seam_dist)) * (0.045 / seam_width);
        let plank_tint = (hash21(vec2<f32>(plank, 3.1)) - 0.5) * 0.070
            * smoothstep(0.0, seam_width, seam_dist) * (1.0 - smoothstep(0.25, 0.75, footprint));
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
        let tuft1 = filtered_noise(p * 3.1 + vec2<f32>(4.1, 8.7));
        let tuft2 = filtered_noise(p * 7.6 + vec2<f32>(13.2, 2.9));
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
        // Keep the rim fixed on the vessel; only the grain follows material scale.
        // Fade unresolved ridges and sand in both color and bump, not just albedo.
        let phase = uv_in.y * 42.0;
        let ribs = 0.5 + 0.5 * sin(phase) * (1.0 - smoothstep(1.5, 3.5, fwidth(phase)));
        let clay_mottle = fbm(uv * 3.0);
        let micro_sand = filtered_noise(uv * 12.0);
        let dusty_rim = smoothstep(0.72, 0.94, uv_in.y) * 0.10;
        let belly_warm = smoothstep(0.0, 0.20, uv_in.y) * (1.0 - smoothstep(0.85, 1.0, uv_in.y));
        let shade = mix(0.92, 1.06, clay_mottle * 0.72 + micro_sand * 0.12 + ribs * 0.16)
            * mix(0.90, 1.04, belly_warm);
        out.albedo_srgb = clamp(mix(base_col * shade, vec3<f32>(0.80, 0.65, 0.52), dusty_rim), vec3<f32>(0.0), vec3<f32>(1.0));
        out.height = clay_mottle * 0.50 + ribs * 0.45 + micro_sand * 0.05;
        out.bump_strength = 0.002;
        out.roughness_delta = (0.5 - clay_mottle) * 0.06;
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
        let dist_fade = 1.0 - smoothstep(0.25, 0.75, max(length(dpdx(uv)), length(dpdy(uv))));
        let shade = mix(0.76, 1.12, mix(0.5, hole * 0.7 + weave * 0.3, dist_fade));
        out.albedo_srgb = clamp(base_col * shade, vec3<f32>(0.0), vec3<f32>(1.0));
        out.height = mix(0.5, hole * 0.65 + weave * 0.35, dist_fade);
        out.bump_strength = 0.009 * dist_fade;
        out.sheen = 0.28;
        return out;
    }
    if tex_id == 10u {
        // Plaster: architectural limewash / micro-cement wall with soft trowel clouding & mineral grain
        let p = vec2<f32>(world_pos.x + world_pos.z * 0.73, world_pos.y) * max(uv_scale, 0.25);
        let trowel = fbm(p * 2.4);
        let wash = fbm(p * 0.85 + vec2<f32>(7.3, 2.1));
        let grit = filtered_noise(p * 24.0);
        let shade = mix(0.92, 1.06, wash * 0.50 + trowel * 0.35 + grit * 0.15);
        out.albedo_srgb = clamp(base_col * shade, vec3<f32>(0.0), vec3<f32>(1.0));
        out.height = trowel * 0.60 + grit * 0.40;
        out.bump_strength = 0.004;
        out.roughness_delta = (0.5 - trowel) * 0.10;
        return out;
    }
    if tex_id == 11u {
        // Marble: honed travertine / veined architectural marble with smooth polished variation
        let p = vec2<f32>(world_pos.x + world_pos.z * 0.65, world_pos.y * 1.15) * 2.8 * max(uv_scale, 0.25);
        let warp = fbm(p * 1.4) * 3.2;
        let phase = p.x * 2.1 + warp;
        let vein = pow(abs(sin(phase)), 0.32);
        let cloud = fbm(p * 3.1 + vec2<f32>(5.2, 1.7));
        let shade = mix(0.78, 1.05, vein * 0.68 + cloud * 0.32);
        out.albedo_srgb = clamp(base_col * shade, vec3<f32>(0.0), vec3<f32>(1.0));
        out.height = vein * 0.65 + cloud * 0.35;
        out.bump_strength = 0.003;
        out.roughness_delta = (1.0 - vein) * 0.12;
        return out;
    }
    if tex_id == 12u {
        // Leather: fine full-grain pebbled leather with subtle specular pore sheen
        let p = uv * 28.0;
        let cell = fbm(p);
        let pebble = filtered_noise(p * 2.7);
        let crease = filtered_noise(p * 0.45 + vec2<f32>(3.4, 9.1));
        let shade = mix(0.89, 1.08, cell * 0.45 + pebble * 0.40 + crease * 0.15);
        out.albedo_srgb = clamp(base_col * shade, vec3<f32>(0.0), vec3<f32>(1.0));
        out.height = cell * 0.55 + pebble * 0.45;
        out.bump_strength = 0.007;
        out.roughness_delta = (0.5 - pebble) * 0.14;
        out.sheen = 0.18;
        return out;
    }
    if tex_id == 13u {
        // LinenWeave: tight woven Scandinavian linen / upholstery textile with warp-weft threads (no polka holes)
        let p = uv * 36.0;
        let footprint = max(length(dpdx(p)), length(dpdy(p)));
        let fade = 1.0 - smoothstep(0.30, 0.95, footprint);
        let warp = 0.5 + 0.5 * sin(p.x * 6.28318);
        let weft = 0.5 + 0.5 * sin(p.y * 6.28318);
        let slub = filtered_noise(vec2<f32>(p.x * 0.15, p.y * 0.85));
        let weave = mix(0.5, warp * 0.44 + weft * 0.44 + slub * 0.12, fade);
        let broad = fbm(uv * 3.5);
        let shade = mix(0.88, 1.09, weave * 0.72 + broad * 0.28);
        out.albedo_srgb = clamp(base_col * shade, vec3<f32>(0.0), vec3<f32>(1.0));
        out.height = weave * 0.75 + broad * 0.25;
        out.bump_strength = 0.006 * fade;
        out.roughness_delta = 0.04;
        out.sheen = 0.36;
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

// Analytic multi-panel studio environment for crisp metallic/glass reflections
// even when no external HDRI panorama has been loaded.
fn studio_softbox(d: vec3<f32>, center: vec3<f32>, size: f32, sharpness: f32) -> f32 {
    let cd = dot(d, normalize(center));
    let ang = acos(clamp(cd, -1.0, 1.0));
    return pow(1.0 - smoothstep(size * 0.45, size, ang), sharpness);
}

fn sample_room_ibl(dir: vec3<f32>, roughness: f32) -> vec3<f32> {
    let d = normalize(dir);
    let sky_l = srgb_to_linear(frame.sky_top.xyz);
    let wall_l = srgb_to_linear(vec3<f32>(0.78, 0.80, 0.84));
    let floor_l = srgb_to_linear(vec3<f32>(0.18, 0.17, 0.16));

    // Base vertical studio gradient (grounded dark floor -> neutral cyclorama -> sky dome)
    var env = mix(floor_l, wall_l * 0.72, smoothstep(-0.42, 0.08, d.y));
    env = mix(env, sky_l * 0.95, smoothstep(0.08, 0.82, d.y));

    let sharp = mix(2.4, 0.75, roughness);
    let energy = mix(1.0, 0.38, roughness);
    let pad = roughness * 0.55;

    // 1) Key warm-white tall softbox window (left-front)
    let key_box = studio_softbox(d, vec3<f32>(-0.72, 0.38, 0.58), 0.58 + pad, sharp);
    env += vec3<f32>(2.9, 2.75, 2.50) * key_box * energy;

    // 2) Cool-white fill softbox (right-front) for balanced visor/chrome highlights
    let fill_box = studio_softbox(d, vec3<f32>(0.78, 0.28, 0.54), 0.50 + pad, sharp);
    env += vec3<f32>(1.85, 2.05, 2.40) * fill_box * energy;

    // 3) Overhead strip softbox (gives helmets/cars/spheres an unmistakable studio crown line)
    let top_strip = pow(max(d.y, 0.0), mix(10.0, 1.8, roughness))
        * (1.0 - smoothstep(0.28 + pad * 0.5, 0.75 + pad, abs(d.z)));
    env += vec3<f32>(1.65, 1.72, 1.82) * top_strip * mix(1.0, 0.45, roughness);

    // 4) Rear-right warm rim light strip to carve dark silhouettes
    let rim_box = studio_softbox(d, vec3<f32>(0.42, 0.45, -0.78), 0.52 + pad, sharp);
    env += vec3<f32>(1.55, 1.48, 1.38) * rim_box * energy;

    // 5) Subtle dark studio horizon band so low-roughness chrome reads with real contrast
    let band = exp(-pow(abs(d.y + 0.04) * mix(9.0, 2.5, roughness), 2.0));
    env *= mix(1.0, 0.62, band * (1.0 - roughness * 0.7));

    return env;
}

// Karis / Lazarov analytical Split-Sum BRDF approximation (zero LUT texture cost).
fn env_brdf_approx(f0: vec3<f32>, roughness: f32, ndotv: f32) -> vec3<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * ndotv)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + vec3<f32>(ab.y);
}

// Directional contact hardening. Use a fixed light-space kernel, not a
// screen-space random rotation: moving the camera must not move the penumbra.
fn sample_shadow_pcf(world_pos: vec3<f32>, normal: vec3<f32>, light_dir: vec3<f32>) -> f32 {
    let p = frame.shadow_params;
    let ndc = (frame.light_view_proj * vec4<f32>(world_pos, 1.0)).xyz;
    let uv = ndc.xy * vec2<f32>(0.5, -0.5) + 0.5;
    if any(uv <= vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) || ndc.z < 0.0 || ndc.z > 1.0 {
        return 1.0;
    }
    let dim = vec2<f32>(textureDimensions(shadow_map));
    // Receiver plane gradient per shadow texel. Correct each tap for slope
    // instead of moving every receiver several millimeters off its surface.
    let projected_n = (frame.light_view_proj * vec4<f32>(normal, 0.0)).xy;
    let slope = projected_n * vec2<f32>(0.5, -0.5) * dim * p.y / max(dot(normal, light_dir), 0.12);
    let grad = slope * p.w;
    let depth = ndc.z - (0.18 + 0.36 * length(slope)) * p.w;
    // Positive angular_radius: interactive PCSS soft shadow.
    // Negative angular_radius: residual inter-sample spacing during multi-sample accumulation
    // so sparse sun-disk samples bridge cleanly with a 5-tap PCF without banding/ghosting.
    let angular_radius = frame.render_flags.w;
    if angular_radius == 0.0 {
        return textureSampleCompareLevel(shadow_map, shadow_sampler, uv, depth);
    }
    if angular_radius < 0.0 {
        let r = clamp(0.75 + (-angular_radius) * 1.15 / p.y, 0.75, 2.5);
        var micro = array<vec2<f32>, 5>(
            vec2<f32>(0.0, 0.0),
            vec2<f32>(0.707, 0.707),
            vec2<f32>(-0.707, 0.707),
            vec2<f32>(0.707, -0.707),
            vec2<f32>(-0.707, -0.707),
        );
        var vis = 0.0;
        for (var i = 0; i < 5; i++) {
            let offset = micro[i] * r;
            vis += textureSampleCompareLevel(shadow_map, shadow_sampler,
                uv + offset / dim, depth + dot(grad, offset));
        }
        return vis * 0.2;
    }
    let center = uv * dim;
    var search = array<vec2<f32>, 9>(
        vec2<f32>(0.0), vec2<f32>(1.0, 0.0), vec2<f32>(-1.0, 0.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(0.0, -1.0),
        vec2<f32>(4.0, 4.0), vec2<f32>(-4.0, 4.0),
        vec2<f32>(4.0, -4.0), vec2<f32>(-4.0, -4.0)
    );
    var separation = 0.0;
    var blockers = 0.0;
    for (var i = 0; i < 9; i++) {
        let xy = clamp(floor(center + search[i]), vec2<f32>(0.0), dim - 1.0);
        let blocker = textureLoad(shadow_map, vec2<i32>(xy), 0);
        let gap = depth + dot(grad, xy + 0.5 - center) - blocker;
        if gap > 0.0 && blocker < 1.0 {
            separation += gap;
            blockers += 1.0;
        }
    }
    // Orthographic depth is linear. Convert the mean separation to world
    // units and then to texels using the user-selected angular radius.
    let gap_world = p.z * separation / max(blockers, 1.0);
    let radius = clamp(0.55 + angular_radius * gap_world / p.y, 0.55, 10.0);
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
    var visibility = 0.0;
    for (var i = 0; i < 16; i++) {
        let offset = disk[i] * radius;
        visibility += textureSampleCompareLevel(shadow_map, shadow_sampler,
            uv + offset / dim, depth + dot(grad, offset));
    }
    return visibility / 16.0;
}

fn distribution_ggx(ndoth: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    return a2 / max(3.14159265 * denom * denom, 0.0001);
}

fn distribution_ggx_aniso(ndoth: f32, tdoth: f32, bdoth: f32, ax: f32, ay: f32) -> f32 {
    let a2 = ax * ay;
    let f = vec3<f32>(ay * tdoth, ax * bdoth, a2 * ndoth);
    let w2 = a2 / max(dot(f, f), 1e-6);
    return a2 * w2 * w2 / 3.14159265;
}

fn distribution_charlie(ndoth: f32, roughness: f32) -> f32 {
    let inv_r = 1.0 / max(roughness * roughness, 0.06);
    let cos2h = ndoth * ndoth;
    let sin2h = max(1.0 - cos2h, 0.0078125);
    return (2.0 + inv_r) * pow(sin2h, inv_r * 0.5) / 6.2831853;
}

fn xform_uv(uv_in: vec2<f32>, scale: f32, xf: vec4<f32>) -> vec2<f32> {
    let c = uv_in - vec2<f32>(0.5);
    let rot = vec2<f32>(c.x * xf.z - c.y * xf.w, c.x * xf.w + c.y * xf.z) + vec2<f32>(0.5);
    return rot * scale + xf.xy;
}

fn tangent_frame(n: vec3<f32>, pos: vec3<f32>, uv: vec2<f32>, rot_rad: f32) -> array<vec3<f32>, 2> {
    let px = dpdx(pos);
    let py = dpdy(pos);
    let ux = dpdx(uv);
    let uy = dpdy(uv);
    let det = ux.x * uy.y - uy.x * ux.y;
    var t: vec3<f32>;
    if abs(det) > 1e-6 * length(ux) * length(uy) {
        let du = (px * uy.y - py * ux.y) * sign(det);
        let cand = du - n * dot(n, du);
        if dot(cand, cand) > 1e-12 {
            t = normalize(cand);
        } else {
            let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.92);
            t = normalize(cross(up, n));
        }
    } else {
        let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.92);
        t = normalize(cross(up, n));
    }
    let b0 = normalize(cross(n, t));
    let cs = cos(rot_rad);
    let sn = sin(rot_rad);
    return array<vec3<f32>, 2>(normalize(t * cs + b0 * sn), normalize(-t * sn + b0 * cs));
}

fn geometry_smith(ndotv: f32, ndotl: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) / 8.0;
    let gv = ndotv / (ndotv * (1.0 - k) + k);
    let gl = ndotl / (ndotl * (1.0 - k) + k);
    return gv * gl;
}


// Invert the UV Jacobian up to a positive scale. Keep both signs for mirrored
// islands; a collapsed UV chart or a cancelling filtered normal is neutral.
fn mapped_normal(n: vec3<f32>, raw_t: vec4<f32>, pos: vec3<f32>, uv: vec2<f32>, scale: f32) -> vec3<f32> {
    if scale == 0.0 {
        return n;
    }
    var t: vec3<f32>;
    var b: vec3<f32>;
    let ux = dpdx(uv);
    let uy = dpdy(uv);
    if dot(raw_t.xyz, raw_t.xyz) > 0.25 {
        let orth = raw_t.xyz - n * dot(n, raw_t.xyz);
        if dot(orth, orth) > 1e-8 {
            t = normalize(orth);
            let handed = select(1.0, -1.0, raw_t.w < 0.0);
            b = cross(n, t) * handed;
            let m = textureSampleGrad(normal_tex, albedo_sampler, uv, ux, uy).rgb * 2.0 - 1.0;
            let perturbed = (t * m.x + b * m.y) * scale + n * m.z;
            if dot(perturbed, perturbed) < 1e-8 { return n; }
            return normalize(perturbed);
        }
    }
    let px = dpdx(pos);
    let py = dpdy(pos);
    let det = ux.x * uy.y - uy.x * ux.y;
    if abs(det) <= 1e-6 * length(ux) * length(uy) { return n; }
    let du = (px * uy.y - py * ux.y) * sign(det);
    let dv = (py * ux.x - px * uy.x) * sign(det);
    let tangent = du - n * dot(n, du);
    if dot(tangent, tangent) < 1e-30 { return n; }
    t = normalize(tangent);
    b = cross(n, t) * sign(dot(cross(n, t), dv));
    let m = textureSampleGrad(normal_tex, albedo_sampler, uv, ux, uy).rgb * 2.0 - 1.0;
    let perturbed = (t * m.x + b * m.y) * scale + n * m.z;
    if dot(perturbed, perturbed) < 1e-8 { return n; }
    return normalize(perturbed);
}

@fragment
fn fs_main(in: MainOut, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    let obj = objects[in.obj_idx];
    let mode = u32(frame.camera_pos.w + 0.5);
    let raw_n = normalize(in.world_normal);
    let geom_n = select(-raw_n, raw_n, is_front);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let geom_ndotv = max(dot(geom_n, v), 0.001);

    if mode == 0u {
        let rim = pow(1.0 - geom_ndotv, 2.0);
        var col = vec3<f32>(0.14, 0.16, 0.20) + vec3<f32>(0.10) * rim;
        if obj.emissive_sel.w > 0.5 {
            col = mix(col, vec3<f32>(0.98, 0.56, 0.14), 0.35);
        }
        return vec4<f32>(display_to_scene(col), 1.0);
    }

    // Sample screen-space blurred dual-radius SSAO
    let screen_uv = clamp(in.clip_pos.xy * vec2<f32>(frame.render_flags.y, frame.render_flags.z), vec2<f32>(0.001), vec2<f32>(0.999));
    let ssao = textureSample(ssao_tex, ssao_sampler, screen_uv).r;

    // Combine base color with imported GLB image texture (1×1 white when unused) & procedural surface
    let uv = xform_uv(in.uv, obj.pbr_params.w, obj.uv_xform);
    let ux = dpdx(uv);
    let uy = dpdy(uv);
    let uv1_dx = dpdx(in.uv1);
    let uv1_dy = dpdy(in.uv1);
    let maps = u32(obj.map_params.z);
    var tex_sample = vec4<f32>(1.0);
    var mr = vec4<f32>(1.0);
    var material_ao = 1.0;
    var emission = vec3<f32>(1.0);
    if (maps & 1u) != 0u {
        tex_sample = textureSampleGrad(albedo_tex, albedo_sampler, uv, ux, uy);
    }
    if obj.map_params.w > 0.0 && mode != 0u {
        if obj.base_color.w * tex_sample.a < obj.map_params.w {
            discard;
        }
    }
    if (maps & 4u) != 0u {
        mr = textureSampleGrad(metallic_roughness_tex, albedo_sampler, uv, ux, uy);
    }
    if (maps & 8u) != 0u && mode != 1u {
        let use_uv1 = obj.coat_params.z > 0.5;
        let ao_uv = select(uv, in.uv1, use_uv1);
        let ao_ux = select(ux, uv1_dx, use_uv1);
        let ao_uy = select(uy, uv1_dy, use_uv1);
        let ao_sample = textureSampleGrad(occlusion_tex, albedo_sampler, ao_uv, ao_ux, ao_uy).r;
        material_ao = 1.0 + obj.map_params.y * (ao_sample - 1.0);
    }
    if (maps & 16u) != 0u {
        emission = textureSampleGrad(emissive_tex, albedo_sampler, uv, ux, uy).rgb;
    }
    let emissive = select(obj.emissive_sel.xyz * emission, vec3<f32>(0.0), mode == 1u);
    let mapped_n = mapped_normal(geom_n, in.world_tangent, in.world_pos, uv, obj.map_params.x);
    let base_rgb = obj.base_color.xyz;
    let tex_id = u32(obj.pbr_params.z + 0.5);
    let surf = eval_procedural_surface(tex_id, base_rgb, uv, in.world_pos, 1.0);

    let albedo_srgb = select(surf.albedo_srgb, vec3<f32>(0.76, 0.77, 0.79), mode == 1u);
    let albedo = srgb_to_linear(albedo_srgb) * select(tex_sample.rgb, vec3<f32>(1.0), mode == 1u);

    if mode == 2u {
        let hemi = mix(0.55, 1.0, mapped_n.y * 0.5 + 0.5) * mix(0.55, 1.0, ssao);
        var col = albedo * hemi * material_ao + emissive;
        if obj.emissive_sel.w > 0.5 {
            let rim = pow(1.0 - geom_ndotv, 2.6);
            col = mix(col, vec3<f32>(1.0, 0.52, 0.08), rim * 0.85);
        }
        return vec4<f32>(pack_radiance(col), 1.0);
    }

    // Perturb shading normal with procedural micro-surface bump map (disabled in clay mode)
    let n = select(
        perturb_normal_from_height(mapped_n, in.world_pos, surf.height, surf.bump_strength),
        geom_n,
        mode == 1u
    );
    let ndotv = max(dot(n, v), 0.001);

    // Specular anti-aliasing floor
    let dndx = dpdx(n);
    let dndy = dpdy(n);
    let geom_var = clamp(dot(dndx, dndx) + dot(dndy, dndy), 0.0, 0.22);
    let metallic = select(obj.pbr_params.x * mr.b, 0.0, mode == 1u);
    let base_rough = select(clamp(obj.pbr_params.y * mr.g + surf.roughness_delta, 0.035, 0.98), 0.62, mode == 1u);
    let roughness = clamp(sqrt(base_rough * base_rough + geom_var * 0.25), 0.035, 0.99);
    let transmission = select(clamp(obj.surface_params.x, 0.0, 1.0), 0.0, mode == 1u);
    let ior = clamp(obj.surface_params.y, 1.0, 2.5);
    let aniso = select(clamp(obj.surface_params.z, -1.0, 1.0), 0.0, mode == 1u);
    let mat_sheen = select(clamp(obj.surface_params.w, 0.0, 1.0), 0.0, mode == 1u);
    let total_sheen = max(surf.sheen, mat_sheen);
    let sheen_tint_lin = srgb_to_linear(obj.sheen_aniso.xyz);
    let f0_dielectric = pow((ior - 1.0) / (ior + 1.0), 2.0);
    let f0 = mix(vec3<f32>(f0_dielectric), albedo, metallic);
    let tb = tangent_frame(n, in.world_pos, uv, obj.sheen_aniso.w);
    let aniso_aspect = sqrt(max(1.0 - 0.9 * abs(aniso), 0.05));
    let rough_a = roughness * roughness;
    let ax = select(max(rough_a * aniso_aspect, 0.004), max(rough_a / aniso_aspect, 0.004), aniso >= 0.0);
    let ay = select(max(rough_a / aniso_aspect, 0.004), max(rough_a * aniso_aspect, 0.004), aniso >= 0.0);

    let light_count = min(u32(frame.sky_horizon.w + 0.5), 8u);
    var lo_diff = vec3<f32>(0.0);
    var lo_spec = vec3<f32>(0.0);

    let panel_count = select(0u, 1u, frame.panel_center.w > 0.0);
    for (var i = 0u; i < light_count + panel_count; i++) {
        let is_panel = i == light_count;
        let slot = min(i, 7u);
        let l_pd = select(frame.light_pos_dir[slot], vec4<f32>(frame.panel_center.xyz, 1.0), is_panel);
        let l_ci = select(frame.light_color_int[slot], vec4<f32>(frame.panel_emission.rgb, 1.0), is_panel);
        var l_dir = l_pd.xyz / max(length(l_pd.xyz), 1e-6);
        var atten = 1.0;
        if l_pd.w > 0.5 {
            let to_l = l_pd.xyz - in.world_pos;
            let dist = max(length(to_l), 0.1);
            l_dir = to_l / dist;
            if is_panel {
                let facing = max(dot(frame.panel_normal.xyz, -l_dir), 0.0);
                atten = facing * frame.panel_center.w / max(dist*dist, 0.01);
                atten *= panel_visibility(in.world_pos, geom_n, l_dir);
            } else {
                atten = 1.0 / (1.0 + 0.35 * dist * dist);
            }
        }
        let ndotl = max(dot(n, l_dir), 0.0);
        if l_pd.w < 0.5 && dot(l_pd.xyz, l_pd.xyz) < 1e-12 {
            continue;
        }
        var shadow = 1.0;
        if f32(i + 1u) == frame.shadow_params.x && (ndotl > 0.0 || surf.sss > 0.01) {
            let face = select(-geom_n, geom_n, dot(geom_n, l_dir) >= 0.0);
            shadow = sample_shadow_pcf(in.world_pos, face, l_dir);
        }
        let radiance = l_ci.xyz * l_ci.w * atten * shadow;

        // Translucent botanical Subsurface Scattering (SSS) when sunlight backlights leaves
        if surf.sss > 0.01 && mode != 1u && i == 0u {
            let back_light = pow(clamp(dot(v, -l_dir + n * 0.35), 0.0, 1.0), 2.5) * 0.55 + max(dot(-n, l_dir), 0.0) * 0.35;
            lo_diff += albedo * vec3<f32>(1.15, 1.30, 0.55) * radiance * back_light * surf.sss * 0.45;
        }

        if ndotl <= 0.0 {
            continue;
        }

        let h = normalize(v + l_dir);
        let ndoth = max(dot(n, h), 0.0);
        let hdotv = max(dot(h, v), 0.0);
        var ndf: f32;
        if abs(aniso) > 0.01 {
            ndf = distribution_ggx_aniso(ndoth, dot(tb[0], h), dot(tb[1], h), ax, ay);
        } else {
            ndf = distribution_ggx(ndoth, roughness);
        }
        let g = geometry_smith(ndotv, ndotl, roughness);
        let fresnel = f0 + (1.0 - f0) * pow(1.0 - hdotv, 5.0);
        let spec = (ndf * g * fresnel) / max(4.0 * ndotv * ndotl, 0.001);
        let kd = (vec3<f32>(1.0) - fresnel) * (1.0 - metallic) * (1.0 - transmission);
        // Gentle micro-shadowing from SSAO without dirtying sunlit areas
        let micro_shadow = mix(0.84, 1.0, ssao);
        var direct_sheen = vec3<f32>(0.0);
        if total_sheen > 0.01 {
            let charlie = distribution_charlie(ndoth, max(roughness, 0.25));
            direct_sheen = sheen_tint_lin * charlie * total_sheen * 0.22;
        }
        let cc_k = select(clamp(obj.coat_params.x, 0.0, 1.0), 0.0, mode == 1u);
        var cc_spec = 0.0;
        var base_atten = 1.0;
        if cc_k > 0.01 {
            let cc_r = clamp(obj.coat_params.y, 0.025, 1.0);
            let cc_ndf = distribution_ggx(ndoth, cc_r);
            let cc_g = geometry_smith(ndotv, ndotl, cc_r);
            let cc_f = 0.04 + 0.96 * pow(1.0 - hdotv, 5.0);
            cc_spec = cc_k * (cc_ndf * cc_g * cc_f) / max(4.0 * ndotv * ndotl, 0.001);
            base_atten = 1.0 - cc_k * cc_f;
        }
        let direct_weight = radiance * ndotl * micro_shadow;
        lo_diff += (kd * albedo / 3.14159265 + direct_sheen) * base_atten * direct_weight;
        lo_spec += (spec * base_atten + vec3<f32>(cc_spec)) * direct_weight;
    }
    let lo = lo_diff + lo_spec;

    // Physical Split-Sum IBL (Diffuse Irradiance + Energy-Conserving GGX Specular)
    let refl_dir = reflect(-v, n);
    let fresnel_ibl = f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(1.0 - ndotv, 5.0);
    let spec_brdf = env_brdf_approx(f0, roughness, ndotv);
    let kd_ibl = (vec3<f32>(1.0) - fresnel_ibl) * (1.0 - metallic) * (1.0 - transmission);

    var irr_env: vec3<f32>;
    var spec_env: vec3<f32>;
    if frame.env.z >= 0.0 {
        irr_env = diffuse_hdr(n);
        spec_env = hdr(refl_dir, roughness);
    } else {
        irr_env = sample_room_ibl(n, 0.92);
        spec_env = sample_room_ibl(refl_dir, roughness);
    }
    // Separate diffuse and specular occlusion to prevent squared dark crevices while
    // respecting full occlusion (material_ao == 0 => zero indirect radiance).
    let diff_ao = ssao * material_ao;
    let combined_ao = min(ssao, material_ao);
    let spec_ao = clamp(pow(ndotv + combined_ao, exp2(-16.0 * roughness - 1.0)) - 1.0 + combined_ao, 0.0, 1.0);

    // Physical grazing sheen for fabrics, mesh backrest, velvet & carpet
    let sheen_col = sheen_tint_lin * pow(1.0 - ndotv, 3.2) * total_sheen * combined_ao * 0.48;

    // Glass refraction & Beer-Lambert optical tinting when transmission > 0
    var glass_refr = vec3<f32>(0.0);
    if transmission > 0.01 {
        let eta = 1.0 / ior;
        var refr_dir = refract(-v, n, eta);
        if dot(refr_dir, refr_dir) < 1e-4 {
            refr_dir = refl_dir;
        }
        var refr_env: vec3<f32>;
        if frame.env.z >= 0.0 {
            refr_env = hdr(refr_dir, roughness * 0.65);
        } else {
            refr_env = sample_room_ibl(refr_dir, roughness * 0.65);
        }
        glass_refr = refr_env * albedo * transmission * (1.0 - fresnel_ibl.x) * 0.30;
    }

    // Both the fallback studio and the imported panorama are scaled by ambient_intensity.
    // Split-Sum env_brdf_approx preserves metallic brightness and grazing Fresnel energy.
    let ibl_diffuse = kd_ibl * albedo * irr_env * diff_ao * 1.12;
    let ibl_spec = spec_brdf * spec_env * spec_ao;
    let cc_ibl_k = select(clamp(obj.coat_params.x, 0.0, 1.0), 0.0, mode == 1u);
    var cc_ibl = vec3<f32>(0.0);
    var ibl_atten = 1.0;
    if cc_ibl_k > 0.01 {
        let cc_r = clamp(obj.coat_params.y, 0.025, 1.0);
        let cc_env = select(sample_room_ibl(refl_dir, cc_r), hdr(refl_dir, cc_r), frame.env.z >= 0.0);
        let cc_brdf = env_brdf_approx(vec3<f32>(0.04), cc_r, ndotv);
        cc_ibl = cc_brdf * cc_env * cc_ibl_k * spec_ao;
        ibl_atten = 1.0 - cc_ibl_k * (0.04 + 0.96 * pow(1.0 - ndotv, 5.0));
    }
    let ambient_scale = max(frame.sky_top.w, 0.0);
    let indirect = ((ibl_diffuse + ibl_spec + sheen_col + glass_refr) * ibl_atten + cc_ibl) * ambient_scale;
    var color = indirect + lo + emissive;

    let base_alpha = obj.base_color.w * select(tex_sample.a, 1.0, mode == 1u);
    let rim_fresnel = f0_dielectric + (1.0 - f0_dielectric) * pow(1.0 - ndotv, 4.0);
    let glass_alpha = clamp(max(1.0 - transmission, rim_fresnel * 0.82 + 0.05), 0.05, 0.92);
    var out_alpha = select(base_alpha, base_alpha * glass_alpha, transmission > 0.01);

    // Transparent BLEND surfaces preserve emissive halos (e.g. lamp/window glow with low alpha)
    // and glossy glass reflections without overflowing packed HDR radiance.
    if obj.coat_params.w > 0.5 {
        let diffuse_part = lo_diff + (ibl_diffuse + sheen_col) * ibl_atten * ambient_scale;
        let spec_part = lo_spec + (ibl_spec * ibl_atten + cc_ibl) * ambient_scale;
        let glass_part = glass_refr * ibl_atten * ambient_scale;
        let glass_presence = smoothstep(0.0, 0.04, base_alpha);
        let em_luma = max(max(emissive.r, emissive.g), emissive.b);
        let spec_luma = max(max(spec_part.r, spec_part.g), spec_part.b) * glass_presence;
        let em_alpha = (em_luma / (1.0 + em_luma)) * 0.88;
        let spec_alpha = (spec_luma / (1.0 + spec_luma)) * 0.72;
        let eff_alpha = clamp(max(out_alpha, max(em_alpha, spec_alpha)), out_alpha, 0.98);
        if eff_alpha > 0.001 {
            color = (diffuse_part * out_alpha + spec_part * glass_presence + glass_part + emissive) / eff_alpha;
        }
        out_alpha = eff_alpha;
    }

    if obj.emissive_sel.w > 0.5 {
        let rim = pow(1.0 - geom_ndotv, 2.5);
        color = mix(color, vec3<f32>(1.0, 0.48, 0.06) * 1.30, rim * 0.72);
    }

    return vec4<f32>(pack_radiance(color), out_alpha);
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
    return vec4<f32>(display_to_scene(in.color.rgb), in.color.a);
}
