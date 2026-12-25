// Resolve and reconstruct scene-linear radiance before the display curve.
struct FxaaParams {
    target_is_srgb: f32,
    inv_output_w: f32,
    inv_output_h: f32,
    sample_weight: f32,
    gi: vec4<f32>,
    vp: mat4x4<f32>,
    prev_vp: mat4x4<f32>,
    eye: vec4<f32>,
    prev_eye: vec4<f32>,
    photo: vec4<f32>, // .x = exposure_mul, .y = tone_mapping (0=ACES, 1=AgX, 2=Neutral), .z = transparent_bg, .w = rendered_flag
    dof: vec4<f32>,   // .x = focus_distance, .y = coc_scale_px, .z = max_blur_px
    atmo: vec4<f32>,  // .x = fog_density, .y = vignette, .z = bloom_strength, .w = color_temp
    fog_color: vec4<f32>, // .rgb = sRGB fog color
};

@group(0) @binding(0) var<uniform> params: FxaaParams;
@group(0) @binding(1) var resolved_tex: texture_2d<f32>;
@group(0) @binding(2) var resolved_sampler: sampler;

@group(1) @binding(0) var positions: texture_2d<f32>;
@group(1) @binding(1) var normals: texture_2d<f32>;
@group(1) @binding(3) var reflectance: texture_2d<f32>;
@group(0) @binding(3) var last_frame: texture_2d<f32>;

fn project(q: vec4<f32>) -> vec2<f32> {
    return q.xy / max(q.w, 0.00001) * vec2<f32>(0.5, -0.5) + 0.5;
}

fn unpack_light(c: vec3<f32>) -> vec3<f32> {
    return c / max(1.0 - 6.0 * max(max(c.r, c.g), c.b), 0.001);
}

// Only replace a fraction of the existing environment contribution on a
// plausible front-face intersection. Misses leave the HDR environment intact.
fn screen_reflection(uv: vec2<f32>, base: vec3<f32>) -> vec3<f32> {
    if params.eye.w <= 0.0 { return base; }
    let dims = vec2<f32>(textureDimensions(positions));
    let pixel = vec2<i32>(uv * dims);
    let mat = textureLoad(reflectance, pixel, 0);
    let p = textureLoad(positions, pixel, 0);
    if p.w <= 0.0 || mat.w >= 0.52 { return base; }
    let n = normalize(textureLoad(normals, pixel, 0).xyz);
    let v = normalize(params.eye.xyz - p.xyz);
    let nv = dot(n,v);
    if nv <= 0.02 { return base; }
    let ray = reflect(-v, n);
    let start = p.xyz + n * max(0.002, 0.001*p.w);
    let stride = clamp(p.w * 0.004, 0.005, 0.045);
    var lo = 0.0;
    for (var i = 1; i <= 26; i++) {
        let t = f32(i);
        var hi = stride * t * (1.0 + 0.34*t);
        let sample_p = start + ray*hi;
        let clip = params.vp * vec4<f32>(sample_p, 1.0);
        var hit = project(clip);
        if clip.w <= 0.0 || any(abs(hit - 0.5) >= vec2<f32>(0.5)) { break; }
        let d = textureLoad(positions, vec2<i32>(hit*dims), 0).w;
        if d < 0.0001 || length(sample_p - params.eye.xyz) < d {
            lo = hi;
            continue;
        }
        for (var k = 0; k < 5; k++) {
            let mid = (lo + hi)*0.5;
            let test = start + ray*mid;
            let coord = project(params.vp * vec4<f32>(test,1.0));
            let depth = textureLoad(positions, vec2<i32>(coord*dims), 0).w;
            if depth > 0.0 && length(test - params.eye.xyz) >= depth {
                hi = mid;
                hit = coord;
            } else { lo = mid; }
        }
        let q = vec2<i32>(hit*dims);
        let at = textureLoad(positions, q, 0);
        let facing = -dot(ray, textureLoad(normals, q, 0).xyz);
        if hi < stride || facing < 0.04 || distance(at.xyz, start+hi*ray) > 0.018 + 0.006*p.w { break; }
        let edge = 0.5 - max(abs(hit.x - 0.5), abs(hit.y - 0.5));
        let confidence = smoothstep(0.0,0.065,edge) * (1.0-smoothstep(0.12,0.52,mat.w));
        let f = mat.rgb + (vec3<f32>(1.0)-mat.rgb)*pow(clamp(1.0-nv,0.0,1.0),5.0);
        let reflected = unpack_light(textureSampleLevel(resolved_tex, resolved_sampler, hit, 0.0).rgb);
        return mix(base, reflected, f * (confidence * params.eye.w));
    }
    return base;
}

