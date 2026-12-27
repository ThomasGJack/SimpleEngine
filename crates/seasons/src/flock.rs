//! Nuées d'oiseaux et bancs de poissons : chacun ne suit que ses six ou sept plus proches
//! voisins, quelle que soit leur distance.
//!
//! Référence : Ballerini et coll., PNAS 105, 1232 (2008), étourneaux filmés à Rome. Interaction
//! avec 6,5 ± 0,9 voisins, plus proche voisin de 0,68 m (nuée la plus dense) à 1,51 m (la plus
//! lâche), environ 11 m/s, et moins de voisins devant et derrière que sur les côtés.

use glam::Vec3;

use crate::unit;

/// Voisins suivis au plus. Un individu sur deux en suit six, l'autre sept.
pub const FOLLOWED: usize = 7;
/// Un individu sur combien relit ses voisins à chaque pas.
const TURNS: usize = 4;
/// Individus par morceau de travail.
const CHUNK: usize = 640;
/// Individus d'un groupe au plus.
pub const MOST: usize = 20_000;

/// Façon de bouger d'une espèce qui vole ou nage en groupe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlockKind {
    /// Nom dans les fichiers et les outils.
    pub name: &'static str,
    /// Nom français.
    pub label: &'static str,
    /// Début du nom des modèles (une pose par numéro).
    pub model: &'static str,
    /// Vitesse de croisière (m/s).
    pub speed: f32,
    /// Écart voulu avec le plus proche voisin (m).
    pub spacing: f32,
    /// Envergure ou longueur (m) : deux corps ne s'approchent jamais autant.
    pub body: f32,
    /// Accélération la plus forte (m/s²).
    pub agility: f32,
    /// Hauteur du groupe rapportée à sa largeur.
    pub flatness: f32,
    /// Battements par seconde.
    pub beat: f32,
    /// Il nage.
    pub swims: bool,
    /// Vol en V.
    pub vee: bool,
}

/// Espèces de nuées et de bancs.
pub const FLOCKS: [FlockKind; 4] = [
    FlockKind {
        name: "starling",
        label: "étourneaux",
        model: "@etourneau",
        speed: 10.4,
        spacing: 0.86,
        body: 0.37,
        agility: 26.0,
        flatness: 0.36,
        beat: 9.0,
        swims: false,
        vee: false,
    },
    FlockKind {
        name: "gull",
        label: "mouettes",
        model: "@mouette",
        speed: 10.0,
        spacing: 3.2,
        body: 1.0,
        agility: 12.0,
        flatness: 0.5,
        beat: 3.0,
        swims: false,
        vee: false,
    },
    FlockKind {
        name: "sardine",
        label: "sardines",
        model: "@sardine",
        speed: 1.1,
        spacing: 0.26,
        body: 0.18,
        agility: 5.0,
        flatness: 0.5,
        beat: 3.5,
        swims: true,
        vee: false,
    },
    FlockKind {
        name: "wild_goose",
        label: "oies en vol",
        model: "@oie_vol",
        speed: 17.0,
        spacing: 1.6,
        body: 1.5,
        agility: 8.0,
        flatness: 0.1,
        beat: 4.3,
        swims: false,
        vee: true,
    },
];

/// Espèce de nuée nommée `name` ; l'erreur liste les noms.
///
/// # Errors
/// Nom inconnu.
pub fn flock_kind(name: &str) -> Result<&'static FlockKind, String> {
    FLOCKS.iter().find(|k| k.name == name).ok_or_else(|| {
        format!(
            "nuée « {name} » inconnue ; possibles : {}",
            FLOCKS.map(|k| k.name).join(", ")
        )
    })
}

