//! Rue d'une ville générée (`se_populate`) avec un passage piéton et des voitures, pour
//! entraîner des piétons à personnalité : un seul cerveau, deux traits en entrée
//! (prudence, impatience), une récompense qui dépend des traits. Aucun comportement n'est
//! écrit : passage piéton, traversée hors passage, attente, coupe devant… émergent.
//!
//! Les voitures sont conduites par des règles simples de conducteur (suivre, céder au
//! passage piéton, freiner devant un piéton) ; le terrain décide des collisions.

#![allow(dead_code)]

use glam::Vec2;
use se_brain::math::BrainRng;
use se_brain::{
    Action, Activation, BrainSpec, Environment, Episode, NetKind, Network, Precision, Scratch,
    Sense, TrainingSpec,
};
use se_populate::{CityParams, default_kit};

/// Pas de simulation (s), 20 Hz comme le serveur.
pub const DT: f32 = 0.05;
/// Le cerveau décide à 10 Hz.
pub const DECIDE_EVERY: u32 = 2;
/// Vitesse maximale d'un piéton (m/s, course).
pub const PED_SPEED: f32 = 2.2;
/// Longueur / largeur d'une voiture (m).
pub const CAR_LEN: f32 = 4.2;
pub const CAR_WIDTH: f32 = 1.8;
/// Rayon d'un piéton (m).
pub const PED_RADIUS: f32 = 0.3;

/// Entrées du cerveau, dans l'ordre (des variables remplies par le jeu : `BrainVars`).
pub const INPUTS: [&str; 15] = [
    "but_x",
    "but_z",
    "but_distance",
    "cote_rue",
    "sur_chaussee",
    "passage_dx",
    "devant_passage",
    "voie1_distance",
    "voie1_vitesse",
    "voie1_arrivee",
    "voie2_distance",
    "voie2_vitesse",
    "voie2_arrivee",
    "prudence",
    "impatience",
];

/// Gestes possibles : le cerveau choisit, le jeu exécute le déplacement (comme une
/// navigation). Un même cerveau enchaîne : aller au passage, attendre, traverser…
pub const GESTURES: [&str; 4] = [
    "par_le_passage",
    "tout_droit",
    "attendre",
    "courir_tout_droit",
];

/// Vitesse de marche (m/s).
pub const WALK: f32 = 1.4;

/// Description du cerveau des piétons.
#[must_use]
pub fn spec(generations: u32) -> BrainSpec {
    let mut senses: Vec<Sense> = INPUTS
        .iter()
        .map(|n| Sense::Var {
            name: (*n).to_owned(),
            scale: 1.0,
        })
        .collect();
    senses.push(Sense::Bias);
    BrainSpec {
        version: 1,
        name: "pieton".into(),
        kind: NetKind::Mlp,
        hidden: vec![24],
        activation: Activation::Tanh,
        precision: Precision::I8,
        rate_hz: 10.0,
        lod: None,
        weights: String::new(),
        weights_sha256: String::new(),
        senses,
        actions: vec![Action::Choice {
            name: "geste".into(),
            options: GESTURES.iter().map(|g| (*g).to_owned()).collect(),
        }],
        training: Some(TrainingSpec {
            maps: 64,
            generations,
            population: 64,
            episodes: 8,
            sigma: 0.15,
            learning_rate: 0.03,
            episode_s: 60.0,
            ..TrainingSpec::default()
        }),
    }
}

/// Géométrie de la rue choisie dans la ville.
#[derive(Debug, Clone)]
pub struct Street {
    /// Centre de la chaussée (z).
    pub center_z: f32,
    /// Demi-largeur de la chaussée.
    pub half_road: f32,
    /// Largeur d'un trottoir.
    pub sidewalk: f32,
    /// Bornes x du tronçon (entre deux carrefours).
    pub x_min: f32,
    pub x_max: f32,
    /// Passage piéton : centre x et demi-largeur.
    pub crossing_x: f32,
    pub crossing_half: f32,
    /// Rectangles (min, max) à dessiner : îlots, bâtiments, autres rues.
    pub blocks: Vec<(Vec2, Vec2)>,
    pub buildings: Vec<(Vec2, Vec2)>,
    pub roads: Vec<(Vec2, Vec2)>,
}

