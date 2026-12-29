//! Matière de l'eau que lèvent les roues (phase 194) : une image qui se répète, calculée une fois.
//! Un pixel d'une gerbe la lit au lieu de calculer un bruit.

/// Côté de l'image (pixels) et longueur qu'elle couvre dans une lame d'eau (m).
pub(super) const SIDE: usize = 256;
pub(super) const SPAN: f32 = 0.8;
/// Moyenne de chaque couche : la matière répartit l'eau d'un grain, elle n'en ajoute pas.
pub(super) const MEAN: f32 = 0.2;

/// Tirage entre 0 et 1.
fn chance(x: usize, y: usize, seed: u32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add((y as u32).wrapping_mul(0x85EB_CA77))
        .wrapping_add(seed.wrapping_mul(0xC2B2_AE3D));
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / 16_777_216.0
}

/// Bruit lisse qui se répète après `cells` cases ; `u`, `v` de 0 à 1.
fn smooth(u: f32, v: f32, cells: [usize; 2], seed: u32) -> f32 {
    let (x, y) = (
        u.rem_euclid(1.0) * cells[0] as f32,
        v.rem_euclid(1.0) * cells[1] as f32,
    );
    let (i, j) = (x as usize, y as usize);
    let ease = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (fx, fy) = (ease(x.fract()), ease(y.fract()));
    let at = |a: usize, b: usize| chance((i + a) % cells[0], (j + b) % cells[1], seed);
    let low = at(0, 0) + (at(1, 0) - at(0, 0)) * fx;
    let high = at(0, 1) + (at(1, 1) - at(0, 1)) * fx;
    low + (high - low) * fy
}

fn layers(u: f32, v: f32, cells: [usize; 2], octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut part, mut total) = (0.0, 1.0, 0.0);
    for k in 0..octaves {
        let c = [cells[0] << k, cells[1] << k];
        sum += part * smooth(u, v, c, seed + k);
        total += part;
        part *= 0.55;
    }
    sum / total
}

fn step(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Gouttes de toutes tailles, les petites bien plus nombreuses.
fn drops() -> Vec<f32> {
    let mut out = vec![0.0f32; SIDE * SIDE];
    for k in 0..5200 {
        let r = |n: u32| chance(k, 7, 100 + n);
        // Rayon en pixels : loi en puissance, de 3 à 25 mm de diamètre.
        let radius = 0.55 / (1.0 - 0.95 * r(2)).powf(0.55);
        // Un peu étirée le long de sa course.
        let long = radius * (1.2 + 1.3 * r(3));
        let (x, y) = (r(0) * SIDE as f32, r(1) * SIDE as f32);
        // Les gouttes viennent par paquets.
        let packed = layers(x / SIDE as f32, y / SIDE as f32, [4, 7], 3, 40);
        if packed < 0.35 + 0.3 * r(4) {
            continue;
        }
        let reach = long.ceil() as i32 + 1;
        for j in -reach..=reach {
            for i in -reach..=reach {
                let (px, py) = (x.floor() + i as f32 + 0.5, y.floor() + j as f32 + 0.5);
                let far = (((px - x) / long).powi(2) + ((py - y) / radius).powi(2)).sqrt();
                let ink = 1.0 - step(0.3, 1.4, far);
                let at = |p: f32| (p as i32).rem_euclid(SIDE as i32) as usize;
                let pixel = &mut out[at(py.floor()) * SIDE + at(px.floor())];
                *pixel = pixel.max(ink * (0.55 + 0.45 * r(5)));
            }
        }
    }
    out
}

/// Multiplie une couche pour que sa moyenne, une fois bornée à 1, soit [`MEAN`].
fn level(layer: &mut [f32]) {
    for _ in 0..12 {
        let mean = layer.iter().sum::<f32>() / layer.len() as f32;
        let gain = MEAN / mean.max(1e-4);
        layer.iter_mut().for_each(|v| *v = (*v * gain).min(1.0));
    }
}

/// L'image et ses réductions, de la plus grande à un pixel. Rouge : bouffées d'une brume ; vert :
/// filets d'une lame d'eau, le long de X ; bleu : gouttes en lesquelles elle se défait.
pub(super) fn mips() -> Vec<Vec<u8>> {
    let mut puffs = Vec::with_capacity(SIDE * SIDE);
    let mut threads = Vec::with_capacity(SIDE * SIDE);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (u, v) = (x as f32 / SIDE as f32, y as f32 / SIDE as f32);
            puffs.push(step(0.22, 0.85, layers(u, v, [4, 4], 5, 1)).powf(1.3));
            // Un filet ondule, s'amincit et se rompt.
            let bend = 0.06 * (layers(u, v, [3, 4], 3, 20) - 0.5);
            let thin = step(0.42, 0.78, layers(u, v + bend, [3, 17], 3, 30));
            let torn = step(0.3, 0.7, layers(u, v + bend, [9, 14], 4, 60));
            threads.push(thin * (0.15 + torn) + 0.1 * torn);
        }
    }
    let mut beads = drops();
    for layer in [&mut puffs, &mut threads, &mut beads] {
        level(layer);
    }
    let mut level: Vec<[f32; 3]> = (0..SIDE * SIDE)
        .map(|i| [puffs[i], threads[i], beads[i]])
        .collect();
    let mut side = SIDE;
    let mut out = Vec::new();
    loop {
        let byte = |v: f32| (v * 255.0 + 0.5) as u8;
        out.push(
            level
                .iter()
                .flat_map(|c| [byte(c[0]), byte(c[1]), byte(c[2]), 255])
                .collect(),
        );
        if side == 1 {
            return out;
        }
        let half = side / 2;
        level = (0..half * half)
            .map(|i| {
                let (x, y) = (2 * (i % half), 2 * (i / half));
                let at = |a: usize, b: usize| level[(y + b) * side + x + a];
                let four = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
                std::array::from_fn(|c| four.iter().map(|p| p[c]).sum::<f32>() / 4.0)
            })
            .collect();
        side = half;
    }
}
