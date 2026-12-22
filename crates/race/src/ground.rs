//! Sol d'un jeu de voiture : route inclinée, relief du paysage, mer, glissières et obstacles.
//!
//! Le relief est une grille calculée une fois : la hauteur du paysage, ramenée à celle de la
//! route quand on s'en approche. La même grille sert à la physique et au maillage affiché :
//! une voiture roule toujours sur ce que l'on voit.

use std::sync::Arc;

use glam::{DVec3, Vec2, Vec3};
use se_gen::{fbm, value_noise};
use se_vehicle::{Ground, Placed, Surface, Wall, flat};

use crate::settings::Landscape;
use crate::track::{Projection, SHOULDER, Track};

/// Écart entre le bord roulable et la glissière (m).
pub const BARRIER_GAP: f32 = 0.4;
/// Distance sur laquelle le paysage rejoint la route (m).
const BLEND: f32 = 45.0;
/// Terrain autour de la route (m).
const MARGIN: f32 = 220.0;
/// Cases au plus sur un côté de la grille.
const MAX_SIDE: f32 = 300.0;
/// Raccord entre l'accotement et la grille (m).
const EDGE: f32 = 5.0;

/// Transition douce de 0 à 1 entre `a` et `b`.
#[must_use]
pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn noise(p: Vec2, size: f32, seed: u64) -> f32 {
    fbm(p.x / size, p.y / size, seed, 4096)
}

/// Hauteur naturelle du paysage en `p`, à `d` m du bord de la route.
#[must_use]
pub fn natural_height(landscape: Landscape, seed: u64, p: Vec2, d: f32) -> f32 {
    match landscape {
        Landscape::Island => {
            let hills = noise(p, 170.0, seed);
            let land = 2.5 + 26.0 * hills * hills * smooth(0.0, 60.0, d + 30.0);
            let shore = 75.0 + 60.0 * value_noise(p.x / 90.0, p.y / 90.0, seed ^ 7, 4096);
            land + (-9.0 - land) * smooth(shore, shore + 70.0, d)
        }
        Landscape::Forest => 30.0 * noise(p, 210.0, seed),
        Landscape::Desert => {
            let dunes = 13.0 * noise(p, 130.0, seed);
            let mesa = value_noise(p.x / 120.0, p.y / 120.0, seed ^ 3, 4096);
            dunes + 38.0 * smooth(0.62, 0.72, mesa) * smooth(50.0, 100.0, d)
        }
        Landscape::Mountain => {
            let ridge = 1.0 - (2.0 * noise(p, 240.0, seed) - 1.0).abs();
            34.0 * noise(p, 260.0, seed ^ 5) + 130.0 * ridge * ridge * smooth(15.0, 210.0, d)
        }
        Landscape::City => 1.0 + 1.5 * noise(p, 260.0, seed),
    }
}

/// Niveau de la mer, s'il y en a une.
#[must_use]
pub fn sea_level(landscape: Landscape) -> Option<f32> {
    (landscape == Landscape::Island).then_some(0.0)
}

/// Fond d'un circuit sur l'eau (m sous la surface).
const BED: f32 = -4.5;
/// Eau libre de chaque côté d'un circuit sur l'eau, avant que le fond ne remonte (m).
const OPEN_WATER: f32 = 14.0;
/// Hauteur minimale des berges d'un circuit sur l'eau, loin de la mer (m).
const BANK: f32 = 3.0;

/// Comme [`natural_height`], autour d'un circuit sur l'eau : les berges restent au sec.
#[must_use]
pub fn shore_height(landscape: Landscape, seed: u64, p: Vec2, d: f32) -> f32 {
    let bank = if landscape == Landscape::Island {
        0.0
    } else {
        BANK
    };
    natural_height(landscape, seed, p, d) + bank
}

/// Obstacle vertical (tronc, rocher, immeuble), vu de dessus.
#[derive(Debug, Clone, PartialEq)]
pub struct Obstacle {
    /// Milieu (x, z).
    pub center: Vec2,
    /// Rayon du disque qui le contient (m).
    pub radius: f32,
    /// Contour convexe.
    outline: Arc<[Vec2]>,
}