/// Place du groupe `seed` à l'instant `time` (s), autour de l'origine : la même sur tous les
/// écrans. `radius` est le rayon de son domaine.
#[must_use]
pub fn wander(kind: &FlockKind, seed: u64, radius: f32, time: f64) -> Vec3 {
    let dice = |channel| f64::from(unit(seed, 5, channel));
    let radius = f64::from(radius);
    // Une boucle à la vitesse de croisière, dont le centre dérive lentement.
    let (wide, slow) = (0.7 * radius, 0.3 * radius);
    let t = time * f64::from(kind.speed) / wide.max(1.0) + dice(1) * 6.3;
    let u = t * 0.37 + dice(2) * 6.3;
    let up = (u * 1.7).sin() * 0.25 * f64::from(kind.flatness);
    Vec3::new(
        (t.sin() * wide + u.cos() * slow) as f32,
        (up * radius) as f32,
        (t.cos() * wide + (u * 1.31).sin() * slow) as f32,
    )
}

/// Rapace (ou gros poisson) qui traverse le groupe toutes les 40 s environ ; `None` entre deux
/// attaques. Même repère que [`wander`].
#[must_use]
pub fn hunter(kind: &FlockKind, seed: u64, radius: f32, time: f64) -> Option<Vec3> {
    let every = 40.0;
    let turn = (time / every).floor();
    let at = time - turn * every - 12.0;
    let length = 6.0;
    if !(0.0..length).contains(&at) {
        return None;
    }
    let hit = wander(kind, seed, radius, turn * every + 12.0 + length / 2.0);
    let angle = unit(seed, turn as u64, 3) * std::f32::consts::TAU;
    let dir = Vec3::new(angle.cos(), -0.25, angle.sin()).normalize();
    // Un faucon arrive près de deux fois plus vite que la nuée.
    Some(hit + dir * ((at - length / 2.0) as f32 * kind.speed * 1.9))
}

/// Ce qu'on mesure d'un groupe, comme les biologistes sur leurs photos.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FlockMeasure {
    /// Distance moyenne au plus proche voisin (m).
    pub nearest: f32,
    /// Plus petite distance entre deux individus (m).
    pub closest: f32,
    /// Vitesse moyenne (m/s).
    pub speed: f32,
    /// Voisins suivis en moyenne.
    pub followed: f32,
    /// Accord des caps (0 désordre, 1 tous parallèles).
    pub order: f32,
    /// Part du plus grand morceau d'un seul tenant.
    pub whole: f32,
    /// Part des plus proches voisins placés devant ou derrière (à moins de 45° du cap). Au
    /// hasard : 0,29.
    pub in_line: f32,
}

/// Un groupe en mouvement, autour de l'origine.
#[derive(Debug, Clone)]
pub struct Flock {
    kind: &'static FlockKind,
    at: Vec<Vec3>,
    velocity: Vec<Vec3>,
    before: Vec<Vec3>,
    near: Vec<[u32; FOLLOWED]>,
    turn: usize,
    grid: Grid,
    seed: u64,
}

/// Rangement des individus par cases : ceux d'une case et de ses voisines suffisent.
#[derive(Debug, Clone, Default)]
struct Grid {
    low: Vec3,
    cell: f32,
    size: [usize; 3],
    starts: Vec<u32>,
    list: Vec<u32>,
    places: Vec<Vec3>,
    cells: Vec<u32>,
}

impl Grid {
    fn coords(&self, p: Vec3) -> [usize; 3] {
        let c = ((p - self.low) / self.cell).max(Vec3::ZERO);
        [
            (c.x as usize).min(self.size[0] - 1),
            (c.y as usize).min(self.size[1] - 1),
            (c.z as usize).min(self.size[2] - 1),
        ]
    }

    fn fill(&mut self, at: &[Vec3], cell: f32) {
        let mut low = Vec3::splat(f32::MAX);
        let mut high = Vec3::splat(f32::MIN);
        for p in at {
            low = low.min(*p);
            high = high.max(*p);
        }
        let span = high - low;
        // Un groupe étiré garde un nombre de cases raisonnable.
        self.cell = cell.max(span.max_element() / 60.0);
        self.low = low;
        self.size = [span.x, span.y, span.z].map(|s| (s / self.cell) as usize + 1);
        let count = self.size.iter().product::<usize>();
        self.starts.clear();
        self.starts.resize(count + 1, 0);
        self.cells.clear();
        for p in at {
            let [x, y, z] = self.coords(*p);
            let c = (z * self.size[1] + y) * self.size[0] + x;
            self.cells.push(c as u32);
            self.starts[c + 1] += 1;
        }
        for c in 0..count {
            self.starts[c + 1] += self.starts[c];
        }
        self.list.resize(at.len(), 0);
        self.places.resize(at.len(), Vec3::ZERO);
        let mut next = self.starts.clone();
        for (i, c) in self.cells.iter().enumerate() {
            let slot = &mut next[*c as usize];
            self.list[*slot as usize] = i as u32;
            self.places[*slot as usize] = at[i];
            *slot += 1;
        }
    }

