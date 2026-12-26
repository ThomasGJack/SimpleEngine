//! Le regard : fixations, petites saccades, clignements, et la part de la tête quand la cible est de
//! côté.

/// Ce que fait la personne : il change le rythme de ses clignements et le trajet de ses yeux.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Activity {
    /// Parle si une phrase est en cours, au repos sinon.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    /// Au repos.
    #[serde(rename = "repos")]
    Rest,
    /// Lit.
    #[serde(rename = "lecture")]
    Reading,
    /// Parle.
    #[serde(rename = "parole")]
    Speaking,
}

impl Activity {
    /// Clignements par minute : 17 au repos, 4,5 en lisant, 26 en parlant (A. Bentivoglio et coll.,
    /// « Analysis of blink rate patterns in normal subjects », Movement Disorders, 1997).
    #[must_use]
    pub fn blinks_per_minute(self) -> f32 {
        match self {
            Self::Auto | Self::Rest => 17.0,
            Self::Reading => 4.5,
            Self::Speaking => BUSIEST,
        }
    }
}

/// Rythme le plus rapide (clignements par minute).
const BUSIEST: f32 = 26.0;
/// Fermeture, œil fermé, ouverture (s) : un clignement dure 0,2 à 0,4 s, et l'œil se ferme deux fois
/// plus vite qu'il ne s'ouvre (K. VanderWerf et coll., 2003).
const BLINK: [f32; 3] = [0.075, 0.025, 0.19];

/// Tirage entre 0 et 1, le même pour la même case.
pub(crate) fn dice(seed: u32, cell: i64, salt: u32) -> f32 {
    let mut x = (cell as u64) ^ (u64::from(seed) << 32) ^ (u64::from(salt) << 20);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

pub(crate) fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Fermeture d'un clignement `t` secondes après son début ; `slow` l'étire (fatigue).
fn lid(t: f32, slow: f32) -> f32 {
    let [close, shut, open] = BLINK.map(|d| d * slow);
    if t < 0.0 {
        0.0
    } else if t < close {
        ease(t / close)
    } else if t < close + shut {
        1.0
    } else {
        1.0 - ease((t - close - shut) / open)
    }
}

/// Instants des clignements dans `from..to` pour ce rythme. Le temps est coupé en cases, une par
/// clignement du rythme le plus rapide ; un rythme plus lent n'en garde qu'une part. Changer de
/// rythme n'avance ni ne recule donc aucun clignement.
fn blink_times(seed: u32, per_minute: f32, from: f64, to: f64) -> impl Iterator<Item = f64> {
    let cell = f64::from(60.0 / BUSIEST);
    let keep = (per_minute / BUSIEST).clamp(0.0, 1.0);
    let offset = f64::from(dice(seed, 0, 1)) * cell;
    let first = ((from - offset) / cell).floor() as i64 - 1;
    let last = ((to - offset) / cell).ceil() as i64;
    (first..=last).filter_map(move |k| {
        // Suite au nombre d'or : les cases gardées sont bien réparties, sans être régulières.
        let rank =
            (k as f64 * 0.618_033_988_75 + f64::from(dice(seed, 0, 2))).rem_euclid(1.0) as f32;
        let t = (k as f64 + 0.1 + 0.8 * f64::from(dice(seed, k, 3))) * cell + offset;
        (rank < keep && t >= from && t < to).then_some(t)
    })
}

/// Fermeture des yeux par les clignements à l'instant `now` (s), de 0 à 1.
#[must_use]
pub fn blink_at(seed: u32, per_minute: f32, slow: f32, now: f64) -> f32 {
    let slow = slow.clamp(0.5, 4.0);
    let span = f64::from(BLINK.iter().sum::<f32>() * slow);
    blink_times(seed, per_minute, now - span, now + 1e-9)
        .map(|t| lid((now - t) as f32, slow))
        .fold(0.0, f32::max)
}

/// Nombre de clignements entre deux instants.
#[must_use]
pub fn count_blinks(seed: u32, per_minute: f32, from: f64, to: f64) -> usize {
    blink_times(seed, per_minute, from, to).count()
}

/// Durée d'une saccade de `degrees` : 21 ms + 2,2 ms par degré (R. Carpenter, « Movements of the
/// Eyes », 1988).
#[must_use]
pub fn saccade_time(degrees: f32) -> f32 {
    0.021 + 0.0022 * degrees.abs()
}

/// Écart du regard autour de ce qu'il vise (degrés, droite et haut) : les yeux passent d'un œil à la
/// bouche de l'autre personne, suivent une ligne de texte, ou errent un peu.
#[must_use]
pub fn wander(seed: u32, activity: Activity, someone: bool, now: f64) -> [f32; 2] {
    // Une fixation dure 0,2 à 0,25 s en lisant (K. Rayner, 1998), 0,3 à 1,2 s sinon.
    let period = match (activity, someone) {
        (Activity::Reading, _) => 0.24,
        (_, true) => 0.75,
        _ => 1.3,
    };
    let start = |k: i64| {
        let jitter = if activity == Activity::Reading {
            0.2
        } else {
            0.7
        };
        (k as f64 + jitter * f64::from(dice(seed, k, 5))) * period
    };
    let mut k = (now / period).floor() as i64;
    if start(k) > now {
        k -= 1;
    }
    let spot = |k: i64| -> [f32; 2] {
        let (a, b) = (dice(seed, k, 6), dice(seed, k, 7));
        match (activity, someone) {
            (Activity::Reading, _) => {
                // Sept arrêts par ligne de 14 degrés, puis retour à la ligne.
                let step = k.rem_euclid(8);
                let line = k.div_euclid(8).rem_euclid(12);
                let x = if step == 7 { 0 } else { step };
                let row = if step == 7 { line + 1 } else { line };
                [
                    -7.0 + 2.2 * x as f32 + a * 0.6,
                    -(row as f32) * 0.6 + (b - 0.5) * 0.3,
                ]
            }
            // Œil gauche, œil droit, bouche d'une personne à un mètre et demi.
            (_, true) => match (a * 10.0) as u32 {
                0..=3 => [-1.2 + b * 0.4, 0.3],
                4..=7 => [1.2 - b * 0.4, 0.3],
                _ => [(b - 0.5) * 0.8, -2.8],
            },
            _ => [(a - 0.5) * 9.0, (b - 0.5) * 5.0],
        }
    };
    let (from, to) = (spot(k - 1), spot(k));
    let size = (to[0] - from[0]).hypot(to[1] - from[1]);
    let s = ease(((now - start(k)) as f32) / saccade_time(size));
    [
        from[0] + (to[0] - from[0]) * s,
        from[1] + (to[1] - from[1]) * s,
    ]
}

/// Partage un regard de `yaw` et `pitch` (degrés) entre la tête et les yeux : `(tête, yeux)`. En
/// dessous de 10 degrés les yeux suffisent ; au-delà la tête prend les deux tiers du reste.
#[must_use]
pub fn share(direction: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    let part = |v: f32, limit: f32, eye: f32| {
        let v = v.clamp(-limit - eye, limit + eye);
        let mut head = (v.abs() - 10.0).max(0.0) * 0.66;
        head = head.max(v.abs() - eye).min(limit);
        (head * v.signum(), v - head * v.signum())
    };
    let (hy, ey) = part(direction[0], 60.0, 32.0);
    let (hp, ep) = part(direction[1], 30.0, 24.0);
    ([hy, hp], [ey, ep])
}

/// Regard qui passe d'une cible à l'autre : les yeux y sautent, la tête suit. Tenu par le client,
/// une fois par visage affiché.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GazeKeeper {
    from: [f32; 2],
    to: [f32; 2],
    since: f64,
    head: [f32; 2],
    last: Option<f64>,
}

