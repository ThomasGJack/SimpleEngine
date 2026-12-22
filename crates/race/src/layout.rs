//! Tracés de départ : une boucle ou une route qui varie avec la graine, toujours praticable.

use glam::{Vec2, Vec3};
use se_gen::Rng;

use crate::RaceError;
use crate::ground::natural_height;
use crate::scene::course_nodes;
use crate::settings::{Landscape, RaceGame};
use crate::track::{Node, Track};

/// Demande de tracé.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackRequest {
    /// Longueur visée (m).
    pub length: f32,
    /// Virages : 0 (larges courbes) à 1 (sinueux).
    pub twisty: f32,
    /// Relief : 0 (plat) à 1 (montées marquées).
    pub relief: f32,
    /// Graine.
    pub seed: u64,
}

impl Default for TrackRequest {
    fn default() -> Self {
        Self {
            length: 1300.0,
            twisty: 0.5,
            relief: 0.5,
            seed: 1,
        }
    }
}

impl TrackRequest {
    /// Vérifie les limites.
    ///
    /// # Errors
    /// Message avec les limites.
    pub fn validate(&self) -> Result<(), RaceError> {
        let check = |name: &str, v: f32, lo: f32, hi: f32| {
            if v.is_finite() && (lo..=hi).contains(&v) {
                Ok(())
            } else {
                Err(RaceError::Track(format!(
                    "{name} = {v} hors limites ({lo} à {hi})"
                )))
            }
        };
        check("longueur", self.length, 300.0, 6000.0)?;
        check("virages", self.twisty, 0.0, 1.0)?;
        check("relief", self.relief, 0.0, 1.0)
    }
}