    /// Les plus proches voisins de `i`, du plus proche au plus lointain ; `u32::MAX` s'il en
    /// manque. `old` : ceux d'avant, repris s'ils sont encore les meilleurs, même loin.
    fn nearest(&self, at: &[Vec3], i: usize, old: &[u32; FOLLOWED]) -> [u32; FOLLOWED] {
        let me = at[i];
        let mut best = [(f32::MAX, u32::MAX); FOLLOWED];
        let mut offer = |far: f32, j: u32| {
            if far >= best[FOLLOWED - 1].0 || best.iter().any(|b| b.1 == j) {
                return;
            }
            let mut k = FOLLOWED - 1;
            while k > 0 && best[k - 1].0 > far {
                best[k] = best[k - 1];
                k -= 1;
            }
            best[k] = (far, j);
        };
        for j in old.iter().filter(|j| **j != u32::MAX) {
            offer(me.distance_squared(at[*j as usize]), *j);
        }
        let [x, y, z] = self.coords(me);
        for cz in z.saturating_sub(1)..(z + 2).min(self.size[2]) {
            for cy in y.saturating_sub(1)..(y + 2).min(self.size[1]) {
                let row = (cz * self.size[1] + cy) * self.size[0];
                let (from, to) = (
                    self.starts[row + x.saturating_sub(1)] as usize,
                    self.starts[row + (x + 2).min(self.size[0])] as usize,
                );
                for (p, j) in self.places[from..to].iter().zip(&self.list[from..to]) {
                    if *j as usize != i {
                        offer(me.distance_squared(*p), *j);
                    }
                }
            }
        }
        best.map(|b| b.1)
    }
}

impl Flock {
    /// Groupe de `count` individus lancé dans la direction de son chemin.
    #[must_use]
    pub fn new(kind: &'static FlockKind, count: usize, seed: u64, centre: Vec3) -> Self {
        let count = count.clamp(1, MOST);
        let dice = |i: usize, c| unit(seed, i as u64, c);
        // Une boule aplatie où chacun a déjà sa place.
        let radius = 0.75 * kind.spacing * (count as f32 / kind.flatness).cbrt();
        let at: Vec<Vec3> = (0..count)
            .map(|i| {
                let angle = dice(i, 11) * std::f32::consts::TAU;
                let y = 2.0 * dice(i, 12) - 1.0;
                let flat = (1.0 - y * y).sqrt();
                let far = dice(i, 13).cbrt() * radius;
                centre + Vec3::new(angle.cos() * flat, y * kind.flatness, angle.sin() * flat) * far
            })
            .collect();
        let velocity = vec![Vec3::X * kind.speed; count];
        let mut flock = Self {
            kind,
            before: at.clone(),
            at,
            velocity,
            near: vec![[u32::MAX; FOLLOWED]; count],
            turn: 0,
            grid: Grid::default(),
            seed,
        };
        flock.grid.fill(&flock.at, kind.spacing * 1.9);
        let (grid, at) = (&flock.grid, &flock.at);
        for (i, near) in flock.near.iter_mut().enumerate() {
            *near = grid.nearest(at, i, near);
        }
        flock
    }

