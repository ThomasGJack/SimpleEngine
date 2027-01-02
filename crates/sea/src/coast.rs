//! Trajet des vagues au-dessus d'un vrai fond.
//!
//! Le retard ψ de chaque vague vérifie |∇ψ| = k(ω, h) : elle ralentit et tourne quand l'eau
//! manque, contourne les caps, et les îles gardent une ombre. L'énergie suit les rayons. Le calcul
//! est fait une fois par fond pour quelques fréquences et directions ; toute vague se lit entre
//! elles.

use std::f32::consts::TAU;

use glam::{DVec2, Vec2};

use crate::spectrum::{dispersion, group_speed};
use crate::surf::Shore;

/// Fréquences calculées, de [`SLOWEST`] à [`FASTEST`].
pub const FREQUENCIES: usize = 8;
/// Directions calculées.
pub const WAYS: usize = 16;
/// Trajets calculés.
pub const LAYERS: usize = FREQUENCIES * WAYS;
const SLOWEST: f32 = 0.04;
const FASTEST: f32 = 0.45;
/// Points par côté du calcul des trajets.
const MOST: u32 = 192;
/// Pas le plus fin (m).
const FINEST: f32 = 2.0;
/// Sous cette profondeur (m), l'eau d'une vague brisée garde sa vitesse.
const SHALLOWEST: f64 = 0.5;
/// Hauteur de plage (m) que les vagues peuvent encore parcourir.
const BEACH: f32 = 6.0;
/// Hauteur de sable (m) sur laquelle une vague cesse d'être une onde.
const SWASH: f32 = 0.15;
/// Nombre d'onde (par mètre) de l'eau qui monte sur le sable, au bord.
const TONGUE: f32 = 0.15;
/// Distance (m) sur le sable au bout de laquelle une vague s'épuise. La loi de montée fixe déjà sa
/// hauteur : ceci n'éteint que ce qui irait bien plus loin.
const SPENT: f32 = 200.0;
/// Même distance (m) sur un sol sec et plat : rien ne fait redescendre l'eau, elle s'y étale.
const SPREAD: f32 = 8.0;
/// Pentes entre lesquelles un sol sec passe du plat à la plage.
const FLAT: [f32; 2] = [0.002, 0.01];
/// Bande du bord de la carte où elle rejoint le large.
const MARGIN: f32 = 0.06;
/// Vague la plus renforcée qu'on garde.
const STRONGEST: f32 = 2.5;

/// Relevé du fond : profondeur d'eau calme (m) par point, négative sur la terre, par rangées
/// selon X.
#[derive(Debug, Clone, PartialEq)]
pub struct Ground {
    /// Premier point (X, Z du monde).
    pub origin: DVec2,
    /// Distance entre deux points (m).
    pub cell: f32,
    /// Points selon X et Z.
    pub size: [u32; 2],
    /// Profondeurs.
    pub depth: Vec<f32>,
}

impl Ground {
    /// Relevé fait par `depth`.
    #[must_use]
    pub fn new(origin: DVec2, cell: f32, size: [u32; 2], depth: impl Fn(DVec2) -> f32) -> Self {
        let point = |i: u32| {
            let at = Vec2::new((i % size[0]) as f32, (i / size[0]) as f32) * cell;
            depth(origin + at.as_dvec2())
        };
        Self {
            origin,
            cell,
            size,
            depth: (0..size[0] * size[1]).map(point).collect(),
        }
    }

    fn get(&self, x: i64, z: i64) -> f32 {
        let x = x.clamp(0, i64::from(self.size[0]) - 1) as usize;
        let z = z.clamp(0, i64::from(self.size[1]) - 1) as usize;
        self.depth
            .get(z * self.size[0] as usize + x)
            .copied()
            .unwrap_or(0.0)
    }

    /// Profondeur en un point, lissée entre les points du relevé.
    fn read(&self, p: DVec2) -> f32 {
        let q = ((p - self.origin) / f64::from(self.cell)).as_vec2();
        let low = q.floor();
        let t = q - low;
        let (x, z) = (low.x as i64, low.y as i64);
        let row = |z: i64| {
            let (a, b) = (self.get(x, z), self.get(x + 1, z));
            a + (b - a) * t.x
        };
        let (a, b) = (row(z), row(z + 1));
        a + (b - a) * t.y
    }

