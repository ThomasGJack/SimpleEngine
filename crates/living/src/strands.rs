//! Mèches posées sur un crâne : cheveux coiffés et barbe.
//!
//! Les racines sont tirées sur la peau du crâne, là où la tête porte des cheveux. Une mèche
//! part dans le sens où elle est coiffée, retombe sous son poids sans traverser la tête ni les
//! épaules, se rassemble avec ses voisines vers la pointe et s'enroule. L'ordre des mèches est
//! tiré au hasard : les `n` premières couvrent tout le crâne, ce qui donne les niveaux de détail.

use std::f32::consts::{PI, TAU};

use glam::Vec3;

/// Coupe d'une chevelure ou d'une barbe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cut {
    /// Courts, plus longs sur le dessus.
    Short,
    /// Raie, longueurs qui tombent (mi-longs et longs).
    Long,
    /// Courts ou mi-longs, bouclés.
    Curly,
    /// Boule de cheveux crépus.
    Afro,
    /// Tirés vers un chignon.
    Bun,
    /// Queue de cheval.
    Ponytail,
    /// Dressés en pointes.
    Spiky,
    /// Barbe, moustache comprise.
    Beard,
    /// Moustache seule.
    Moustache,
    /// Bouc : menton et moustache.
    Goatee,
}

/// Réglages d'une chevelure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// Coupe.
    pub cut: Cut,
    /// Longueur des mèches (m).
    pub length: f32,
    /// Boucles (0 : raides, 1 : très frisés).
    pub curl: f32,
    /// Densité (0 à 1).
    pub density: f32,
    /// Un chapeau couvre le crâne : pas de mèche sous lui, le reste est plaqué.
    pub hat: bool,
    /// Graine.
    pub seed: u64,
}

impl Style {
    /// Mèches qu'un rayon croise par mètre dans cette chevelure, sans la faire pousser : ajusté sur
    /// la mesure de [`crossings`]. Un chignon et une queue, bien plus serrés, sont opaques.
    #[must_use]
    pub fn crossings(&self) -> f32 {
        let l = self.length;
        let full = match self.cut {
            Cut::Short => 60.0 + 1200.0 * l.min(0.05),
            Cut::Long => 30.0 + 2150.0 * l,
            Cut::Curly if self.falls() => 58.0 + 1080.0 * l,
            Cut::Curly => 58.0 + 500.0 * l,
            Cut::Afro => 45.0,
            Cut::Spiky => 47.0 + 150.0 * l,
            Cut::Bun | Cut::Ponytail => 60.0 + 4000.0 * l,
            Cut::Moustache | Cut::Goatee => 40.0 + 1000.0 * l,
            Cut::Beard => 62.0 + 1650.0 * l,
        };
        full * (0.7 + 0.5 * self.density.clamp(0.0, 1.0))
    }
}

/// Largeur d'une mèche dessinée (m) : elle vaut quelques cheveux.
pub const STRAND_WIDTH: f32 = 0.000_26;

/// Mèches qu'un rayon croise par mètre de chevelure : longueur de mèche par volume, fois leur
/// largeur vue de côté. Mesuré dans des cases d'un centimètre, pondéré par la longueur : c'est ce
/// que rencontre la lumière entre une mèche et le dehors.
#[must_use]
pub fn crossings(strands: &[Strand], width: f32) -> f32 {
    const CELL: f32 = 0.01;
    let mut cells: std::collections::HashMap<glam::IVec3, f32> = std::collections::HashMap::new();
    for pair in strands.iter().flat_map(|s| s.points.windows(2)) {
        let cell = ((pair[0] + pair[1]) * (0.5 / CELL)).floor().as_ivec3();
        *cells.entry(cell).or_default() += pair[0].distance(pair[1]);
    }
    let (sum, square) = cells
        .values()
        .fold((0.0f32, 0.0f32), |(a, b), l| (a + l, b + l * l));
    square / sum.max(1e-9) / (CELL * CELL * CELL) * width * std::f32::consts::FRAC_PI_4
}

