//! Unified 64D vector & zero-cost `8×8` matrix algebra primitives for HermitCrab V2.
//!
//! Core invariants enforced across every primitive:
//! - Unified 64D currency (`D = 64`, `S = 8`, `S * S == D`) for zero-cost dual-face access.
//! - Zero Softmax and zero averaging dilution; strictly sparse `ReLU²` and non-amplifying caps.
//! - Exact differentiable smooth unit-sphere & radial/soft caps with matched analytical backward ops.
//! - Bit-exact FNV-1a checksumming for `0-bit` freeze verification.

pub const D: usize = 64;
pub const S: usize = 8;
pub const EPS_NORM: f64 = 1e-4;

pub type Vec64 = [f64; D];
pub type Mat8 = [[f64; S]; S];

/// Deterministic xorshift64 PRNG for 100% reproducible CPU experiments and baseline tests.
#[derive(Clone, Debug)]
pub struct Rng64(u64);

impl Rng64 {
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9e37_79b9_7f4a_7c15)
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    #[inline]
    pub fn uniform(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }

    #[inline]
    pub fn gauss(&mut self) -> f64 {
        let u1 = self.uniform().max(1e-12);
        let u2 = self.uniform();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }

    pub fn unit_vec64(&mut self) -> Vec64 {
        let mut v = [0.0; D];
        for x in &mut v {
            *x = self.gauss();
        }
        normalize64(&v)
    }

    pub fn mat64(&mut self, scale: f64) -> [[f64; D]; D] {
        let s = scale / (D as f64).sqrt();
        let mut m = [[0.0; D]; D];
        for r in &mut m {
            for c in r.iter_mut() {
                *c = self.gauss() * s;
            }
        }
        m
    }

    pub fn mat8(&mut self, scale: f64) -> Mat8 {
        let s = scale / (S as f64).sqrt();
        let mut m = [[0.0; S]; S];
        for r in &mut m {
            for c in r.iter_mut() {
                *c = self.gauss() * s;
            }
        }
        m
    }

    #[inline]
    pub fn usize_below(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        (self.next_u64() as usize) % n
    }

    /// Generate `count` Gram-Schmidt orthonormal 64D prototypes (`count <= 64`).
    pub fn orthogonal_prototypes(&mut self, count: usize) -> Vec<Vec64> {
        let mut protos: Vec<Vec64> = Vec::with_capacity(count);
        for _ in 0..count {
            let mut v = self.unit_vec64();
            for p in &protos {
                let proj = dot64(&v, p);
                for i in 0..D {
                    v[i] -= proj * p[i];
                }
            }
            protos.push(normalize64(&v));
        }
        protos
    }
}

#[inline]
pub fn dot64(a: &Vec64, b: &Vec64) -> f64 {
    let mut s = 0.0;
    for i in 0..D {
        s += a[i] * b[i];
    }
    s
}

#[inline]
pub fn norm2_64(a: &Vec64) -> f64 {
    dot64(a, a)
}

#[inline]
pub fn norm64(a: &Vec64) -> f64 {
    norm2_64(a).sqrt()
}

#[inline]
pub fn normalize64(a: &Vec64) -> Vec64 {
    let n = norm64(a);
    if n < 1e-12 {
        return [0.0; D];
    }
    let inv = 1.0 / n;
    let mut out = [0.0; D];
    for i in 0..D {
        out[i] = a[i] * inv;
    }
    out
}

#[inline]
pub fn cos64(a: &Vec64, b: &Vec64) -> f64 {
    let na = norm64(a);
    let nb = norm64(b);
    if na < 1e-12 || nb < 1e-12 {
        return 0.0;
    }
    dot64(a, b) / (na * nb)
}

/// Differentiable unit-sphere projection `v / sqrt(EPS_NORM² + ||v||²)`.
#[inline]
pub fn smooth_unit64(v: &Vec64) -> (Vec64, f64) {
    let denom = (EPS_NORM * EPS_NORM + norm2_64(v)).sqrt();
    let inv = 1.0 / denom;
    let mut out = [0.0; D];
    for i in 0..D {
        out[i] = v[i] * inv;
    }
    (out, denom)
}

