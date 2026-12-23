//! Trajets du son dans une scène (phase 129) : par les ouvertures et par rebond.
//!
//! Derrière un mur, le trajet le plus court passe par des arêtes : bord d'une porte, coin d'un
//! couloir, haut d'un muret. On les explore de proche en proche, le plus court d'abord. Chaque
//! trajet perd ce que prévoit l'ISO 9613-2 pour un écran : d'autant plus que le détour est
//! grand devant la longueur d'onde, donc surtout dans les aigus.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use bevy_ecs::entity::Entity;
use glam::Vec3;

use crate::acoustics::{Acoustics, HearOptions, distance_attenuation};
use crate::bands::{BAND_HZ, BANDS, Bands, SPEED_IN_AIR, broadband, from_db};

/// Le son passe à cette distance des arêtes (m) : une fente plus étroite n'est pas un passage.
const EDGE_MARGIN: f32 = 0.02;
/// Coins au plus sur un trajet.
const MAX_CORNERS: usize = 6;
/// Points explorés et boîtes regardées par point : borne le coût d'une recherche. Un étage de
/// 25 pièces meublées, sans plafond, en demande jusqu'à 340.
const MAX_STEPS: usize = 600;
const MAX_BLOCKERS: usize = 10;

/// Passage du son par une ou plusieurs arêtes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Detour {
    /// Numéro stable du passage (dernière arête).
    pub key: u64,
    /// Longueur totale (m).
    pub length: f32,
    /// Coin d'où le son semble venir.
    pub last_corner: Vec3,
    /// Nombre de coins.
    pub corners: usize,
    /// Perte par bande (dB).
    pub loss_db: Bands,
}

/// Plafond au-dessus d'un passage, au plus haut (m) : au-delà, le passage est dehors.
const CEILING: f32 = 12.0;
/// Perte à chaque coin à l'intérieur (dB). Dehors, seul le bord du mur courbe le son ; dedans,
/// les parois le renvoient dans l'ombre. Valeur d'un coude droit non traité de plus de 2 m de
/// large au-dessus de 380 Hz (ASHRAE Handbook, « Noise and Vibration Control »).
const BEND_LOSS_DB: f32 = 3.0;

#[derive(Debug, Clone, Copy)]
struct Step {
    point: Vec3,
    /// Distance parcourue depuis la source.
    length: f32,
    corners: usize,
    first_corner: Vec3,
    key: u64,
}

struct Open {
    total: f32,
    step: usize,
}

impl PartialEq for Open {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        // Tas maximal : le plus court d'abord, à égalité le premier trouvé.
        other
            .total
            .total_cmp(&self.total)
            .then(other.step.cmp(&self.step))
    }
}

/// Première boîte qui barre le segment, ou `None` s'il est libre.
fn blocker(acoustics: &Acoustics, a: Vec3, b: Vec3, ignore: &[Option<Entity>; 2]) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    acoustics.tree().along(a, b, |i| {
        if let Some(span) = acoustics.obstacles()[i].block.span(a, b)
            && !acoustics.skips(i, ignore)
            && best.is_none_or(|(t, _)| span.enter < t)
        {
            best = Some((span.enter, i));
        }
        true
    });
    best.map(|(_, i)| i)
}

/// Boîte qui contient `p`.
fn holder(acoustics: &Acoustics, p: Vec3, ignore: &[Option<Entity>; 2]) -> Option<usize> {
    let mut found = None;
    acoustics.tree().around(p, 0.0, |i| {
        if acoustics.obstacles()[i].block.contains(p) && !acoustics.skips(i, ignore) {
            found = Some(i);
        }
        found.is_none()
    });
    found
}

/// Point de l'arête (milieu `middle`, demi-longueur `along`) qui donne le plus court chemin de
/// `a` à `b` : en dépliant les deux plans, c'est une ligne droite.
fn best_on_edge(middle: Vec3, along: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let half = along.length();
    if half < 1e-5 {
        return middle;
    }
    let axis = along / half;
    let (za, zb) = ((a - middle).dot(axis), (b - middle).dot(axis));
    let ra = (a - middle - axis * za).length();
    let rb = (b - middle - axis * zb).length();
    let z = za + (zb - za) * ra / (ra + rb).max(1e-6);
    middle
        + axis
            * z.clamp(
                -half + EDGE_MARGIN,
                (half - EDGE_MARGIN).max(-half + EDGE_MARGIN),
            )
}