// Gather one diffuse bounce from visible, currently lit surfaces. This never
// samples history, so a material edit or camera cut cannot feed back old light.
fn bounce(uv: vec2<f32>) -> vec3<f32> {
    if params.gi.x <= 0.0 { return vec3<f32>(0.0); }
    let dims = vec2<f32>(textureDimensions(positions));
    let xy = vec2<i32>(uv*dims);
    let p = textureLoad(positions, xy, 0);
    let n = textureLoad(normals, xy, 0);
    if n.w < 0.5 { return vec3<f32>(0.0); }
    let bits = u32(round((n.w - 1.0) * 1024.0));
    let tint = vec3<f32>(f32(bits & 7u)/7.0, f32((bits>>3u)&15u)/15.0, f32(bits>>7u)/7.0);
    let radius = clamp(0.48 / max(0.1, p.w), 0.04, 0.3)*dims.y;
    var total = vec3<f32>(0.0);
    for (var i = 0; i < 12; i++) {
        let angle = f32(i)*2.399963 + params.gi.y;
        let delta = vec2<f32>(cos(angle), sin(angle)) * radius * ((f32(i)+1.0)/12.0);
        let q = xy + vec2<i32>(round(delta));
        if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(dims)) { continue; }
        let other = textureLoad(normals, q, 0);
        let v = textureLoad(positions, q, 0).xyz - p.xyz;
        let d = length(v);
        if other.w < 0.5 || d < 0.012 || d > 0.65 { continue; }
        let dir = v / d;
        let form = max(dot(n.xyz,dir)-0.04,0.0) * max(dot(other.xyz,-dir),0.0);
        if form <= 0.0 { continue; }
        // Reject a foreground surface crossing the midpoint of the segment.
        let mid = textureLoad(positions, (xy+q)/2, 0).w;
        if mid > 0.0 && mid < p.w - d - 0.02 { continue; }
        let raw = textureLoad(resolved_tex, q, 0).rgb;
        let src = raw / max(1.0 - 6.0*max(max(raw.r,raw.g),raw.b), 0.001);
        total += min(src, vec3<f32>(3.0)) * form * (1.0-smoothstep(0.05,0.65,d));
    }
    return total * (tint*tint) * (params.gi.x / 6.0);
}

struct FxaaOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

fn aces_tonemap(color: vec3<f32>) -> vec3<f32> {
    let x = max(color, vec3<f32>(0.0));
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14),
                 vec3<f32>(0.0), vec3<f32>(1.0));
}

// Troy Sobotka / Blender AgX display transform (column-major matrices).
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
    // AgX contrast output is ~2.2-encoded; convert back to linear before sRGB display curve.
    return pow(v, vec3<f32>(2.2));
}

// Khronos PBR Neutral tone mapper for color-accurate product visualization.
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

fn tonemap(color: vec3<f32>) -> vec3<f32> {
    let exposed = max(color * params.photo.x, vec3<f32>(0.0));
    let mode = u32(params.photo.y + 0.5);
    if mode == 1u {
        return agx_tonemap(exposed);
    }
    if mode == 2u {
        return pbr_neutral_tonemap(exposed);
    }
    return aces_tonemap(exposed);
}

