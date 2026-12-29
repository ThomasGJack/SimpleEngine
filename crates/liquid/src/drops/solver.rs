//! Petits volumes : des gouttes qui se repoussent pour garder leur volume (fluides par positions,
//! Macklin et Müller, 2013). Chaque paroi compte comme du liquide dans le noyau : une goutte s'y
//! appuie à la bonne distance, sans couche tassée contre les bords.

use std::collections::HashMap;
use std::f32::consts::PI;

use glam::{IVec3, Vec3};
use se_physics::{NearPoint, NearSolid};

use super::Droplet;

/// Pas de calcul par tick.
const SUBSTEPS: u32 = 5;
const ITERATIONS: usize = 4;
/// Assouplissement de la contrainte, rapporté à son échelle.
const SOFT: f32 = 0.02;
/// Densité de l'air (kg/m³) et traînée d'une sphère.
const AIR: f32 = 1.2;
const SPHERE_DRAG: f32 = 0.47;
/// Résolution de la viscosité : itérations au plus, et erreur acceptée.
const VISCOUS_ROUNDS: usize = 40;
const VISCOUS_ERROR: f64 = 1e-6;
/// Cisaillement (1/s) sous lequel une boue compte comme arrêtée.
const FROZEN: f32 = 0.02;
/// Frottement turbulent d'un film sur une paroi.
const SKIN: f32 = 0.01;
/// Plus grande vitesse calculée (m/s).
const FASTEST: f32 = 60.0;
/// Gouttes par lot de calcul.
const CHUNK: usize = 64;

/// Liquide d'une goutte.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Matter {
    /// Densité (kg/m³).
    pub density: f32,
    /// Viscosité cinématique (m²/s).
    pub viscosity: f32,
    /// Contrainte sous laquelle il ne coule pas (Pa).
    pub yield_stress: f32,
    /// Tension de surface (N/m).
    pub tension: f32,
}

/// Goutte en cours de calcul.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moving {
    pub drop: Droplet,
    pub matter: Matter,
    /// Groupe d'où elle vient.
    pub owner: usize,
    /// Position au début du sous-pas, et vitesse avant les contacts.
    from: Vec3,
    impact: Vec3,
    /// Où le filet vient de se poser, avant que la pression n'en écarte la goutte.
    pub touched: Option<Vec3>,
    /// Côté du cube de même volume.
    side: f32,
}

/// Bec d'où sort un filet, et l'endroit où il s'enroule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Spout {
    /// Groupe de gouttes qu'il nourrit.
    pub owner: usize,
    pub at: Vec3,
    pub velocity: Vec3,
    pub radius: f32,
    /// Une fente : du milieu à un bout (m). Zéro : un tube.
    pub half: Vec3,
    /// Débit (m³/s).
    pub rate: f32,
    /// `true` si le filet y tient encore.
    pub open: bool,
    /// `true` si son bas se pose, ou se brise en gouttes, toujours au même endroit.
    pub steady: bool,
    pub coil: Coil,
}

/// Enroulement d'un filet épais au point où il se pose, comme le miel sur une tartine.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Coil {
    /// Rayon de la boucle (m) ; 0 : il tombe droit.
    pub radius: f32,
    /// Angle atteint (rad).
    pub turn: f32,
    /// Altitude où il se pose.
    pub foot: f32,
}

impl Coil {
    /// Un point du filet se pose à l'altitude `y`, à `gap` mètres du suivant.
    fn meets(&mut self, m: &Moving, (y, gap): (f32, f32), gravity: f32) {
        let thick = (m.drop.volume / (PI * gap)).sqrt();
        let speed = m.drop.velocity.length();
        let wanted = coil_radius(m.matter.viscosity, thick, speed, gravity);
        self.radius += (wanted - self.radius) * 0.05;
        if wanted <= 0.0 {
            self.radius = 0.0;
        }
        self.foot += (y - self.foot) * if self.turn == 0.0 { 1.0 } else { 0.1 };
    }