impl Obstacle {
    /// Obstacle rond.
    #[must_use]
    pub fn round(center: Vec2, radius: f32) -> Self {
        const SIDES: usize = 24;
        // Les côtés, et non les sommets, sont sur le cercle, à moitié près.
        let far = radius * (1.0 + 0.25 * (std::f32::consts::PI / SIDES as f32).powi(2));
        let corner = |i| Vec2::from_angle(i as f32 * std::f32::consts::TAU / SIDES as f32);
        Self {
            center,
            radius: far,
            outline: (0..SIDES).map(|i| center + corner(i) * far).collect(),
        }
    }

    /// Obstacle dont le contour entoure `points`. `None` sans surface.
    #[must_use]
    pub fn of_outline(points: &[Vec2]) -> Option<Self> {
        let outline = flat::convex(points);
        if outline.len() < 3 {
            return None;
        }
        let (lo, hi) = outline
            .iter()
            .fold((Vec2::MAX, Vec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        let center = (lo + hi) * 0.5;
        let far = outline.iter().map(|p| p.distance(center));
        Some(Self {
            center,
            radius: far.fold(0.0, f32::max),
            outline: outline.into(),
        })
    }

    /// Contour (x, z).
    #[must_use]
    pub fn outline(&self) -> &[Vec2] {
        &self.outline
    }

    /// Le point `p` (x, z) est dans le contour.
    fn contains(&self, p: Vec2) -> bool {
        if self.center.distance_squared(p) >= self.radius * self.radius {
            return false;
        }
        let next = self.outline.iter().cycle().skip(1);
        let sides = self.outline.iter().zip(next);
        let (mut left, mut right) = (false, false);
        for (a, b) in sides {
            let side = (*b - *a).perp_dot(p - *a);
            left |= side > 0.0;
            right |= side < 0.0;
        }
        !(left && right)
    }

    /// Mur que forme cet obstacle pour la caisse `body`, de milieu `middle`.
    fn against(&self, body: &[Vec2], middle: Vec2) -> Option<Wall> {
        let (normal, depth) = flat::overlap(body, &self.outline)?;
        let at = flat::common(body, &self.outline);
        let push = -normal * depth;
        if push.dot(middle - at) >= 0.0 {
            return Some(Wall { push, at });
        }
        // Passée de l'autre côté d'un poteau mince : la voiture reste du côté de son milieu.
        let far =
            |shape: &[Vec2], way: Vec2| shape.iter().map(|p| p.dot(way)).fold(f32::MIN, f32::max);
        let back = far(body, -normal) + far(&self.outline, normal);
        Some(Wall {
            push: normal * back,
            at,
        })
    }
}

/// `true` si `p` est à l'intérieur de la boucle.
fn inside(line: &[Vec2], p: Vec2) -> bool {
    let mut odd = false;
    for (i, a) in line.iter().enumerate() {
        let b = line[(i + 1) % line.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            odd = !odd;
        }
    }
    odd
}

/// Grille de hauteurs du terrain.
#[derive(Debug, Clone, PartialEq)]
pub struct Terrain {
    /// Coin minimal (x, z).
    pub origin: Vec2,
    /// Côté d'une case (m).
    pub cell: f32,
    /// Sommets en x.
    pub nx: usize,
    /// Sommets en z.
    pub nz: usize,
    /// Hauteurs, ligne par ligne (z puis x).
    pub heights: Vec<f32>,
    /// Distance au bord de la route de chaque sommet (m), plafonnée à [`MARGIN`].
    pub distances: Vec<f32>,
}

impl Terrain {
    /// Calcule la grille autour de `track`.
    #[must_use]
    pub fn build(track: &Track, landscape: Landscape, seed: u64, water: bool) -> Self {
        let (lo, hi) = track.bounds();
        let origin = lo - Vec2::splat(MARGIN);
        let size = hi - lo + Vec2::splat(2.0 * MARGIN);
        let cell = (size.max_element() / MAX_SIDE).max(4.0);
        let nx = (size.x / cell).ceil() as usize + 1;
        let nz = (size.y / cell).ceil() as usize + 1;
        // Route vue de chaque sommet : distance au bord et hauteur moyenne pondérée. Un point
        // entre deux branches de la route prend les deux en compte, sans marche.
        let mut distances = vec![MARGIN; nx * nz];
        let mut sums = vec![(0.0f32, 0.0f32); nx * nz];
        let reach = ((BLEND + 20.0) / cell).ceil() as i64;
        let far = (MARGIN / cell).ceil() as i64;
        for (k, sample) in track.samples.iter().enumerate() {
            let c = Vec2::new(sample.position.x, sample.position.z);
            let g = (c - origin) / cell;
            let (gx, gz) = (g.x.round() as i64, g.y.round() as i64);
            // La distance lointaine n'a pas besoin de tous les échantillons.
            let r = if k.is_multiple_of(4) { far } else { reach };
            for z in (gz - r).max(0)..=(gz + r).min(nz as i64 - 1) {
                for x in (gx - r).max(0)..=(gx + r).min(nx as i64 - 1) {
                    let i = z as usize * nx + x as usize;
                    let p = origin + Vec2::new(x as f32, z as f32) * cell;
                    let offset = p - c;
                    let d2 = offset.length_squared();
                    distances[i] = distances[i].min(d2.sqrt() - sample.half);
                    if (x - gx).abs() <= reach && (z - gz).abs() <= reach {
                        let edge = sample.half + SHOULDER;
                        let lateral = offset.dot(sample.right()).clamp(-edge, edge);
                        let w = 1.0 / (d2 + 1.0).powi(2);
                        sums[i].0 += w * (sample.position.y + lateral * sample.bank.tan());
                        sums[i].1 += w;
                    }
                }
            }
        }
        // Une île n'a pas de mer au milieu de son circuit.
        let loop_line: Vec<Vec2> = if track.closed && landscape == Landscape::Island {
            let points = track.samples.iter().step_by(6);
            points
                .map(|s| Vec2::new(s.position.x, s.position.z))
                .collect()
        } else {
            Vec::new()
        };
        let heights = (0..nx * nz)
            .map(|i| {
                let p = origin + Vec2::new((i % nx) as f32, (i / nx) as f32) * cell;
                let mut d = distances[i];
                if d > 40.0 && inside(&loop_line, p) {
                    d = 40.0 + (d - 40.0) * 0.15;
                }
                if water {
                    let natural = shore_height(landscape, seed, p, d.max(0.0));
                    return BED + (natural - BED) * smooth(OPEN_WATER, BLEND, d);
                }
                let natural = natural_height(landscape, seed, p, d.max(0.0));
                let (sum, weight) = sums[i];
                if weight <= 0.0 {
                    return natural;
                }
                let road = sum / weight;
                road + (natural - road) * smooth(SHOULDER + 3.0, BLEND, d)
            })
            .collect();
        Self {
            origin,
            cell,
            nx,
            nz,
            heights,
            distances,
        }
    }

    fn bilinear(&self, values: &[f32], x: f32, z: f32) -> f32 {
        let g = (Vec2::new(x, z) - self.origin) / self.cell;
        let gx = g.x.clamp(0.0, self.nx as f32 - 1.001);
        let gz = g.y.clamp(0.0, self.nz as f32 - 1.001);
        let (ix, iz) = (gx as usize, gz as usize);
        let (fx, fz) = (gx - ix as f32, gz - iz as f32);
        let at = |a: usize, b: usize| values[(iz + b) * self.nx + ix + a];
        // Même découpage en deux triangles que le maillage affiché.
        if fx + fz <= 1.0 {
            at(0, 0) + (at(1, 0) - at(0, 0)) * fx + (at(0, 1) - at(0, 0)) * fz
        } else {
            at(1, 1) + (at(0, 1) - at(1, 1)) * (1.0 - fx) + (at(1, 0) - at(1, 1)) * (1.0 - fz)
        }
    }

    /// Hauteur de la grille (sans la chaussée).
    #[must_use]
    pub fn height(&self, x: f32, z: f32) -> f32 {
        self.bilinear(&self.heights, x, z)
    }

    /// Distance au bord de la route (m), approchée.
    #[must_use]
    pub fn road_distance(&self, x: f32, z: f32) -> f32 {
        self.bilinear(&self.distances, x, z)
    }

    /// Coin maximal (x, z).
    #[must_use]
    pub fn max(&self) -> Vec2 {
        self.origin + Vec2::new((self.nx - 1) as f32, (self.nz - 1) as f32) * self.cell
    }
}

const OBSTACLE_CELL: f32 = 16.0;
/// Rayon maximal d'un obstacle (m).
const MAX_OBSTACLE: f32 = 200.0;

/// Rayon à partir duquel un obstacle cache la vue (m).
const THICK: f32 = 0.6;

/// Sol complet, branché dans la physique des véhicules.
#[derive(Debug, Clone)]
pub struct RaceGround {
    /// Route.
    pub track: Track,
    /// Relief.
    pub terrain: Terrain,
    /// Glissières posées.
    pub barriers: bool,
    /// Circuit sur l'eau, balisé par des bouées.
    pub water: bool,
    sea: Option<f32>,
    /// Sol hors de la route.
    around: Surface,
    obstacles: std::collections::HashMap<(i32, i32), Vec<Obstacle>>,
}

impl RaceGround {
    /// Sol de `track` dans `landscape`.
    #[must_use]
    pub fn new(track: Track, landscape: Landscape, seed: u64, barriers: bool) -> Self {
        Self::build(track, landscape, seed, barriers, false)
    }

    /// Plan d'eau de `track` dans `landscape`.
    #[must_use]
    pub fn on_water(track: Track, landscape: Landscape, seed: u64, barriers: bool) -> Self {
        Self::build(track, landscape, seed, barriers, true)
    }

    fn build(track: Track, landscape: Landscape, seed: u64, barriers: bool, water: bool) -> Self {
        let terrain = Terrain::build(&track, landscape, seed, water);
        Self {
            track,
            terrain,
            barriers,
            water,
            sea: if water {
                Some(0.0)
            } else {
                sea_level(landscape)
            },
            around: match landscape {
                Landscape::Island | Landscape::Forest => Surface::Grass,
                Landscape::Desert => Surface::Sand,
                Landscape::Mountain => Surface::Gravel,
                Landscape::City => Surface::Concrete,
            },
            obstacles: std::collections::HashMap::new(),
        }
    }

    /// Ajoute les obstacles solides du décor.
    #[must_use]
    pub fn with_obstacles(mut self, obstacles: impl IntoIterator<Item = Obstacle>) -> Self {
        for o in obstacles {
            if !(o.center.is_finite() && o.radius > 0.0 && o.radius < MAX_OBSTACLE) {
                continue;
            }
            // Inscrit dans toutes les cases qu'il touche.
            let (lo, hi) = (o.center - o.radius, o.center + o.radius);
            for x in key(lo.x)..=key(hi.x) {
                for z in key(lo.y)..=key(hi.y) {
                    self.obstacles.entry((x, z)).or_default().push(o.clone());
                }
            }
        }
        self
    }

    /// Écart au milieu de la route où se trouve la glissière.
    #[must_use]
    pub fn barrier_line(half: f32) -> f32 {
        half + SHOULDER + BARRIER_GAP
    }

    /// Distance du premier obstacle au regard sur `max` mètres : relief, mer, rochers et
    /// immeubles. Un tronc fin ou une glissière ne cachent rien.
    #[must_use]
    pub fn sight(&self, from: Vec3, dir: Vec3, max: f32) -> Option<f32> {
        const STEP: f32 = 0.4;
        let blocked = |t: f32| {
            let p = from + dir * t;
            let floor = self.height(p.x, p.z).max(self.sea.unwrap_or(f32::MIN));
            p.y < floor + 0.1
                || self
                    .obstacles
                    .get(&(key(p.x), key(p.z)))
                    .into_iter()
                    .flatten()
                    .any(|o| o.radius >= THICK && o.contains(Vec2::new(p.x, p.z)))
        };
        let steps = (max / STEP).ceil().clamp(1.0, 400.0) as usize;
        let mut clear = 0.0;
        for i in 1..=steps {
            let t = max * i as f32 / steps as f32;
            if blocked(t) {
                // Point de contact exact, pour que la caméra ne saute pas d'un pas à l'autre.
                let (mut lo, mut hi) = (clear, t);
                for _ in 0..6 {
                    let mid = (lo + hi) / 2.0;
                    if blocked(mid) { hi = mid } else { lo = mid }
                }
                return Some(lo);
            }
            clear = t;
        }
        None
    }

    fn near(&self, x: f32, z: f32) -> Option<Projection> {
        self.track.project_within(Vec2::new(x, z), 24.0)
    }
}

fn key(v: f32) -> i32 {
    (v / OBSTACLE_CELL).floor() as i32
}

impl Ground for RaceGround {
    fn origin(&self) -> DVec3 {
        self.track.origin
    }

    fn height(&self, x: f32, z: f32) -> f32 {
        let grid = self.terrain.height(x, z);
        if self.water {
            return grid;
        }
        let Some(p) = self.near(x, z) else {
            return grid;
        };
        let edge = p.sample.half + SHOULDER;
        let beyond = p.distance - edge;
        if beyond >= EDGE {
            return grid;
        }
        let road = p.sample.position.y + p.lateral.clamp(-edge, edge) * p.sample.bank.tan();
        road + (grid - road) * smooth(0.0, EDGE, beyond)
    }

    fn water_level(&self, _x: f32, _z: f32) -> Option<f32> {
        self.sea
    }

    fn surface(&self, x: f32, z: f32) -> Surface {
        match self.near(x, z) {
            Some(p) if p.distance < p.sample.half + SHOULDER => Surface::Asphalt,
            _ => self.around,
        }
    }

    fn push_out(&self, center: Vec2, radius: f32) -> Vec2 {
        let mut c = center;
        // Un disque peut déborder sur les cases voisines.
        for o in self.obstacles_near(center, radius) {
            let min = o.radius + radius;
            if c.distance_squared(o.center) < min * min {
                c += flat::push_disc(&o.outline, c, radius);
            }
        }
        self.fenced(c, radius)
    }

    fn touch(&self, body: &Placed<'_>) -> Option<Wall> {
        let (middle, reach) = (body.flat(), body.hull.reach());
        let outline = body.outline();
        let mut found: Vec<Wall> = self
            .obstacles_near(middle, reach)
            .filter(|o| o.center.distance_squared(middle) < (o.radius + reach).powi(2))
            .filter_map(|o| o.against(&outline, middle))
            .collect();
        found.extend(self.fence_hits(middle, reach, &outline));
        Wall::merge(&found)
    }

    fn sweep_body(&self, body: &Placed<'_>, delta: Vec3) -> Option<(f32, Wall)> {
        /// Écart entre deux essais (m) : moins qu'un tronc.
        const STEP: f32 = 0.2;
        let way = Vec2::new(delta.x, delta.z);
        let (from, reach) = (body.flat(), body.hull.reach());
        let outline = body.outline();
        let (middle, around) = (from + way * 0.5, reach + way.length() * 0.5);
        let near: Vec<&Obstacle> = self
            .obstacles_near(middle, around)
            .filter(|o| o.center.distance_squared(middle) < (o.radius + around).powi(2))
            .collect();
        let steps = (way.length() / STEP).ceil().clamp(1.0, 200.0);
        let ahead = |t: f32| outline.map(|p| p + way * t);
        let mut first = (!near.is_empty()).then(|| {
            (1..=steps as u32).find_map(|k| {
                let t = k as f32 / steps;
                let (shape, middle) = (ahead(t), from + way * t);
                let hits: Vec<Wall> = near
                    .iter()
                    .filter_map(|o| o.against(&shape, middle))
                    .collect();
                Wall::merge(&hits).map(|wall| (t, wall))
            })
        });
        // La glissière est continue : touchée à la fin, elle l'est à partir d'un seul instant.
        let fence = |t: f32| Wall::merge(&self.fence_hits(from + way * t, reach, &ahead(t)));
        let end = first.flatten().map_or(1.0, |(t, _)| t);
        if let Some(mut wall) = fence(end) {
            let (mut before, mut after) = (0.0, end);
            while (after - before) * way.length() > 0.05 {
                let t = (before + after) * 0.5;
                if let Some(earlier) = fence(t) {
                    (after, wall) = (t, earlier);
                } else {
                    before = t;
                }
            }
            first = Some(Some((after, wall)));
        }
        first.flatten()
    }
}

impl RaceGround {
    /// Obstacles solides, chacun une fois.
    #[must_use]
    pub fn obstacles(&self) -> Vec<&Obstacle> {
        let mut all: Vec<&Obstacle> = self
            .obstacles
            .iter()
            .flat_map(|(cell, list)| list.iter().map(move |o| (cell, o)))
            .filter(|(cell, o)| **cell == (key(o.center.x), key(o.center.y)))
            .map(|(_, o)| o)
            .collect();
        all.sort_by(|a, b| {
            let (a, b) = (a.center, b.center);
            a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))
        });
        all
    }