    /// Étendue (m).
    fn extent(&self) -> Vec2 {
        Vec2::new((self.size[0] - 1) as f32, (self.size[1] - 1) as f32) * self.cell
    }

    /// Pente autour d'un point, sur la largeur d'un bas de plage.
    fn slope(&self, p: DVec2) -> f32 {
        let far = self.cell.max(6.0);
        let read = |x: f32, z: f32| self.read(p + Vec2::new(x, z).as_dvec2());
        let dx = read(far, 0.0) - read(-far, 0.0);
        let dz = read(0.0, far) - read(0.0, -far);
        dx.hypot(dz) / (2.0 * far)
    }
}

/// Travail à faire pour un fond : [`LAYERS`] trajets indépendants, puis [`Self::finish`].
#[derive(Debug, Clone)]
pub struct CoastPlan {
    ground: Ground,
    cell: f32,
    size: [usize; 2],
    depth: Vec<f32>,
}

/// Retard (rad) et hauteur (rapportée au large) d'un trajet, point par point.
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    late: Vec<f32>,
    gain: Vec<f32>,
}

fn frequency(i: usize) -> f32 {
    SLOWEST * (FASTEST / SLOWEST).powf(i as f32 / (FREQUENCIES - 1) as f32)
}

fn way(i: usize) -> Vec2 {
    Vec2::from_angle(i as f32 * TAU / WAYS as f32)
}

impl CoastPlan {
    /// `None` si le fond ne gêne aucune vague.
    #[must_use]
    pub fn new(ground: Ground) -> Option<Self> {
        let [w, h] = ground.size;
        // Une houle de 25 s sent le fond à 500 m ; au-delà de 150 m, l'effet est invisible.
        if w < 4 || h < 4 || ground.depth.iter().all(|d| *d > 150.0) {
            return None;
        }
        let extent = ground.extent();
        let cell = (extent.max_element() / (MOST - 1) as f32).max(FINEST);
        let size = [extent.x, extent.y].map(|e| ((e / cell).floor() as usize + 1).max(4));
        let mut depth = Vec::with_capacity(size[0] * size[1]);
        for z in 0..size[1] {
            for x in 0..size[0] {
                let at = Vec2::new(x as f32, z as f32) * cell;
                depth.push(ground.read(ground.origin + at.as_dvec2()));
            }
        }
        Some(Self {
            ground,
            cell,
            size,
            depth,
        })
    }

