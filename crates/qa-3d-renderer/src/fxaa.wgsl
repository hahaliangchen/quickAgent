// FXAA 3.11 Edge-Directed Post-Process Composite Pass (4× MSAA Resolved sRGB -> Final Target)

struct FxaaParams {
    target_is_srgb: f32,
    inv_w: f32,
    inv_h: f32,
    _pad: f32,
};

@group(0) @binding(0) var<uniform> params: FxaaParams;
@group(0) @binding(1) var resolved_tex: texture_2d<f32>;
@group(0) @binding(2) var resolved_sampler: sampler;

struct FxaaOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = clamped / 12.92;
    let hi = pow((clamped + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, clamped <= vec3<f32>(0.04045));
}

fn fxaa_luma(rgb: vec3<f32>) -> f32 {
    return dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
}

@vertex
fn vs_fxaa(@builtin(vertex_index) vid: u32) -> FxaaOut {
    var pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0)
    );
    let p = pts[vid];
    var out: FxaaOut;
    out.clip_pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_fxaa(in: FxaaOut) -> @location(0) vec4<f32> {
    let texel = vec2<f32>(params.inv_w, params.inv_h);
    let uv = in.uv;

    let rgb_m = textureSample(resolved_tex, resolved_sampler, uv).rgb;
    let rgb_nw = textureSample(resolved_tex, resolved_sampler, uv + vec2<f32>(-1.0, -1.0) * texel).rgb;
    let rgb_ne = textureSample(resolved_tex, resolved_sampler, uv + vec2<f32>(1.0, -1.0) * texel).rgb;
    let rgb_sw = textureSample(resolved_tex, resolved_sampler, uv + vec2<f32>(-1.0, 1.0) * texel).rgb;
    let rgb_se = textureSample(resolved_tex, resolved_sampler, uv + vec2<f32>(1.0, 1.0) * texel).rgb;

    let luma_m = fxaa_luma(rgb_m);
    let luma_nw = fxaa_luma(rgb_nw);
    let luma_ne = fxaa_luma(rgb_ne);
    let luma_sw = fxaa_luma(rgb_sw);
    let luma_se = fxaa_luma(rgb_se);

    let luma_min = min(luma_m, min(min(luma_nw, luma_ne), min(luma_sw, luma_se)));
    let luma_max = max(luma_m, max(max(luma_nw, luma_ne), max(luma_sw, luma_se)));
    let range = luma_max - luma_min;

    var final_srgb = rgb_m;
    if range >= max(0.0312, luma_max * 0.125) {
        var dir = vec2<f32>(
            -((luma_nw + luma_ne) - (luma_sw + luma_se)),
            ((luma_nw + luma_sw) - (luma_ne + luma_se))
        );
        let dir_reduce = max((luma_nw + luma_ne + luma_sw + luma_se) * (0.25 * 0.125), 1.0 / 128.0);
        let rcp_dir_min = 1.0 / (min(abs(dir.x), abs(dir.y)) + dir_reduce);
        dir = clamp(dir * rcp_dir_min, vec2<f32>(-6.0), vec2<f32>(6.0)) * texel;

        let rgb_a = 0.5 * (
            textureSample(resolved_tex, resolved_sampler, uv + dir * (1.0 / 3.0 - 0.5)).rgb +
            textureSample(resolved_tex, resolved_sampler, uv + dir * (2.0 / 3.0 - 0.5)).rgb
        );
        let rgb_b = rgb_a * 0.5 + 0.25 * (
            textureSample(resolved_tex, resolved_sampler, uv + dir * -0.5).rgb +
            textureSample(resolved_tex, resolved_sampler, uv + dir * 0.5).rgb
        );
        let luma_b = fxaa_luma(rgb_b);
        if luma_b < luma_min || luma_b > luma_max {
            final_srgb = rgb_a;
        } else {
            final_srgb = rgb_b;
        }
    }

    if params.target_is_srgb > 0.5 {
        return vec4<f32>(srgb_to_linear(final_srgb), 1.0);
    }
    return vec4<f32>(final_srgb, 1.0);
}