impl Street {
    /// Prend une rue horizontale près du centre d'une ville générée.
    ///
    /// # Errors
    /// Ville impossible à générer ou sans rue horizontale.
    pub fn from_city(seed: u64) -> Result<Self, String> {
        let kit = default_kit();
        let params = CityParams {
            seed,
            size: [220.0, 220.0],
            ..CityParams::default()
        };
        let city = se_populate::City::generate(&params, &kit).map_err(|e| e.to_string())?;
        let road = city
            .roads
            .iter()
            .filter(|r| !r.avenue && r.rect.size().x > r.rect.size().y)
            .min_by(|a, b| a.rect.center().y.abs().total_cmp(&b.rect.center().y.abs()))
            .ok_or("ville sans rue horizontale")?;
        let center_z = road.rect.center().y;
        let half_road = road.rect.size().y * 0.5;
        // Tronçon : l'îlot juste au-dessus de la rue le plus proche de x = 0.
        let block = city
            .blocks
            .iter()
            .filter(|b| (b.rect.min.y - road.rect.max.y).abs() < 0.5)
            .min_by(|a, b| a.rect.center().x.abs().total_cmp(&b.rect.center().x.abs()))
            .ok_or("aucun îlot le long de la rue")?;
        let (x_min, x_max) = (block.rect.min.x, block.rect.max.x);
        let rect = |r: &se_populate::Rect| (r.min, r.max);
        Ok(Self {
            center_z,
            half_road,
            sidewalk: params.sidewalk,
            x_min,
            x_max,
            crossing_x: (x_min + x_max) * 0.5,
            crossing_half: 2.0,
            blocks: city.blocks.iter().map(|b| rect(&b.rect)).collect(),
            buildings: city
                .buildings
                .iter()
                .map(|b| {
                    let h = b.half_extents(&kit);
                    (b.center - h, b.center + h)
                })
                .collect(),
            roads: city.roads.iter().map(|r| rect(&r.rect)).collect(),
        })
    }

    /// Voie d'une voiture : z de la voie (voie 0 vers +x, voie 1 vers −x).
    #[must_use]
    pub fn lane_z(&self, lane: usize) -> f32 {
        if lane == 0 {
            self.center_z + self.half_road * 0.5
        } else {
            self.center_z - self.half_road * 0.5
        }
    }

    /// Sur la chaussée ?
    #[must_use]
    pub fn on_road(&self, p: Vec2) -> bool {
        (p.y - self.center_z).abs() < self.half_road
    }

    /// Dans la bande du passage piéton (en x) ?
    #[must_use]
    pub fn at_crossing(&self, p: Vec2) -> bool {
        (p.x - self.crossing_x).abs() <= self.crossing_half
    }

    fn clamp(&self, p: Vec2) -> Vec2 {
        let edge = self.half_road + self.sidewalk - PED_RADIUS;
        Vec2::new(
            p.x.clamp(self.x_min + 1.0, self.x_max - 1.0),
            p.y.clamp(self.center_z - edge, self.center_z + edge),
        )
    }
}

/// Une voiture.
#[derive(Debug, Clone, Copy)]
pub struct Car {
    pub lane: usize,
    /// Abscisse du centre.
    pub x: f32,
    pub speed: f32,
    pub max_speed: f32,
    /// Couleur (index de palette).
    pub color: u8,
}

impl Car {
    fn dir(&self) -> f32 {
        if self.lane == 0 { 1.0 } else { -1.0 }
    }
}

/// Un piéton.
#[derive(Debug, Clone)]
pub struct Pedestrian {
    pub pos: Vec2,
    pub goal: Vec2,
    pub prudence: f32,
    pub impatience: f32,
    pub velocity: Vec2,
    pub done: bool,
    pub hit: bool,
    /// A traversé hors du passage (pour les statistiques).
    pub jaywalk_ticks: u32,
    pub road_ticks: u32,
    /// Dernier geste choisi.
    pub gesture: u8,
    memory: Vec<f32>,
}