    /// Place d'un point du filet autour de son axe, à l'altitude `y`.
    pub fn sway(&self, y: f32) -> Vec3 {
        if self.radius <= 0.0 {
            return Vec3::ZERO;
        }
        let (sin, cos) = self.turn.sin_cos();
        let near = (-(y - self.foot).max(0.0) / (1.5 * self.radius)).exp();
        Vec3::new(cos, 0.0, sin) * self.radius * near
    }
}

/// Rayon de la boucle d'un filet de rayon `thick` et de viscosité cinématique `viscosity` qui
/// arrive à `speed` : la résistance à la flexion y équilibre le poids et l'élan (Ribe, 2004).
/// 0 si le filet est trop fluide pour s'enrouler.
pub(super) fn coil_radius(viscosity: f32, thick: f32, speed: f32, gravity: f32) -> f32 {
    let bend = viscosity * thick * thick * speed;
    let (mut low, mut high) = (0.0, 1.0_f32);
    for _ in 0..40 {
        let r = (low + high) / 2.0;
        if bend > r.powi(3) * (gravity * r + speed * speed) {
            low = r;
        } else {
            high = r;
        }
    }
    if low > 0.8 * thick { low } else { 0.0 }
}

impl Moving {
    pub fn new(drop: Droplet, matter: Matter, owner: usize) -> Self {
        Self {
            drop,
            matter,
            owner,
            from: drop.at,
            impact: drop.velocity,
            touched: None,
            side: drop.volume.cbrt(),
        }
    }

    /// Temps (s) qu'un filet de rayon `radius` reste d'un seul tenant : la tension de surface le
    /// coupe en gouttes (Rayleigh, 1879), bien plus tard s'il est épais (Weber, 1931).
    fn lasts(&self, radius: f32) -> f32 {
        let (density, tension) = (self.matter.density, self.matter.tension);
        let capillary = (density * radius.powi(3) / tension).sqrt();
        let thick = self.matter.viscosity * (density / (tension * radius)).sqrt();
        12.0 * capillary * (1.0 + 3.0 * thick)
    }

    fn mass(&self) -> f32 {
        self.matter.density * self.drop.volume
    }
}

/// Paroi proche d'une goutte, prise pour un plan le temps d'un sous-pas.
#[derive(Clone, Copy)]
struct Plane {
    solid: u32,
    point: Vec3,
    normal: Vec3,
}

/// Poussée reçue par un solide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Shove {
    pub solid: usize,
    pub impulse: Vec3,
    pub at: Vec3,
}

/// Part du noyau de rayon `h` qui dépasse un plan situé à la distance `d`, et sa dérivée.
fn beyond(d: f32, h: f32) -> (f32, f32) {
    let q = (d / h).clamp(-1.0, 1.0);
    // 315/256 ∫ (1 − z²)⁴ dz, de q à 1.
    let q2 = q * q;
    let primitive = q * (1.0 + q2 * (-4.0 / 3.0 + q2 * (6.0 / 5.0 + q2 * (-4.0 / 7.0 + q2 / 9.0))));
    let w = 1.0 - q2;
    let scale = 315.0 / 256.0;
    (0.5 - scale * primitive, -scale * w * w * w * w / h)
}

fn kernel(r2: f32, h: f32) -> f32 {
    let w = (h * h - r2).max(0.0);
    315.0 / (64.0 * PI * h.powi(9)) * w * w * w
}

/// Dérivée du noyau par rapport à la distance (forme pointue : deux gouttes se repoussent même
/// très proches).
fn steepness(r: f32, h: f32) -> f32 {
    let w = (h - r).max(0.0);
    -45.0 / (PI * h.powi(6)) * w * w
}

/// Paroi devant une goutte. Déjà un peu entrée dans le solide, elle garde la paroi par où elle est
/// arrivée : la plus proche pourrait être celle de l'autre côté.
fn facing(solid: &NearSolid, m: &Moving, back: f32) -> Option<NearPoint> {
    let here = solid.nearest(m.drop.at, back);
    if here.is_some_and(|n| n.distance > 0.0) {
        return here;
    }
    let before = solid.nearest(m.from, back);
    if before.is_some_and(|n| n.distance > 0.0) {
        before
    } else {
        here.or(before)
    }
}

