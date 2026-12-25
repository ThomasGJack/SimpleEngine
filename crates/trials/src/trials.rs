//! Relevé et comparaison de chaque essai.

use glam::DVec3;
use se_ecs::Transform3d;
use se_physics::{Physics3dConfig, RigidBody3d};

use crate::csv::{Csv, FRAMES, at};
use crate::report::{Gap, TrialLine, TrialReport};
use crate::scenes::{self, Tracked};
use crate::{Trial, plane};

/// Trajectoire d'un objet : une position et une vitesse par tick, départ compris.
struct Path {
    name: &'static str,
    places: Vec<DVec3>,
    speeds: Vec<DVec3>,
}

impl Path {
    /// Hauteur du bas de l'objet, `half` sous son centre, au fil des ticks.
    fn heights(&self, half: f32) -> Vec<f64> {
        self.places.iter().map(|p| p.y - f64::from(half)).collect()
    }
}

/// Premier instant (s) où `values` descend jusqu'à `level`, placé entre deux relevés : l'objet
/// garde la vitesse de l'intervalle précédent, car celui de l'impact est coupé par le sol.
fn reaches(values: &[f64], rate: f64, level: f64) -> f64 {
    let Some(i) = values.iter().skip(1).position(|v| *v <= level + 2e-3) else {
        return f64::NAN;
    };
    let last = values[i];
    let before = i.checked_sub(1).map_or(last, |j| values[j]);
    // Une chute gagne encore g·dt pendant cet intervalle.
    let step = (before - last) + 9.81 / (rate * rate);
    let part = if step > 0.0 {
        ((last - level) / step).clamp(0.0, 1.0)
    } else {
        1.0
    };
    (i as f64 + part) / rate
}

/// Premier instant (s) où `values` monte jusqu'à `level`, en ligne droite entre deux relevés.
/// Une butée juste derrière `level` coupe le dernier intervalle : l'élan des précédents le
/// prolonge alors.
fn passes(values: &[f64], rate: f64, level: f64) -> f64 {
    let Some(i) = values
        .windows(2)
        .position(|w| w[0] < level && w[1] >= level)
    else {
        return f64::NAN;
    };
    let before = |n: usize| i.checked_sub(n).map_or(values[i], |j| values[j]);
    let (last, gone) = (values[i] - before(1), before(1) - before(2));
    let step = (values[i + 1] - values[i]).max(2.0 * last - gone);
    (i as f64 + (level - values[i]) / step) / rate
}

/// Premier sommet (m) atteint après le relevé `from`, sous une gravité `g`. Il tombe entre deux
/// relevés : l'élan restant du dernier relevé montant dit où (`v² / 2g`).
fn top(path: &Path, half: f32, from: usize, g: f64) -> f64 {
    let heights = path.heights(half);
    let rising = path.speeds.windows(2).enumerate().skip(from);
    rising
        .filter(|(_, v)| v[0].y > 0.0 && v[1].y <= 0.0)
        .map(|(i, v)| heights[i] + v[0].y * v[0].y / (2.0 * g))
        .next()
        .unwrap_or(f64::NAN)
}

/// Sommet (m) qui suit le premier contact avec le sol.
fn rebound(path: &Path, half: f32) -> f64 {
    let hit = path
        .speeds
        .windows(2)
        .position(|v| v[0].y < 0.0 && v[1].y > 0.0);
    hit.map_or(f64::NAN, |i| top(path, half, i + 1, 9.81))
}

/// Rejoue un essai et le compare.
pub(crate) fn replay(
    trial: &Trial,
    rate: u32,
    config: &Physics3dConfig,
) -> Result<TrialReport, String> {
    let mut engine = crate::engine(rate, config)?;
    let tracked = scenes::spawn(&mut engine.world, trial.id)?;
    let mut paths: Vec<Path> = tracked
        .iter()
        .map(|t| Path {
            name: t.name,
            places: Vec::new(),
            speeds: Vec::new(),
        })
        .collect();
    let mut record = |engine: &se_core::Engine| {
        for (Tracked { entity, .. }, path) in tracked.iter().zip(&mut paths) {
            let place = engine.world.get::<Transform3d>(*entity);
            path.places.push(place.map_or(DVec3::NAN, |p| p.position()));
            let body = engine.world.get::<RigidBody3d>(*entity);
            path.speeds
                .push(body.map_or(DVec3::NAN, |b| b.velocity.as_dvec3()));
        }
    };
    record(&engine);
    for _ in 0..trial.seconds * rate {
        engine.tick();
        record(&engine);
    }
    let faults = engine.take_new_faults();
    if !faults.is_empty() {
        return Err(format!(
            "essai {} : système en panne : {faults:?}",
            trial.id
        ));
    }
    let run = Run {
        paths,
        rate,
        csv: Csv::of(trial.id),
    };
    let lines = match trial.id {
        "01" => run.fall(),
        "02" => run.bounce(),
        "03" => run.jump(),
        "04" => run.push(),
        "05" => run.slope(),
        "06" => run.throw(),
        "07" => run.wall(),
        "08" => run.float(),
        "09" => run.take_off(),
        _ => run.stall(),
    };
    Ok(TrialReport {
        trial: trial.id,
        title: trial.title,
        rate,
        ok: lines.iter().all(|l| l.ok),
        lines,
    })
}