/// Déplacement voulu pour un geste (exécuté par le jeu, pas par le cerveau).
fn gesture_velocity(s: &Street, p: &Pedestrian, g: usize) -> Vec2 {
    let to_goal = p.goal - p.pos;
    let goal_side = (p.goal.y - s.center_z).signum();
    let my_side = (p.pos.y - s.center_z).signum();
    let crossed = goal_side == my_side && !s.on_road(p.pos);
    match g {
        0 if !crossed => {
            if s.at_crossing(p.pos) {
                // Sur le passage : traverser droit vers l'autre trottoir.
                let dx = (s.crossing_x - p.pos.x).clamp(-0.5, 0.5);
                Vec2::new(dx, goal_side).normalize_or_zero() * WALK
            } else if s.on_road(p.pos) {
                // Déjà sur la chaussée : finir la traversée au plus court.
                Vec2::new(0.0, goal_side) * WALK
            } else {
                Vec2::new((s.crossing_x - p.pos.x).signum(), 0.0) * WALK
            }
        }
        2 => Vec2::ZERO,
        3 => to_goal.normalize_or_zero() * PED_SPEED,
        _ => to_goal.normalize_or_zero() * WALK,
    }
}

/// La rue vivante : voitures, piétons.
pub struct StreetSim {
    pub street: Street,
    pub cars: Vec<Car>,
    pub peds: Vec<Pedestrian>,
    pub rng: BrainRng,
    pub tick: u32,
    /// Geste imposé (pilote écrit à la main, pour vérifier le terrain).
    pub forced: Option<usize>,
    scratch: Scratch,
    out: Vec<f32>,
    inputs: Vec<f32>,
}

impl StreetSim {
    /// Rue vide (`seed` : voitures).
    #[must_use]
    pub fn new(street: Street, seed: u64) -> Self {
        let mut sim = Self {
            street,
            cars: Vec::new(),
            peds: Vec::new(),
            rng: BrainRng::new(seed ^ 0x00C0_FFEE),
            tick: 0,
            forced: None,
            scratch: Scratch::default(),
            out: Vec::new(),
            inputs: Vec::new(),
        };
        for lane in 0..2 {
            let mut x = sim.street.x_min - 10.0;
            while x < sim.street.x_max + 10.0 {
                let car = sim.new_car(lane, x);
                sim.cars.push(car);
                x += 18.0 + sim.uniform() * 45.0;
            }
        }
        sim
    }

    fn uniform(&mut self) -> f32 {
        self.rng.signed() * 0.5 + 0.5
    }

    fn new_car(&mut self, lane: usize, x: f32) -> Car {
        let max_speed = 9.0 + self.uniform() * 4.0;
        Car {
            lane,
            x,
            speed: max_speed,
            max_speed,
            color: (self.rng.next_u64() % 6) as u8,
        }
    }

    /// Ajoute un piéton sur un trottoir, but sur le trottoir d'en face.
    pub fn spawn_pedestrian(&mut self, prudence: f32, impatience: f32) {
        let s = self.street.clone();
        let span = (s.x_max - s.x_min) * 0.5 - 4.0;
        let side = if self.uniform() < 0.5 { 1.0 } else { -1.0 };
        let walk = s.half_road + s.sidewalk * 0.5;
        let x0 = s.crossing_x + (self.rng.signed()) * span;
        let x1 = s.crossing_x + (self.rng.signed()) * span;
        let (cz,) = (s.center_z,);
        self.peds.push(Pedestrian {
            pos: Vec2::new(x0, cz + side * walk),
            goal: Vec2::new(x1, cz - side * walk),
            prudence,
            impatience,
            velocity: Vec2::ZERO,
            done: false,
            hit: false,
            jaywalk_ticks: 0,
            road_ticks: 0,
            gesture: 2,
            memory: Vec::new(),
        });
    }

    /// Entrées du cerveau pour le piéton `i` (même ordre que [`INPUTS`], puis biais).
    pub fn perceive(&self, i: usize, out: &mut Vec<f32>) {
        let s = &self.street;
        let p = &self.peds[i];
        out.clear();
        let to_goal = p.goal - p.pos;
        let d = to_goal.length();
        let dir = if d > 1e-4 { to_goal / d } else { Vec2::ZERO };
        out.extend([dir.x, dir.y, (d / 40.0).min(1.5)]);
        out.push((p.pos.y - s.center_z) / (s.half_road + s.sidewalk));
        out.push(f32::from(u8::from(s.on_road(p.pos))));
        out.push(((s.crossing_x - p.pos.x) / 30.0).clamp(-1.0, 1.0));
        out.push(f32::from(u8::from(s.at_crossing(p.pos))));
        for lane in 0..2 {
            // Voiture la plus proche qui arrive vers le piéton dans cette voie.
            let near = self
                .cars
                .iter()
                .filter(|c| c.lane == lane)
                .map(|c| ((p.pos.x - c.x) * c.dir(), c))
                .filter(|(ahead, _)| *ahead > -CAR_LEN)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            match near {
                Some((ahead, c)) => {
                    let eta = ahead.max(0.0) / c.speed.max(0.3);
                    out.extend([
                        (ahead / 40.0).clamp(-0.2, 1.0),
                        c.speed / 12.0,
                        (eta / 6.0).min(1.0),
                    ]);
                }
                None => out.extend([1.0, 0.0, 1.0]),
            }
        }
        out.extend([p.prudence, p.impatience, 1.0]);
    }