/// Une mèche, de la racine à la pointe.
#[derive(Debug, Clone, PartialEq)]
pub struct Strand {
    /// Points, plus serrés près de la racine ([`spread`]).
    pub points: Vec<Vec3>,
    /// Sens vers le dehors de la tête à la racine.
    pub outward: Vec3,
    /// Hasard propre à la mèche (0 à 1).
    pub random: f32,
}

/// Mèches les plus nombreuses d'une chevelure.
pub const MAX_STRANDS: usize = 18_000;
/// Centre du crâne dans le repère des personnages (m), face vers +Z.
pub const CENTER: Vec3 = Vec3::new(0.0, 1.685, 0.0);
/// Au-dessus de cette hauteur (m), un chapeau couvre les cheveux.
pub const HAT_LINE: f32 = 1.722;

/// Rayon du cou (m).
const NECK: f32 = 0.062;
const COLUMNS: usize = 72;
const ROWS: usize = 40;

/// Tirage au hasard répété à l'identique (SplitMix64).
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }

    fn vector(&mut self) -> Vec3 {
        Vec3::new(self.next(), self.next(), self.next()) * 2.0 - Vec3::ONE
    }
}

fn smooth(x: f32, lo: f32, hi: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Peau d'une tête : d'où partent les mèches, et ce qu'elles ne traversent pas.
#[derive(Debug, Clone)]
pub struct Skull {
    points: Vec<Vec3>,
    normals: Vec<Vec3>,
    /// Cheveux (positif) ou barbe (négatif) à chaque sommet.
    roots: Vec<f32>,
    triangles: Vec<[u32; 3]>,
    /// Rayon de la tête depuis [`CENTER`], par direction.
    radius: Vec<f32>,
}

impl Skull {
    /// Tête de maillage donné ; `roots` : cheveux (0 à 1) ou barbe (−1 à 0) à chaque sommet.
    #[must_use]
    pub fn new(points: Vec<Vec3>, normals: Vec<Vec3>, roots: Vec<f32>, indices: &[u32]) -> Self {
        let count = points.len().min(normals.len()).min(roots.len());
        let triangles: Vec<[u32; 3]> = indices
            .as_chunks::<3>()
            .0
            .iter()
            .copied()
            .filter(|t| t.iter().all(|i| (*i as usize) < count))
            .collect();
        let mut radius = vec![0.0f32; COLUMNS * ROWS];
        for t in &triangles {
            let [a, b, c] = t.map(|i| points[i as usize]);
            for i in 0..=5u8 {
                for j in 0..=(5 - i) {
                    let (u, v) = (f32::from(i) / 5.0, f32::from(j) / 5.0);
                    let p = a * u + b * v + c * (1.0 - u - v) - CENTER;
                    let (x, y) = cell(p);
                    let at = (y as usize).min(ROWS - 1) * COLUMNS + (x as usize) % COLUMNS;
                    radius[at] = radius[at].max(p.length());
                }
            }
        }
        // Directions sans peau (sous le cou) : la moyenne des voisines, de proche en proche.
        for _ in 0..ROWS {
            let old = radius.clone();
            for y in 0..ROWS {
                for x in 0..COLUMNS {
                    if old[y * COLUMNS + x] > 0.0 {
                        continue;
                    }
                    let around = [
                        old[y * COLUMNS + (x + 1) % COLUMNS],
                        old[y * COLUMNS + (x + COLUMNS - 1) % COLUMNS],
                        old[y.saturating_sub(1) * COLUMNS + x],
                        old[(y + 1).min(ROWS - 1) * COLUMNS + x],
                    ];
                    let known = around.iter().filter(|r| **r > 0.0).count();
                    if known > 0 {
                        radius[y * COLUMNS + x] = around.iter().sum::<f32>() / known as f32;
                    }
                }
            }
        }
        Self {
            points,
            normals,
            roots,
            triangles,
            radius,
        }
    }

    /// Rayon de la tête dans la direction de `p` (relatif à [`CENTER`]).
    fn reach(&self, p: Vec3) -> f32 {
        let (x, y) = cell(p);
        let (x, y) = (x - 0.5, (y - 0.5).clamp(0.0, ROWS as f32 - 1.0));
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let column = |k: i32| (x.floor() as i32 + k).rem_euclid(COLUMNS as i32) as usize;
        let row = |k: usize| (y as usize + k).min(ROWS - 1);
        let get = |i: i32, j: usize| self.radius[row(j) * COLUMNS + column(i)];
        let low = get(0, 0) * (1.0 - fx) + get(1, 0) * fx;
        let high = get(0, 1) * (1.0 - fx) + get(1, 1) * fx;
        low * (1.0 - fy) + high * fy
    }

    /// `p` remis à `margin` mètres au moins hors de la tête, du cou et des épaules.
    #[must_use]
    pub fn outside(&self, p: Vec3, margin: f32) -> Vec3 {
        self.clear(p, margin, [0.0; 2])
    }

    /// De combien la forme simplifiée de la tête et du cou dépasse la vraie peau en `root`.
    fn slack(&self, root: Vec3) -> [f32; 2] {
        let from = root - CENTER;
        [
            (self.reach(from) - from.length()).max(0.0),
            (NECK - Vec3::new(root.x, 0.0, root.z + 0.018).length()).max(0.0),
        ]
    }

    /// [`Skull::outside`] pour une mèche née en `root` : sous la mâchoire ou près de l'oreille, la
    /// forme simplifiée déborde de la peau et l'étirerait de plusieurs centimètres.
    fn outside_from(&self, p: Vec3, margin: f32, root: Vec3, slack: [f32; 2]) -> Vec3 {
        let near = 1.0 - smooth(p.distance(root), 0.015, 0.06);
        self.clear(p, margin, slack.map(|s| s * near))
    }

    fn clear(&self, p: Vec3, margin: f32, slack: [f32; 2]) -> Vec3 {
        let mut p = p;
        let from = p - CENTER;
        let distance = from.length().max(1e-5);
        let least = self.reach(from) - slack[0] + margin;
        // Loin sous le menton, la tête ne compte plus : le cou est un tube.
        if distance < least && from.y > -0.16 {
            p = CENTER + from * (least / distance);
        }
        let neck = Vec3::new(p.x, 0.0, p.z + 0.018);
        if p.y < 1.60 && p.y > 1.42 {
            let r = NECK - slack[1] + margin;
            let d = neck.length().max(1e-5);
            if d < r {
                p += neck * (r / d - 1.0);
            }
        }
        // Épaules et buste habillés.
        let part = (p - Vec3::new(0.0, 1.32, -0.005)) / Vec3::new(0.245, 0.185, 0.128);
        let d = part.length().max(1e-5);
        let least = 1.0 + margin * 6.0;
        if d < least {
            p = Vec3::new(0.0, 1.32, -0.005) + part * (least / d) * Vec3::new(0.245, 0.185, 0.128);
        }
        p
    }

    /// Racines tirées sur la peau : place, normale.
    fn pick(&self, count: usize, style: &Style, dice: &mut Dice) -> Vec<(Vec3, Vec3)> {
        let beard = matches!(style.cut, Cut::Beard | Cut::Moustache | Cut::Goatee);
        let sign = if beard { -1.0 } else { 1.0 };
        let mut sums = Vec::with_capacity(self.triangles.len());
        let mut total = 0.0f32;
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| self.points[i as usize]);
            let weight: f32 = t
                .iter()
                .map(|i| (self.roots[*i as usize] * sign).clamp(0.0, 1.0))
                .sum();
            total += (b - a).cross(c - a).length() * weight;
            sums.push(total);
        }
        if total <= 0.0 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count * 6 {
            if out.len() == count {
                break;
            }
            let at = dice.next() * total;
            let k = sums.partition_point(|s| *s < at).min(sums.len() - 1);
            let (mut u, mut v) = (dice.next(), dice.next());
            if u + v > 1.0 {
                (u, v) = (1.0 - u, 1.0 - v);
            }
            let w = 1.0 - u - v;
            let [a, b, c] = self.triangles[k].map(|i| i as usize);
            let mask = (self.roots[a] * u + self.roots[b] * v + self.roots[c] * w) * sign;
            let p = self.points[a] * u + self.points[b] * v + self.points[c] * w;
            let n = self.normals[a] * u + self.normals[b] * v + self.normals[c] * w;
            // Naissance des cheveux : clairsemée, jamais une ligne nette.
            let kept = match style.cut {
                Cut::Moustache => moustache(p),
                Cut::Goatee => moustache(p) || (p.x.abs() < 0.026 && p.y < 1.603 && p.z > 0.075),
                _ => true,
            };
            if !kept
                || dice.next() > smooth(mask, 0.05, 0.9)
                || (style.hat && p.y > HAT_LINE + 0.02)
            {
                continue;
            }
            out.push((p, n.normalize_or(Vec3::Y)));
        }
        out
    }
}