/// Voisines de chaque goutte, à la suite.
#[derive(Default)]
struct Neighbours(Vec<Vec<u32>>);

fn neighbours(cloud: &[Moving]) -> Neighbours {
    let widest = 1.5 * cloud.iter().map(|m| m.side).fold(1e-4, f32::max);
    let cell = 2.0 * widest;
    let key = |p: Vec3| (p / cell).floor().as_ivec3();
    let mut grid: HashMap<IVec3, Vec<u32>> = HashMap::new();
    for (i, m) in cloud.iter().enumerate().filter(|(_, m)| !m.drop.flying) {
        grid.entry(key(m.drop.at)).or_default().push(i as u32);
    }
    let lists = se_core::par_map(cloud, CHUNK, |i, m| {
        // Un filet en l'air n'a de voisins que lui-même.
        if m.drop.flying {
            return Vec::new();
        }
        let home = key(m.drop.at);
        let mut out = Vec::with_capacity(32);
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    for j in grid
                        .get(&(home + IVec3::new(x, y, z)))
                        .into_iter()
                        .flatten()
                    {
                        let other = &cloud[*j as usize];
                        // Un peu plus loin que le noyau : elles bougent pendant le sous-pas.
                        let reach = (m.side + other.side) * 1.1;
                        if *j as usize != i
                            && m.drop.at.distance_squared(other.drop.at) < reach * reach
                        {
                            out.push(*j);
                        }
                    }
                }
            }
        }
        out
    });
    Neighbours(lists)
}

/// Ce qui entoure chaque goutte.
struct Around {
    near: Neighbours,
    planes: Vec<Vec<Plane>>,
}

/// Avance les gouttes de `dt` secondes. `sink` dit si une goutte rejoint une eau plus grande :
/// elle est alors retirée et rendue, avec sa vitesse d'arrivée.
pub(super) fn step(
    cloud: &mut Vec<Moving>,
    solids: &[NearSolid],
    spouts: &mut [Spout],
    (gravity, dt): (Vec3, f32),
    sink: &(dyn Fn(&Moving) -> bool + Sync),
) -> (Vec<Moving>, Vec<Shove>) {
    let mut sunk = Vec::new();
    let mut shoves: Vec<Shove> = Vec::new();
    let h = dt / SUBSTEPS as f32;
    let mut around = look_around(cloud, solids, dt);
    for n in 0..SUBSTEPS {
        let back = h * (SUBSTEPS - 1 - n) as f32;
        substep(
            cloud,
            solids,
            spouts,
            &mut around,
            (gravity, h, back),
            &mut shoves,
        );
        let before = cloud.len();
        cloud.retain(|m| {
            let gone = m.drop.age >= 0.0 && sink(m);
            if gone {
                let mut m = *m;
                m.drop.velocity = m.impact;
                if m.drop.flying
                    && let Some(spout) = spouts.iter_mut().find(|s| s.owner == m.owner)
                {
                    // Il s'enroule aussi en arrivant dans une cuve.
                    spout.steady = true;
                    let gap = (m.impact.length() * m.drop.volume / spout.rate.max(1e-9))
                        .clamp(0.2 * m.side, 4.0 * m.side);
                    spout.coil.meets(&m, (m.drop.at.y, gap), gravity.length());
                    m.drop.at += spout.coil.sway(spout.coil.foot);
                    if spout.coil.radius > 0.0 {
                        spout.coil.turn = (spout.coil.turn + gap / spout.coil.radius) % (2.0 * PI);
                    }
                }
                sunk.push(m);
            }
            !gone
        });
        if cloud.len() < before && n + 1 < SUBSTEPS {
            around = look_around(cloud, solids, back);
        }
    }
    (sunk, shoves)
}

fn look_around(cloud: &[Moving], solids: &[NearSolid], back: f32) -> Around {
    let planes = se_core::par_map(cloud, CHUNK, |_, m| {
        let reach = 2.0 * m.side;
        let mut out: Vec<Plane> = Vec::new();
        for (i, solid) in solids.iter().enumerate() {
            if solid.within(m.drop.at, reach)
                && let Some(near) = facing(solid, m, back)
                && near.distance < reach
            {
                out.push(Plane {
                    solid: i as u32,
                    point: near.point,
                    normal: near.normal,
                });
            }
        }
        out
    });
    Around {
        near: neighbours(cloud),
        planes,
    }
}

