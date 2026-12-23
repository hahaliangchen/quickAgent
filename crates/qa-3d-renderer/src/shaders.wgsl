// QuickAgent 建模工厂 (3D Studio) — Native WGSL 4× MSAA PBR + 16-tap Poisson PCF Soft Shadows
// + Smooth Anti-Aliased Procedural Materials + Sky + Gizmo + FXAA Post-Process Composite.

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,      // .xyz = eye, .w = shading_mode (0=wire, 1=clay, 2=mat, 3=rendered)
    sky_top: vec4<f32>,         // .xyz = sky top, .w = ambient_intensity
    sky_horizon: vec4<f32>,     // .xyz = sky horizon, .w = light_count
    render_flags: vec4<f32>,    // .x = target_is_srgb (for composite), .y = inv_w, .z = inv_h
    light_pos_dir: array<vec4<f32>, 4>, // .xyz = dir(towards light) or pos, .w = 0 dir / 1 point
    light_color_int: array<vec4<f32>, 4>, // .xyz = color, .w = intensity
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

// ── sRGB helpers ─────────────────────────────────────────────────────────────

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

// ── 1. Fullscreen Sky Gradient Pass (renders into 4× MSAA Rgba8Unorm sRGB) ───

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

// ── 3. Main 4× MSAA PBR + Anti-Aliased Procedural Material Pass ──────────────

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

