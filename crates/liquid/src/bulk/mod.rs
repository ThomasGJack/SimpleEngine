//! Écoulement complet d'un liquide, calculé en temps réel : pression, viscosité, tension de
//! surface, seuil d'écoulement et refroidissement, sur une grille fine portée par des particules.
//!
//! Les particules gardent le volume et la vitesse (APIC, Jiang et al., 2015). À chaque pas, leur
//! mouvement passe sur une grille décalée où sont résolus ensemble la viscosité, avec une surface
//! vraiment libre (forme variationnelle, Batty et Bridson, 2008), puis la pression. Toutes les
//! grandeurs sont celles du liquide, en unités réelles : rien n'est réglé pour l'image.

mod grid;
pub mod laws;
mod levels;
mod matter;
mod pressure;
mod skin;
mod viscous;

use glam::{IVec3, Vec3};

pub use matter::{Cooling, Liquid, Thickness};
pub use skin::{Skin, SkinPoint};

use grid::Grid;

/// Particules par cellule.
const PER_CELL: f32 = 8.0;
/// Poids d'une grosse particule : une par cellule au lieu de huit.
const HEAVY: f32 = 8.0;
/// Cellules parcourues au plus en un pas.
const CFL: f32 = 6.0;
/// Plus long pas de calcul (s) : une eau vive y perdrait de l'élan, un liquide où la viscosité
/// l'emporte n'en a pas à perdre.
const LONGEST: f32 = 1.0 / 120.0;
const LONGEST_THICK: f32 = 1.0 / 60.0;
/// Température de l'air (K).
const ROOM: f32 = 293.15;
/// Longueur du tube derrière la sortie d'un bec, en cellules.
const TUBE: f32 = 6.0;

/// Un point du liquide : un volume fixe, sa vitesse et son mouvement autour de lui.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parcel {
    pub at: Vec3,
    pub velocity: Vec3,
    /// Variation de chaque composante de la vitesse autour de lui (1/s).
    pub spin: [Vec3; 3],
    /// Température (K).
    pub kelvin: f32,
    /// Temps passé à la surface (s).
    pub bared: f32,
    /// Volume, en particules ordinaires : au cœur du liquide, une seule en vaut huit.
    pub weight: f32,
}

impl Default for Parcel {
    fn default() -> Self {
        Self {
            at: Vec3::ZERO,
            velocity: Vec3::ZERO,
            spin: [Vec3::ZERO; 3],
            kelvin: 0.0,
            bared: 0.0,
            weight: 1.0,
        }
    }
}

impl Parcel {
    /// Une seule particule pour deux : même volume, même élan, même centre.
    fn joined(&self, other: &Self) -> Self {
        let weight = self.weight + other.weight;
        let share = other.weight / weight;
        let mix = |a: f32, b: f32| a + (b - a) * share;
        Self {
            at: self.at.lerp(other.at, share),
            velocity: self.velocity.lerp(other.velocity, share),
            spin: std::array::from_fn(|a| self.spin[a].lerp(other.spin[a], share)),
            kelvin: mix(self.kelvin, other.kelvin),
            bared: mix(self.bared, other.bared),
            weight,
        }
    }

    /// Deux moitiés de part et d'autre du centre, avec le mouvement connu autour de lui. `n` choisit
    /// la direction.
    fn halves(&self, far: f32, n: u32) -> [Self; 2] {
        let y = 2.0 * spread(n, 0.754_877_666) - 1.0;
        let (sin, cos) = (spread(n, 0.569_840_29) * std::f32::consts::TAU).sin_cos();
        let flat = (1.0 - y * y).max(0.0).sqrt();
        let step = Vec3::new(flat * cos, y, flat * sin) * far;
        let change = Vec3::from_array(self.spin.map(|s| s.dot(step)));
        [-1.0, 1.0].map(|side| Self {
            at: self.at + step * side,
            velocity: self.velocity + change * side,
            weight: self.weight / 2.0,
            ..*self
        })
    }

