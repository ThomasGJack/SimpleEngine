//! Transformée de Fourier rapide, pour mesurer un son.

use std::f32::consts::TAU;

/// Puissance de chaque fréquence d'un son dont la longueur est une puissance de deux : la case
/// `i` est à `i` × échantillons par seconde / longueur.
pub(crate) fn power(mut re: Vec<f32>) -> Vec<f32> {
    let n = re.len();
    if n < 2 {
        return Vec::new();
    }
    let mut im = vec![0.0_f32; n];
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            re.swap(i, j);
        }
    }
    let turns: Vec<(f32, f32)> = (0..n / 2)
        .map(|k| (-TAU * k as f32 / n as f32).sin_cos())
        .collect();
    let mut size = 2;
    while size <= n {
        let half = size / 2;
        for block in (0..n).step_by(size) {
            for k in 0..half {
                let (s, c) = turns[k * (n / size)];
                let (a, b) = (block + k, block + k + half);
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        size *= 2;
    }
    re[..n / 2]
        .iter()
        .zip(&im[..n / 2])
        .map(|(a, b)| a * a + b * b)
        .collect()
}

/// Puissance de `samples` sans fenêtre, complété par des zéros jusqu'à `points`.
pub(crate) fn plain(samples: &[f32], points: usize) -> Vec<f32> {
    let mut padded = samples.to_vec();
    padded.resize(points, 0.0);
    power(padded)
}