/// Au-dessus de la lèvre.
fn moustache(p: Vec3) -> bool {
    p.x.abs() < 0.034 && p.y > 1.603 && p.y < 1.635 && p.z > 0.075
}

/// Case (colonne, ligne) d'une direction.
fn cell(p: Vec3) -> (f32, f32) {
    let d = p.normalize_or(Vec3::Y);
    let turn = d.z.atan2(d.x) / TAU + 0.5;
    let rise = d.y.clamp(-1.0, 1.0).acos() / PI;
    (turn * COLUMNS as f32, rise * ROWS as f32)
}

impl Style {
    /// Mèches et points par mèche : assez pour couvrir le crâne et suivre les boucles.
    #[must_use]
    pub fn counts(&self) -> (usize, usize) {
        let (count, points) = match self.cut {
            Cut::Short | Cut::Spiky => (1.0, 7),
            Cut::Long if self.curl > 0.3 => (0.6, 26),
            Cut::Long => (0.8, 16),
            Cut::Ponytail | Cut::Bun => (0.8, 16),
            Cut::Curly => (0.6, 22),
            Cut::Afro => (0.95, 30),
            Cut::Beard => (0.7, 6),
            Cut::Moustache => (0.09, 6),
            Cut::Goatee => (0.2, 6),
        };
        let density = 0.55 + 0.45 * self.density.clamp(0.0, 1.0);
        ((MAX_STRANDS as f32 * count * density) as usize, points)
    }