/// Essai joué, prêt à comparer.
struct Run {
    paths: Vec<Path>,
    rate: u32,
    csv: Csv,
}

const HEIGHT: (&str, &str) = ("hauteur", "m");

impl Run {
    fn hertz(&self) -> f64 {
        f64::from(self.rate)
    }

    fn gap(
        &self,
        what: (&'static str, &'static str),
        measured: &[f64],
        series: &[f64],
        until: f64,
    ) -> (Gap, Vec<[f64; 3]>) {
        Gap::of(what, self.rate, measured, |t| at(series, t), until)
    }

    fn fall(&self) -> Vec<TrialLine> {
        let halves = [0.108, 0.2, 0.002];
        self.paths
            .iter()
            .enumerate()
            .map(|(i, path)| {
                let (place, object) = path.name.split_once(',').unwrap_or_default();
                let which = [("milieu", place), ("objet", object)];
                let wanted = self.csv.series(&which, "y_bas_m");
                let heights = path.heights(halves[i % 3]);
                let expected = if i < 3 {
                    (2.0 * f64::from(scenes::FALL) / 9.81).sqrt()
                } else {
                    reaches(&wanted, FRAMES, 0.0)
                };
                let time = reaches(&heights, self.hertz(), 0.0);
                let tolerance = if i < 3 { 1.0 } else { 2.0 };
                let name = format!("{object} ({})", if i < 3 { "vide" } else { "air" });
                let line = TrialLine::images(&name, "durée de chute", (time, expected), tolerance)
                    .with_gap(self.gap(HEIGHT, &heights, &wanted, expected));
                // Le balancement de la feuille est imposé dans la référence.
                if i == 5 { line.indicative() } else { line }
            })
            .collect()
    }

    fn bounce(&self) -> Vec<TrialLine> {
        self.paths
            .iter()
            .zip(scenes::BALLS)
            .map(|(path, (name, e, radius))| {
                let heights = path.heights(radius);
                let wanted = self.csv.series(&[("objet", name)], "y_bas_m");
                let expected = f64::from(e * e * scenes::DROP);
                TrialLine::relative(
                    name,
                    ("premier rebond", "m"),
                    (rebound(path, radius), expected),
                    2.0,
                )
                .with_gap(self.gap(HEIGHT, &heights, &wanted, 2.0))
            })
            .collect()
    }

    fn jump(&self) -> Vec<TrialLine> {
        self.paths
            .iter()
            .zip(scenes::WORLDS)
            .map(|(path, (name, gravity))| {
                let heights = path.heights(scenes::JUMPER);
                let wanted = self.csv.series(&[("monde", name)], "y_pieds_m");
                let expected = 9.0 / (2.0 * f64::from(gravity));
                TrialLine::relative(
                    name,
                    ("hauteur du saut", "m"),
                    (top(path, scenes::JUMPER, 0, f64::from(gravity)), expected),
                    2.0,
                )
                .with_gap(self.gap(
                    HEIGHT,
                    &heights,
                    &wanted,
                    6.0 / f64::from(gravity),
                ))
            })
            .collect()
    }

    fn push(&self) -> Vec<TrialLine> {
        self.paths
            .iter()
            .zip(scenes::CRATES)
            .map(|(path, (name, _))| {
                let travel: Vec<f64> = path
                    .places
                    .iter()
                    .map(|p| p.x - f64::from(scenes::CRATE_X))
                    .collect();
                let wanted = self.csv.series(&[("objet", name)], "x_m");
                let expected = wanted.last().copied().unwrap_or(f64::NAN);
                let measured = travel.last().copied().unwrap_or(f64::NAN);
                let what = ("distance", "m");
                let line = if expected > 0.0 {
                    TrialLine::relative(name, what, (measured, expected), 3.0)
                } else {
                    TrialLine::absolute(name, what, (measured, expected), 0.001).behaviour()
                };
                line.with_gap(self.gap(what, &travel, &wanted, f64::MAX))
            })
            .collect()
    }

