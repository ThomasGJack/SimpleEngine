//! Calculs de base du modèle de dialogue, en Rust pur et sans `unsafe` : produits de
//! matrices par blocs (vectorisés par le compilateur), normalisation, GELU, softmax.
//!
//! Matrices en lignes contiguës. Les poids `W` sont rangés `[sorties, entrées]`.

/// `out[m×n] = a[m×k] · b[n×k]ᵀ` (chaque sortie est un produit scalaire de deux lignes).
pub fn mm_nt(a: &[f32], m: usize, k: usize, b: &[f32], n: usize, out: &mut [f32]) {
    if m >= 8 {
        // Plusieurs lignes : on transpose `b` une fois et on combine des lignes (bien plus
        // rapide que des produits scalaires sur les processeurs sans FMA).
        let mut bt = vec![0.0f32; k * n];
        transpose_into(b, n, k, &mut bt);
        out[..m * n].fill(0.0);
        mm_nn_add(a, m, k, &bt, n, out);
        return;
    }
    let mut i = 0;
    while i + 4 <= m {
        let (a0, a1, a2, a3) = (
            &a[i * k..(i + 1) * k],
            &a[(i + 1) * k..(i + 2) * k],
            &a[(i + 2) * k..(i + 3) * k],
            &a[(i + 3) * k..(i + 4) * k],
        );
        for j in 0..n {
            let bj = &b[j * k..(j + 1) * k];
            let d = dot4(a0, a1, a2, a3, bj);
            out[i * n + j] = d[0];
            out[(i + 1) * n + j] = d[1];
            out[(i + 2) * n + j] = d[2];
            out[(i + 3) * n + j] = d[3];
        }
        i += 4;
    }
    while i < m {
        let ai = &a[i * k..(i + 1) * k];
        for j in 0..n {
            out[i * n + j] = dot(ai, &b[j * k..(j + 1) * k]);
        }
        i += 1;
    }
}

/// `out[m×n] += a[m×k] · b[k×n]` (combinaisons de lignes de `b`).
pub fn mm_nn_add(a: &[f32], m: usize, k: usize, b: &[f32], n: usize, out: &mut [f32]) {
    let mut i = 0;
    while i + 4 <= m {
        let (o01, o23) = out[i * n..(i + 4) * n].split_at_mut(2 * n);
        let (o0, o1) = o01.split_at_mut(n);
        let (o2, o3) = o23.split_at_mut(n);
        for p in 0..k {
            let bp = &b[p * n..(p + 1) * n];
            let (c0, c1, c2, c3) = (
                a[i * k + p],
                a[(i + 1) * k + p],
                a[(i + 2) * k + p],
                a[(i + 3) * k + p],
            );
            for j in 0..n {
                let v = bp[j];
                o0[j] += c0 * v;
                o1[j] += c1 * v;
                o2[j] += c2 * v;
                o3[j] += c3 * v;
            }
        }
        i += 4;
    }
    while i < m {
        let oi = &mut out[i * n..(i + 1) * n];
        for p in 0..k {
            let c = a[i * k + p];
            let bp = &b[p * n..(p + 1) * n];
            for j in 0..n {
                oi[j] += c * bp[j];
            }
        }
        i += 1;
    }
}

/// `out[m×n] += a[k×m]ᵀ · b[k×n]` (gradient des poids : `dW += dYᵀ · X`).
pub fn mm_tn_add(a: &[f32], k: usize, m: usize, b: &[f32], n: usize, out: &mut [f32]) {
    for r in 0..m {
        let orow = &mut out[r * n..(r + 1) * n];
        let mut p = 0;
        while p + 4 <= k {
            let (c0, c1, c2, c3) = (
                a[p * m + r],
                a[(p + 1) * m + r],
                a[(p + 2) * m + r],
                a[(p + 3) * m + r],
            );
            if c0 != 0.0 || c1 != 0.0 || c2 != 0.0 || c3 != 0.0 {
                let (b0, b1, b2, b3) = (
                    &b[p * n..(p + 1) * n],
                    &b[(p + 1) * n..(p + 2) * n],
                    &b[(p + 2) * n..(p + 3) * n],
                    &b[(p + 3) * n..(p + 4) * n],
                );
                for j in 0..n {
                    orow[j] += c0 * b0[j] + c1 * b1[j] + c2 * b2[j] + c3 * b3[j];
                }
            }
            p += 4;
        }
        while p < k {
            let c = a[p * m + r];
            if c != 0.0 {
                let bp = &b[p * n..(p + 1) * n];
                for j in 0..n {
                    orow[j] += c * bp[j];
                }
            }
            p += 1;
        }
    }
}