/// Le liquide résiste à son propre cisaillement et colle aux parois : toutes les vitesses sont
/// trouvées ensemble, pour qu'un miel coule aussi lentement qu'il doit, quel que soit le pas
/// (viscosité implicite, gradient conjugué).
fn thicken(cloud: &mut [Moving], around: &Around, solids: &[NearSolid], h: f32) {
    // Une boue sous son seuil se comporte comme un liquide presque figé.
    let viscosity = se_core::par_map(cloud, CHUNK, |i, m| {
        let own = m.matter.viscosity * m.matter.density;
        if m.matter.yield_stress <= 0.0 || m.drop.flying {
            return own;
        }
        let (mut sum, mut count) = (0.0, 0.0_f32);
        for j in &around.near.0[i] {
            let other = &cloud[*j as usize].drop;
            let away = m.drop.at.distance_squared(other.at).max(1e-8);
            sum += m.drop.velocity.distance_squared(other.velocity) / away;
            count += 1.0;
        }
        for plane in around.planes[i].iter().filter(|p| grips(m, p)) {
            let wall = solids[plane.solid as usize].velocity_at(plane.point);
            sum += m.drop.velocity.distance_squared(wall) / (0.25 * m.side * m.side);
            count += 1.0;
        }
        own + m.matter.yield_stress / (sum / count.max(1.0)).sqrt().max(FROZEN)
    });
    // Liens entre gouttes, et prise de chaque paroi (raideur, normale, vitesse).
    type Links = (Vec<f32>, f32, Vec<(f32, Vec3, Vec3)>);
    let links: Vec<Links> = se_core::par_map(cloud, CHUNK, |i, m| {
        if m.drop.flying {
            return (Vec::new(), m.mass(), Vec::new());
        }
        let mut diagonal = m.mass();
        let pairs = around.near.0[i]
            .iter()
            .map(|j| {
                let other = &cloud[*j as usize];
                let r = m.drop.at.distance(other.drop.at);
                let reach = m.side + other.side;
                if r >= reach || other.drop.flying {
                    return 0.0;
                }
                let thick = (viscosity[i] + viscosity[*j as usize]) / 2.0;
                // Diffusion de la vitesse (Morris et al., 1997).
                let link = 2.0 * thick * m.drop.volume * other.drop.volume * -steepness(r, reach)
                    / (r + 0.01 * reach)
                    * h;
                diagonal += link;
                link
            })
            .collect();
        let grip = around.planes[i]
            .iter()
            .filter(|p| grips(m, p))
            .map(|plane| {
                let wall = solids[plane.solid as usize].velocity_at(plane.point);
                let slip = (m.drop.velocity - wall).reject_from_normalized(plane.normal);
                // Film mince : 3ν/e², plus un frottement turbulent.
                let rate = 3.0 * viscosity[i] / m.matter.density / (m.side * m.side)
                    + SKIN * slip.length() / m.side;
                (rate * h * m.mass(), plane.normal, wall)
            })
            .collect();
        (pairs, diagonal, grip)
    });
    let apply = |v: &[Vec3]| -> Vec<Vec3> {
        se_core::par_map(v, CHUNK, |i, own| {
            let (pairs, diagonal, grips) = &links[i];
            let mut out = *own * *diagonal;
            for (j, link) in around.near.0[i].iter().zip(pairs) {
                out -= v[*j as usize] * *link;
            }
            for (grip, normal, _) in grips {
                out += own.reject_from_normalized(*normal) * *grip;
            }
            out
        })
    };
    let scale: Vec<f32> = links
        .iter()
        .map(|(_, d, grips)| 1.0 / (d + grips.iter().map(|g| g.0).sum::<f32>()))
        .collect();
    let dot = |a: &[Vec3], b: &[Vec3]| -> f64 {
        a.iter().zip(b).map(|(a, b)| f64::from(a.dot(*b))).sum()
    };
    let mut v: Vec<Vec3> = cloud.iter().map(|m| m.drop.velocity).collect();
    let mut rest: Vec<Vec3> = apply(&v)
        .into_iter()
        .zip(cloud.iter())
        .zip(&links)
        .map(|((now, m), (.., grips))| {
            let walls: Vec3 = grips
                .iter()
                .map(|(grip, normal, wall)| wall.reject_from_normalized(*normal) * *grip)
                .sum();
            m.drop.velocity * m.mass() + walls - now
        })
        .collect();
    let mut eased: Vec<Vec3> = rest.iter().zip(&scale).map(|(r, s)| *r * *s).collect();
    let mut way = eased.clone();
    let mut size = dot(&rest, &eased);
    let goal = size * VISCOUS_ERROR;
    for _ in 0..VISCOUS_ROUNDS {
        if size <= goal || size <= 1e-14 {
            break;
        }
        let pushed = apply(&way);
        let along = dot(&way, &pushed);
        if along <= 0.0 {
            break;
        }
        let far = (size / along) as f32;
        for i in 0..v.len() {
            v[i] += way[i] * far;
            rest[i] -= pushed[i] * far;
            eased[i] = rest[i] * scale[i];
        }
        let next = dot(&rest, &eased);
        let keep = (next / size) as f32;
        size = next;
        for (w, e) in way.iter_mut().zip(&eased) {
            *w = *e + *w * keep;
        }
    }
    for (m, v) in cloud.iter_mut().zip(v) {
        if !m.drop.flying && v.is_finite() {
            m.drop.velocity = v;
        }
    }
}