    /// Obstacles des cases que touche un disque, chacun une fois.
    fn obstacles_near(&self, center: Vec2, radius: f32) -> impl Iterator<Item = &Obstacle> {
        let (lo, hi) = (center - radius, center + radius);
        let cells = (key(lo.x)..=key(hi.x)).flat_map(move |x| {
            let rows = key(lo.y)..=key(hi.y);
            rows.map(move |z| (x, z))
        });
        cells.flat_map(move |cell| {
            let list = self.obstacles.get(&cell).map_or(&[][..], Vec::as_slice);
            list.iter().filter(move |o| {
                // La première case commune seulement.
                let first = (o.center - o.radius).max(lo);
                cell == (key(first.x), key(first.y))
            })
        })
    }

    /// Sommets de `outline` passés derrière une glissière ou le bord du monde.
    fn fence_hits(&self, middle: Vec2, reach: f32, outline: &[Vec2]) -> Vec<Wall> {
        let edge = self.terrain.origin + 4.0 + reach;
        let inside =
            middle.cmpge(edge).all() && middle.cmple(self.terrain.max() - 4.0 - reach).all();
        let near = if self.barriers {
            self.track.project_within(middle, 32.0)
        } else {
            None
        };
        let clear = near.is_none_or(|p| {
            let s = &p.sample;
            let here = Vec2::new(s.position.x, s.position.z);
            let along = (middle - here).dot(s.dir).abs();
            p.lateral.abs() + reach < Self::barrier_line(s.half) - 0.3
                && (self.track.closed || along < 1e-3 && !self.near_end(p.s, reach))
        });
        if inside && clear {
            return Vec::new();
        }
        outline
            .iter()
            .filter_map(|&at| {
                let push = self.fenced(at, 0.0) - at;
                (push.length_squared() > 1e-10).then_some(Wall { push, at })
            })
            .collect()
    }