    /// Calcule le trajet `layer` (moins de [`LAYERS`]).
    #[must_use]
    pub fn path(&self, layer: usize) -> Path {
        let toward = way(layer % WAYS);
        let omega = f64::from(TAU * frequency(layer / WAYS));
        let [w, h] = self.size;
        let deep = dispersion(omega, 1e5);
        let deep_speed = group_speed(omega, deep, 1e5) as f32;
        // Nombre d'onde et vitesse de l'énergie selon la profondeur, rangés une fois.
        const STEPS: usize = 256;
        let reach = (std::f64::consts::TAU / deep).max(1.0);
        let table: Vec<(f32, f32)> = (0..=STEPS)
            .map(|i| {
                let depth = (reach * (i as f64 / STEPS as f64).powi(3)).max(SHALLOWEST);
                let k = dispersion(omega, depth);
                (k as f32, group_speed(omega, k, depth) as f32)
            })
            .collect();
        let look = |depth: f32| {
            let x = (f64::from(depth.max(0.0)) / reach).min(1.0).cbrt() as f32 * STEPS as f32;
            let i = (x as usize).min(STEPS - 1);
            let (a, b) = (table[i], table[i + 1]);
            let t = x - i as f32;
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        };
        let deep = deep as f32;
        let laws: Vec<(f32, f32)> = self.depth.iter().map(|d| look(*d)).collect();
        let blocked = |i: usize| self.depth[i] < -BEACH;
        let straight =
            |x: usize, z: usize| deep * toward.dot(Vec2::new(x as f32, z as f32)) * self.cell;

        const NEVER: f32 = 1e30;
        let mut psi = vec![NEVER; w * h];
        let mut direction = vec![Vec2::ZERO; w * h];
        let mut flux = vec![0.0f32; w * h];
        let mut enters = vec![false; w * h];
        // Les bords d'où viennent les vagues ont la houle du large. Là où le fond s'y sent déjà,
        // il est prolongé dehors par un plan : le nombre d'onde le long des lignes de niveau est
        // gardé (Snell), le reste suit la profondeur.
        let arriving = |x: usize, z: usize| {
            let i = z * w + x;
            let read = |x: usize, z: usize| self.depth[z * w + x];
            let fall = Vec2::new(
                read((x + 1).min(w - 1), z) - read(x.saturating_sub(1), z),
                read(x, (z + 1).min(h - 1)) - read(x, z.saturating_sub(1)),
            );
            let k = laws[i].0;
            if fall.length() < 1e-3 * self.cell {
                return (toward * k, 1.0);
            }
            let down = fall.normalize();
            let along = down.perp();
            let kept = deep * toward.dot(along);
            let facing = toward.dot(down);
            let rest = (k * k - kept * kept).max(0.0).sqrt().copysign(facing);
            let fan = (deep * facing / rest.abs().max(0.05 * deep) * k / deep).abs();
            // Une vague rasante ne porte pas d'énergie en travers : la loi ne dit plus rien.
            let fan = if facing.abs() < 0.05 {
                1.0
            } else {
                fan.min(4.0)
            };
            (along * kept + down * rest, fan)
        };
        for along_x in [true, false] {
            let (forward, across) = if along_x {
                (toward.x, toward.y)
            } else {
                (toward.y, toward.x)
            };
            if across.abs() < 1e-4 {
                continue;
            }
            let (count, others) = if along_x { (w, h) } else { (h, w) };
            let fixed = if across > 0.0 { 0 } else { others - 1 };
            let step = if forward >= 0.0 {
                self.cell
            } else {
                -self.cell
            };
            let mut before: Option<(f32, f32)> = None;
            for n in 0..count {
                let n = if forward >= 0.0 { n } else { count - 1 - n };
                let (x, z) = if along_x { (n, fixed) } else { (fixed, n) };
                let i = z * w + x;
                if self.depth[i] <= 0.5 {
                    before = None;
                    continue;
                }
                let (k, fan) = arriving(x, z);
                let pace = if along_x { k.x } else { k.y };
                let late = match before {
                    Some((late, last)) => late + 0.5 * (pace + last) * step,
                    None => straight(x, z),
                };
                before = Some((late, pace));
                // Un coin appartient aux deux bords : le premier arrivé compte.
                if late >= psi[i] {
                    continue;
                }
                psi[i] = late;
                direction[i] = k.normalize_or(toward);
                flux[i] = deep_speed * fan;
                enters[i] = true;
            }
        }
        // Balayages croisés (Zhao, 2005), en commençant dans le sens de la marche.
        let first = [toward.x >= 0.0, toward.y >= 0.0];
        for turn in 0..12 {
            let (fx, fz) = match turn % 4 {
                0 => (first[0], first[1]),
                1 => (!first[0], first[1]),
                2 => (first[0], !first[1]),
                _ => (!first[0], !first[1]),
            };
            let mut moved = 0.0f32;
            for zi in 0..h {
                let z = if fz { zi } else { h - 1 - zi };
                for xi in 0..w {
                    let x = if fx { xi } else { w - 1 - xi };
                    let i = z * w + x;
                    if blocked(i) || enters[i] {
                        continue;
                    }
                    let (a, b) = neighbours(&psi, (w, h), (x, z), NEVER);
                    let (low, high) = (a.min(b), a.max(b));
                    if low >= NEVER {
                        continue;
                    }
                    let f = laws[i].0 * self.cell;
                    let next = if high - low >= f {
                        low + f
                    } else {
                        0.5 * (a + b + (2.0 * f * f - (a - b) * (a - b)).sqrt())
                    };
                    if next < psi[i] {
                        moved = moved.max((psi[i] - next).min(1e3));
                        psi[i] = next;
                    }
                }
            }
            if turn >= 3 && moved < 1e-2 {
                break;
            }
        }

        // L'énergie suit les rayons : ce qui sort d'une case vient de l'amont.
        for i in 0..w * h {
            if psi[i] < NEVER && !enters[i] {
                direction[i] = gradient(&psi, (w, h), (i % w, i / w), NEVER).normalize_or_zero();
            }
        }
        let spent: Vec<f32> = (0..w * h).map(|i| self.spent(i % w, i / w)).collect();
        for turn in 0..8 {
            let (fx, fz) = match turn % 4 {
                0 => (first[0], first[1]),
                1 => (!first[0], first[1]),
                2 => (first[0], !first[1]),
                _ => (!first[0], !first[1]),
            };
            for zi in 0..h {
                let z = if fz { zi } else { h - 1 - zi };
                for xi in 0..w {
                    let x = if fx { xi } else { w - 1 - xi };
                    let i = z * w + x;
                    let s = direction[i];
                    if s == Vec2::ZERO || enters[i] {
                        continue;
                    }
                    // Flux conservé : Σ sortie = Σ entrée, chaque face prenant le sens de
                    // la case d'où vient l'eau.
                    let mut come = 0.0;
                    let mut leave = 0.0;
                    let mut face = |n: Option<usize>, outward: Vec2| {
                        let out = s.dot(outward);
                        // La terre absorbe ce qui lui arrive et n'envoie rien.
                        let there = n.map_or(s, |n| direction[n]);
                        let mean = if there == Vec2::ZERO {
                            out.max(0.0)
                        } else {
                            0.5 * (out + there.dot(outward))
                        };
                        if mean > 0.0 {
                            leave += mean;
                        } else if let Some(n) = n {
                            come -= mean * flux[n];
                        }
                    };
                    face((x > 0).then(|| i - 1), Vec2::NEG_X);
                    face((x + 1 < w).then(|| i + 1), Vec2::X);
                    face((z > 0).then(|| i - w), Vec2::NEG_Y);
                    face((z + 1 < h).then(|| i + w), Vec2::Y);
                    let mut next = come / leave.max(0.2);
                    if self.depth[i] <= 0.0 {
                        next *= (-self.cell / spent[i]).exp();
                    }
                    flux[i] = next.min(deep_speed * 40.0);
                }
            }
        }
        self.climb(&mut psi, NEVER);
        let mut late: Vec<f32> = (0..w * h)
            .map(|i| {
                if psi[i] >= NEVER {
                    f32::NAN
                } else {
                    psi[i] - straight(i % w, i / w)
                }
            })
            .collect();
        spill(&mut late, (w, h));
        let gain = (0..w * h)
            .map(|i| (flux[i] / laws[i].1.max(0.1)).sqrt().min(STRONGEST))
            .collect();
        Path { late, gain }
    }