    /// Longueur d'une mèche de racine `p`.
    fn reach(&self, p: Vec3) -> f32 {
        let length = self.length.clamp(0.002, 1.0);
        let top = smooth(p.y, 1.70, 1.765);
        match self.cut {
            // Dégradé : ras sur la nuque et les tempes, long sur le dessus.
            Cut::Short => length * (0.32 + 0.68 * top),
            Cut::Curly => length * (0.5 + 0.5 * top),
            Cut::Spiky => length * (0.25 + 0.55 * top),
            Cut::Beard | Cut::Goatee => {
                let chin = smooth(1.612 - p.y, 0.0, 0.03);
                length * (0.35 + 0.65 * chin)
            }
            Cut::Moustache => length.min(0.022),
            _ => length,
        }
    }

    /// Sens où la mèche est coiffée en `p` (racine `root`), et force du peigne.
    fn comb(&self, root: Vec3, p: Vec3, part: f32) -> (Vec3, f32) {
        let side = if root.x >= part { 1.0 } else { -1.0 };
        let crown = Vec3::new(0.012, CENTER.y + 0.1, -0.045);
        match self.cut {
            Cut::Short | Cut::Curly if !self.falls() => {
                // Épi au sommet : tout s'en éloigne ; la mèche du front part de côté.
                let away = (p - crown).normalize_or(Vec3::Z);
                let front = smooth(root.z, 0.03, 0.085) * smooth(root.y, 1.70, 1.74);
                let swept = Vec3::new(0.75, 0.25, 0.1);
                (away.lerp(swept, front * 0.8), 0.5)
            }
            Cut::Long | Cut::Short | Cut::Curly => {
                let front = smooth(p.z, -0.01, 0.06);
                let above = smooth(p.y, 1.69, 1.765);
                // Les tempes passent derrière l'oreille.
                let temple = smooth(1.705 - root.y, 0.0, 0.02) * smooth(root.z, -0.03, 0.01);
                let back = 0.15 + 0.75 * front + 2.0 * temple;
                let out = Vec3::new(side * (0.35 + 0.65 * above), -0.75, -back);
                (
                    out,
                    0.45 * smooth(p.y, 1.60 - 0.06 * temple, 1.68 - 0.06 * temple),
                )
            }
            Cut::Ponytail | Cut::Bun => {
                let tie = self.tie();
                (tie - p, 0.75)
            }
            Cut::Beard | Cut::Goatee => (Vec3::new(p.x * 2.0, -1.0, 0.25), 0.4),
            Cut::Moustache => (Vec3::new(p.x.signum() * 0.9, -0.55, 0.1), 0.6),
            Cut::Afro => (p - CENTER, 0.6),
            Cut::Spiky => ((p - CENTER).normalize_or(Vec3::Y) + Vec3::Y * 0.7, 0.6),
        }
    }