    /// Bout d'une route ouverte à moins de `reach` mètres.
    fn near_end(&self, s: f32, reach: f32) -> bool {
        s < reach + 1.0 || s > self.track.length - reach - 1.0
    }

    /// Centre d'un disque ramené entre les glissières et dans le monde.
    fn fenced(&self, center: Vec2, radius: f32) -> Vec2 {
        let mut c = center;
        if self.barriers
            && let Some(p) = self.track.project_within(c, 32.0)
        {
            let sample = &p.sample;
            let line = Self::barrier_line(sample.half);
            let limit = line - radius;
            let middle = Vec2::new(sample.position.x, sample.position.z);
            let along = (c - middle).dot(sample.dir);
            // Bout d'une route ouverte : un mur ferme le passage.
            let ends = !self.track.closed && along.abs() > 0.5;
            if ends {
                c = middle + sample.right() * p.lateral.clamp(-limit, limit);
            } else if p.lateral.abs() > limit && p.lateral.abs() < line + 6.0 {
                // Poussée exactement perpendiculaire : une voiture qui frôle la glissière
                // garde sa vitesse.
                c += sample.right() * (p.lateral.clamp(-limit, limit) - p.lateral);
            }
        }
        // Bord du monde.
        c.clamp(self.terrain.origin + 4.0, self.terrain.max() - 4.0)
    }
}