    /// Distance (m) au bout de laquelle une vague s'épuise sur ce sol, s'il est sec.
    fn spent(&self, x: usize, z: usize) -> f32 {
        let [w, h] = self.size;
        let here = self.depth[z * w + x];
        if here > 0.0 {
            return SPENT;
        }
        let near = [
            (x.saturating_sub(1), z),
            ((x + 1).min(w - 1), z),
            (x, z.saturating_sub(1)),
            (x, (z + 1).min(h - 1)),
        ];
        let steep = (near.into_iter())
            .map(|(x, z)| (self.depth[z * w + x] - here).abs() / self.cell)
            .fold(0.0, f32::max);
        let t = ((steep - FLAT[0]) / (FLAT[1] - FLAT[0])).clamp(0.0, 1.0);
        SPREAD + (SPENT - SPREAD) * t
    }

    /// Sur le sable, l'eau monte et redescend d'un bloc, vagues courtes et longues ensemble : elle
    /// garde presque la phase du bord juste en dessous. Sinon une crête isolée remonterait la
    /// plage, détachée de la mer.
    fn climb(&self, psi: &mut [f32], never: f32) {
        let [w, h] = self.size;
        let mut sand: Vec<usize> = (0..w * h)
            .filter(|i| (-BEACH..0.0).contains(&self.depth[*i]) && psi[*i] < never)
            .collect();
        // Du bord vers le haut de la plage.
        sand.sort_by(|a, b| self.depth[*b].total_cmp(&self.depth[*a]));
        for i in sand {
            let (x, z) = (i % w, i / w);
            let below = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (z > 0).then(|| i - w),
                (z + 1 < h).then(|| i + w),
            ];
            let (mut sum, mut all) = (0.0, 0.0);
            for n in below.into_iter().flatten() {
                let drop = self.depth[n] - self.depth[i];
                if drop > 0.0 && psi[n] < never {
                    sum += drop * psi[n];
                    all += drop;
                }
            }
            // Un creux que rien ne relie à la mer garde sa phase.
            if all > 0.0 {
                psi[i] = sum / all + TONGUE * (self.depth[i] / SWASH).exp() * self.cell;
            }
        }
    }

    /// Réunit les trajets, dans l'ordre.
    #[must_use]
    pub fn finish(self, paths: &[Path]) -> Coast {
        let [w, h] = self.size;
        let mut paths_by_point = vec![[0.0, 1.0]; w * h * LAYERS];
        for (layer, path) in paths.iter().enumerate().take(LAYERS) {
            for (i, (late, gain)) in path.late.iter().zip(&path.gain).enumerate() {
                // Le bord de la carte rejoint la houle du large, sans marche.
                let u = Vec2::new(
                    (i % w) as f32 / (w - 1) as f32,
                    (i / w) as f32 / (h - 1) as f32,
                );
                let edge = u.min(1.0 - u).min_element();
                let t = (edge / MARGIN).clamp(0.0, 1.0);
                let t = t * t * (3.0 - 2.0 * t);
                if let Some(slot) = paths_by_point.get_mut(i * LAYERS + layer) {
                    *slot = [late * t, 1.0 + (gain - 1.0) * t];
                }
            }
        }
        let [gw, gh] = self.ground.size;
        let slopes = (0..gw * gh)
            .map(|i| {
                let at = Vec2::new((i % gw) as f32, (i / gw) as f32) * self.ground.cell;
                self.ground.slope(self.ground.origin + at.as_dvec2())
            })
            .collect();
        Coast {
            slopes,
            ground: self.ground,
            cell: self.cell,
            size: self.size,
            paths: paths_by_point,
        }
    }

    /// Tout le calcul, sur un seul fil.
    #[must_use]
    pub fn solve(self) -> Coast {
        let paths: Vec<Path> = (0..LAYERS).map(|l| self.path(l)).collect();
        self.finish(&paths)
    }
}