/// Une goutte assez près d'une paroi pour y coller.
fn grips(m: &Moving, plane: &Plane) -> bool {
    (m.drop.at - plane.point).dot(plane.normal) < 0.8 * m.side
}

/// Un filet qui s'étire se retient lui-même : trois fois sa viscosité (Trouton, 1906). Celle qui
/// sort du bec le tient par le haut.
fn stretch(cloud: &mut [Moving], spouts: &[Spout], h: f32) {
    for spout in spouts {
        let mut line: Vec<usize> = (0..cloud.len())
            .filter(|i| {
                let m = &cloud[*i];
                m.drop.flying && m.owner == spout.owner && m.drop.age + h > 0.0
            })
            .collect();
        if line.is_empty() || cloud[line[0]].matter.viscosity < 1e-5 {
            continue;
        }
        // De la plus récente à la plus ancienne.
        line.sort_unstable_by_key(|i| std::cmp::Reverse(cloud[*i].drop.strand));
        let pull = |a: Vec3, b: Vec3, m: &Moving| {
            3.0 * m.matter.viscosity / a.distance_squared(b).max(1e-8) * h
        };
        // Système à trois diagonales, résolu exactement.
        let mut left = Vec::with_capacity(line.len());
        for (n, i) in line.iter().enumerate() {
            let m = &cloud[*i];
            left.push(if n > 0 {
                let above = &cloud[line[n - 1]].drop;
                if above.strand == m.drop.strand + 1 {
                    pull(above.at, m.drop.at, m)
                } else {
                    0.0
                }
            } else if spout.open {
                pull(spout.at, m.drop.at, m)
            } else {
                0.0
            });
        }
        let mut carried = vec![0.0_f32; line.len()];
        let mut found = vec![Vec3::ZERO; line.len()];
        for n in 0..line.len() {
            let below = left.get(n + 1).copied().unwrap_or(0.0);
            let v = cloud[line[n]].drop.velocity;
            let (before, known) = if n > 0 {
                (carried[n - 1], found[n - 1])
            } else {
                (0.0, spout.velocity)
            };
            let pivot = 1.0 + left[n] + below - left[n] * before;
            carried[n] = below / pivot;
            found[n] = (v + known * left[n]) / pivot;
        }
        for n in (0..line.len()).rev() {
            if n + 1 < line.len() {
                found[n] = found[n] + found[n + 1] * carried[n];
            }
            cloud[line[n]].drop.velocity = found[n];
        }
    }
}