    /// Espèce.
    #[must_use]
    pub fn kind(&self) -> &'static FlockKind {
        self.kind
    }

    /// Nombre d'individus.
    #[must_use]
    pub fn count(&self) -> usize {
        self.at.len()
    }

    /// Place et vitesse de l'individu `i`, entre les deux derniers pas (`part` de 0 à 1).
    #[must_use]
    pub fn shown(&self, i: usize, part: f32) -> (Vec3, Vec3) {
        (self.before[i].lerp(self.at[i], part), self.velocity[i])
    }

    /// Centre du groupe.
    #[must_use]
    pub fn centre(&self) -> Vec3 {
        self.at.iter().sum::<Vec3>() / self.at.len() as f32
    }

    /// Un pas de `dt` secondes vers `goal`, qui avance à `drift` m/s, loin de `hunter`.
    pub fn step(&mut self, dt: f32, goal: Vec3, drift: Vec3, hunter: Option<Vec3>) {
        if self.kind.vee {
            return self.step_vee(dt, goal, drift);
        }
        self.before.clone_from(&self.at);
        self.grid.fill(&self.at, self.kind.spacing * 1.9);
        self.turn = (self.turn + 1) % TURNS;
        let centre = self.centre();
        let chunks: Vec<usize> = (0..self.at.len()).step_by(CHUNK).collect();
        let me = &*self;
        let done = se_core::par_map(&chunks, 1, |_, &from| {
            let to = (from + CHUNK).min(me.at.len());
            let mut near = Vec::new();
            let mut velocity = Vec::with_capacity(to - from);
            for i in from..to {
                let followed = if hunter.is_some() || i % TURNS == me.turn {
                    let list = me.grid.nearest(&me.at, i, &me.near[i]);
                    near.push((i, list));
                    list
                } else {
                    me.near[i]
                };
                velocity.push(me.steer(i, &followed, dt, (goal, drift, centre), hunter));
            }
            (near, velocity)
        });
        let mut i = 0;
        for (near, velocity) in done {
            for (k, list) in near {
                self.near[k] = list;
            }
            for v in velocity {
                self.velocity[i] = v;
                self.at[i] += v * dt;
                i += 1;
            }
        }
    }

    /// Nouvelle vitesse de l'individu `i`.
    fn steer(
        &self,
        i: usize,
        near: &[u32; FOLLOWED],
        dt: f32,
        (goal, drift, centre): (Vec3, Vec3, Vec3),
        hunter: Option<Vec3>,
    ) -> Vec3 {
        let kind = self.kind;
        let (me, v) = (self.at[i], self.velocity[i]);
        let speed = v.length().max(1e-3);
        let ahead = v / speed;
        // Six voisins pour l'un, sept pour l'autre : 6,5 en moyenne.
        let follow = FOLLOWED - i % 2;
        let pace = kind.agility;
        let mut dodge = Vec3::ZERO;
        let (mut push, mut pull, mut match_v) = (Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
        let mut count = 0.0_f32;
        for j in near.iter().take(follow).filter(|j| **j != u32::MAX) {
            let j = *j as usize;
            let gap = self.at[j] - me;
            let far = gap.length().max(1e-3);
            let dir = gap / far;
            // Il garde plus de place devant et derrière que sur les côtés.
            let along = dir.dot(ahead);
            let room = kind.spacing * (1.18 + 0.45 * along * along);
            let close = room / far;
            push -= dir * (close * close - 0.35).clamp(0.0, 9.0);
            pull += dir * (far / room - 1.0).clamp(0.0, 3.0);
            // Trop près : il s'écarte d'un coup d'aile, plus fort que toute autre envie.
            let tight = 1.0 - far / (2.2 * kind.body.min(0.6 * kind.spacing));
            if tight > 0.0 {
                let closing = (v - self.velocity[j]).dot(dir).max(0.0);
                dodge -= dir * (tight * 6.0 * pace + 6.0 * closing);
            }
            match_v += self.velocity[j] - v;
            count += 1.0;
        }
        let mut wish = Vec3::ZERO;
        if count > 0.0 {
            wish += push * (0.42 * pace / count.sqrt());
            wish += pull * (0.42 * pace / count);
            wish += match_v * (2.6 / count);
        }
        // Au bord, il voit ses voisins d'un seul côté et rentre ; au milieu, il est tranquille.
        let edge = if count > 0.0 {
            (pull + push).length().min(1.0)
        } else {
            1.0
        };
        let out = me - centre;
        let home = (goal - me).with_y((goal.y - me.y) * 2.2);
        let size = 0.8 * kind.spacing * (self.at.len() as f32 / kind.flatness).cbrt();
        let astray = ((home.length() / size.max(1.0)) - 0.5).clamp(0.0, 3.0);
        wish += home.normalize_or(Vec3::ZERO) * (0.18 * pace * astray);
        wish -= Vec3::new(0.0, out.y / kind.flatness, 0.0) * (0.02 * pace * edge / size.max(1.0));
        let toward = drift * 0.5 + ahead * kind.speed * 0.5;
        wish += (toward.normalize_or(ahead) * kind.speed - v) * 0.7;
        // Un peu de vie : chacun a ses envies.
        let whim = unit(self.seed ^ i as u64, (self.turn + i) as u64 / 8, 31) - 0.5;
        wish += Vec3::new(-ahead.z, 0.0, ahead.x) * (whim * 0.5 * pace);
        if let Some(hunter) = hunter {
            let gap = me - hunter;
            let far = gap.length().max(0.1);
            let reach = 9.0 * kind.spacing.max(kind.speed * 0.12);
            if far < reach {
                wish += gap / far * (1.6 * pace * (1.0 - far / reach));
            }
        }
        let v = v + (wish.clamp_length_max(pace) + dodge.clamp_length_max(6.0 * pace)) * dt;
        v.clamp_length(0.72 * kind.speed, 1.35 * kind.speed)
    }

    /// Oies : un V dont la tête change. Écarts mesurés sur des ibis (Portugal et coll., Nature
    /// 505, 399, 2014), ramenés à leur envergure : un peu derrière et sur le côté du précédent.
    fn step_vee(&mut self, dt: f32, goal: Vec3, drift: Vec3) {
        self.before.clone_from(&self.at);
        let ahead = drift.with_y(0.0).normalize_or(Vec3::X);
        let right = Vec3::new(-ahead.z, 0.0, ahead.x);
        for i in 0..self.at.len() {
            let row = i.div_ceil(2) as f32;
            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            let wobble = unit(self.seed, i as u64, 32) - 0.5;
            let place = goal - ahead * (row * self.kind.body + wobble * 0.4)
                + right * (side * row * 0.78 * self.kind.body)
                + Vec3::Y * wobble * 0.5;
            let v = (drift + (place - self.at[i]) * 0.8).clamp_length_max(1.4 * self.kind.speed);
            self.velocity[i] = v.lerp(self.velocity[i], (-3.0 * dt).exp());
            self.at[i] += self.velocity[i] * dt;
        }
    }

    /// Mesure le groupe. Lent : pour les outils et les tests.
    #[must_use]
    pub fn measure(&self) -> FlockMeasure {
        let count = self.at.len();
        let mut grid = Grid::default();
        grid.fill(&self.at, self.kind.spacing * 2.5);
        let mut out = FlockMeasure {
            closest: f32::MAX,
            ..FlockMeasure::default()
        };
        let mut sum = Vec3::ZERO;
        let mut alone = 0;
        let mut root: Vec<usize> = (0..count).collect();
        fn top(root: &mut [usize], mut i: usize) -> usize {
            while root[i] != i {
                root[i] = root[root[i]];
                i = root[i];
            }
            i
        }
        for i in 0..count {
            let near = grid.nearest(&self.at, i, &[u32::MAX; FOLLOWED]);
            sum += self.velocity[i].normalize_or(Vec3::ZERO);
            out.speed += self.velocity[i].length() / count as f32;
            let follow = FOLLOWED - i % 2;
            let kept = self.near[i].iter().take(follow);
            out.followed += kept.filter(|j| **j != u32::MAX).count() as f32 / count as f32;
            for j in near.iter().filter(|j| **j != u32::MAX) {
                let j = *j as usize;
                if self.at[i].distance(self.at[j]) < 5.0 * self.kind.spacing {
                    let (a, b) = (top(&mut root, i), top(&mut root, j));
                    root[a] = b;
                }
            }
            if near[0] == u32::MAX {
                alone += 1;
                continue;
            }
            let gap = self.at[near[0] as usize] - self.at[i];
            out.nearest += gap.length();
            out.closest = out.closest.min(gap.length());
            let along = gap
                .normalize_or(Vec3::ZERO)
                .dot(self.velocity[i].normalize_or(Vec3::X));
            if along.abs() > std::f32::consts::FRAC_1_SQRT_2 {
                out.in_line += 1.0;
            }
        }
        let paired = (count - alone).max(1) as f32;
        out.nearest /= paired;
        out.in_line /= paired;
        out.order = sum.length() / count as f32;
        let mut sizes = vec![0u32; count];
        for i in 0..count {
            sizes[top(&mut root, i)] += 1;
        }
        out.whole = sizes.iter().copied().max().unwrap_or(0) as f32 / count as f32;
        if out.closest == f32::MAX {
            out.closest = 0.0;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.05;

    fn fly(flock: &mut Flock, seconds: f32, start: f64, hunted: bool) -> (f64, FlockMeasure) {
        let kind = flock.kind();
        let (seed, radius) = (4, if kind.vee { 400.0 } else { 90.0 });
        let mut time = start;
        let mut sum = FlockMeasure {
            closest: f32::MAX,
            ..FlockMeasure::default()
        };
        let steps = (seconds / DT) as usize;
        for i in 0..steps {
            let goal = wander(kind, seed, radius, time);
            let drift = (wander(kind, seed, radius, time + 0.1) - goal) / 0.1;
            let hunter = hunted.then(|| hunter(kind, seed, radius, time)).flatten();
            flock.step(DT, goal, drift, hunter);
            time += f64::from(DT);
            if i % 20 == 0 {
                let m = flock.measure();
                sum.closest = sum.closest.min(m.closest);
            }
        }
        let m = flock.measure();
        (
            time,
            FlockMeasure {
                closest: sum.closest,
                ..m
            },
        )
    }

    /// Réf. Ballerini 2008.
    #[test]
    fn a_murmuration_measures_like_a_real_one() {
        let kind = &FLOCKS[0];
        let mut flock = Flock::new(kind, 1200, 4, wander(kind, 4, 90.0, 0.0));
        let (time, _) = fly(&mut flock, 12.0, 0.0, false);
        let (time, m) = fly(&mut flock, 20.0, time, false);
        eprintln!("{m:?}");
        assert!((m.followed - 6.5).abs() < 0.9, "{m:?}");
        assert!((0.68..=1.51).contains(&m.nearest), "{m:?}");
        assert!((m.speed / 11.0 - 1.0).abs() < 0.15, "{m:?}");
        assert!(m.closest > kind.body, "collision : {m:?}");
        assert!(m.order > 0.8 && m.whole > 0.97, "{m:?}");
        assert!(m.in_line < 0.27, "voisins devant ou derrière : {m:?}");
        // Le rapace la coupe, elle se referme.
        let (_, m) = fly(&mut flock, 45.0, time, true);
        eprintln!("après le rapace : {m:?}");
        assert!(m.whole > 0.97 && m.closest > kind.body, "{m:?}");
    }

    #[test]
    fn a_school_swims_and_geese_keep_their_vee() {
        let kind = flock_kind("sardine").unwrap_or(&FLOCKS[2]);
        let mut school = Flock::new(kind, 800, 4, wander(kind, 4, 90.0, 0.0));
        let (time, _) = fly(&mut school, 6.0, 0.0, false);
        let (_, m) = fly(&mut school, 25.0, time, true);
        eprintln!("{m:?}");
        assert!(m.closest > 0.4 * kind.body && m.whole > 0.95, "{m:?}");
        let kind = flock_kind("wild_goose").unwrap_or(&FLOCKS[3]);
        let mut geese = Flock::new(kind, 15, 4, wander(kind, 4, 400.0, 0.0));
        let (time, _) = fly(&mut geese, 25.0, 0.0, false);
        let (_, m) = fly(&mut geese, 20.0, time, false);
        eprintln!("{m:?}");
        assert!(m.closest > 1.0 && m.order > 0.95, "{m:?}");
        assert!(flock_kind("dragon").is_err_and(|e| e.contains("starling")));
    }
}