/// Plus court passage de `source` à `ear` par les arêtes des obstacles, en `reach` mètres au
/// plus. `None` : pièce fermée, ou passage trop long.
pub(crate) fn find_detour(
    acoustics: &Acoustics,
    source: Vec3,
    ear: Vec3,
    reach: f32,
    ignore: &[Option<Entity>; 2],
) -> Option<Detour> {
    count_detour(acoustics, source, ear, reach, ignore, &mut 0)
}

/// Comme [`find_detour`], en ajoutant à `steps_taken` les points explorés (le coût).
pub(crate) fn count_detour(
    acoustics: &Acoustics,
    source: Vec3,
    ear: Vec3,
    reach: f32,
    ignore: &[Option<Entity>; 2],
    steps_taken: &mut usize,
) -> Option<Detour> {
    let mut steps = vec![Step {
        point: source,
        length: 0.0,
        corners: 0,
        first_corner: source,
        key: u64::MAX,
    }];
    let mut heap = BinaryHeap::from([Open {
        total: source.distance(ear),
        step: 0,
    }]);
    let mut best: HashMap<u64, f32> = HashMap::new();
    let mut boxes: Vec<usize> = Vec::with_capacity(MAX_BLOCKERS);
    for _ in 0..MAX_STEPS {
        *steps_taken += 1;
        let Open { step: at, .. } = heap.pop()?;
        let step = steps[at];
        if at != 0 && best.get(&step.key).is_some_and(|l| *l < step.length) {
            continue;
        }
        let Some(first) = blocker(acoustics, step.point, ear, ignore) else {
            if at == 0 {
                return None;
            }
            let length = step.length + step.point.distance(ear);
            let mut loss_db = screen_loss(
                length - source.distance(ear),
                step.length - source.distance(step.first_corner),
                step.corners,
            );
            if [step.first_corner, step.point]
                .iter()
                .all(|p| blocker(acoustics, *p, *p + Vec3::Y * CEILING, ignore).is_some())
            {
                #[allow(clippy::cast_precision_loss)]
                let bends = BEND_LOSS_DB * step.corners as f32;
                loss_db = loss_db.map(|l| l.min(bends));
            }
            return Some(Detour {
                key: step.key,
                length,
                last_corner: step.point,
                corners: step.corners,
                loss_db,
            });
        };
        if step.corners >= MAX_CORNERS {
            continue;
        }
        boxes.clear();
        boxes.push(first);
        let mut looked = 0;
        while let Some(b) = boxes.get(looked).copied() {
            looked += 1;
            for edge in acoustics.obstacles()[b].block.edges() {
                let key = (b as u64) << 4 | u64::from(edge.index);
                let middle = edge.middle + edge.outward * EDGE_MARGIN;
                let point = best_on_edge(middle, edge.along, step.point, ear);
                let leg = step.point.distance(point);
                if leg < 1e-3 {
                    continue;
                }
                let length = step.length + leg;
                let total = length + point.distance(ear);
                if total > reach || best.get(&key).is_some_and(|l| *l <= length) {
                    continue;
                }
                // Arête prise dans un autre mur, ou cachée : ce mur aussi est à contourner.
                let hidden = holder(acoustics, point, ignore)
                    .or_else(|| blocker(acoustics, step.point, point, ignore));
                if let Some(other) = hidden {
                    if boxes.len() < MAX_BLOCKERS && !boxes.contains(&other) {
                        boxes.push(other);
                    }
                    continue;
                }
                best.insert(key, length);
                steps.push(Step {
                    point,
                    length,
                    corners: step.corners + 1,
                    first_corner: if step.corners == 0 {
                        point
                    } else {
                        step.first_corner
                    },
                    key,
                });
                heap.push(Open {
                    total,
                    step: steps.len() - 1,
                });
            }
        }
    }
    None
}

/// Affaiblissement d'un écran, ISO 9613-2 (équation 14) : `10 log₁₀(3 + 20 C₃ z / λ)`, plafonné
/// à 20 dB pour un seul bord et 25 dB pour plusieurs. `extra` = détour `z` (m), `thick` =
/// distance entre le premier et le dernier bord (m).
fn screen_loss(extra: f32, thick: f32, corners: usize) -> Bands {
    let extra = extra.max(0.0);
    BAND_HZ.map(|hz| {
        let wave = SPEED_IN_AIR / hz;
        let (double, cap) = if corners > 1 && thick > 1e-3 {
            let k = (5.0 * wave / thick).powi(2);
            ((1.0 + k) / (1.0 / 3.0 + k), 25.0)
        } else {
            (1.0, 20.0)
        };
        (10.0 * (3.0 + 20.0 * double * extra / wave).log10()).min(cap)
    })
}

/// Un écho sur une paroi.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Echo {
    pub key: u64,
    /// Point de rebond.
    pub point: Vec3,
    pub length: f32,
    pub loss_db: Bands,
}