/// Les points d'un filet qui touchent quelque chose rejoignent le liquide posé ; ceux qui ont
/// volé trop longtemps se séparent en gouttes.
fn touch_down(
    cloud: &mut [Moving],
    solids: &[NearSolid],
    spouts: &mut [Spout],
    (gravity, h, back): (Vec3, f32, f32),
) {
    for spout in spouts.iter_mut() {
        let mut line: Vec<usize> = (0..cloud.len())
            .filter(|i| {
                let m = &cloud[*i];
                m.drop.flying && m.owner == spout.owner && m.drop.age > 0.0
            })
            .collect();
        if line.is_empty() {
            continue;
        }
        line.sort_unstable_by_key(|i| cloud[*i].drop.strand);
        let widest = cloud.iter().map(|m| m.side).fold(1e-4, f32::max);
        let key = |p: Vec3| (p / widest).floor().as_ivec3();
        let mut settled: HashMap<IVec3, Vec<(Vec3, f32, Vec3)>> = HashMap::new();
        for m in cloud.iter().filter(|m| !m.drop.flying) {
            settled
                .entry(key(m.drop.at))
                .or_default()
                .push((m.drop.at, m.side, m.drop.velocity));
        }
        let mut turned = 0.0;
        for (n, i) in line.iter().enumerate() {
            let m = cloud[*i];
            let way = m.drop.at - m.from;
            let stops = (way.length() / (0.4 * m.side)).ceil().clamp(1.0, 40.0);
            let met = (1..=stops as u32).find_map(|k| {
                let p = m.from + way * (k as f32 / stops);
                let home = key(p);
                // Du liquide posé, pas une éclaboussure ni ce qui vient d'arriver et file encore.
                let (mut around, mut touched) = (0, false);
                for c in 0..27 {
                    let cell = home + IVec3::new(c % 3 - 1, c / 3 % 3 - 1, c / 9 - 1);
                    for (at, side, v) in settled.get(&cell).into_iter().flatten() {
                        let away = p.distance(*at) / (m.side + side);
                        let slower = (m.drop.velocity - *v).dot(m.drop.velocity)
                            > 0.4 * m.drop.velocity.length_squared();
                        if slower && away < 0.75 {
                            around += 1;
                            touched |= away < 0.4;
                        }
                    }
                }
                let liquid = touched && around >= 4;
                let ground = || {
                    solids.iter().any(|s| {
                        s.within(p, 0.6 * m.side)
                            && s.nearest(p, back).is_some_and(|n| {
                                // La paroi d'où il sort, il s'en éloigne : il ne s'y pose pas.
                                n.distance < 0.55 * m.side && m.drop.velocity.dot(n.normal) < 0.0
                            })
                    })
                };
                (liquid || ground()).then_some(p)
            });
            let Some(p) = met else {
                if m.drop.age > m.lasts(spout.radius) {
                    cloud[*i].drop.flying = false;
                    spout.steady = true;
                }
                continue;
            };
            // Finesse du filet à l'arrivée : son volume réparti jusqu'au point suivant.
            let gap = line
                .get(n + 1)
                .map_or(m.side, |j| m.drop.at.distance(cloud[*j].drop.at))
                .max(0.2 * m.side);
            spout.steady = true;
            spout.coil.meets(&m, (p.y, gap), gravity.length());
            let coil = &spout.coil;
            // Il se pose à la vitesse où il arrive : une longueur de filet, un arc de boucle.
            if coil.radius > 0.0 {
                turned += gap / coil.radius;
            }
            let (sin, cos) = (coil.turn + turned).sin_cos();
            let m = &mut cloud[*i];
            // Un jet n'est jamais parfaitement droit : posés au même point, ses points
            // s'écarteraient tous du même côté.
            let turn = 2.399_963 * m.drop.strand as f32;
            let stray = Vec3::new(turn.cos(), 0.0, turn.sin()) * 0.25 * m.side;
            m.drop.at = p + Vec3::new(cos, 0.0, sin) * coil.radius + stray;
            m.from = m.drop.at - m.drop.velocity * h;
            m.touched = Some(m.drop.at);
            m.drop.flying = false;
        }
        spout.coil.turn = (spout.coil.turn + turned) % (2.0 * PI);
    }
}