impl GazeKeeper {
    /// Temps que met la tête à faire les deux tiers du chemin (s).
    const HEAD: f32 = 0.18;

    /// Avance jusqu'à `now` vers `target` (degrés, droite et haut, depuis le buste). Rend la rotation
    /// de la tête et celle des yeux dans la tête.
    pub fn step(&mut self, target: [f32; 2], now: f64) -> ([f32; 2], [f32; 2]) {
        let distance = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        let dt = self.last.map_or(1e3, |l| (now - l) as f32);
        // Un trou de plus d'une seconde (visage qui n'était plus affiché) : on repart en place.
        if !(0.0..1.0).contains(&dt) {
            *self = Self {
                from: target,
                to: target,
                since: now,
                head: share(target).0,
                last: Some(now),
            };
            return share(target);
        }
        self.last = Some(now);
        let line = |s: &Self| {
            let k = ease((now - s.since) as f32 / saccade_time(distance(s.from, s.to)));
            [
                s.from[0] + (s.to[0] - s.from[0]) * k,
                s.from[1] + (s.to[1] - s.from[1]) * k,
            ]
        };
        let current = line(self);
        // Une cible qui glisse est suivie ; un saut de plus de 3 degrés est une nouvelle saccade.
        if distance(self.to, target) > 3.0 {
            (self.from, self.since) = (current, now);
        }
        self.to = target;
        let eye = line(self);
        let goal = share(target).0;
        let k = 1.0 - (-dt / Self::HEAD).exp();
        for a in 0..2 {
            self.head[a] += (goal[a] - self.head[a]) * k;
        }
        let limit = [35.0, 26.0];
        let eyes = std::array::from_fn(|a| (eye[a] - self.head[a]).clamp(-limit[a], limit[a]));
        (self.head, eyes)
    }
}