fn apply_dof(uv: vec2<f32>, center_rgb: vec3<f32>) -> vec3<f32> {
    if params.dof.y <= 0.001 {
        return center_rgb;
    }
    let dims = vec2<f32>(textureDimensions(positions));
    let xy = clamp(vec2<i32>(uv * dims), vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1));
    let d_raw = textureLoad(positions, xy, 0).w;
    let d0 = select(80.0, d_raw, d_raw > 0.001);
    let focus = max(params.dof.x, 0.05);
    let coc0 = clamp(abs(d0 - focus) / max(d0, 0.1) * params.dof.y, 0.0, params.dof.z);
    if coc0 < 0.45 {
        return center_rgb;
    }
    let step = vec2<f32>(params.inv_output_w, params.inv_output_h);
    var accum = center_rgb;
    var wsum = 1.0;
    for (var i = 0; i < 16; i++) {
        let fi = f32(i);
        let r = sqrt((fi + 0.5) / 16.0) * coc0;
        let ang = fi * 2.3999632 + params.gi.y;
        let suv = clamp(uv + vec2<f32>(cos(ang), sin(ang)) * r * step, vec2<f32>(0.001), vec2<f32>(0.999));
        let sxy = clamp(vec2<i32>(suv * dims), vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1));
        let sd_raw = textureLoad(positions, sxy, 0).w;
        let sd = select(80.0, sd_raw, sd_raw > 0.001);
        let scoc = clamp(abs(sd - focus) / max(sd, 0.1) * params.dof.y, 0.0, params.dof.z);
        // Prevent crisp foreground edges from bleeding into blurred background
        let weight = select(clamp(scoc / max(coc0, 0.1), 0.0, 1.0), 1.0, sd >= d0 - 0.08);
        let tap = unpack_light(textureSampleLevel(resolved_tex, resolved_sampler, suv, 0.0).rgb);
        accum += tap * weight;
        wsum += weight;
    }
    return accum / max(wsum, 1.0);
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

// Four bilinear taps integrate the output pixel. At 1:1 the offsets vanish;
// the render size can be capped independently on each axis.
fn sample_ssaa(uv: vec2<f32>, offset: vec2<f32>) -> vec3<f32> {
    let other = vec2<f32>(offset.x, -offset.y);
    let linear = 0.25 * (
        textureSampleLevel(resolved_tex, resolved_sampler, uv + offset, 0.0).rgb +
        textureSampleLevel(resolved_tex, resolved_sampler, uv - offset, 0.0).rgb +
        textureSampleLevel(resolved_tex, resolved_sampler, uv + other, 0.0).rgb +
        textureSampleLevel(resolved_tex, resolved_sampler, uv - other, 0.0).rgb
    );
    return linear;
}

fn reconstruct(in: FxaaOut) -> vec3<f32> {
    let step = vec2<f32>(params.inv_output_w, params.inv_output_h);
    let input_pitch = 1.0 / vec2<f32>(textureDimensions(resolved_tex));
    let texel = max(step - input_pitch, vec2<f32>(0.0));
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

    var filtered = rgb_m;
    if range >= max(0.004, luma_max * 0.095) {
        var dir = vec2<f32>(
            -((luma_nw + luma_ne) - (luma_sw + luma_se)),
            ((luma_nw + luma_sw) - (luma_ne + luma_se))
        );
        let dir_reduce = max((luma_nw + luma_ne + luma_sw + luma_se) * (0.25 * 0.10), 1.0 / 128.0);
        let rcp_dir_min = 1.0 / (min(abs(dir.x), abs(dir.y)) + dir_reduce);
        dir = clamp(dir * rcp_dir_min, vec2<f32>(-6.0), vec2<f32>(6.0)) * step;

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
            filtered = rgb_a;
        } else {
            filtered = rgb_b;
        }
    }

    // Keep thin rails and bevel highlights: FXAA only assists the area resolve.
    // Do not scatter bright neighbors onto unrelated edges in the editor.
    // On an isolated subpixel rail the center lies outside all four diagonal
    // neighbors. Preserve its covered energy instead of averaging it away.
    let neighbor_min = min(min(luma_nw, luma_ne), min(luma_sw, luma_se));
    let neighbor_max = max(max(luma_nw, luma_ne), max(luma_sw, luma_se));
    let isolated = max(neighbor_min-luma_m, luma_m-neighbor_max) / max(range, 0.001);
    let linear = mix(rgb_m, filtered, mix(0.85, 0.22, smoothstep(0.25, 0.85, isolated)));
    // Inverse of pack_radiance, after filtering in the same space as MSAA.
    let peak = max(max(linear.r, linear.g), linear.b);
    let lit = linear / max(1.0 - 6.0 * peak, 0.001) + bounce(uv);
    let refl = screen_reflection(uv, lit);
    let bloomed = soft_emissive_bloom(uv, refl);
    let dofed = apply_dof(uv, bloomed);
    return apply_atmosphere(uv, dofed);
}