fn substep(
    cloud: &mut [Moving],
    solids: &[NearSolid],
    spouts: &mut [Spout],
    around: &mut Around,
    (gravity, h, back): (Vec3, f32, f32),
    shoves: &mut Vec<Shove>,
) {
    se_core::par_for_each_mut(cloud, CHUNK, |_, m| {
        // Encore dans le bec : il avance à la vitesse du débit.
        let free = (m.drop.age + h).clamp(0.0, h);
        if free <= 0.0 {
            return;
        }
        let drag = 0.5 * AIR * SPHERE_DRAG * m.side * m.side * m.drop.velocity.length() / m.mass();
        m.drop.velocity = (m.drop.velocity + gravity * free) / (1.0 + drag * free);
    });
    stretch(cloud, spouts, h);
    se_core::par_for_each_mut(cloud, CHUNK, |_, m| {
        m.impact = m.drop.velocity.clamp_length_max(FASTEST);
        m.touched = None;
        m.from = m.drop.at;
        m.drop.at += m.impact * h;
        m.drop.age += h;
        // Une goutte rapide ne traverse pas une paroi fine.
        // Encore dans le bec, elle peut être dans l'épaisseur de la cuve.
        if (!m.drop.flying || m.drop.age > h) && m.impact.length() * h > 0.25 * m.side {
            let mut first = 1.0;
            let mut stop = m.drop.at;
            for solid in solids
                .iter()
                .filter(|s| s.within(m.from, m.side + m.impact.length() * h))
            {
                if let Some((t, normal)) = solid.crossing(m.from, m.drop.at, back)
                    && t < first
                {
                    first = t;
                    stop = m.from.lerp(m.drop.at, t) + normal * 0.25 * m.side;
                }
            }
            m.drop.at = stop;
        }
    });
    touch_down(cloud, solids, spouts, (gravity, h, back));
    *around = look_around(cloud, solids, back);
    let Around { near, planes } = &*around;
    for _ in 0..ITERATIONS {
        let pressures = se_core::par_map(cloud, CHUNK, |i, m| {
            if m.drop.flying {
                return 0.0;
            }
            pressure(cloud, m, &near.0[i], &planes[i])
        });
        let moves = se_core::par_map(cloud, CHUNK, |i, m| {
            let mut push = Vec3::ZERO;
            for j in &near.0[i] {
                let other = &cloud[*j as usize];
                let away = m.drop.at - other.drop.at;
                let r = away.length();
                let reach = m.side + other.side;
                if r >= reach {
                    continue;
                }
                let dir = if r > 1e-6 {
                    away / r
                } else {
                    // Deux gouttes au même endroit se séparent, l'une en haut, l'autre en bas.
                    Vec3::Y * if (i as u32) < *j { 1.0 } else { -1.0 }
                };
                let share =
                    pressures[i] * other.drop.volume + pressures[*j as usize] * m.drop.volume;
                push += dir * share * steepness(r, reach);
            }
            for plane in &planes[i] {
                let d = (m.drop.at - plane.point).dot(plane.normal);
                push += plane.normal * pressures[i] * beyond(d, 2.0 * m.side).1;
            }
            push / m.mass()
        });
        se_core::par_for_each_mut(cloud, CHUNK, |i, m| {
            if m.drop.flying {
                return;
            }
            m.drop.at += moves[i].clamp_length_max(0.5 * m.side);
            for plane in &planes[i] {
                let d = (m.drop.at - plane.point).dot(plane.normal);
                let least = 0.25 * m.side;
                if d < least {
                    m.drop.at += plane.normal * (least - d);
                }
            }
        });
    }
    // Vitesses : ce qui a vraiment été parcouru.
    se_core::par_for_each_mut(cloud, CHUNK, |i, m| {
        let under = planes[i].iter().find(|p| p.normal.y > 0.2 && grips(m, p));
        m.drop.rests = under.map_or(Vec3::ZERO, |p| p.normal);
        if !m.drop.flying {
            m.drop.velocity = ((m.drop.at - m.from) / h).clamp_length_max(FASTEST);
        }
    });
    // La viscosité freine aussi ce que la pression vient de pousser : sans cela, un tas de miel
    // s'étalerait bien trop vite.
    let pushed: Vec<Vec3> = cloud.iter().map(|m| m.drop.velocity).collect();
    thicken(cloud, around, solids, h);
    for (m, pushed) in cloud.iter_mut().zip(pushed) {
        m.drop.at += (m.drop.velocity - pushed) * h;
    }
    for (i, m) in cloud.iter().enumerate() {
        // Ce que la goutte a perdu contre une paroi, le solide le reçoit.
        if let Some(plane) = planes[i].iter().find(|p| solids[p.solid as usize].dynamic)
            && grips(m, plane)
        {
            let lost = (m.impact - m.drop.velocity).dot(plane.normal).min(0.0);
            shoves.push(Shove {
                solid: plane.solid as usize,
                impulse: plane.normal * lost * m.mass(),
                at: plane.point,
            });
        }
    }
}