    /// Les longueurs tombent de chaque côté d'une raie et dégagent le visage.
    fn falls(&self) -> bool {
        self.cut == Cut::Long || (self.cut == Cut::Curly && self.length > 0.09)
    }

    /// Où les cheveux sont attachés.
    fn tie(&self) -> Vec3 {
        match self.cut {
            Cut::Bun => Vec3::new(0.0, 1.765, -0.105),
            _ => Vec3::new(0.0, 1.725, -0.118),
        }
    }
}

/// Mèches de la coiffure `style` sur la tête `skull`.
#[must_use]
pub fn grow(skull: &Skull, style: &Style) -> Vec<Strand> {
    let mut dice = Dice(style.seed ^ 0x5eed_4a12);
    let (count, points) = style.counts();
    let part = if style.seed.is_multiple_of(2) {
        0.022
    } else {
        -0.022
    };
    let mut roots = skull.pick(count, style, &mut dice);
    if style.falls() {
        // Au bord de la raie, rien ne vient d'à côté couvrir le crâne : les racines y sont plus
        // serrées, sinon la raie serait large de deux doigts.
        let near = if style.cut == Cut::Long { 0.014 } else { 0.024 };
        let close: Vec<_> = skull
            .pick(count, style, &mut dice)
            .into_iter()
            .filter(|(root, _)| (root.x - part).abs() < near && root.y > 1.70)
            .collect();
        // Mêlées aux autres : une chevelure allégée de loin les garde en proportion.
        let every = (count / close.len().max(1)).max(2);
        for (place, extra) in roots.iter_mut().step_by(every).zip(close) {
            *place = extra;
        }
    }
    let mut strands: Vec<Strand> = roots
        .iter()
        .map(|(root, normal)| {
            let random = dice.next();
            // Des boucles n'ont pas de raie nette : elles partent des deux côtés, mêlées, sauf au-dessus du
            // front, où elles dégagent le visage.
            let part = if style.cut == Cut::Curly {
                part + dice.range(-0.035, 0.035) * (1.0 - 0.8 * smooth(root.z, 0.03, 0.07))
            } else {
                part
            };
            Strand {
                points: lay(skull, style, (*root, *normal, part), points, &mut dice),
                outward: *normal,
                random,
            }
        })
        .collect();
    gather(skull, style, &mut strands, &mut dice);
    strands
}

/// Place le long de la mèche (0 à 1) du point de rang `x` (0 à 1).
#[must_use]
pub fn spread(x: f32) -> f32 {
    0.35 * x + 0.65 * x * x
}