    fn drive(&mut self) {
        let s = self.street.clone();
        let mut order: Vec<usize> = (0..self.cars.len()).collect();
        order.sort_by(|a, b| self.cars[*a].x.total_cmp(&self.cars[*b].x));
        let snapshot = self.cars.clone();
        for (k, car) in self.cars.iter_mut().enumerate() {
            let dir = car.dir();
            let mut target = car.max_speed;
            // Voiture de devant.
            let gap = snapshot
                .iter()
                .enumerate()
                .filter(|(j, o)| *j != k && o.lane == car.lane)
                .map(|(_, o)| (o.x - car.x) * dir - CAR_LEN)
                .filter(|g| *g > -1.0)
                .fold(f32::MAX, f32::min);
            let safe = 3.0 + car.speed * 1.2;
            if gap < safe {
                target = target.min((gap - 2.0).max(0.0) / 1.2);
            }
            let front = car.x + dir * CAR_LEN * 0.5;
            let mut emergency = false;
            for p in self.peds.iter().filter(|p| !p.done) {
                let ahead = (p.pos.x - front) * dir;
                // Céder au passage : piéton dessus ou qui attend au bord.
                let waiting = (p.pos.y - s.center_z).abs() < s.half_road + s.sidewalk;
                if s.at_crossing(p.pos) && waiting {
                    let stop_at = (s.crossing_x - front) * dir - s.crossing_half - 1.5;
                    if stop_at > -1.0 && stop_at < 30.0 {
                        target = target.min((stop_at.max(0.0) * 0.6).sqrt() * 1.6);
                    }
                }
                // Piéton sur la chaussée devant, dans la voie : freinage d'urgence.
                if s.on_road(p.pos)
                    && (p.pos.y - s.lane_z(car.lane)).abs() < CAR_WIDTH
                    && ahead > -0.5
                    && ahead < 14.0
                {
                    target = 0.0;
                    emergency = true;
                }
            }
            let decel = if emergency { 7.5 } else { 4.0 };
            if car.speed > target {
                car.speed = (car.speed - decel * DT).max(target);
            } else {
                car.speed = (car.speed + 2.5 * DT).min(target);
            }
            car.x += dir * car.speed * DT;
        }
        // Les voitures sorties reviennent de l'autre côté (flot continu).
        let (lo, hi) = (s.x_min - 25.0, s.x_max + 25.0);
        for k in 0..self.cars.len() {
            let c = self.cars[k];
            if (c.lane == 0 && c.x > hi) || (c.lane == 1 && c.x < lo) {
                let back = if c.lane == 0 { lo } else { hi };
                let last = self
                    .cars
                    .iter()
                    .filter(|o| o.lane == c.lane)
                    .map(|o| (o.x - back) * c.dir())
                    .fold(f32::MAX, f32::min);
                let start = back - c.dir() * (10.0 + self.uniform() * 40.0 - last.min(0.0));
                let mut car = self.new_car(c.lane, start);
                car.color = c.color;
                self.cars[k] = car;
            }
        }
    }