/// Plus petites valeurs voisines selon X et selon Z.
fn neighbours(
    psi: &[f32],
    (w, h): (usize, usize),
    (x, z): (usize, usize),
    never: f32,
) -> (f32, f32) {
    let i = z * w + x;
    let left = if x > 0 { psi[i - 1] } else { never };
    let right = if x + 1 < w { psi[i + 1] } else { never };
    let back = if z > 0 { psi[i - w] } else { never };
    let front = if z + 1 < h { psi[i + w] } else { never };
    (left.min(right), back.min(front))
}

/// Pente de ψ prise du côté amont, comme le balayage.
fn gradient(psi: &[f32], (w, h): (usize, usize), (x, z): (usize, usize), never: f32) -> Vec2 {
    let i = z * w + x;
    let here = psi[i];
    let axis = |low: f32, high: f32| {
        let (a, b) = (here - low, here - high);
        // L'amont est du côté le plus en avance ; au bord d'entrée, l'aval fait l'affaire.
        if a <= 0.0 && b <= 0.0 {
            if low < never && a < 0.0 && b >= 0.0 {
                return a;
            }
            return 0.0;
        }
        if a >= b { a } else { -b }
    };
    let left = if x > 0 { psi[i - 1] } else { never };
    let right = if x + 1 < w { psi[i + 1] } else { never };
    let back = if z > 0 { psi[i - w] } else { never };
    let front = if z + 1 < h { psi[i + w] } else { never };
    Vec2::new(axis(left, right), axis(back, front))
}