    fn slope(&self) -> Vec<TrialLine> {
        let down = scenes::downhill().as_dvec3();
        self.paths
            .iter()
            .zip(scenes::ROLLERS)
            .map(|(path, name)| {
                let start = path.places[0];
                let travel: Vec<f64> = path.places.iter().map(|p| (*p - start).dot(down)).collect();
                let wanted = self.csv.series(&[("objet", name)], "distance_pente_m");
                let run = f64::from(scenes::RUN);
                // Formule : d = g·sin(10°)·t² / (2·(1 + k)), avec k = I / (m·r²).
                let k = match name {
                    "Boule pleine" => 0.4,
                    "Cylindre plein" => 0.5,
                    "Anneau creux" => 1.0,
                    _ => 0.0,
                };
                let pull = 9.81 * 10f64.to_radians().sin() / (1.0 + k);
                let expected = (2.0 * run / pull).sqrt();
                let time = passes(&travel, self.hertz(), run);
                TrialLine::images(name, "durée de descente", (time, expected), 2.0)
                    .with_gap(self.gap(("distance", "m"), &travel, &wanted, expected))
            })
            .collect()
    }

    fn throw(&self) -> Vec<TrialLine> {
        self.paths
            .iter()
            .map(|path| {
                let which = [("objet", path.name)];
                let (xs, ys) = (
                    self.csv.series(&which, "x_m"),
                    self.csv.series(&which, "y_m"),
                );
                let travel: Vec<f64> = path
                    .places
                    .iter()
                    .map(|p| p.x - f64::from(scenes::SHOT_X))
                    .collect();
                let heights = path.heights(0.0);
                let landing = reaches(&heights, self.hertz(), 0.0);
                let measured = landing_place(&travel, landing, self.hertz());
                let expected = xs.last().copied().unwrap_or(f64::NAN);
                let end = landing.min(reaches(&ys, FRAMES, 0.0));
                // Écart entre les deux trajectoires, en distance.
                let apart: Vec<f64> = travel
                    .iter()
                    .zip(&heights)
                    .enumerate()
                    .map(|(i, (x, y))| {
                        let t = i as f64 / self.hertz();
                        (x - at(&xs, t)).hypot(y - at(&ys, t))
                    })
                    .collect();
                let gap = Gap::of(
                    ("distance entre les trajectoires", "m"),
                    self.rate,
                    &apart,
                    |_| 0.0,
                    end,
                );
                TrialLine::relative(path.name, ("portée", "m"), (measured, expected), 2.0)
                    .with_gap(gap)
            })
            .collect()
    }

    fn wall(&self) -> Vec<TrialLine> {
        let moved = |brick: &str| {
            let bricks = self.paths.iter().filter(|p| p.name == brick);
            let far = |p: &&Path| match (p.places.first(), p.places.last()) {
                (Some(a), Some(b)) => a.distance(*b) > 0.25,
                _ => false,
            };
            bricks.filter(far).count() as f64
        };
        let what = ("caisses déplacées de plus de 25 cm, sur 15", "");
        let [light, heavy] = scenes::WALLS.map(|w| w.0);
        // La balle ne démolit rien ; le boulet emporte presque tout (14 dans la référence).
        let holds = (moved(scenes::BRICKS[0]), 0.0);
        let falls = (moved(scenes::BRICKS[1]), 14.0);
        // Avant de toucher le mur, le vol du projectile se compare image par image.
        let flight = |line: TrialLine, name: &str| {
            let which = [("essai", name), ("corps", "projectile")];
            let wanted = self.csv.series(&which, "y_centre_m");
            match self.paths.iter().find(|p| p.name == name) {
                Some(ball) => line.with_gap(self.gap(HEIGHT, &ball.heights(0.0), &wanted, 0.3)),
                None => line,
            }
        };
        let holds = TrialLine::absolute(light, what, holds, 0.0).behaviour();
        let falls = TrialLine::absolute(heavy, what, falls, 4.0).behaviour();
        vec![flight(holds, light), flight(falls, heavy)]
    }