/// Ce qui repousse une goutte trop serrée (multiplicateur de sa contrainte de volume).
fn pressure(cloud: &[Moving], m: &Moving, near: &[u32], planes: &[Plane]) -> f32 {
    let mut filled = m.drop.volume * kernel(0.0, 2.0 * m.side);
    let mut own = Vec3::ZERO;
    let mut others = 0.0;
    for j in near {
        let other = &cloud[*j as usize];
        let away = m.drop.at - other.drop.at;
        let r2 = away.length_squared();
        let reach = m.side + other.side;
        if r2 >= reach * reach {
            continue;
        }
        let r = r2.sqrt();
        filled += other.drop.volume * kernel(r2, reach);
        let slope = other.drop.volume * steepness(r, reach);
        own += away / r.max(1e-6) * slope;
        others += slope * slope / other.mass();
    }
    for plane in planes {
        let d = (m.drop.at - plane.point).dot(plane.normal);
        let (part, slope) = beyond(d, 2.0 * m.side);
        filled += part;
        own += plane.normal * slope;
    }
    let excess = filled - 1.0;
    if excess <= 0.0 {
        return 0.0;
    }
    let soft = SOFT / (m.mass() * m.side * m.side);
    -excess / (own.length_squared() / m.mass() + others + soft)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_of_the_kernel_is_behind_a_touching_plane() {
        assert!((beyond(0.0, 1.0).0 - 0.5).abs() < 1e-4);
        assert!(beyond(1.0, 1.0).0.abs() < 1e-4);
        assert!((beyond(-1.0, 1.0).0 - 1.0).abs() < 1e-4);
        let e = 1e-3;
        let measured = (beyond(0.3 + e, 1.0).0 - beyond(0.3 - e, 1.0).0) / (2.0 * e);
        assert!((measured - beyond(0.3, 1.0).1).abs() < 1e-2);
    }

    /// Un cube de gouttes bien rangées remplit exactement son volume : rien ne le pousse.
    #[test]
    fn a_lattice_is_at_rest() {
        let side = 0.02;
        let matter = Matter {
            density: 1000.0,
            viscosity: 1e-6,
            yield_stress: 0.0,
            tension: 0.07,
        };
        let mut cloud = Vec::new();
        for i in 0..343 {
            let at = Vec3::new((i % 7) as f32, (i / 7 % 7) as f32, (i / 49) as f32) * side;
            let drop = Droplet {
                at,
                velocity: Vec3::ZERO,
                volume: side * side * side,
                ..Droplet::default()
            };
            cloud.push(Moving::new(drop, matter, 0));
        }
        let near = neighbours(&cloud);
        let middle = 3 + 7 * 3 + 49 * 3;
        let filled: f32 = near.0[middle]
            .iter()
            .map(|j| {
                let d = cloud[middle]
                    .drop
                    .at
                    .distance_squared(cloud[*j as usize].drop.at);
                side.powi(3) * kernel(d, 2.0 * side)
            })
            .sum::<f32>()
            + side.powi(3) * kernel(0.0, 2.0 * side);
        assert!((filled - 1.0).abs() < 0.03, "{filled}");
    }
}
