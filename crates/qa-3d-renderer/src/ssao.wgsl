// QuickAgent 建模工厂 — G-Buffer Prepass + Dual-Radius World-Space SSAO + Edge-Preserving Bilateral Blur

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    sky_top: vec4<f32>,
    sky_horizon: vec4<f32>,
    render_flags: vec4<f32>, // .x = target_is_srgb, .y = inv_w, .z = inv_h
    light_pos_dir: array<vec4<f32>, 4>,
    light_color_int: array<vec4<f32>, 4>,
};

struct ObjectUniforms {
    model: mat4x4<f32>,
    normal_mat: mat4x4<f32>,
    base_color: vec4<f32>,
    pbr_params: vec4<f32>,
    emissive_sel: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var<storage, read> objects: array<ObjectUniforms>;

struct VertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct GbufVertOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
};

struct GbufFragOut {
    @location(0) world_pos_depth: vec4<f32>,
    @location(1) world_norm_mask: vec4<f32>,
};

@vertex
fn vs_gbuf(in: VertexIn, @builtin(instance_index) inst: u32) -> GbufVertOut {
    let obj = objects[inst];
    let wp = obj.model * vec4<f32>(in.pos, 1.0);
    let wn = normalize((obj.normal_mat * vec4<f32>(in.normal, 0.0)).xyz);
    var out: GbufVertOut;
    out.clip_pos = frame.view_proj * wp;
    out.world_pos = wp.xyz;
    out.world_normal = wn;
    return out;
}

@fragment
fn fs_gbuf(in: GbufVertOut) -> GbufFragOut {
    let dist = length(in.world_pos - frame.camera_pos.xyz);
    var out: GbufFragOut;
    out.world_pos_depth = vec4<f32>(in.world_pos, dist);
    out.world_norm_mask = vec4<f32>(normalize(in.world_normal), 1.0);
    return out;
}

// ── Fullscreen Triangle + Dual-Radius World-Space SSAO ───────────────────────

@group(1) @binding(0) var gbuf_pos_tex: texture_2d<f32>;
@group(1) @binding(1) var gbuf_norm_tex: texture_2d<f32>;
@group(1) @binding(2) var gbuf_sampler: sampler;

struct FullOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) vid: u32) -> FullOut {
    var pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0)
    );
    let p = pts[vid];
    var out: FullOut;
    out.clip_pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

fn ign(xy: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(xy, vec2<f32>(0.06711056, 0.00583715))));
}

@fragment
fn fs_ssao(in: FullOut) -> @location(0) vec4<f32> {
    let nm = textureSample(gbuf_norm_tex, gbuf_sampler, in.uv);
    if nm.w < 0.5 {
        return vec4<f32>(1.0, 1.0, 1.0, 1.0);
    }
    let pd = textureSample(gbuf_pos_tex, gbuf_sampler, in.uv);
    let pos = pd.xyz;
    let depth = pd.w;
    let n = normalize(nm.xyz);

    // Screen-space spiral directions scaled inversely by camera distance for stable world-space radii
    let texel = vec2<f32>(frame.render_flags.y, frame.render_flags.z);
    let ang0 = ign(in.clip_pos.xy) * 6.2831853;
    let px_scale = clamp(1.45 / max(depth, 0.35), 0.25, 2.2);

    var occ_micro = 0.0;
    var occ_macro = 0.0;
    const SAMPLES: i32 = 16;

    for (var i = 0; i < SAMPLES; i++) {
        let fi = f32(i);
        let frac = (fi + 0.5) / f32(SAMPLES);
        let ang = ang0 + fi * 2.3999632; // golden angle spiral
        let dir = vec2<f32>(cos(ang), sin(ang));

        // 1) Micro contact crevice AO (radius ~14px @ 1.5m -> grounds keyboard, feet, drawers, pot rim)
        let r_micro = (3.0 + frac * 15.0) * px_scale;
        let uv1 = clamp(in.uv + dir * r_micro * texel, vec2<f32>(0.001), vec2<f32>(0.999));
        let nm1 = textureSample(gbuf_norm_tex, gbuf_sampler, uv1);
        if nm1.w > 0.5 {
            let p1 = textureSample(gbuf_pos_tex, gbuf_sampler, uv1).xyz;
            let diff = p1 - pos;
            let d = length(diff);
            if d > 0.004 && d < 0.16 {
                let vn = dot(n, diff / d);
                let w = smoothstep(0.16, 0.02, d) * max(vn - 0.08, 0.0);
                occ_micro += w;
            }
        }

        // 2) Macro room / furniture AO (radius ~46px @ 1.5m -> wall corners, under desk, around chair)
        let r_macro = (10.0 + frac * 48.0) * px_scale;
        let uv2 = clamp(in.uv + dir * r_macro * texel, vec2<f32>(0.001), vec2<f32>(0.999));
        let nm2 = textureSample(gbuf_norm_tex, gbuf_sampler, uv2);
        if nm2.w > 0.5 {
            let p2 = textureSample(gbuf_pos_tex, gbuf_sampler, uv2).xyz;
            let diff = p2 - pos;
            let d = length(diff);
            if d > 0.015 && d < 0.62 {
                let vn = dot(n, diff / d);
                let w = smoothstep(0.62, 0.06, d) * max(vn - 0.10, 0.0);
                occ_macro += w;
            }
        }
    }

    let ao_micro = 1.0 - clamp((occ_micro / f32(SAMPLES)) * 2.25, 0.0, 0.72);
    let ao_macro = 1.0 - clamp((occ_macro / f32(SAMPLES)) * 1.95, 0.0, 0.62);
    let ao = clamp(ao_micro * ao_macro, 0.18, 1.0);
    return vec4<f32>(ao, ao, ao, 1.0);
}

// ── Edge-Preserving 5×5 Bilateral Blur for Silky Noise-Free AO ───────────────

@group(1) @binding(3) var ssao_raw_tex: texture_2d<f32>;

@fragment
fn fs_ssao_blur(in: FullOut) -> @location(0) vec4<f32> {
    let nm0 = textureSample(gbuf_norm_tex, gbuf_sampler, in.uv);
    if nm0.w < 0.5 {
        return vec4<f32>(1.0, 1.0, 1.0, 1.0);
    }
    let d0 = textureSample(gbuf_pos_tex, gbuf_sampler, in.uv).w;
    let n0 = normalize(nm0.xyz);
    let texel = vec2<f32>(frame.render_flags.y, frame.render_flags.z);

    var sum = 0.0;
    var wsum = 0.0;
    for (var dy = -2; dy <= 2; dy++) {
        for (var dx = -2; dx <= 2; dx++) {
            let off = vec2<f32>(f32(dx), f32(dy)) * texel * 1.6;
            let suv = clamp(in.uv + off, vec2<f32>(0.001), vec2<f32>(0.999));
            let s_nm = textureSample(gbuf_norm_tex, gbuf_sampler, suv);
            let s_d = textureSample(gbuf_pos_tex, gbuf_sampler, suv).w;
            let s_ao = textureSample(ssao_raw_tex, gbuf_sampler, suv).r;

            let spatial = exp(-f32(dx * dx + dy * dy) * 0.22);
            let depth_w = exp(-abs(s_d - d0) * 14.0);
            let norm_w = pow(max(dot(n0, normalize(s_nm.xyz)), 0.0), 6.0);
            let w = spatial * depth_w * norm_w * s_nm.w;
            sum += s_ao * w;
            wsum += w;
        }
    }
    let blurred = select(1.0, sum / wsum, wsum > 0.0001);
    return vec4<f32>(blurred, blurred, blurred, 1.0);
}
