// Fullscreen bilinear HDR storage-buffer presenter for real-time progressive viewport path tracing.
// Applies exposure EV + AgX / ACES / Khronos PBR Neutral tone mapping and sRGB display encoding
// matching `fxaa.wgsl` and `qa_3d_core::pathtracer::tonemap_linear_to_rgba8`.

struct PresentParams {
    dims: vec4<u32>,      // width, height, tone_mapping (0=ACES, 1=AgX, 2=Neutral), target_is_srgb
    exposure: vec4<f32>,  // exposure_mult, 0, 0, 0
};

@group(0) @binding(0) var<uniform> params: PresentParams;
@group(0) @binding(1) var<storage, read> hdr_pixels: array<vec4<f32>>;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_present(@builtin(vertex_index) vid: u32) -> VsOut {
    let x = f32(i32(vid & 1u) * 4 - 1);
    let y = f32(i32(vid & 2u) * 2 - 1);
    var out: VsOut;
    out.clip_pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}

fn fetch_hdr(x: i32, y: i32, w: i32, h: i32) -> vec4<f32> {
    let cx = clamp(x, 0, w - 1);
    let cy = clamp(y, 0, h - 1);
    return hdr_pixels[u32(cy * w + cx)];
}

fn sample_bilinear(uv: vec2<f32>) -> vec4<f32> {
    let w = i32(params.dims.x);
    let h = i32(params.dims.y);
    let fx = uv.x * f32(w) - 0.5;
    let fy = uv.y * f32(h) - 0.5;
    let x0 = i32(floor(fx));
    let y0 = i32(floor(fy));
    let tx = clamp(fx - f32(x0), 0.0, 1.0);
    let ty = clamp(fy - f32(y0), 0.0, 1.0);
    let c00 = fetch_hdr(x0, y0, w, h);
    let c10 = fetch_hdr(x0 + 1, y0, w, h);
    let c01 = fetch_hdr(x0, y0 + 1, w, h);
    let c11 = fetch_hdr(x0 + 1, y0 + 1, w, h);
    return mix(mix(c00, c10, tx), mix(c01, c11, tx), ty);
}

fn aces_tonemap(color: vec3<f32>) -> vec3<f32> {
    let x = max(color, vec3<f32>(0.0));
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn agx_default_contrast(x: vec3<f32>) -> vec3<f32> {
    let x2 = x * x;
    let x4 = x2 * x2;
    return 15.5 * x4 * x2
        - 40.14 * x4 * x
        + 31.96 * x4
        - 6.868 * x2 * x
        + 0.4298 * x2
        + 0.1191 * x
        - 0.00232;
}

fn agx_tonemap(color: vec3<f32>) -> vec3<f32> {
    let inset = mat3x3<f32>(
        vec3<f32>(0.84247906, 0.04232824, 0.04237565),
        vec3<f32>(0.07843360, 0.87846864, 0.07843360),
        vec3<f32>(0.07922375, 0.07916613, 0.87914297)
    );
    let outset = mat3x3<f32>(
        vec3<f32>(1.19687900, -0.05289685, -0.05297164),
        vec3<f32>(-0.09802088, 1.15190313, -0.09804345),
        vec3<f32>(-0.09902974, -0.09896118, 1.15107367)
    );
    var v = max(inset * max(color, vec3<f32>(0.0)), vec3<f32>(1e-10));
    v = clamp((log2(v) - (-12.47393)) / (4.026069 - (-12.47393)), vec3<f32>(0.0), vec3<f32>(1.0));
    v = agx_default_contrast(v);
    v = clamp(outset * v, vec3<f32>(0.0), vec3<f32>(1.0));
    return pow(v, vec3<f32>(2.2));
}

fn pbr_neutral_tonemap(color: vec3<f32>) -> vec3<f32> {
    let x = max(color, vec3<f32>(0.0));
    let start_comp = 0.8 - 0.04;
    let desat = 0.15;
    let x_min = min(x.r, min(x.g, x.b));
    let offset = select(0.04, x_min - 6.25 * x_min * x_min, x_min < 0.08);
    var c = x - vec3<f32>(offset);
    let peak = max(c.r, max(c.g, c.b));
    if peak < start_comp {
        return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    let d = 1.0 - start_comp;
    let new_peak = 1.0 - d * d / (peak + d - start_comp);
    c *= new_peak / max(peak, 1e-6);
    let g = 1.0 - 1.0 / (desat * (peak - new_peak) + 1.0);
    return clamp(mix(c, vec3<f32>(new_peak), g), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn linear_to_srgb_ch(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    if x <= 0.0031308 {
        return x * 12.92;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(linear_to_srgb_ch(c.r), linear_to_srgb_ch(c.g), linear_to_srgb_ch(c.b));
}

@fragment
fn fs_present(in: VsOut) -> @location(0) vec4<f32> {
    let sample = sample_bilinear(in.uv);
    let exposed = max(sample.rgb * params.exposure.x, vec3<f32>(0.0));
    var graded = aces_tonemap(exposed);
    if params.dims.z == 1u {
        graded = agx_tonemap(exposed);
    } else if params.dims.z == 2u {
        graded = pbr_neutral_tonemap(exposed);
    }
    let alpha = clamp(sample.a, 0.0, 1.0);
    if params.dims.w != 0u {
        return vec4<f32>(graded, alpha);
    }
    return vec4<f32>(linear_to_srgb(graded), alpha);
}