fn apply_atmosphere(uv: vec2<f32>, rgb: vec3<f32>) -> vec3<f32> {
    var out = rgb;
    // 1) Exponential distance fog (softly blends far geometry into atmosphere)
    if params.atmo.x > 0.0005 && params.photo.z < 0.5 {
        let dims = vec2<f32>(textureDimensions(positions));
        let xy = clamp(vec2<i32>(uv * dims), vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1));
        let d_raw = textureLoad(positions, xy, 0).w;
        if d_raw > 0.001 {
            let f = 1.0 - exp(-params.atmo.x * d_raw * d_raw * 0.045);
            let fc = pow(clamp(params.fog_color.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(2.2));
            out = mix(out, fc, clamp(f, 0.0, 0.92));
        }
    }
    // 2) Warm/cool color temperature balance (-1 cool blue .. +1 warm gold)
    let temp = clamp(params.atmo.w, -1.0, 1.0);
    if abs(temp) > 0.001 {
        let shift = vec3<f32>(1.0 + temp * 0.14, 1.0 + temp * 0.02, 1.0 - temp * 0.14);
        out *= max(shift, vec3<f32>(0.65));
    }
    // 3) Subtle photographic edge vignette
    if params.atmo.y > 0.001 {
        let dist = length(uv - vec2<f32>(0.5)) * 1.4142135;
        let vig = 1.0 - clamp(params.atmo.y, 0.0, 1.0) * smoothstep(0.32, 1.05, dist) * 0.65;
        out *= vig;
    }
    return out;
}

fn soft_emissive_bloom(uv: vec2<f32>, base_rgb: vec3<f32>) -> vec3<f32> {
    if params.photo.w < 0.5 || params.atmo.z <= 0.001 {
        return base_rgb;
    }
    let dims = vec2<f32>(textureDimensions(positions));
    let step = vec2<f32>(params.inv_output_w, params.inv_output_h);
    var glow = vec3<f32>(0.0);
    var taps = array<vec2<f32>, 8>(
        vec2<f32>( 1.0,  0.0), vec2<f32>(-1.0,  0.0),
        vec2<f32>( 0.0,  1.0), vec2<f32>( 0.0, -1.0),
        vec2<f32>( 0.707,  0.707), vec2<f32>(-0.707,  0.707),
        vec2<f32>( 0.707, -0.707), vec2<f32>(-0.707, -0.707),
    );
    // Three-ring wide-kernel bloom (tight ~2.2px + mid ~7.2px + wide ~18.5px)
    // emulating multi-mip Gaussian spill for warm lanterns, signage, and HUDs.
    for (var ring = 0; ring < 3; ring++) {
        let radius = select(select(2.2, 7.2, ring == 1), 18.5, ring == 2);
        let ring_w = select(select(1.0, 0.72, ring == 1), 0.42, ring == 2);
        let lo_thresh = select(select(0.95, 1.25, ring == 1), 1.55, ring == 2);
        for (var i = 0; i < 8; i++) {
            let suv = clamp(uv + taps[i] * step * radius, vec2<f32>(0.001), vec2<f32>(0.999));
            let sxy = clamp(vec2<i32>(suv * dims), vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1));
            if textureLoad(positions, sxy, 0).w <= 0.001 {
                continue;
            }
            let s = unpack_light(textureSampleLevel(resolved_tex, resolved_sampler, suv, 0.0).rgb);
            let peak = max(s.r, max(s.g, s.b));
            if peak > lo_thresh {
                let soft = smoothstep(lo_thresh, lo_thresh + 1.4, peak);
                glow += min(s * soft, vec3<f32>(2.5)) * ring_w;
            }
        }
    }
    return base_rgb + glow * (0.028 * clamp(params.atmo.z, 0.0, 4.0));
}