/// `out[c×r] = a[r×c]ᵀ`.
pub fn transpose_into(a: &[f32], r: usize, c: usize, out: &mut [f32]) {
    const B: usize = 32;
    for i0 in (0..r).step_by(B) {
        for j0 in (0..c).step_by(B) {
            for i in i0..(i0 + B).min(r) {
                for j in j0..(j0 + B).min(c) {
                    out[j * r + i] = a[i * c + j];
                }
            }
        }
    }
}

/// Produit scalaire (8 accumulateurs, ordre fixe).
#[inline]
#[must_use]
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    crate::math::dot_f32(a, b)
}

#[inline]
fn dot4(a0: &[f32], a1: &[f32], a2: &[f32], a3: &[f32], b: &[f32]) -> [f32; 4] {
    let n = b.len();
    let mut s0 = [0.0f32; 8];
    let mut s1 = [0.0f32; 8];
    let mut s2 = [0.0f32; 8];
    let mut s3 = [0.0f32; 8];
    let chunks = n / 8;
    for c in 0..chunks {
        let r = c * 8..c * 8 + 8;
        let (x0, x1, x2, x3, y) = (
            &a0[r.clone()],
            &a1[r.clone()],
            &a2[r.clone()],
            &a3[r.clone()],
            &b[r],
        );
        for l in 0..8 {
            s0[l] += x0[l] * y[l];
            s1[l] += x1[l] * y[l];
            s2[l] += x2[l] * y[l];
            s3[l] += x3[l] * y[l];
        }
    }
    let mut out = [sum8(&s0), sum8(&s1), sum8(&s2), sum8(&s3)];
    for p in chunks * 8..n {
        out[0] += a0[p] * b[p];
        out[1] += a1[p] * b[p];
        out[2] += a2[p] * b[p];
        out[3] += a3[p] * b[p];
    }
    out
}

#[inline]
fn sum8(s: &[f32; 8]) -> f32 {
    ((s[0] + s[1]) + (s[2] + s[3])) + ((s[4] + s[5]) + (s[6] + s[7]))
}

/// Normalisation RMS d'une ligne : `out = x / rms(x) · g`. Renvoie `1 / rms`.
pub fn rmsnorm(x: &[f32], g: &[f32], out: &mut [f32]) -> f32 {
    let ms = dot(x, x) / x.len() as f32;
    let inv = 1.0 / (ms + 1e-5).sqrt();
    for ((o, &v), &w) in out.iter_mut().zip(x).zip(g) {
        *o = v * inv * w;
    }
    inv
}

/// Rétropropagation de [`rmsnorm`] : ajoute à `dx` et `dg`.
pub fn rmsnorm_back(x: &[f32], g: &[f32], inv: f32, dout: &[f32], dx: &mut [f32], dg: &mut [f32]) {
    let n = x.len() as f32;
    // s = Σ dout·g·x
    let mut s = 0.0f32;
    for i in 0..x.len() {
        s += dout[i] * g[i] * x[i];
        dg[i] += dout[i] * x[i] * inv;
    }
    let c = s * inv * inv * inv / n;
    for i in 0..x.len() {
        dx[i] += dout[i] * g[i] * inv - x[i] * c;
    }
}

const GELU_C: f32 = 0.797_884_6; // √(2/π)

/// GELU (approximation tanh).
#[inline]
#[must_use]
pub fn gelu(x: f32) -> f32 {
    0.5 * x * (1.0 + (GELU_C * (x + 0.044_715 * x * x * x)).tanh())
}

/// Dérivée de [`gelu`].
#[inline]
#[must_use]
pub fn gelu_grad(x: f32) -> f32 {
    let u = GELU_C * (x + 0.044_715 * x * x * x);
    let t = u.tanh();
    0.5 * (1.0 + t) + 0.5 * x * (1.0 - t * t) * GELU_C * (1.0 + 3.0 * 0.044_715 * x * x)
}