#[inline]
pub fn smooth_unit64_bwd(v: &Vec64, denom: f64, g_out: &Vec64) -> Vec64 {
    let d_gv = dot64(g_out, v);
    let inv = 1.0 / denom;
    let coeff = d_gv * inv * inv * inv;
    let mut gv = [0.0; D];
    for i in 0..D {
        gv[i] = g_out[i] * inv - coeff * v[i];
    }
    gv
}

/// Non-amplifying radial cap `h / (1 + sqrt(EPS_NORM² + ||h||²) / cap)`.
/// Keeps `0` strictly silent (`0 -> 0`) while bounding large sparse `ReLU²` bursts smoothly.
#[inline]
pub fn radial_cap64(h: &Vec64, cap: f64) -> (Vec64, f64, f64) {
    let r = (EPS_NORM * EPS_NORM + norm2_64(h)).sqrt();
    let s = 1.0 / (1.0 + r / cap);
    let mut out = [0.0; D];
    for i in 0..D {
        out[i] = s * h[i];
    }
    (out, r, s)
}

#[inline]
pub fn radial_cap64_bwd(h: &Vec64, r: f64, s: f64, cap: f64, g_out: &Vec64) -> Vec64 {
    let gh = dot64(g_out, h);
    let coeff = (s * s / (cap * r)) * gh;
    let mut gh_in = [0.0; D];
    for i in 0..D {
        gh_in[i] = s * g_out[i] - coeff * h[i];
    }
    gh_in
}

/// Strictly non-amplifying soft norm cap `v / sqrt(1 + ||v||² / r_max²)`.
/// Guarantees `||out|| <= ||v||` everywhere (zero free energy on noise!) and `||out|| < r_max`.
#[inline]
pub fn soft_cap64(v: &Vec64, r_max: f64) -> (Vec64, f64) {
    let f2 = norm2_64(v);
    let denom = (1.0 + f2 / (r_max * r_max)).sqrt();
    let inv = 1.0 / denom;
    let mut out = [0.0; D];
    for i in 0..D {
        out[i] = v[i] * inv;
    }
    (out, denom)
}

#[inline]
pub fn soft_cap64_bwd(v: &Vec64, denom: f64, r_max: f64, g_out: &Vec64) -> Vec64 {
    let gv = dot64(g_out, v);
    let inv = 1.0 / denom;
    let coeff = gv * inv * inv * inv / (r_max * r_max);
    let mut g_in = [0.0; D];
    for i in 0..D {
        g_in[i] = g_out[i] * inv - coeff * v[i];
    }
    g_in
}

/// Zero-cost fold of a 64D vector into its `8×8` inner-layer matrix face.
#[inline]
pub fn vec64_to_mat8(v: &Vec64) -> Mat8 {
    let mut m = [[0.0; S]; S];
    for i in 0..S {
        for j in 0..S {
            m[i][j] = v[i * S + j];
        }
    }
    m
}

/// Zero-cost unfold of an `8×8` inner-layer matrix back to its 64D vector face.
#[inline]
pub fn mat8_to_vec64(m: &Mat8) -> Vec64 {
    let mut v = [0.0; D];
    for i in 0..S {
        for j in 0..S {
            v[i * S + j] = m[i][j];
        }
    }
    v
}

#[inline]
pub fn mat8_identity() -> Mat8 {
    let mut m = [[0.0; S]; S];
    for i in 0..S {
        m[i][i] = 1.0;
    }
    m
}

#[inline]
pub fn mat8_add(a: &Mat8, b: &Mat8) -> Mat8 {
    let mut c = [[0.0; S]; S];
    for i in 0..S {
        for j in 0..S {
            c[i][j] = a[i][j] + b[i][j];
        }
    }
    c
}

#[inline]
pub fn mat8_sub(a: &Mat8, b: &Mat8) -> Mat8 {
    let mut c = [[0.0; S]; S];
    for i in 0..S {
        for j in 0..S {
            c[i][j] = a[i][j] - b[i][j];
        }
    }
    c
}