/// Point du sol sous (x, z).
#[must_use]
pub fn on_ground(ground: &dyn Ground, p: Vec2) -> Vec3 {
    Vec3::new(p.x, ground.height(p.x, p.y), p.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::tests::circle;

    #[test]
    fn road_is_exact_and_banked_and_the_sea_is_around() {
        let g = RaceGround::new(circle(160.0), Landscape::Island, 4, true);
        for s in (0..900).step_by(37) {
            let sample = g.track.sample(s as f32);
            for lateral in [-5.0, 0.0, 5.0] {
                let p = sample.at(lateral);
                assert!((g.height(p.x, p.z) - p.y).abs() < 0.12, "{lateral} {p}");
            }
        }
        let corner = g.terrain.origin + 1.0;
        assert!(g.height(corner.x, corner.y) < -5.0);
        assert_eq!(g.water_level(0.0, 0.0), Some(0.0));
    }

    #[test]
    fn ground_has_no_steps_near_the_road() {
        for landscape in Landscape::ALL {
            let g = RaceGround::new(circle(160.0), *landscape, 9, true);
            let sample = g.track.sample(210.0);
            let mut last = None;
            for i in -400..400 {
                let q = Vec2::new(sample.position.x, sample.position.z)
                    + sample.right() * (i as f32 * 0.1);
                let h = g.height(q.x, q.y);
                if let Some(l) = last {
                    let step: f32 = h - l;
                    assert!(step.abs() < 0.16, "{landscape:?} à {i} : marche de {step}");
                }
                last = Some(h);
            }
        }
    }

    #[test]
    fn hills_and_buildings_stop_the_look_but_thin_trunks_do_not() {
        let block = |radius| {
            let sample = circle(160.0).sample(100.0);
            let p = sample.at(0.0);
            let far = Vec2::new(p.x, p.z) + Vec2::new(sample.dir.x, sample.dir.y) * 6.0;
            let g = RaceGround::new(circle(160.0), Landscape::City, 9, true)
                .with_obstacles([Obstacle::round(far, radius)]);
            let from = p + Vec3::Y * 1.5;
            (g, from, Vec3::new(sample.dir.x, 0.0, sample.dir.y))
        };
        let (g, from, dir) = block(2.0);
        let hit = g.sight(from, dir, 20.0).unwrap();
        assert!((hit - 4.0).abs() < 0.05, "{hit}");
        let (g, from, dir) = block(0.3);
        assert_eq!(g.sight(from, dir, 8.0), None);
        let down = g.sight(from, Vec3::NEG_Y, 8.0).unwrap();
        assert!((down - 1.4).abs() < 0.05, "{down}");
    }

    #[test]
    fn a_long_stand_only_blocks_the_look_where_it_stands() {
        let corners = [(-20.0, 0.0), (20.0, 0.0), (20.0, 3.0), (-20.0, 3.0)];
        let stand = Obstacle::of_outline(&corners.map(|(x, y)| Vec2::new(x, y))).unwrap();
        assert!(stand.contains(Vec2::new(18.0, 1.5)));
        assert!(!stand.contains(Vec2::new(0.0, 4.0)) && !stand.contains(Vec2::new(0.0, -1.0)));
    }

    #[test]
    fn barriers_and_obstacles_push_back() {
        let g = RaceGround::new(circle(160.0), Landscape::Forest, 9, true)
            .with_obstacles([Obstacle::round(Vec2::ZERO, 1.0)]);
        let sample = g.track.sample(100.0);
        let p = sample.at(8.0);
        let out = g.push_out(Vec2::new(p.x, p.z), 0.9);
        let lateral = g.track.project(out).lateral;
        assert!(
            (lateral - (6.0 + SHOULDER + BARRIER_GAP - 0.9)).abs() < 0.05,
            "{lateral}"
        );
        let out = g.push_out(Vec2::new(0.5, 0.0), 0.9);
        assert!((out.length() - 1.9).abs() < 0.01);
        // Au milieu de la route : rien ne bouge.
        let p = sample.at(0.0);
        assert!(
            g.push_out(Vec2::new(p.x, p.z), 0.9)
                .distance(Vec2::new(p.x, p.z))
                < 1e-4
        );
    }
}