    fn float(&self) -> Vec<TrialLine> {
        self.paths
            .iter()
            .zip(scenes::FLOATS)
            .map(|(path, (name, density))| {
                let heights = path.heights(0.0);
                let wanted = self.csv.series(&[("objet", name)], "y_centre_m_surface0");
                // Une fois calme : moyenne de la dernière seconde.
                let last = &heights[heights.len().saturating_sub(self.rate as usize)..];
                let rest = last.iter().sum::<f64>() / last.len() as f64;
                let share = 100.0 * submerged(rest, f64::from(scenes::FLOAT_RADIUS));
                let expected = f64::from((density / 10.0).min(100.0));
                let what = ("part immergée au repos", "%");
                let mut line = TrialLine::absolute(name, what, (share, expected), 2.0)
                    .with_gap(self.gap(HEIGHT, &heights, &wanted, 11.0));
                line.error_unit = "points";
                line
            })
            .collect()
    }

    fn take_off(&self) -> Vec<TrialLine> {
        let path = &self.paths[0];
        let heights = path.heights(scenes::PLANE_RADIUS);
        let wanted = self.csv.series(&[], "altitude_m");
        let (vx, vy) = (
            self.csv.series(&[], "vx_m_s"),
            self.csv.series(&[], "vy_m_s"),
        );
        // Décollage : premier instant à 1 mm du sol en montant.
        let leaves = |values: &[f64], rate| passes(values, rate, 1e-3);
        let start = leaves(&wanted, FRAMES);
        let expected = at(&vx, start).hypot(at(&vy, start));
        let time = leaves(&heights, self.hertz());
        let speeds: Vec<f64> = path.speeds.iter().map(|v| v.length()).collect();
        let index = (time * self.hertz()).floor();
        let measured = if index.is_finite() {
            speeds.get(index as usize).copied().unwrap_or(f64::NAN)
        } else {
            f64::NAN
        };
        let what = ("vitesse au décollage", "m/s");
        let line = TrialLine::absolute("Avion", what, (measured, expected), 1.0);
        vec![line.with_gap(self.gap(("altitude", "m"), &heights, &wanted, f64::MAX))]
    }

    fn stall(&self) -> Vec<TrialLine> {
        let path = &self.paths[0];
        let heights = path.heights(0.0);
        let wanted = self.csv.series(&[], "altitude_m");
        let lifts: Vec<(f64, f64)> = path
            .speeds
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let t = i as f32 / self.rate as f32;
                let pitch = scenes::pitch("10", t).to_radians();
                let angle = plane::incidence(v.as_vec3(), pitch);
                (f64::from(angle), f64::from(plane::lift(angle)))
            })
            .collect();
        let most = |past: f64| {
            let kept = lifts.iter().filter(|(angle, _)| *angle > past);
            kept.map(|(_, lift)| *lift).fold(f64::MIN, f64::max)
        };
        let lost = |heights: &[f64]| {
            let low = heights.iter().copied().fold(f64::MAX, f64::min);
            f64::from(scenes::HIGH) - low
        };
        let peak = ("Cz maximal de l'aile", "");
        let past = ("Cz au-delà de 24° d'incidence", "");
        let drop = ("altitude perdue", "m");
        vec![
            TrialLine::absolute("Avion", peak, (most(f64::MIN), 1.554), 0.02).behaviour(),
            TrialLine::absolute("Avion", past, (most(24.0), 0.75), 0.02).behaviour(),
            TrialLine::absolute("Avion", drop, (lost(&heights), lost(&wanted)), 2.0)
                .behaviour()
                .with_gap(self.gap(("altitude", "m"), &heights, &wanted, f64::MAX)),
        ]
    }
}

/// Distance parcourue à l'instant `t`, prolongée depuis le dernier relevé d'avant l'impact.
fn landing_place(travel: &[f64], t: f64, rate: f64) -> f64 {
    if !t.is_finite() {
        return f64::NAN;
    }
    let place = t * rate;
    let i = (place.floor() as usize).clamp(1, travel.len() - 1);
    travel[i] + (travel[i] - travel[i - 1]) * (place - i as f64)
}

/// Part immergée d'une sphère dont le centre est à `y` de la surface.
fn submerged(y: f64, radius: f64) -> f64 {
    let depth = (radius - y).clamp(0.0, 2.0 * radius) / radius;
    depth * depth * (3.0 - depth) / 4.0
}