fn eval_procedural_albedo(
    tex_id: u32,
    base_col: vec3<f32>,
    uv_in: vec2<f32>,
    world_pos: vec3<f32>,
    uv_scale: f32
) -> vec3<f32> {
    let uv = uv_in * uv_scale;
    if tex_id == 1u {
        // WoodOak: smooth natural oak planks & fine fibers (band-limited)
        let p = vec2<f32>(world_pos.x * 2.2, world_pos.z * 12.5);
        let warp = fbm(vec2<f32>(p.x * 1.3, p.y * 0.32)) * 2.1;
        let rings = sin(p.y * 2.9 + warp * 4.2) * 0.5 + 0.5;
        let fine = noise2(vec2<f32>(world_pos.x * 16.0, world_pos.z * 42.0));
        let plank_pos = (world_pos.z + 2.0) * 8.0;
        let plank = floor(plank_pos);
        let plank_seam = smoothstep(0.0, 0.06, fract(plank_pos)) * smoothstep(1.0, 0.94, fract(plank_pos));
        let plank_tint = (hash21(vec2<f32>(plank, 3.1)) - 0.5) * 0.06;
        let grain = (mix(0.86, 1.07, rings * 0.72 + fine * 0.28) + plank_tint) * mix(0.93, 1.0, plank_seam);
        return clamp(base_col * grain, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if tex_id == 2u {
        // OfficeCarpet: smooth multi-scale woven loop-pile carpet (no blocky pixel noise!)
        let p = world_pos.xz * 14.0;
        let weave_broad = fbm(p * 0.65);
        let weave_mid = noise2(p * 2.4 + vec2<f32>(3.7, 9.2));
        let weave_fine = noise2(p * 5.2 + vec2<f32>(11.4, 2.8));
        // Distance attenuation prevents high-frequency shimmering at grazing angles
        let dist_fade = clamp(1.0 - length(frame.camera_pos.xyz - world_pos) * 0.14, 0.25, 1.0);
        let fleck = mix(0.82, 1.18, weave_broad * 0.45 + mix(0.5, weave_mid * 0.6 + weave_fine * 0.4, dist_fade) * 0.55);
        return clamp(base_col * fleck, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if tex_id == 3u {
        // Terracotta: warm ribbed clay bands + mineral grain
        let band = sin(uv.y * 24.0) * 0.5 + 0.5;
        let speckle = fbm(uv * 12.0);
        let rim_dark = smoothstep(0.0, 0.22, uv_in.y) * smoothstep(1.0, 0.82, uv_in.y);
        let shade = mix(0.84, 1.09, band * 0.32 + speckle * 0.68) * mix(0.91, 1.04, rim_dark);
        return clamp(base_col * shade, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if tex_id == 4u {
        // LeafVein: smooth botanical green with gentle pale central midrib & lateral veins
        let cx = abs(uv_in.x - 0.5) * 2.0;
        let v = uv_in.y;
        let midrib = exp(-cx * 14.0) * (1.0 - v * 0.62);
        let lat_wave = abs(sin((v * 7.5 - cx * 3.4) * 3.14159));
        let lat_vein = pow(1.0 - lat_wave, 5.0) * (1.0 - cx * 0.55) * smoothstep(0.04, 0.24, v);
        let vein = clamp(midrib * 0.78 + lat_vein * 0.48, 0.0, 1.0);
        let edge_dark = mix(1.0, 0.76, smoothstep(0.62, 1.0, cx));
        let blade = base_col * edge_dark * (0.93 + 0.14 * fbm(uv_in * 6.5));
        let vein_col = vec3<f32>(0.68, 0.84, 0.52);
        return mix(blade, vein_col, vein * 0.68);
    }
    if tex_id == 5u {
        // ForestWallpaper: smooth photographic sunlit pine forest + canopy + golden trail
        let u = uv_in.x;
        let v = 1.0 - uv_in.y;
        let sky = mix(vec3<f32>(0.90, 0.86, 0.70), vec3<f32>(0.54, 0.72, 0.88), clamp((v - 0.42) * 2.0, 0.0, 1.0));
        let foliage = mix(vec3<f32>(0.13, 0.27, 0.10), vec3<f32>(0.38, 0.48, 0.18), fbm(vec2<f32>(u * 12.0, v * 9.0)));
        var col = mix(foliage, sky, smoothstep(0.46, 0.94, v) * (0.38 + 0.62 * noise2(vec2<f32>(u * 7.0, v * 4.5))));
        let trail_center = 0.52 + (0.35 - v) * 0.35;
        let on_trail = exp(-pow((u - trail_center) * 4.8, 2.0));
        let ground = mix(vec3<f32>(0.22, 0.29, 0.12), vec3<f32>(0.58, 0.44, 0.28), on_trail * 0.86);
        col = mix(ground, col, smoothstep(0.26, 0.40, v));
        // Soft anti-aliased tree trunks (smoothstep instead of harsh binary step)
        let trunk_grid = fract(u * 10.0 + 0.19);
        let trunk_id = floor(u * 10.0 + 0.19);
        let trunk_w = 0.09 + hash21(vec2<f32>(trunk_id, 2.0)) * 0.07;
        let trunk_d = abs(trunk_grid - 0.5);
        let is_trunk = (1.0 - smoothstep(trunk_w - 0.035, trunk_w + 0.035, trunk_d)) * smoothstep(0.18, 0.30, v);
        let trunk_col = vec3<f32>(0.24, 0.18, 0.13) * (0.72 + 0.55 * hash21(vec2<f32>(trunk_id, 7.0)));
        col = mix(col, trunk_col, is_trunk * 0.82);
        let sun = exp(-length((vec2<f32>(u, v) - vec2<f32>(0.52, 0.68)) * vec2<f32>(2.3, 2.6)));
        return clamp(col + vec3<f32>(0.36, 0.28, 0.14) * sun, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if tex_id == 6u {
        // FrostedWindow: luminous sunlit frosted glass with soft outdoor foliage blur
        let blur = fbm(vec2<f32>(world_pos.z * 0.95, world_pos.y * 0.95));
        let daylight = mix(vec3<f32>(0.86, 0.88, 0.85), vec3<f32>(1.0, 0.99, 0.96), smoothstep(0.18, 0.85, blur));
        let sun_glow = smoothstep(0.0, 2.6, world_pos.y) * 0.11;
        return clamp(daylight + vec3<f32>(sun_glow), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if tex_id == 7u {
        // BrushedMetal: smooth fine satin brushed metal
        let brush = noise2(vec2<f32>(uv.x * 28.0, uv.y * 4.0));
        return clamp(base_col * mix(0.94, 1.06, brush), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if tex_id == 8u {
        // Anti-aliased Checkerboard
        let fw = max(fwidth(uv), vec2<f32>(0.002));
        let i = abs(fract(uv * 0.5 - 0.25) - 0.5) * 4.0 - 1.0;
        let check = smoothstep(-fw.x, fw.x, i.x) * smoothstep(-fw.y, fw.y, i.y)
            + (1.0 - smoothstep(-fw.x, fw.x, i.x)) * (1.0 - smoothstep(-fw.y, fw.y, i.y));
        return mix(base_col * 0.74, base_col * 1.04, clamp(check, 0.0, 1.0));
    }
    return base_col;
}

// 16-tap rotated Poisson disk PCF soft shadows (silky smooth, zero shadow stair-stepping)
fn sample_shadow_pcf(world_pos: vec3<f32>, world_normal: vec3<f32>, light_dir: vec3<f32>, frag_xy: vec2<f32>) -> f32 {
    let ndotl = max(dot(world_normal, light_dir), 0.0);
    let bias_world = world_pos + world_normal * (0.006 + 0.014 * (1.0 - ndotl));
    let lp = frame.light_view_proj * vec4<f32>(bias_world, 1.0);
    let ndc = lp.xyz / lp.w;
    let suv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if suv.x < 0.01 || suv.x > 0.99 || suv.y < 0.01 || suv.y > 0.99 || ndc.z < 0.0 || ndc.z > 1.0 {
        return 1.0;
    }

    var disk = array<vec2<f32>, 16>(
        vec2<f32>(-0.94201624, -0.39906216),
        vec2<f32>(0.94558609, -0.76890725),
        vec2<f32>(-0.09418410, -0.92938870),
        vec2<f32>(0.34495938, 0.29387760),
        vec2<f32>(-0.91588581, 0.45771432),
        vec2<f32>(-0.81544232, -0.87912464),
        vec2<f32>(-0.38277543, 0.27676845),
        vec2<f32>(0.97484398, 0.75648379),
        vec2<f32>(0.44323325, -0.97511554),
        vec2<f32>(0.53742981, -0.47373420),
        vec2<f32>(-0.26496911, -0.41893023),
        vec2<f32>(0.79197514, 0.19090188),
        vec2<f32>(-0.24188840, 0.99706507),
        vec2<f32>(-0.81409955, 0.91437590),
        vec2<f32>(0.19984126, 0.78641367),
        vec2<f32>(0.14383161, -0.14100790)
    );

    // Interleaved gradient noise rotation smooths shadow penumbra without banding
    let ang = fract(52.9829189 * fract(dot(frag_xy, vec2<f32>(0.06711056, 0.00583715)))) * 6.2831853;
    let ca = cos(ang);
    let sa = sin(ang);
    let radius = 2.4 / 2048.0;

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
    let n = normalize(in.world_normal);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let ndotv = max(dot(n, v), 0.001);

    if mode == 0u {
        let rim = pow(1.0 - ndotv, 2.0);
        var col = vec3<f32>(0.14, 0.16, 0.20) + vec3<f32>(0.10) * rim;
        if obj.emissive_sel.w > 0.5 {
            col = mix(col, vec3<f32>(0.98, 0.56, 0.14), 0.35);
        }
        return vec4<f32>(col, 1.0);
    }

    let tex_id = u32(obj.pbr_params.z + 0.5);
    let albedo_srgb = select(
        eval_procedural_albedo(tex_id, obj.base_color.xyz, in.uv, in.world_pos, obj.pbr_params.w),
        vec3<f32>(0.74, 0.75, 0.77),
        mode == 1u
    );
    let albedo = srgb_to_linear(albedo_srgb);

    if mode == 2u {
        let hemi = mix(0.55, 1.0, n.y * 0.5 + 0.5);
        var col = albedo * hemi + obj.emissive_sel.xyz;
        if obj.emissive_sel.w > 0.5 {
            let rim = pow(1.0 - ndotv, 2.6);
            col = mix(col, vec3<f32>(1.0, 0.52, 0.08), rim * 0.85);
        }
        return vec4<f32>(linear_to_srgb(aces_tonemap(col)), 1.0);
    }

    // Specular anti-aliasing (Toksvig-inspired geometric roughness floor on sharp curvature)
    let dndx = dpdx(n);
    let dndy = dpdy(n);
    let geom_var = clamp(dot(dndx, dndx) + dot(dndy, dndy), 0.0, 0.25);
    let metallic = select(obj.pbr_params.x, 0.0, mode == 1u);
    let base_rough = select(obj.pbr_params.y, 0.65, mode == 1u);
    let roughness = clamp(sqrt(base_rough * base_rough + geom_var * 0.35), 0.08, 1.0);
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
        if ndotl <= 0.0 {
            continue;
        }
        var shadow = 1.0;
        if i == 0u && l_pd.w < 0.5 {
            shadow = sample_shadow_pcf(in.world_pos, n, l_dir, in.clip_pos.xy);
        }

        let h = normalize(v + l_dir);
        let ndoth = max(dot(n, h), 0.0);
        let hdotv = max(dot(h, v), 0.0);
        let ndf = distribution_ggx(ndoth, roughness);
        let g = geometry_smith(ndotv, ndotl, roughness);
        let fresnel = f0 + (1.0 - f0) * pow(1.0 - hdotv, 5.0);
        let spec = (ndf * g * fresnel) / max(4.0 * ndotv * ndotl, 0.001);
        let kd = (vec3<f32>(1.0) - fresnel) * (1.0 - metallic);
        let radiance = l_ci.xyz * l_ci.w * atten;
        lo += (kd * albedo / 3.14159265 + spec) * radiance * ndotl * mix(0.30, 1.0, shadow);
    }

    let sky_l = srgb_to_linear(frame.sky_top.xyz);
    let ground_l = srgb_to_linear(frame.sky_horizon.xyz * 0.52);
    let hemi_col = mix(ground_l, sky_l, n.y * 0.5 + 0.5);
    let spec_ibl = f0 * mix(0.45, 0.12, roughness) * sky_l;
    let floor_ao = mix(0.76, 1.0, smoothstep(0.0, 0.16, in.world_pos.y));
    let ambient = (albedo * (1.0 - metallic * 0.75) * hemi_col + spec_ibl) * frame.sky_top.w * floor_ao;

    let screen_glow = select(vec3<f32>(0.0), albedo * 0.92, tex_id == 5u && mode != 1u);
    var color = ambient + lo + obj.emissive_sel.xyz + screen_glow;
    if obj.emissive_sel.w > 0.5 {
        let rim = pow(1.0 - ndotv, 2.4);
        color = mix(color, vec3<f32>(1.0, 0.48, 0.06) * 1.35, rim * 0.80);
    }

    // Store post-ACES perceptual sRGB in the 4× MSAA Rgba8Unorm target so FXAA works in perceptual space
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