/// Tracé d'une mèche.
fn lay(
    skull: &Skull,
    style: &Style,
    (root, normal, part): (Vec3, Vec3, f32),
    points: usize,
    dice: &mut Dice,
) -> Vec<Vec3> {
    let even = if style.cut == Cut::Afro { 0.94 } else { 0.82 };
    let length = style.reach(root) * dice.range(even, 1.06);
    let last = (points - 1).max(1) as f32;
    let whole = length;
    // Hauteur propre à la mèche dans l'épaisseur de la chevelure.
    let depth = dice.next();
    let (lift, weight, thick) = match style.cut {
        Cut::Short => (0.72, 0.10, 0.016),
        Cut::Curly if style.falls() => (0.5, 0.36, 0.024),
        Cut::Curly => (0.7, 0.24, 0.026),
        Cut::Long => (0.45, 0.42, 0.013),
        Cut::Ponytail | Cut::Bun => (0.12, 0.0, 0.005),
        Cut::Afro => (0.95, 0.0, 0.05),
        Cut::Spiky => (0.9, 0.0, 0.05),
        Cut::Beard | Cut::Goatee => (0.5, 0.25, 0.008),
        Cut::Moustache => (0.35, 0.1, 0.004),
    };
    let (first, _) = style.comb(root, root, part);
    let flat = |v: Vec3, n: Vec3| (v - n * v.dot(n)).normalize_or(v.normalize_or(n));
    let mut dir = (flat(first, normal) * (1.0 - lift) + normal * lift + dice.vector() * 0.10)
        .normalize_or(normal);
    let mut p = root;
    let mut out = Vec::with_capacity(points);
    out.push(p - normal * 0.0006);
    let tied = matches!(style.cut, Cut::Ponytail | Cut::Bun);
    let tie = style.tie();
    let mut held = false;
    let slack = skull.slack(root);
    let offset = dice.vector();
    let turn = dice.next() * TAU;
    for k in 1..points {
        // Points plus serrés près de la racine : la mèche épouse la courbe du crâne.
        let t = spread(k as f32 / last);
        let step = whole * (t - spread((k - 1) as f32 / last));
        if tied {
            if !held && (p - tie).length() < step.max(0.012) {
                held = true;
            }
            if held {
                p = match style.cut {
                    // La queue tombe derrière la nuque et s'élargit un peu.
                    Cut::Ponytail => {
                        dir = (dir * 0.75 + Vec3::new(0.0, -0.42, -0.06)).normalize_or(dir);
                        if dir.z > -0.05 && p.y > tie.y - 0.03 {
                            dir = Vec3::new(0.0, 0.1, -1.0);
                        }
                        let target = p + dir * step;
                        target + offset * step * 0.09
                    }
                    // Le chignon s'enroule autour de son centre.
                    _ => {
                        let ball = tie + Vec3::new(0.0, 0.014, -0.022);
                        let a = turn + t * 9.0;
                        let tilt = offset.y * 1.3;
                        let ring =
                            Vec3::new(a.cos() * tilt.cos(), a.sin() * tilt.cos(), tilt.sin());
                        ball + Vec3::new(ring.x, ring.y, ring.z * 0.8) * (0.034 + 0.004 * depth)
                    }
                };
                p = skull.outside_from(p, 0.002, root, slack);
                out.push(p);
                continue;
            }
        }
        let (target, comb) = style.comb(root, p, part);
        let away = (p - CENTER).normalize_or(normal);
        let near = smooth(p.y, 1.55, 1.62);
        let target = if near > 0.0 && style.cut != Cut::Afro && style.cut != Cut::Spiky {
            flat(target, away)
        } else {
            target.normalize_or(away)
        };
        dir = (dir * (1.0 - comb) + target * comb).normalize_or(dir);
        let heavy = weight * (0.35 + t) * (step / 0.012).min(2.5);
        let stray = match style.cut {
            Cut::Afro => 0.30,
            Cut::Long | Cut::Ponytail => 0.022,
            _ => 0.045,
        };
        dir = (dir - Vec3::Y * heavy + dice.vector() * stray).normalize_or(dir);
        // Les cheveux longs dégagent le visage.
        if style.falls() && p.z > 0.012 && p.y < 1.735 {
            let side = if root.x >= part { 1.0 } else { -1.0 };
            let clear = smooth(0.088 - p.x * side, 0.0, 0.03);
            dir = (dir + Vec3::new(side * 0.9, 0.0, -0.9) * clear).normalize_or(dir);
        }
        // Dans l'attache, les mèches vont droit au nœud sans le dépasser.
        let ahead = if tied {
            step.min((tie - p).length())
        } else {
            step
        };
        p += dir * ahead.max(1e-4);
        let layer = 0.0012 + thick * depth * smooth(t, 0.0, 0.35);
        let layer = if style.hat && p.y > HAT_LINE - 0.02 {
            layer.min(0.0015)
        } else {
            layer
        };
        p = skull.outside_from(p, layer, root, slack);
        out.push(p);
    }
    out
}