/// Étend les retards connus aux points qu'aucune vague n'atteint : lire entre un point connu et un
/// point sec ne doit pas inventer de phase.
fn spill(late: &mut [f32], (w, h): (usize, usize)) {
    for _ in 0..6 {
        let before = late.to_vec();
        for (i, slot) in late.iter_mut().enumerate() {
            if !slot.is_nan() {
                continue;
            }
            let (x, z) = (i % w, i / w);
            let near = [
                (x > 0).then(|| before[i - 1]),
                (x + 1 < w).then(|| before[i + 1]),
                (z > 0).then(|| before[i - w]),
                (z + 1 < h).then(|| before[i + w]),
            ];
            let known: Vec<f32> = near.into_iter().flatten().filter(|v| !v.is_nan()).collect();
            if !known.is_empty() {
                *slot = known.iter().sum::<f32>() / known.len() as f32;
            }
        }
    }
    for slot in late {
        if slot.is_nan() {
            *slot = 0.0;
        }
    }
}

/// Fond et trajets, prêts à être lus.
#[derive(Debug, Clone, PartialEq)]
pub struct Coast {
    ground: Ground,
    slopes: Vec<f32>,
    cell: f32,
    size: [usize; 2],
    /// Retard et hauteur : tous les trajets d'un point, puis ceux du suivant.
    paths: Vec<[f32; 2]>,
}

/// Où lire une vague entre les trajets calculés.
///
/// Le retard se lit avec des poids exacts en eau mince, où il vaut `a·ω − b·ω²` entre deux
/// fréquences voisines.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Slot {
    /// Fréquence du dessous.
    pub ring: u8,
    /// Direction de gauche.
    pub way: u8,
    /// Part de la fréquence suivante, pour la hauteur.
    pub up: f32,
    /// Part de la direction suivante, pour la hauteur.
    pub aside: f32,
    /// Poids du retard : fréquence du dessous (gauche, droite), puis du dessus.
    pub late: [f32; 4],
}

impl Slot {
    /// Pour une vague de pulsation `omega` allant vers `toward`.
    #[must_use]
    pub fn of(omega: f32, toward: Vec2) -> Self {
        let real = omega / TAU;
        let f = real.clamp(SLOWEST, FASTEST);
        let mut ring = 0;
        while ring + 2 < FREQUENCIES && f > frequency(ring + 1) {
            ring += 1;
        }
        let (low, high) = (frequency(ring), frequency(ring + 1));
        let turn = toward.to_angle().rem_euclid(TAU) / TAU * WAYS as f32;
        let way = turn.floor();
        let (up, aside) = ((f - low) / (high - low), turn - way);
        // Une vague plus courte que toutes les autres ne sent presque plus le fond.
        let short = (f / real).powi(4).min(1.0);
        let below = short * f / low * (1.0 - up);
        let above = short * f / high * up;
        let (left, right) = (1.0 - aside, aside);
        Self {
            ring: ring as u8,
            way: (way as usize % WAYS) as u8,
            up,
            aside,
            late: [below * left, below * right, above * left, above * right],
        }
    }
}

impl Slot {
    /// Les quatre trajets lus : rang, poids du retard, poids de la hauteur.
    fn parts(self) -> [(usize, f32, f32); 4] {
        let (r, w) = (usize::from(self.ring), usize::from(self.way));
        let next = (w + 1) % WAYS;
        let (up, aside) = (self.up, self.aside);
        [
            (r * WAYS + w, self.late[0], (1.0 - up) * (1.0 - aside)),
            (r * WAYS + next, self.late[1], (1.0 - up) * aside),
            ((r + 1) * WAYS + w, self.late[2], up * (1.0 - aside)),
            ((r + 1) * WAYS + next, self.late[3], up * aside),
        ]
    }
}

/// Ce que le fond a fait à une vague.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bend {
    /// Retard (rad) sur la houle du large.
    pub late: f32,
    /// Changement du nombre d'onde (rad/m, X et Z).
    pub turn: Vec2,
    /// Hauteur rapportée au large.
    pub gain: f32,
}

/// Trajets lus en un point.
#[derive(Debug, Clone)]
pub struct Felt {
    /// Retard, ses pentes X et Z, hauteur.
    rows: [[f32; 4]; LAYERS],
}