    /// Refait des particules ordinaires, dans le cube que celle-ci occupait.
    fn split(&self, cell: f32, n: u32, out: &mut Vec<Self>) {
        if self.weight == HEAVY {
            // Deux par côté, comme un liquide neuf.
            for k in 0..8_u32 {
                let side = |bit: u32| if k >> bit & 1 == 1 { 0.25 } else { -0.25 };
                let step = Vec3::new(side(0), side(1), side(2)) * cell;
                out.push(Self {
                    at: self.at + step,
                    velocity: self.velocity + Vec3::from_array(self.spin.map(|s| s.dot(step))),
                    weight: 1.0,
                    ..*self
                });
            }
        } else if self.weight > 1.0 {
            let far = 0.25 * cell * (self.weight / 2.0).cbrt();
            for (k, half) in (1_u32..).zip(self.halves(far, n)) {
                half.split(cell, n.wrapping_mul(2).wrapping_add(k), out);
            }
        } else {
            out.push(*self);
        }
    }
}

/// Bec : un tube, ou une fente, d'où le liquide sort à vitesse égale.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Nozzle {
    pub at: Vec3,
    /// Vitesse de sortie (m/s).
    pub velocity: Vec3,
    /// Rayon intérieur (m).
    pub radius: f32,
    pub open: bool,
    /// Une fente : du milieu à un bout, en travers de la vitesse (m). Zéro : un tube.
    pub half: Vec3,
    /// Débit (m³/s), si ce n'est pas celui d'une section pleine.
    pub rate: Option<f32>,
}

impl Nozzle {
    /// Section d'où sort le liquide (m²).
    #[must_use]
    pub fn area(&self) -> f32 {
        std::f32::consts::PI * self.radius * self.radius + 4.0 * self.radius * self.half.length()
    }

    /// `true` si le bec peut compter pour les parois du bloc de milieu `middle` : le calcul ne regarde
    /// pas une paroi à plus de deux cellules.
    fn reaches(&self, middle: Vec3, cell: f32) -> bool {
        let way = self.velocity.normalize_or(Vec3::NEG_Y);
        let half = TUBE / 2.0 * cell;
        // Du milieu d'un bloc à son coin, puis deux cellules et une de marge.
        let around = 6.5 * cell;
        let from = self.centred(middle - (self.at - way * half));
        from.length() < half + self.radius + around
    }

    /// `from`, mesuré depuis le milieu de la fente, ramené à celui du tube le plus proche.
    fn centred(&self, from: Vec3) -> Vec3 {
        let far = self.half.length_squared();
        if far <= 0.0 {
            return from;
        }
        from - self.half * (from.dot(self.half) / far).clamp(-1.0, 1.0)
    }

    /// Un point de la section, bien réparti d'un rang `n` à l'autre.
    fn point(&self, n: u32) -> Vec3 {
        let way = self.velocity.normalize_or(Vec3::NEG_Y);
        let round = std::f32::consts::PI * self.radius * self.radius / self.area();
        let slot = self.half != Vec3::ZERO;
        let share = if slot { spread(n, 0.438_579_02) } else { 0.0 };
        if share < round {
            let (right, up) = way.any_orthonormal_pair();
            let (sin, cos) = (spread(n, 0.618_033_988_7) * std::f32::consts::TAU).sin_cos();
            let far = self.radius * spread(n, 0.754_877_666).sqrt();
            let aside = (right * cos + up * sin) * far;
            // Une moitié de disque à chaque bout de la fente.
            return aside
                + self.half
                    * if aside.dot(self.half) < 0.0 {
                        -1.0
                    } else {
                        1.0
                    };
        }
        let across = way.cross(self.half).normalize_or(Vec3::Y);
        self.half * (2.0 * spread(n, 0.618_033_988_7) - 1.0)
            + across * self.radius * (2.0 * spread(n, 0.754_877_666) - 1.0)
    }
}

/// Paroi au point demandé : distance (négative dans le solide) et vitesse.
pub type Walls<'a> = dyn Fn(Vec3) -> (f32, Vec3) + Sync + 'a;

/// Ce qu'a coûté le dernier pas.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Effort {
    pub cells: usize,
    pub pressure_rounds: usize,
    pub viscous_rounds: usize,
    /// Durées (s) : grille, viscosité, pression, particules.
    pub seconds: [f32; 4],
}