/// Les mèches voisines se rejoignent vers la pointe, puis s'enroulent ensemble.
fn gather(skull: &Skull, style: &Style, strands: &mut [Strand], dice: &mut Dice) {
    let (guides, pull) = match style.cut {
        Cut::Short => (420, 0.5),
        Cut::Curly => (300, 0.93),
        Cut::Long => (300, 0.55),
        Cut::Afro => (1500, 0.12),
        Cut::Spiky => (260, 0.8),
        Cut::Ponytail | Cut::Bun => (260, 0.3),
        Cut::Beard => (260, 0.35),
        Cut::Moustache | Cut::Goatee => (60, 0.35),
    };
    let guides = guides.min(strands.len());
    if guides == 0 {
        return;
    }
    // Dans une boule crépue, chaque cheveu boucle pour lui-même : rien ne s'aligne.
    let loose = if style.cut == Cut::Afro { TAU } else { 0.5 };
    let leaders: Vec<(Vec<Vec3>, f32)> = strands[..guides]
        .iter()
        .map(|s| (s.points.clone(), dice.next() * TAU))
        .collect();
    let curl = style.curl.clamp(0.0, 1.0);
    // Pas et rayon de l'hélice : larges vagues, puis boucles serrées.
    let (pitch, radius) = if style.cut == Cut::Afro {
        (0.030 - 0.012 * curl, 0.0012 + 0.0026 * curl)
    } else {
        (0.080 - 0.050 * curl * curl.sqrt(), 0.0015 + 0.0085 * curl)
    };
    for (k, strand) in strands.iter_mut().enumerate() {
        let root = strand.points[0];
        let near = leaders
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let d = |l: &(Vec<Vec3>, f32)| l.0[0].distance_squared(root);
                d(a).total_cmp(&d(b))
            })
            .map_or(0, |(i, _)| i);
        let (leader, phase) = &leaders[near];
        let own = strand.points.clone();
        // Quelques cheveux s'échappent.
        let free = if strand.random > 0.95 { 0.25 } else { 1.0 };
        let last = (own.len() - 1).max(1) as f32;
        // Une mèche ne rejoint sa voisine que dans la mesure de sa longueur : sinon une barbe d'un
        // demi-centimètre s'étirerait jusqu'à la touffe d'à côté.
        let length: f32 = own.windows(2).map(|w| w[0].distance(w[1])).sum();
        let close = (0.45 * length / leader[0].distance(root).max(1e-4)).min(1.0);
        let slack = skull.slack(root);
        let mut along = 0.0;
        for i in 1..own.len() {
            along += own[i].distance(own[i - 1]);
            let t = spread(i as f32 / last);
            let mut p = own[i];
            if k >= guides {
                p = p.lerp(leader[i], pull * free * close * t.powf(1.3));
            }
            if curl > 0.02 {
                let axis = (own[i] - own[i - 1]).normalize_or(Vec3::Y);
                let across = axis.any_orthonormal_vector();
                let other = axis.cross(across);
                let turn = along / pitch * TAU + phase + (strand.random - 0.5) * loose;
                let r = radius * smooth(along, 0.0, 0.02);
                p += (across * turn.cos() + other * turn.sin()) * r;
            }
            strand.points[i] = skull.outside_from(p, 0.0008, root, slack);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boule de 9 cm autour du centre, chevelue au-dessus, barbue en bas devant.
    fn ball() -> Skull {
        let (rows, columns) = (24u32, 32u32);
        let (mut points, mut normals, mut roots, mut indices) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for i in 0..=rows {
            for j in 0..columns {
                let (a, b) = (PI * i as f32 / rows as f32, TAU * j as f32 / columns as f32);
                let n = Vec3::new(a.sin() * b.cos(), a.cos(), a.sin() * b.sin());
                points.push(CENTER + n * 0.09);
                normals.push(n);
                roots.push(if n.y > 0.1 {
                    1.0
                } else if n.z > 0.3 {
                    -1.0
                } else {
                    0.0
                });
            }
        }
        for i in 0..rows {
            for j in 0..columns {
                let (a, b) = (i * columns + j, i * columns + (j + 1) % columns);
                indices.extend([a, a + columns, b, b, a + columns, b + columns]);
            }
        }
        Skull::new(points, normals, roots, &indices)
    }

    fn style(cut: Cut, length: f32, curl: f32) -> Style {
        Style {
            cut,
            length,
            curl,
            density: 0.6,
            hat: false,
            seed: 4,
        }
    }

    #[test]
    fn la_densite_annoncee_est_celle_des_meches() {
        let skull = ball();
        for (cut, length, curl) in [
            (Cut::Short, 0.05, 0.0),
            (Cut::Long, 0.05, 0.0),
            (Cut::Long, 0.3, 0.0),
            (Cut::Curly, 0.05, 0.9),
            (Cut::Curly, 0.3, 0.9),
            (Cut::Afro, 0.05, 0.9),
            (Cut::Spiky, 0.05, 0.0),
            (Cut::Beard, 0.05, 0.0),
        ] {
            for density in [0.3, 0.6] {
                let style = Style {
                    density,
                    ..style(cut, length, curl)
                };
                let real = crossings(&grow(&skull, &style), STRAND_WIDTH);
                let said = style.crossings();
                assert!(
                    (said / real - 1.0).abs() < 0.3,
                    "{cut:?} {length} m : {said:.0} annoncées, {real:.0} mesurées"
                );
            }
        }
    }

    #[test]
    fn aucune_meche_ne_traverse_la_tete() {
        let skull = ball();
        for (cut, length, curl) in [
            (Cut::Short, 0.06, 0.0),
            (Cut::Long, 0.35, 0.1),
            (Cut::Curly, 0.1, 0.8),
            (Cut::Afro, 0.08, 1.0),
            (Cut::Bun, 0.3, 0.0),
            (Cut::Ponytail, 0.4, 0.0),
            (Cut::Spiky, 0.06, 0.0),
            (Cut::Beard, 0.03, 0.2),
        ] {
            let strands = grow(&skull, &style(cut, length, curl));
            assert!(strands.len() > 3_000, "{cut:?} : {} mèches", strands.len());
            let inside = strands
                .iter()
                .flat_map(|s| &s.points[1..])
                .filter(|p| p.distance(CENTER) < 0.0885)
                .count();
            assert_eq!(inside, 0, "{cut:?}");
            assert!(
                strands
                    .iter()
                    .all(|s| s.points.iter().all(|p| p.is_finite()))
            );
        }
    }

    #[test]
    fn les_longueurs_degagent_le_visage() {
        let skull = ball();
        for (cut, length, curl) in [(Cut::Long, 0.35, 0.0), (Cut::Curly, 0.2, 0.8)] {
            let strands = grow(&skull, &style(cut, length, curl));
            let points: Vec<_> = strands.iter().flat_map(|s| &s.points).collect();
            let face = |p: &&&Vec3| p.x.abs() < 0.035 && p.y < 1.69 && p.z > 0.06;
            let over = points.iter().filter(face).count();
            assert!(
                over * 200 < points.len(),
                "{cut:?} : {over} / {}",
                points.len()
            );
        }
    }

    #[test]
    fn la_coupe_garde_sa_longueur_et_se_refait_a_l_identique() {
        let skull = ball();
        let long = style(Cut::Long, 0.35, 0.0);
        let strands = grow(&skull, &long);
        assert_eq!(strands, grow(&skull, &long));
        let mean = strands
            .iter()
            .map(|s| {
                s.points
                    .windows(2)
                    .map(|w| w[0].distance(w[1]))
                    .sum::<f32>()
            })
            .sum::<f32>()
            / strands.len() as f32;
        assert!((0.28..0.42).contains(&mean), "{mean} m");
        // Les cheveux longs tombent sous le menton, les courts restent sur la tête.
        let lowest = |s: &[Strand]| {
            s.iter()
                .flat_map(|s| &s.points)
                .fold(9.0f32, |m, p| m.min(p.y))
        };
        assert!(lowest(&strands) < 1.52);
        assert!(lowest(&grow(&skull, &style(Cut::Short, 0.05, 0.0))) > 1.6);
    }

    #[test]
    fn un_chapeau_couvre_le_dessus_du_crane() {
        let skull = ball();
        let hat = Style {
            hat: true,
            ..style(Cut::Short, 0.05, 0.0)
        };
        let strands = grow(&skull, &hat);
        assert!(!strands.is_empty());
        assert!(strands.iter().all(|s| s.points[0].y < HAT_LINE + 0.021));
    }
}
