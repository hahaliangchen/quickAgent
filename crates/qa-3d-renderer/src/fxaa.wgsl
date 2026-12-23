// FXAA 3.11 + Soft Sunlit Daylight Bloom + Subtle Filmic Vignette Composite Pass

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

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = clamped * 12.92;
    let hi = 1.055 * pow(clamped, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(hi, lo, clamped <= vec3<f32>(0.0031308));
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

// Soft 12-tap dual-ring bloom glow on bright sunlit window & metallic specular highlights
fn sample_soft_bloom(uv: vec2<f32>, texel: vec2<f32>) -> vec3<f32> {
    var bloom = vec3<f32>(0.0);
    var offsets = array<vec2<f32>, 12>(
        vec2<f32>( 1.0,  0.0), vec2<f32>(-1.0,  0.0), vec2<f32>( 0.0,  1.0), vec2<f32>( 0.0, -1.0),
        vec2<f32>( 0.707,  0.707), vec2<f32>(-0.707,  0.707), vec2<f32>( 0.707, -0.707), vec2<f32>(-0.707, -0.707),
        vec2<f32>( 2.2,  0.9), vec2<f32>(-2.2,  0.9), vec2<f32>( 0.9, -2.2), vec2<f32>(-0.9,  2.2)
    );
    for (var i = 0; i < 12; i++) {
        let r = select(8.0, 20.0, i >= 8);
        let suv = clamp(uv + offsets[i] * texel * r, vec2<f32>(0.001), vec2<f32>(0.999));
        let c = textureSample(resolved_tex, resolved_sampler, suv).rgb;
        let l = fxaa_luma(c);
        let bright = max(l - 0.86, 0.0) / 0.14;
        bloom += c * bright * bright;
    }
    return bloom / 12.0;
}

// Rotated-grid 4-tap supersampled resolve for 1.5× SSAA -> 1× output (eliminates shallow-angle jaggies)
fn sample_ssaa(uv: vec2<f32>, texel: vec2<f32>) -> vec3<f32> {
    let o1 = vec2<f32>( 0.35,  0.15) * texel;
    let o2 = vec2<f32>(-0.35, -0.15) * texel;
    let o3 = vec2<f32>(-0.15,  0.35) * texel;
    let o4 = vec2<f32>( 0.15, -0.35) * texel;
    return 0.25 * (
        textureSample(resolved_tex, resolved_sampler, uv + o1).rgb +
        textureSample(resolved_tex, resolved_sampler, uv + o2).rgb +
        textureSample(resolved_tex, resolved_sampler, uv + o3).rgb +
        textureSample(resolved_tex, resolved_sampler, uv + o4).rgb
    );
}

@fragment
fn fs_fxaa(in: FxaaOut) -> @location(0) vec4<f32> {
    let texel = vec2<f32>(params.inv_w, params.inv_h);
    let step = texel * 1.5; // output-pixel pitch inside the 1.5× SSAA buffer
    let uv = in.uv;

    let rgb_m = sample_ssaa(uv, texel);
    let rgb_nw = sample_ssaa(uv + vec2<f32>(-1.0, -1.0) * step, texel);
    let rgb_ne = sample_ssaa(uv + vec2<f32>( 1.0, -1.0) * step, texel);
    let rgb_sw = sample_ssaa(uv + vec2<f32>(-1.0,  1.0) * step, texel);
    let rgb_se = sample_ssaa(uv + vec2<f32>( 1.0,  1.0) * step, texel);

    let luma_m = fxaa_luma(rgb_m);
    let luma_nw = fxaa_luma(rgb_nw);
    let luma_ne = fxaa_luma(rgb_ne);
    let luma_sw = fxaa_luma(rgb_sw);
    let luma_se = fxaa_luma(rgb_se);

    let luma_min = min(luma_m, min(min(luma_nw, luma_ne), min(luma_sw, luma_se)));
    let luma_max = max(luma_m, max(max(luma_nw, luma_ne), max(luma_sw, luma_se)));
    let range = luma_max - luma_min;

    var final_srgb = rgb_m;
    if range >= max(0.020, luma_max * 0.095) {
        var dir = vec2<f32>(
            -((luma_nw + luma_ne) - (luma_sw + luma_se)),
            ((luma_nw + luma_sw) - (luma_ne + luma_se))
        );
        let dir_reduce = max((luma_nw + luma_ne + luma_sw + luma_se) * (0.25 * 0.10), 1.0 / 128.0);
        let rcp_dir_min = 1.0 / (min(abs(dir.x), abs(dir.y)) + dir_reduce);
        dir = clamp(dir * rcp_dir_min, vec2<f32>(-10.0), vec2<f32>(10.0)) * step;

        let rgb_a = 0.5 * (
            sample_ssaa(uv + dir * (1.0 / 3.0 - 0.5), texel) +
            sample_ssaa(uv + dir * (2.0 / 3.0 - 0.5), texel)
        );
        let rgb_b = rgb_a * 0.5 + 0.25 * (
            sample_ssaa(uv + dir * -0.5, texel) +
            sample_ssaa(uv + dir *  0.5, texel)
        );
        let luma_b = fxaa_luma(rgb_b);
        if luma_b < luma_min || luma_b > luma_max {
            final_srgb = rgb_a;
        } else {
            final_srgb = rgb_b;
        }
    }

    // Add gentle sunlit window bloom & very subtle photographic lens vignette
    let bloom = sample_soft_bloom(uv, texel);
    let lin = srgb_to_linear(final_srgb) + srgb_to_linear(bloom) * 0.18;
    let d_center = length(uv - vec2<f32>(0.5, 0.5));
    let vignette = 1.0 - smoothstep(0.48, 0.92, d_center) * 0.10;
    let graded_lin = clamp(lin * vignette, vec3<f32>(0.0), vec3<f32>(1.0));

    if params.target_is_srgb > 0.5 {
        return vec4<f32>(graded_lin, 1.0);
    }
    return vec4<f32>(linear_to_srgb(graded_lin), 1.0);
}