    /// Un pas : décisions (tous les [`DECIDE_EVERY`] ticks), piétons, voitures,
    /// collisions. Renvoie la récompense de chaque piéton pendant ce pas.
    pub fn step(&mut self, net: &Network) -> Vec<f32> {
        let s = self.street.clone();
        let decide = self.tick.is_multiple_of(DECIDE_EVERY);
        let mut rewards = vec![0.0; self.peds.len()];
        #[allow(clippy::needless_range_loop)] // `self` est emprunté dans la boucle.
        for i in 0..self.peds.len() {
            if self.peds[i].done {
                continue;
            }
            if decide {
                let mut inputs = std::mem::take(&mut self.inputs);
                self.perceive(i, &mut inputs);
                let mut memory = std::mem::take(&mut self.peds[i].memory);
                net.forward(&inputs, &mut memory, &mut self.scratch, &mut self.out);
                self.peds[i].memory = memory;
                self.inputs = inputs;
                let g = self.forced.unwrap_or_else(|| {
                    (0..GESTURES.len())
                        .max_by(|a, b| self.out[*a].total_cmp(&self.out[*b]))
                        .unwrap_or(2)
                });
                self.peds[i].gesture = g as u8;
                self.peds[i].velocity = gesture_velocity(&s, &self.peds[i], g);
            }
            let p = &mut self.peds[i];
            let before = p.goal.distance(p.pos);
            p.pos = s.clamp(p.pos + p.velocity * DT);
            let after = p.goal.distance(p.pos);
            let on_road = s.on_road(p.pos);
            let jaywalk = on_road && !s.at_crossing(p.pos);
            p.road_ticks += u32::from(on_road);
            p.jaywalk_ticks += u32::from(jaywalk);
            let mut r = before - after - (0.004 + 0.12 * p.impatience);
            if jaywalk {
                r -= 0.4 * p.prudence;
            }
            if on_road {
                let danger = self.cars.iter().any(|c| {
                    c.speed > 2.0
                        && ((c.x - p.pos.x).abs() < 9.0)
                        && (c.lane_z_dist(&s, p.pos.y) < 2.0)
                });
                if danger {
                    r -= 0.05 + 1.0 * p.prudence;
                }
            }
            if after < 1.2 {
                r += 8.0;
                p.done = true;
            }
            rewards[i] = r;
        }
        self.drive();
        // Collisions : le terrain décide (pas le cerveau).
        for (i, p) in self.peds.iter_mut().enumerate() {
            if p.done {
                continue;
            }
            let hit = self.cars.iter().any(|c| {
                (p.pos.x - c.x).abs() < CAR_LEN * 0.5 + PED_RADIUS
                    && (p.pos.y - s.lane_z(c.lane)).abs() < CAR_WIDTH * 0.5 + PED_RADIUS
                    && c.speed > 0.5
            });
            if hit {
                p.hit = true;
                p.done = true;
                rewards[i] -= 40.0;
            }
        }
        self.tick += 1;
        rewards
    }
}

impl Car {
    fn lane_z_dist(&self, s: &Street, z: f32) -> f32 {
        (s.lane_z(self.lane) - z).abs()
    }
}

/// Terrain d'entraînement : une rue, un piéton aux traits tirés au sort par épisode.
pub struct Crossing {
    street: Street,
    map: u64,
}

impl Crossing {
    /// Terrain pour la carte `map` (la rue est la même, voitures et départs changent).
    ///
    /// # Errors
    /// Ville impossible à générer.
    pub fn new(map: u64, street: &Street) -> Result<Self, String> {
        Ok(Self {
            street: street.clone(),
            map,
        })
    }
}

/// Traits tirés pour un épisode.
#[must_use]
pub fn traits(seed: u64) -> (f32, f32) {
    let mut r = BrainRng::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 77);
    (r.signed() * 0.5 + 0.5, r.signed() * 0.5 + 0.5)
}

impl Environment for Crossing {
    fn run(&mut self, net: &Network, episode_seed: u64) -> Result<Episode, String> {
        let seed = self.map.wrapping_mul(1_000_003) ^ episode_seed;
        let mut sim = StreetSim::new(self.street.clone(), seed);
        let (prudence, impatience) = traits(seed);
        sim.spawn_pedestrian(prudence, impatience);
        let mut ep = Episode::default();
        let ticks = (60.0 / DT) as u32;
        for _ in 0..ticks {
            let r = sim.step(net);
            ep.reward += r[0];
            ep.ticks += 1;
            if sim.peds[0].done {
                break;
            }
        }
        let p = &sim.peds[0];
        ep.success = p.done && !p.hit;
        ep.goals_reached = u32::from(ep.success);
        ep.blocked = p.jaywalk_ticks;
        Ok(ep)
    }
}