/// Volume de liquide calculé en entier.
#[derive(Debug, Clone)]
pub struct Bulk {
    pub liquid: Liquid,
    pub parcels: Vec<Parcel>,
    pub nozzles: Vec<Nozzle>,
    pub gravity: Vec3,
    /// Côté d'une cellule (m).
    cell: f32,
    grid: Grid,
    /// Volume dû par chaque bec, en particules.
    owed: Vec<f32>,
    /// Volume ajouté plus petit qu'une particule, en particules.
    rest: f32,
    /// Particules sorties depuis le début : elle fixe leur place dans le bec.
    released: u32,
    effort: Effort,
    /// Durée du dernier pas (s).
    last: f32,
    /// Pas aussi longs que ceux d'un liquide épais.
    hurries: bool,
}

/// Suite bien répartie entre 0 et 1.
fn spread(n: u32, ratio: f64) -> f32 {
    (f64::from(n) * ratio).fract() as f32
}

/// Diffusion par pas (en cellules carrées) au-delà de laquelle la viscosité lisse aussi la tension.
const THICK: f32 = 1.0;

impl Bulk {
    /// Aucun liquide, sur des cellules de `cell` mètres.
    #[must_use]
    pub fn new(liquid: Liquid, cell: f32) -> Self {
        Self {
            liquid,
            parcels: Vec::new(),
            nozzles: Vec::new(),
            gravity: Vec3::new(0.0, -9.81, 0.0),
            cell,
            grid: Grid::new(cell),
            owed: Vec::new(),
            rest: 0.0,
            released: 0,
            effort: Effort::default(),
            last: 0.0,
            hurries: false,
        }
    }

    #[must_use]
    pub fn cell(&self) -> f32 {
        self.cell
    }

    #[must_use]
    pub fn effort(&self) -> Effort {
        self.effort
    }

    /// Volume d'une particule (m³).
    #[must_use]
    pub fn parcel_volume(&self) -> f32 {
        self.cell.powi(3) / PER_CELL
    }

    /// Volume total (m³).
    #[must_use]
    pub fn volume(&self) -> f32 {
        let count: f64 = self.parcels.iter().map(|p| f64::from(p.weight)).sum();
        (count + f64::from(self.rest)) as f32 * self.parcel_volume()
    }

    /// Allonge les pas de calcul, pour une machine qui ne suit pas : une eau vive y perd un peu d'élan,
    /// ce qui se voit moins qu'une eau au ralenti. `false` au départ.
    pub fn hurry(&mut self, hurries: bool) {
        self.hurries = hurries;
    }

    /// `true`, le réglage de départ : le cœur du liquide se calcule plus gros que ses bords. `false`
    /// calcule tout au plus fin, pour comparer.
    pub fn ease_core(&mut self, eases: bool) {
        self.grid.eases = eases;
    }

    /// Le décor a changé : les parois seront relevées de nouveau.
    pub fn walls_changed(&mut self) {
        self.grid.forget_walls();
    }

    /// Remplit de liquide au repos les points de la boîte `low`..`high` que `inside` accepte.
    pub fn fill(&mut self, low: Vec3, high: Vec3, inside: impl Fn(Vec3) -> bool) {
        let step = self.cell / PER_CELL.cbrt();
        let count = ((high - low) / step).round().as_ivec3().max(IVec3::ZERO);
        for z in 0..count.z {
            for y in 0..count.y {
                for x in 0..count.x {
                    self.released = self.released.wrapping_add(1);
                    let n = self.released;
                    // Une grille parfaite s'effondrerait couche par couche.
                    let stray = Vec3::new(
                        spread(n, 0.754_877_666),
                        spread(n, 0.569_840_29),
                        spread(n, 0.438_579_02),
                    ) - 0.5;
                    let at = low + (IVec3::new(x, y, z).as_vec3() + 0.5 + stray * 0.4) * step;
                    if inside(at) {
                        self.parcels.push(Parcel {
                            at,
                            kelvin: self.liquid.kelvin,
                            ..Parcel::default()
                        });
                    }
                }
            }
        }
    }

    /// Ajoute une goutte de `volume` m³ centrée en `at`.
    pub fn add(&mut self, at: Vec3, volume: f32, velocity: Vec3) {
        let side = volume.max(0.0).cbrt();
        self.rest += volume / self.parcel_volume();
        let count = self.rest.floor().max(0.0);
        self.rest -= count;
        for _ in 0..count as u32 {
            self.released = self.released.wrapping_add(1);
            let n = self.released;
            let place = Vec3::new(
                spread(n, 0.819_172_513_4),
                spread(n, 0.671_043_606_7),
                spread(n, 0.549_700_477_9),
            ) - 0.5;
            self.parcels.push(Parcel {
                at: at + place * side,
                velocity,
                kelvin: self.liquid.kelvin,
                ..Parcel::default()
            });
        }
    }