#[inline]
pub fn mat8_scale(a: &Mat8, s: f64) -> Mat8 {
    let mut c = [[0.0; S]; S];
    for i in 0..S {
        for j in 0..S {
            c[i][j] = a[i][j] * s;
        }
    }
    c
}

#[inline]
pub fn mat8_trace(a: &Mat8) -> f64 {
    let mut t = 0.0;
    for i in 0..S {
        t += a[i][i];
    }
    t
}

#[inline]
pub fn mat8_sym(a: &Mat8) -> Mat8 {
    let mut c = [[0.0; S]; S];
    for i in 0..S {
        for j in 0..S {
            c[i][j] = 0.5 * (a[i][j] + a[j][i]);
        }
    }
    c
}

/// Strip the identity baseline `I_8` to isolate pure non-commutative `GL(8)` displacement `M - I_8`.
#[inline]
pub fn mat8_sub_identity(m: &Mat8) -> Mat8 {
    let mut d = *m;
    for i in 0..S {
        d[i][i] -= 1.0;
    }
    d
}

/// Lift a centered 64D unit semantic bridge vector into an invertible `GL(8)` operator `I_8 + alpha * M(r)`.
#[inline]
pub fn bridge64_to_gl8(r: &Vec64, alpha: f64) -> Mat8 {
    let mut m = [[0.0; S]; S];
    for a in 0..S {
        for b in 0..S {
            m[a][b] = (if a == b { 1.0 } else { 0.0 }) + alpha * r[a * S + b];
        }
    }
    m
}

#[inline]
pub fn mat8_vec(m: &Mat8, v: &[f64; S]) -> [f64; S] {
    let mut out = [0.0; S];
    for r in 0..S {
        let mut s = 0.0;
        for c in 0..S {
            s += m[r][c] * v[c];
        }
        out[r] = s;
    }
    out
}

#[inline]
pub fn norm8(v: &[f64; S]) -> [f64; S] {
    let n = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    if n < 1e-12 {
        return [0.0; S];
    }
    let mut out = [0.0; S];
    for i in 0..S {
        out[i] = v[i] / n;
    }
    out
}