/// Parois assez proches pour un écho distinct (m).
const ECHO_RADIUS: f32 = 15.0;

/// Premiers échos (source image) les plus forts, dans un ordre stable.
pub(crate) fn reflections(
    acoustics: &Acoustics,
    source: Vec3,
    ear: Vec3,
    reach: f32,
    options: &HearOptions,
) -> Vec<Echo> {
    let mut near = Vec::new();
    acoustics.tree().around(ear, ECHO_RADIUS, |i| {
        if !acoustics.skips(i, &options.ignore) {
            near.push(i);
        }
        near.len() < 64
    });
    let mut echoes: Vec<(f32, Echo)> = Vec::new();
    for i in near {
        let o = &acoustics.obstacles()[i];
        for face in o.block.faces() {
            let (hs, he) = (
                (source - face.center).dot(face.normal),
                (ear - face.center).dot(face.normal),
            );
            if hs <= 0.05 || he <= 0.05 {
                continue;
            }
            let point = source - face.normal * hs
                + (ear - face.normal * he - (source - face.normal * hs)) * (hs / (hs + he));
            let on_face = face
                .sides
                .iter()
                .all(|(axis, half)| (point - face.center).dot(*axis).abs() <= *half);
            if !on_face {
                continue;
            }
            let length = source.distance(point) + point.distance(ear);
            if length >= reach {
                continue;
            }
            let lifted = point + face.normal * 1e-3;
            if blocker(acoustics, source, lifted, &options.ignore).is_some()
                || blocker(acoustics, lifted, ear, &options.ignore).is_some()
            {
                continue;
            }
            let loss_db: Bands =
                std::array::from_fn(|b| -10.0 * (1.0 - o.surface.absorption[b]).max(1e-4).log10());
            let strength = broadband(&loss_db.map(|db| from_db(-db)))
                * distance_attenuation(length, 1.0, reach);
            echoes.push((
                strength,
                Echo {
                    key: 1 << 62 | (i as u64) << 4 | u64::from(face.index),
                    point,
                    length,
                    loss_db,
                },
            ));
        }
    }
    echoes.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.key.cmp(&b.1.key)));
    echoes.truncate(options.reflections);
    echoes.into_iter().map(|(_, e)| e).collect()
}