/// Softmax en place.
pub fn softmax(v: &mut [f32]) {
    let max = v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0;
    for x in v.iter_mut() {
        *x = (*x - max).exp();
        sum += *x;
    }
    let inv = 1.0 / sum;
    for x in v.iter_mut() {
        *x *= inv;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive(a: &[f32], m: usize, k: usize, b: &[f32], n: usize) -> Vec<f32> {
        let mut out = vec![0.0; m * n];
        for i in 0..m {
            for j in 0..n {
                for p in 0..k {
                    out[i * n + j] += a[i * k + p] * b[p * n + j];
                }
            }
        }
        out
    }

    fn transpose(a: &[f32], r: usize, c: usize) -> Vec<f32> {
        let mut t = vec![0.0; r * c];
        for i in 0..r {
            for j in 0..c {
                t[j * r + i] = a[i * c + j];
            }
        }
        t
    }

    #[test]
    fn matmuls_match_naive() {
        let (m, k, n) = (7, 13, 5);
        let a: Vec<f32> = (0..m * k)
            .map(|i| ((i * 7 % 11) as f32 - 5.0) * 0.1)
            .collect();
        let b: Vec<f32> = (0..k * n)
            .map(|i| ((i * 3 % 7) as f32 - 3.0) * 0.2)
            .collect();
        let want = naive(&a, m, k, &b, n);
        let close = |x: &[f32]| x.iter().zip(&want).all(|(p, q)| (p - q).abs() < 1e-4);

        let mut out = vec![0.0; m * n];
        mm_nn_add(&a, m, k, &b, n, &mut out);
        assert!(close(&out));

        let bt = transpose(&b, k, n);
        let mut out = vec![0.0; m * n];
        mm_nt(&a, m, k, &bt, n, &mut out);
        assert!(close(&out));

        let at = transpose(&a, m, k);
        let mut out = vec![0.0; m * n];
        mm_tn_add(&at, k, m, &b, n, &mut out);
        assert!(close(&out));
    }

    #[test]
    fn gelu_grad_matches_finite_difference() {
        for &x in &[-2.0f32, -0.5, 0.0, 0.3, 1.7] {
            let h = 1e-3;
            let fd = (gelu(x + h) - gelu(x - h)) / (2.0 * h);
            assert!((fd - gelu_grad(x)).abs() < 1e-3, "{x}");
        }
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    #[test]
    #[ignore = "mesure"]
    fn ops_bench() {
        let (t, d, f) = (200usize, 256usize, 768usize);
        let a = vec![0.5f32; t * d];
        let w = vec![0.25f32; f * d];
        let dy = vec![0.1f32; t * f];
        let flops = (2 * t * d * f) as f32;
        let mut out = vec![0.0f32; t * f];
        let s = std::time::Instant::now();
        for _ in 0..10 {
            mm_nt(&a, t, d, &w, f, &mut out);
        }
        println!(
            "nt {:.1} GFLOPS",
            flops * 10.0 / s.elapsed().as_secs_f32() / 1e9
        );
        let mut dx = vec![0.0f32; t * d];
        let s = std::time::Instant::now();
        for _ in 0..10 {
            mm_nn_add(&dy, t, f, &w, d, &mut dx);
        }
        println!(
            "nn {:.1} GFLOPS",
            flops * 10.0 / s.elapsed().as_secs_f32() / 1e9
        );
        let mut dw = vec![0.0f32; f * d];
        let s = std::time::Instant::now();
        for _ in 0..10 {
            mm_tn_add(&dy, t, f, &a, d, &mut dw);
        }
        println!(
            "tn {:.1} GFLOPS",
            flops * 10.0 / s.elapsed().as_secs_f32() / 1e9
        );
        let s = std::time::Instant::now();
        let mut acc = 0.0;
        for i in 0..1_000_000 {
            acc += gelu(i as f32 * 1e-6);
        }
        println!("gelu {:.1} ns ({acc})", s.elapsed().as_secs_f32() * 1e3);
    }
}