    /// Double le volume des cellules : deux particules voisines n'en font plus qu'une, avec leur
    /// élan, leur chaleur et leur centre.
    pub fn coarsen(&mut self) {
        // Rangées par petites cases qui se suivent, deux voisines de liste sont voisines de place.
        let place = |p: &Parcel| {
            let c = (p.at / (0.5 * self.cell)).floor().as_ivec3();
            let (even, odd) = (c.y & 1 == 0, (c.x >> 1) & 1 == 0);
            // Une rangée sur deux à l'envers : le bout de l'une touche le début de l'autre.
            (c.z, c.y, if even == odd { c.x } else { -c.x })
        };
        let mut order: Vec<_> = (0_u32..)
            .zip(&self.parcels)
            .map(|(n, p)| (place(p), n))
            .collect();
        order.sort_unstable();
        let near = 1.5 * self.cell;
        let mut alone: Option<Parcel> = None;
        let mut merged = Vec::with_capacity(self.parcels.len() / 2 + 1);
        let mut left = order
            .iter()
            .map(|(_, n)| self.parcels[*n as usize])
            .peekable();
        while let Some(p) = left.next() {
            if p.weight > 1.0 {
                // Une grosse garde son volume, compté dans la nouvelle unité.
                merged.push(p);
            } else if let Some(q) =
                left.next_if(|q| q.weight == 1.0 && q.at.distance_squared(p.at) < near * near)
            {
                merged.push(p.joined(&q));
            } else if let Some(q) = alone.take() {
                // Deux isolées : l'une prend le volume de l'autre, sans quitter sa place.
                merged.push(Parcel {
                    at: p.at,
                    ..p.joined(&q)
                });
            } else {
                alone = Some(p);
            }
        }
        self.rest /= 2.0;
        for p in &mut merged {
            p.weight /= 2.0;
        }
        if let Some(p) = alone {
            // La moitié qui manque à cette dernière est prise sur les prochaines gouttes.
            merged.push(p);
            self.rest -= 0.5;
        }
        self.parcels = merged;
        self.resize(2.0);
    }

    /// Divise par deux le volume des cellules : chaque particule en fait deux, écartées de part et
    /// d'autre de son centre avec le mouvement qu'elle connaît autour d'elle.
    pub fn refine(&mut self) {
        let far = 0.25 * self.cell;
        let mut split = Vec::with_capacity(self.parcels.len() * 2);
        for p in &self.parcels {
            self.released = self.released.wrapping_add(1);
            let n = self.released;
            for half in p.halves(far * p.weight.cbrt(), n) {
                split.push(Parcel {
                    weight: 2.0 * half.weight,
                    ..half
                });
            }
        }
        self.parcels = split;
        self.rest *= 2.0;
        self.resize(0.5);
    }

    /// Change le volume des cellules, déjà fait pour les particules.
    fn resize(&mut self, times: f32) {
        let eases = self.grid.eases;
        self.cell *= times.cbrt();
        self.grid = Grid::new(self.cell);
        self.grid.eases = eases;
        for owed in &mut self.owed {
            *owed /= times;
        }
    }

    /// Avance de `dt` secondes, en autant de pas qu'il en faut. Rend leur nombre.
    pub fn advance(&mut self, dt: f32, walls: &Walls) -> u32 {
        let mut left = dt;
        let mut steps = 0;
        while left > 1e-6 && steps < 400 {
            let h = self.longest_step().min(left);
            // Pas un reste minuscule.
            let h = if left - h < 0.3 * h && left > h {
                left / 2.0
            } else {
                h
            };
            self.step(h, walls);
            left -= h;
            steps += 1;
        }
        steps
    }