const _: () = assert!(BANDS == 8);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acoustics::Obstacle;
    use crate::geometry::Block;
    use crate::surface::Surface;
    use glam::Quat;

    fn wall(center: [f32; 3], size: [f32; 3]) -> Obstacle {
        Obstacle::new(
            Block::new(center.into(), size.into(), Quat::IDENTITY),
            Surface::named("concrete", 0.2).unwrap(),
        )
    }

    fn scene(walls: Vec<Obstacle>) -> Acoustics {
        Acoustics::new(Vec::new(), walls, Vec::new())
    }

    #[test]
    fn sound_goes_over_a_low_wall() {
        let a = scene(vec![wall([0.0, 1.0, 0.0], [100.0, 2.0, 0.2])]);
        let (s, e) = (Vec3::new(0.0, 1.0, -5.0), Vec3::new(0.0, 1.0, 5.0));
        let d = find_detour(&a, s, e, 100.0, &[None; 2]).unwrap();
        // Deux bords, 1 m plus haut : 4,9 + 0,2 + 4,9 m en ligne brisée.
        let want = 2.0 * 4.9_f32.hypot(1.0) + 0.2;
        assert!((d.length - want).abs() < 0.05, "{d:?} / {want}");
        assert!(d.last_corner.y > 2.0 && d.last_corner.y < 2.05);
        assert!(d.loss_db[7] > d.loss_db[0] + 10.0, "{:?}", d.loss_db);
        // Écran mince de même hauteur : formule de Maekawa à la main, 1 kHz.
        let z = want - 10.0;
        let hand = 10.0 * (3.0 + 20.0 * z / 0.343_f32).log10();
        assert!(
            (d.loss_db[4] - hand).abs() < 1.5,
            "{} / {hand}",
            d.loss_db[4]
        );
    }

    #[test]
    fn sound_finds_the_door_then_the_next_one() {
        // Deux cloisons pleine hauteur, une porte dans chacune, à l'opposé l'une de l'autre,
        // entre un sol et un plafond.
        let walls = vec![
            wall([0.0, -0.1, 0.0], [20.0, 0.2, 20.0]),
            wall([0.0, 3.1, 0.0], [20.0, 0.2, 20.0]),
            wall([-10.0, 1.5, 0.0], [0.2, 3.0, 20.0]),
            wall([10.0, 1.5, 0.0], [0.2, 3.0, 20.0]),
            wall([0.0, 1.5, -10.0], [20.0, 3.0, 0.2]),
            wall([0.0, 1.5, 10.0], [20.0, 3.0, 0.2]),
            wall([1.0, 1.5, -2.0], [18.0, 3.0, 0.2]),
            wall([-1.0, 1.5, 2.0], [18.0, 3.0, 0.2]),
        ];
        let a = scene(walls.clone());
        let (s, e) = (Vec3::new(5.0, 1.5, -6.0), Vec3::new(-5.0, 1.5, 6.0));
        let d = find_detour(&a, s, e, 100.0, &[None; 2]).unwrap();
        assert!((3..=6).contains(&d.corners), "{d:?}");
        assert!(d.length > 43.0 && d.length < 45.0, "{d:?}");
        assert!(d.last_corner.x > 7.9, "vient de la seconde porte : {d:?}");
        assert!(find_detour(&a, s, e, 20.0, &[None; 2]).is_none());
        // Seconde porte bouchée : plus aucun passage.
        let mut closed = walls;
        closed.push(wall([9.0, 1.5, 2.0], [2.2, 3.0, 0.2]));
        assert!(find_detour(&scene(closed), s, e, 100.0, &[None; 2]).is_none());
    }

    /// Étage de `n` × `n` pièces de 6 m, une porte de 1,2 m dans chaque cloison, avec des meubles.
    fn storey(n: u8, ceiling: bool) -> Vec<Obstacle> {
        let size = f32::from(n) * 6.0;
        let mid = size / 2.0;
        let mut walls = vec![wall([mid, -0.1, mid], [size, 0.2, size])];
        if ceiling {
            walls.push(wall([mid, 3.1, mid], [size, 0.2, size]));
        }
        for line in 0..=n {
            let at = f32::from(line) * 6.0;
            for room in 0..n {
                let from = f32::from(room) * 6.0;
                if line == 0 || line == n {
                    walls.push(wall([at, 1.5, from + 3.0], [0.2, 3.0, 6.0]));
                    walls.push(wall([from + 3.0, 1.5, at], [6.0, 3.0, 0.2]));
                    continue;
                }
                // Porte tantôt d'un côté, tantôt de l'autre.
                let door = if (line + room) % 2 == 0 { 1.2 } else { 4.8 };
                for (low, high) in [(0.0, door - 0.6), (door + 0.6, 6.0)] {
                    let (center, length) = (from + (low + high) / 2.0, high - low);
                    walls.push(wall([at, 1.5, center], [0.2, 3.0, length]));
                    walls.push(wall([center, 1.5, at], [length, 3.0, 0.2]));
                }
            }
        }
        for x in 0..n {
            for z in 0..n {
                let at = [f32::from(x) * 6.0 + 4.5, 0.5, f32::from(z) * 6.0 + 2.0];
                walls.push(wall(at, [1.0, 1.0, 1.0]));
            }
        }
        walls
    }

    #[test]
    fn no_room_of_a_big_building_is_silent() {
        for ceiling in [true, false] {
            let a = scene(storey(5, ceiling));
            let room = |i: u8| {
                Vec3::new(
                    f32::from(i % 5) * 6.0 + 2.5,
                    1.5,
                    f32::from(i / 5) * 6.0 + 3.5,
                )
            };
            for (i, j) in (0..25).flat_map(|i| (0..25).map(move |j| (i, j))) {
                let (s, e) = (room(i), room(j));
                // Avec un plafond, les pièces voisines ; sans, le son passe par-dessus tout.
                let near = if ceiling { 6.5 } else { 30.0 };
                if i == j || s.distance(e) > near || blocker(&a, s, e, &[None; 2]).is_none() {
                    continue;
                }
                let way = find_detour(&a, s, e, 40.0, &[None; 2]);
                assert!(way.is_some(), "plafond {ceiling}, de {s} à {e}");
            }
        }
    }

    #[test]
    fn a_floor_reflects_like_a_mirror() {
        let a = scene(vec![wall([0.0, -0.1, 0.0], [20.0, 0.2, 20.0])]);
        let options = HearOptions {
            reflections: 6,
            ..HearOptions::default()
        };
        let (s, e) = (Vec3::new(-2.0, 1.5, 0.0), Vec3::new(2.0, 1.5, 0.0));
        let echoes = reflections(&a, s, e, 50.0, &options);
        assert_eq!(echoes.len(), 1);
        assert!((echoes[0].length - 5.0).abs() < 1e-3, "{:?}", echoes[0]);
        assert!(echoes[0].point.length() < 1e-3);
    }
}