impl Felt {
    /// Effet sur une vague.
    #[must_use]
    pub fn of(&self, slot: Slot) -> Bend {
        let mut out = [0.0f32; 4];
        for (row, late, tall) in slot.parts() {
            if let Some(row) = self.rows.get(row) {
                out[0] += row[0] * late;
                out[1] += row[1] * late;
                out[2] += row[2] * late;
                out[3] += row[3] * tall;
            }
        }
        Bend {
            late: out[0],
            turn: Vec2::new(out[1], out[2]),
            gain: out[3],
        }
    }
}

impl Coast {
    fn inside(&self, p: DVec2) -> bool {
        let d = p - self.ground.origin;
        let e = self.ground.extent().as_dvec2();
        d.x >= 0.0 && d.y >= 0.0 && d.x <= e.x && d.y <= e.y
    }

    /// `true` si le fond peut changer les vagues ici.
    #[must_use]
    pub fn matters(&self, p: DVec2) -> bool {
        self.inside(p)
    }

    /// Fond sous un point ; le large hors du relevé.
    #[must_use]
    pub fn ground(&self, p: DVec2) -> Shore {
        if !self.inside(p) {
            return Shore::DEEP;
        }
        let q = ((p - self.ground.origin) / f64::from(self.ground.cell)).as_vec2();
        let index = |x: f32, z: f32| {
            let [w, h] = self.ground.size;
            let x = (x as u32).min(w - 1);
            let z = (z as u32).min(h - 1);
            (z * w + x) as usize
        };
        let nearest = index((q.x + 0.5).floor(), (q.y + 0.5).floor());
        Shore {
            depth: self.ground.read(p),
            slope: self.slopes.get(nearest).copied().unwrap_or(0.0),
        }
    }

    /// Tous les trajets en un point.
    #[must_use]
    pub fn felt(&self, p: DVec2) -> Felt {
        let q = ((p - self.ground.origin) / f64::from(self.cell)).as_vec2();
        let most = Vec2::new((self.size[0] - 2) as f32, (self.size[1] - 2) as f32);
        let low = q.floor().clamp(Vec2::ZERO, most);
        let t = (q - low).clamp(Vec2::ZERO, Vec2::ONE);
        let first = low.y as usize * self.size[0] + low.x as usize;
        let row = |i: usize| self.paths.get(i * LAYERS..(i + 1) * LAYERS).unwrap_or(&[]);
        let (a, b) = (row(first), row(first + 1));
        let (c, d) = (row(first + self.size[0]), row(first + self.size[0] + 1));
        let mut rows = [[0.0, 0.0, 0.0, 1.0]; LAYERS];
        for ((((out, a), b), c), d) in rows.iter_mut().zip(a).zip(b).zip(c).zip(d) {
            let near = [b[0] - a[0], b[1] - a[1]];
            let far = [d[0] - c[0], d[1] - c[1]];
            let front = [a[0] + near[0] * t.x, a[1] + near[1] * t.x];
            let back = [c[0] + far[0] * t.x, c[1] + far[1] * t.x];
            *out = [
                front[0] + (back[0] - front[0]) * t.y,
                (near[0] + (far[0] - near[0]) * t.y) / self.cell,
                (back[0] - front[0]) / self.cell,
                front[1] + (back[1] - front[1]) * t.y,
            ];
        }
        Felt { rows }
    }

    /// Relevé du fond.
    #[must_use]
    pub fn survey(&self) -> &Ground {
        &self.ground
    }

    /// Pente de chaque point du relevé.
    #[must_use]
    pub fn slopes(&self) -> &[f32] {
        &self.slopes
    }

    /// Points par côté et pas (m) de la carte des trajets, qui part du même coin que le relevé.
    #[must_use]
    pub fn paths_size(&self) -> ([u32; 2], f32) {
        (self.size.map(|s| s as u32), self.cell)
    }

    /// Effet du fond sur la vague `slot` en chaque point de la carte, par rangées selon X.
    #[must_use]
    pub fn along(&self, slot: Slot) -> Vec<[f32; 2]> {
        let parts = slot.parts();
        self.paths
            .as_chunks::<LAYERS>()
            .0
            .iter()
            .map(|rows| {
                let mut out = [0.0; 2];
                for (row, late, tall) in parts {
                    if let Some([l, g]) = rows.get(row) {
                        out[0] += l * late;
                        out[1] += g * tall;
                    }
                }
                out
            })
            .collect()
    }
}
