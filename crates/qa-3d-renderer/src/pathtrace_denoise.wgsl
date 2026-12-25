// GPU Edge-Preserving À-Trous Wavelet Denoiser guided by Albedo, Normal & Depth AOVs.

struct DenoiseParams {
    width: u32,
    height: u32,
    step: i32,
    pass_idx: u32,
};

struct GpuGuideAov {
    albedo_depth: vec4<f32>,
    normal_hits: vec4<f32>,
};

@group(0) @binding(0) var<uniform> dparams: DenoiseParams;
@group(0) @binding(1) var<storage, read> src_hdr: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> guides: array<GpuGuideAov>;
@group(0) @binding(3) var<storage, read_write> dst_hdr: array<vec4<f32>>;

fn kernel_weight(d: i32) -> f32 {
    let ad = abs(d);
    if ad == 0 {
        return 1.0;
    }
    if ad == 1 {
        return 2.0 / 3.0;
    }
    return 1.0 / 6.0;
}

@compute @workgroup_size(8, 8, 1)
fn cs_denoise(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = dparams.width;
    let h = dparams.height;
    if gid.x >= w || gid.y >= h {
        return;
    }
    let idx = gid.y * w + gid.x;
    let c0 = src_hdr[idx];
    let g0 = guides[idx];
    if g0.albedo_depth.w <= 0.0 || g0.normal_hits.w < 0.5 {
        dst_hdr[idx] = c0;
        return;
    }
    let sigma_c = 0.55 / (1.0 + 0.35 * f32(dparams.pass_idx));
    let inv_2sc2 = 0.5 / (sigma_c * sigma_c);
    let inv_2sn2 = 0.5 / (0.20 * 0.20);
    let inv_2sa2 = 0.5 / (0.06 * 0.06);
    let inv_2sd2 = 0.5 / (0.10 * 0.10);

    let rgb0 = c0.xyz;
    let n0 = g0.normal_hits.xyz;
    let a0 = g0.albedo_depth.xyz;
    let d0 = g0.albedo_depth.w;

    var accum = rgb0;
    var wsum = 1.0;
    let step = dparams.step;
    let iw = i32(w);
    let ih = i32(h);

    for (var dy = -2; dy <= 2; dy++) {
        let ny = clamp(i32(gid.y) + dy * step, 0, ih - 1);
        let ky = kernel_weight(dy);
        for (var dx = -2; dx <= 2; dx++) {
            if dx == 0 && dy == 0 {
                continue;
            }
            let nx = clamp(i32(gid.x) + dx * step, 0, iw - 1);
            let nidx = u32(ny) * w + u32(nx);
            let g1 = guides[nidx];
            if g1.albedo_depth.w <= 0.0 || g1.normal_hits.w < 0.5 {
                continue;
            }
            let rgb1 = src_hdr[nidx].xyz;
            let dc = length(rgb0 - rgb1) / (0.15 + max(length(rgb0), length(rgb1)));
            let dn = max(1.0 - clamp(dot(n0, g1.normal_hits.xyz), -1.0, 1.0), 0.0);
            let da = length(a0 - g1.albedo_depth.xyz);
            let dd = abs(d0 - g1.albedo_depth.w) / max(d0, 0.1);
            let weight = kernel_weight(dx)
                * ky
                * exp(-dc * dc * inv_2sc2 - dn * dn * inv_2sn2 - da * da * inv_2sa2 - dd * dd * inv_2sd2);
            accum += rgb1 * weight;
            wsum += weight;
        }
    }
    let out_rgb = accum / max(wsum, 1e-5);
    dst_hdr[idx] = vec4<f32>(out_rgb, c0.w);
}