/// Points d'un tracé praticable de la longueur demandée.
///
/// # Errors
/// Demande hors limites, ou aucun tracé trouvé (jamais vu dans les limites).
pub fn generate_nodes(request: &TrackRequest, game: &RaceGame) -> Result<Vec<Node>, RaceError> {
    request.validate()?;
    let mut last = RaceError::Track("aucun essai".to_owned());
    for attempt in 0..60u32 {
        // Chaque essai raté calme un peu les virages : on finit toujours par trouver.
        let calm = 1.0 - attempt as f32 / 60.0;
        let mut rng = Rng::new(request.seed ^ (u64::from(attempt) << 32));
        let plan = if game.closed {
            loop_plan(&mut rng, request.twisty * calm, request.length)
        } else {
            road_plan(&mut rng, request.twisty * calm, request.length)
        };
        let nodes = lift(&plan, request, game, calm);
        match Track::build(&nodes, game.closed, game.banking.to_radians()) {
            Ok(track) => {
                let ratio = request.length / track.length;
                if (0.9..1.1).contains(&ratio) {
                    return Ok(nodes);
                }
                // Mise à l'échelle vers la longueur voulue, puis dernière vérification.
                let scaled: Vec<Vec2> = plan.iter().map(|p| *p * ratio).collect();
                let nodes = lift(&scaled, request, game, calm);
                match Track::build(&nodes, game.closed, game.banking.to_radians()) {
                    Ok(_) => return Ok(nodes),
                    Err(e) => last = e,
                }
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Boucle : un rayon qui varie autour d'un centre, étirée et tournée.
fn loop_plan(rng: &mut Rng, twisty: f32, length: f32) -> Vec<Vec2> {
    use std::f32::consts::TAU;
    let count = 9 + (twisty * 6.0) as usize + (length / 900.0) as usize;
    let radius = length / TAU / (1.0 + 0.35 * twisty);
    let stretch = rng.range(1.15, 1.6);
    let turn = rng.range(0.0, TAU);
    // Une ligne droite : quelques points voisins alignés, pour la grille et la vitesse.
    let mut points: Vec<Vec2> = (0..count)
        .map(|i| {
            let jitter = rng.range(-0.25, 0.25) * twisty;
            let angle = (i as f32 + jitter) / count as f32 * TAU;
            let r = radius * (1.0 + twisty * rng.range(-0.5, 0.32));
            Vec2::new(angle.cos() * r * stretch, angle.sin() * r / stretch.sqrt())
        })
        .collect();
    if count > 6 {
        let (a, b) = (points[count - 1], points[2]);
        points[0] = a.lerp(b, 1.0 / 3.0);
        points[1] = a.lerp(b, 2.0 / 3.0);
        // Le départ (point 0) laisse la ligne droite derrière et devant lui.
    }
    if rng.unit() < 0.5 {
        points.reverse();
        points.rotate_right(1);
    }
    let rotate = Vec2::from_angle(turn);
    points.iter().map(|p| rotate.rotate(*p)).collect()
}

/// Route ouverte : avance vers le nord en ondulant.
fn road_plan(rng: &mut Rng, twisty: f32, length: f32) -> Vec<Vec2> {
    let count = (length / 130.0).clamp(4.0, 40.0) as usize;
    let step = length / (count - 1) as f32 / (1.0 + 0.25 * twisty);
    let mut heading: f32 = 0.0;
    let mut at = Vec2::ZERO;
    let mut points = vec![at];
    for i in 1..count {
        // Départ et arrivée en ligne droite.
        if i > 1 && i + 1 < count {
            heading = heading * 0.45 + rng.range(-1.1, 1.1) * twisty;
        }
        at += Vec2::new(heading.sin(), -heading.cos()) * step;
        points.push(at);
    }
    points
}

/// Pose les points sur le relief.
fn lift(plan: &[Vec2], request: &TrackRequest, game: &RaceGame, calm: f32) -> Vec<Node> {
    let low = if game.landscape == Landscape::Island {
        3.0
    } else {
        1.0
    };
    let mut heights: Vec<f32> = plan
        .iter()
        .map(|p| {
            let natural = natural_height(game.landscape, game.seed, *p, 0.0);
            low + (natural - low).max(0.0) * request.relief * 1.4 * calm
        })
        .collect();
    // Adoucit : une montée se voit venir.
    for _ in 0..2 {
        let old = heights.clone();
        let n = old.len();
        for i in 0..n {
            let (a, b) = if game.closed {
                (old[(i + n - 1) % n], old[(i + 1) % n])
            } else {
                (old[i.saturating_sub(1)], old[(i + 1).min(n - 1)])
            };
            heights[i] = old[i] * 0.5 + (a + b) * 0.25;
        }
    }
    let nodes: Vec<Node> = plan
        .iter()
        .zip(heights)
        .map(|(p, y)| Node {
            position: Vec3::new(p.x, y, p.y).as_dvec3(),
            width: game.width,
            bank: None,
        })
        .collect();
    course_nodes(game, &nodes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_seed_gives_a_drivable_track_of_the_asked_length() {
        for landscape in Landscape::ALL {
            for closed in [true, false] {
                for seed in 0..12 {
                    let game = RaceGame {
                        landscape: *landscape,
                        closed,
                        seed,
                        ..RaceGame::default()
                    };
                    let request = TrackRequest {
                        length: 900.0 + 300.0 * seed as f32,
                        twisty: seed as f32 / 11.0,
                        relief: 1.0 - seed as f32 / 11.0,
                        seed,
                    };
                    let nodes = generate_nodes(&request, &game)
                        .unwrap_or_else(|e| panic!("{landscape:?} {closed} {seed} : {e}"));
                    let track = Track::build(&nodes, closed, 0.14).unwrap();
                    let ratio = track.length / request.length;
                    assert!((0.8..1.25).contains(&ratio), "{seed} : {ratio}");
                }
            }
        }
    }

    #[test]
    fn same_seed_same_track() {
        let game = RaceGame::default();
        let r = TrackRequest::default();
        assert_eq!(
            generate_nodes(&r, &game).unwrap(),
            generate_nodes(&r, &game).unwrap()
        );
    }
}