#[inline]
pub fn cos8(a: &[f64; S], b: &[f64; S]) -> f64 {
    let (mut d, mut na, mut nb) = (0.0, 0.0, 0.0);
    for i in 0..S {
        d += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    if na < 1e-12 || nb < 1e-12 {
        0.0
    } else {
        d / (na.sqrt() * nb.sqrt())
    }
}

/// Exact `8×8` matrix inverse via Gaussian elimination with partial pivoting (for bidirectional `GL(8)` loop audit).
pub fn mat8_inv(m: &Mat8) -> Option<Mat8> {
    let mut a = *m;
    let mut inv = mat8_identity();
    for col in 0..S {
        let mut piv = col;
        for r in (col + 1)..S {
            if a[r][col].abs() > a[piv][col].abs() {
                piv = r;
            }
        }
        if a[piv][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, piv);
        inv.swap(col, piv);
        let d = a[col][col];
        for c in 0..S {
            a[col][c] /= d;
            inv[col][c] /= d;
        }
        for r in 0..S {
            if r == col {
                continue;
            }
            let f = a[r][col];
            for c in 0..S {
                a[r][c] -= f * a[col][c];
                inv[r][c] -= f * inv[col][c];
            }
        }
    }
    Some(inv)
}

/// Pure multiplicative GL(8) narrative step operator:
///   `((1 - 0.65 * gate) * I_8) + (1.25 * gate) * M(e)`
/// - When `gate == 0.0` (detour/filler skipped): equals exact `I_8` (100% lossless pass-through!).
/// - When `gate == 1.0` (active event): balanced Frobenius norms (`||0.35 I_8||_F ≈ 0.99` vs `||1.25 M(e)||_F ≈ 1.25`).
#[inline]
pub fn mat8_lie_op(e: &Vec64, gate: f64) -> Mat8 {
    let diag_scale = 1.0 - 0.65 * gate;
    let ev_scale = 1.25 * gate;
    let mut m = [[0.0; S]; S];
    for i in 0..S {
        for j in 0..S {
            m[i][j] = ev_scale * e[i * S + j];
        }
        m[i][i] += diag_scale;
    }
    m
}

#[inline]
pub fn mat8_mul(a: &Mat8, b: &Mat8) -> Mat8 {
    let mut c = [[0.0; S]; S];
    for i in 0..S {
        for k in 0..S {
            let aik = a[i][k];
            if aik == 0.0 {
                continue;
            }
            for j in 0..S {
                c[i][j] += aik * b[k][j];
            }
        }
    }
    c
}

/// Computes `A * B^T` (used for exact BPTT gradient `dL/dA = dL/dC * B^T`).
#[inline]
pub fn mat8_mul_bt(a: &Mat8, b: &Mat8) -> Mat8 {
    let mut c = [[0.0; S]; S];
    for i in 0..S {
        for j in 0..S {
            let mut s = 0.0;
            for k in 0..S {
                s += a[i][k] * b[j][k];
            }
            c[i][j] = s;
        }
    }
    c
}

/// Computes `A^T * B` (used for exact BPTT gradient `dL/dB = A^T * dL/dC`).
#[inline]
pub fn mat8_at_mul(a: &Mat8, b: &Mat8) -> Mat8 {
    let mut c = [[0.0; S]; S];
    for i in 0..S {
        for k in 0..S {
            let aki = a[k][i];
            if aki == 0.0 {
                continue;
            }
            for j in 0..S {
                c[i][j] += aki * b[k][j];
            }
        }
    }
    c
}

#[inline]
pub fn mat8_inner(a: &Mat8, b: &Mat8) -> f64 {
    let mut s = 0.0;
    for i in 0..S {
        for j in 0..S {
            s += a[i][j] * b[i][j];
        }
    }
    s
}

#[inline]
pub fn mat8_frob2(a: &Mat8) -> f64 {
    mat8_inner(a, a)
}

#[inline]
pub fn mat8_frob(a: &Mat8) -> f64 {
    mat8_frob2(a).sqrt()
}

#[inline]
pub fn mat8_cos(a: &Mat8, b: &Mat8) -> f64 {
    let na = mat8_frob(a);
    let nb = mat8_frob(b);
    if na < 1e-12 || nb < 1e-12 {
        return 0.0;
    }
    mat8_inner(a, b) / (na * nb)
}

#[inline]
pub fn mat8_soft_cap(m: &Mat8, r_max: f64) -> (Mat8, f64) {
    let v = mat8_to_vec64(m);
    let (out, den) = soft_cap64(&v, r_max);
    (vec64_to_mat8(&out), den)
}

#[inline]
pub fn mat8_soft_cap_bwd(m: &Mat8, denom: f64, r_max: f64, g_out: &Mat8) -> Mat8 {
    let v = mat8_to_vec64(m);
    let gv = mat8_to_vec64(g_out);
    let gin = soft_cap64_bwd(&v, denom, r_max, &gv);
    vec64_to_mat8(&gin)
}

#[inline]
pub fn matvec64(w: &[[f64; D]; D], x: &Vec64) -> Vec64 {
    let mut out = [0.0; D];
    for i in 0..D {
        let mut s = 0.0;
        for j in 0..D {
            s += w[i][j] * x[j];
        }
        out[i] = s;
    }
    out
}

#[inline]
pub fn matvec64_unit(w: &[[f64; D]; D], x: &Vec64) -> (Vec64, Vec64, f64) {
    let raw = matvec64(w, x);
    let (u, den) = smooth_unit64(&raw);
    (raw, u, den)
}

/// Bit-exact 64-bit FNV-1a checksum over IEEE-754 `f64` bit patterns for `0-bit` freeze auditing.
pub fn checksum_f64_slice(xs: &[f64]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &x in xs {
        h ^= x.to_bits();
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

pub fn checksum_mat64_list(mats: &[&[[f64; D]; D]], vecs: &[&Vec64]) -> u64 {
    let mut flat = Vec::with_capacity(mats.len() * D * D + vecs.len() * D);
    for m in mats {
        for r in *m {
            flat.extend_from_slice(r);
        }
    }
    for v in vecs {
        flat.extend_from_slice(*v);
    }
    checksum_f64_slice(&flat)
}