    /// Plus long pas de calcul que le liquide permet maintenant (s).
    #[must_use]
    pub fn longest_step(&self) -> f32 {
        let pace = self
            .parcels
            .iter()
            .map(|p| p.velocity.length_squared())
            .fold(0.0, f32::max)
            .sqrt()
            .max(
                self.nozzles
                    .iter()
                    .filter(|n| n.open)
                    .map(|n| n.velocity.length())
                    .fold(0.0, f32::max),
            );
        // La courbure est lissée sur trois cellules : la plus courte ride en compte six, et bat
        // d'autant moins vite.
        let capillary =
            (1.8 * self.liquid.density * self.cell.powi(3) / self.liquid.tension.max(1e-6)).sqrt();
        // Une ride amortie par la viscosité ne limite plus le pas.
        let damped = self.liquid.thickness.at(self.liquid.kelvin) * self.cell
            / self.liquid.tension.max(1e-6);
        let spread = self.liquid.thickness.at(self.liquid.kelvin) * LONGEST
            / (self.liquid.density * self.cell * self.cell);
        let longest = if spread > THICK || self.hurries {
            LONGEST_THICK
        } else {
            LONGEST
        };
        longest
            .min(CFL * self.cell / pace.max(1e-6))
            .min(capillary.max(damped))
    }

    /// Un pas de calcul.
    fn step(&mut self, dt: f32, walls: &Walls) {
        self.pour(dt);
        if self.parcels.is_empty() {
            return;
        }
        let mut clock = std::time::Instant::now();
        let mut lap = || {
            let past = clock.elapsed().as_secs_f32();
            clock = std::time::Instant::now();
            past
        };
        let whole = |p: Vec3| {
            let (mut far, mut velocity) = walls(p);
            for n in self.nozzles.iter().filter(|n| n.open) {
                let way = n.velocity.normalize_or(Vec3::NEG_Y);
                let from = n.centred(p - n.at);
                let along = from.dot(way);
                let aside = (from - way * along).length() - n.radius;
                // Le liquide encore dans le tube avance d'un bloc.
                let inside = Vec3::new(along, aside, -along - TUBE * self.cell);
                let d = inside.max_element().min(0.0) + inside.max(Vec3::ZERO).length();
                if d < far {
                    (far, velocity) = (d, n.velocity);
                }
            }
            (far, velocity)
        };
        self.grid.fit(&mut self.parcels, &self.nozzles, &whole);
        self.grid.gather(&self.parcels, &self.liquid);
        self.grid.ease(&mut self.parcels);
        self.grid.stiffen(&self.liquid);
        self.grid.push(self.gravity * dt);
        self.grid.pull_surface(&self.liquid);
        let grid = lap();
        let steady = self.liquid.thickness.at(self.liquid.kelvin) * dt
            / (self.liquid.density * self.cell * self.cell);
        let thick = steady > THICK;
        let first = if thick {
            self.grid.press_first(&self.liquid, dt)
        } else {
            0
        };
        let viscous_rounds = self.grid.thicken(&self.liquid, dt, self.gravity * dt);
        let viscous = lap();
        let pressure_rounds = first + self.grid.press_last(&self.liquid, dt, thick);
        self.grid.spread();
        let pressure = lap();
        self.grid
            .carry(&mut self.parcels, &self.liquid, (self.gravity, dt));
        self.last = dt;
        self.effort = Effort {
            cells: self.grid.liquid_cells(),
            pressure_rounds,
            viscous_rounds,
            seconds: [grid, viscous, pressure, lap()],
        };
    }

    /// Fait sortir le liquide des becs.
    fn pour(&mut self, dt: f32) {
        self.owed.resize(self.nozzles.len(), 0.0);
        for (nozzle, owed) in self.nozzles.iter().zip(&mut self.owed) {
            if !nozzle.open {
                continue;
            }
            let speed = nozzle.velocity.length();
            let rate = nozzle.rate.unwrap_or(nozzle.area() * speed);
            *owed += rate * dt * PER_CELL / self.cell.powi(3);
            let count = owed.floor();
            *owed -= count;
            let way = nozzle.velocity.normalize_or(Vec3::NEG_Y);
            for i in 0..count as u32 {
                self.released = self.released.wrapping_add(1);
                let n = self.released;
                // Encore dans le tube : ce pas les amène juste derrière les précédentes.
                let along = ((i as f32 + 0.5) / count - 1.0) * speed * dt;
                self.parcels.push(Parcel {
                    at: nozzle.at + nozzle.point(n) + way * along,
                    velocity: nozzle.velocity,
                    kelvin: self.liquid.kelvin,
                    ..Parcel::default()
                });
            }
        }
    }
}