fn display(rgb: vec3<f32>, alpha: f32) -> vec4<f32> {
    let graded_lin = tonemap(rgb);
    if params.target_is_srgb > 0.5 {
        return vec4<f32>(graded_lin, alpha);
    }
    return vec4<f32>(linear_to_srgb(graded_lin), alpha);
}

@fragment
fn fs_fxaa(in: FxaaOut) -> @location(0) vec4<f32> {
    let rgb = reconstruct(in);
    var alpha = 1.0;
    if params.photo.z > 0.5 {
        alpha = clamp(textureSampleLevel(resolved_tex, resolved_sampler, in.uv, 0.0).a, 0.0, 1.0);
    }
    return display(rgb, alpha);
}

// Fixed-function blending computes old + (sample - old) / N in RGBA16F.
// The weight is not surface opacity. Do not average tone-mapped display pixels.
@fragment
fn fs_accumulate(in: FxaaOut) -> @location(0) vec4<f32> {
    return vec4<f32>(reconstruct(in), params.sample_weight);
}

@fragment
fn fs_present(in: FxaaOut) -> @location(0) vec4<f32> {
    let rgb = textureSampleLevel(resolved_tex, resolved_sampler, in.uv, 0.0).rgb;
    var alpha = 1.0;
    if params.photo.z > 0.5 {
        let dims = vec2<f32>(textureDimensions(positions));
        let xy = clamp(vec2<i32>(in.uv * dims), vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1));
        let has_opaque = textureLoad(positions, xy, 0).w > 0.001;
        let peak = max(rgb.r, max(rgb.g, rgb.b));
        alpha = select(select(0.0, clamp(peak * 3.0 + 0.15, 0.12, 1.0), peak > 0.0005), 1.0, has_opaque);
    }
    return display(rgb, alpha);
}

// Reproject world position through the previous camera. A geometry or
// material edit invalidates the history on the CPU. Depth rejects disocclusion;
// a current-neighbourhood clamp prevents trails on fine specular highlights.
@fragment
fn fs_motion(in: FxaaOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let p = textureLoad(positions, vec2<i32>(uv*vec2<f32>(textureDimensions(positions))), 0);
    let lit = reconstruct(in);
    let current = vec4<f32>(lit, p.w);
    if p.w <= 0.0 || params.prev_eye.w < 0.5 { return current; }
    let clip = params.prev_vp * vec4<f32>(p.xyz, 1.0);
    // Project the same G-buffer sample twice. Its subpixel offset from the
    // reconstructed output center is not part of the motion vector.
    let prev = uv + project(clip) - project(params.vp * vec4<f32>(p.xyz, 1.0));
    if clip.w <= 0.0 || any(abs(prev-0.5) >= vec2<f32>(0.5)) { return current; }
    let old = textureSampleLevel(last_frame, resolved_sampler, prev, 0.0);
    let expected = distance(p.xyz, params.prev_eye.xyz);
    if abs(old.w-expected) > max(0.005, expected*0.009) { return current; }
    let step = vec2<f32>(params.inv_output_w,params.inv_output_h);
    let speed = length((prev-uv)/step);
    var low = lit;
    var high = lit;
    for (var i = 0; i < 4; i++) {
        let offset = vec2<f32>(f32(i%2),f32(i/2))*2.0 - 1.0;
        let neighbor = unpack_light(textureSampleLevel(resolved_tex, resolved_sampler, uv+offset*step*0.75,0.0).rgb);
        low = min(low, neighbor);
        high = max(high, neighbor);
    }
    let history = clamp(old.rgb,low,high);
    let disagreement = length(history-lit) / (0.08+length(lit));
    let weight = 0.48 * (1.0-smoothstep(2.0,20.0,speed)) / (1.0 + 4.0*disagreement);
    return vec4<f32>(mix(lit,history,weight),p.w);
}
