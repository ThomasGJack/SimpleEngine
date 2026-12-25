//! Ce qui se déduit de l'état, dans chaque programme : la courbe des voies, leur dessin
//! (rails, traverses, ballast) et les parties mobiles des véhicules.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use glam::{Quat, Vec3};
use se_ecs::prelude::*;
use se_ecs::{Model3d, Transform3d};

use super::rail::{Rail, RailTrack, Rails, connect};
use super::state::LandState;
use super::units::sync_units;
use crate::models::write_glb;
use crate::solid::any;
use crate::workshop::shape::{METAL, Pose, Sketch, quad};

/// Début du chemin d'un tronçon de voie dessiné.
pub(crate) const RAIL_PREFIX: &str = "@atelier/voie-";
/// Longueur d'un tronçon (m).
const PIECE: f32 = 60.0;
/// Voies gardées en mémoire pour leur dessin.
const MAX_KNOWN: usize = 512;

/// Voies connues de ce programme, par empreinte.
static KNOWN: Mutex<BTreeMap<u32, Arc<Rail>>> = Mutex::new(BTreeMap::new());

/// État affiché des véhicules que ce programme ne simule pas (client réseau).
#[derive(Resource, Debug, Clone, Default)]
pub struct ShownLand(pub HashMap<Entity, LandState>);

/// Tronçon de voie affiché.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
struct RailPiece;

/// Composants [`RailTrack`] dont [`Rails`] a été calculé.
#[derive(Resource, Default)]
struct Drawn {
    tracks: Vec<RailTrack>,
    /// Voies dessinées.
    pieces: Vec<u32>,
}

/// Recalcule la ressource [`Rails`] si une voie a changé. L'ordre des voies ne dépend que de
/// leur forme : il est le même sur le serveur et chez chaque client.
pub fn refresh_rails(world: &mut World) {
    if !any::<RailTrack>(world) && !world.contains_resource::<Drawn>() {
        return;
    }
    let tracks: Vec<&RailTrack> = world.query::<&RailTrack>().iter(world).collect();
    let same = world
        .get_resource::<Drawn>()
        .map_or(tracks.is_empty(), |d| {
            d.tracks.len() == tracks.len() && d.tracks.iter().zip(&tracks).all(|(a, b)| a == *b)
        });
    if same {
        return;
    }
    let tracks: Vec<RailTrack> = tracks.into_iter().cloned().collect();
    let mut found: Vec<(Rail, [bool; 2])> =
        tracks.iter().map(|t| (Rail::new(t), t.switched)).collect();
    found.sort_by_key(|(r, _)| r.id);
    found.dedup_by_key(|(r, _)| r.id);
    let (mut rails, switched): (Vec<Rail>, Vec<[bool; 2]>) = found.into_iter().unzip();
    connect(&mut rails, &switched);
    let rails: Vec<Arc<Rail>> = rails.into_iter().map(Arc::new).collect();
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    for rail in &rails {
        if known.len() >= MAX_KNOWN {
            known.pop_first();
        }
        known.insert(rail.id, rail.clone());
    }
    drop(known);
    world.insert_resource(Rails(rails));
    let pieces = world
        .remove_resource::<Drawn>()
        .map_or_else(Vec::new, |d| d.pieces);
    world.insert_resource(Drawn { tracks, pieces });
}

fn pieces(rail: &Rail) -> (usize, f32) {
    let count = (rail.length / PIECE).ceil().max(1.0);
    (count as usize, rail.length / count)
}

fn draw_rails(world: &mut World) {
    if !world.contains_resource::<Drawn>() {
        return;
    }
    let rails = world.get_resource::<Rails>().cloned().unwrap_or_default();
    let now: Vec<u32> = rails.0.iter().map(|r| r.id).collect();
    let Some(mut drawn) = world.get_resource_mut::<Drawn>() else {
        return;
    };
    if drawn.pieces == now {
        return;
    }
    drawn.pieces = now;
    let old: Vec<Entity> = world
        .query_filtered::<Entity, With<RailPiece>>()
        .iter(world)
        .collect();
    for entity in old {
        world.despawn(entity);
    }
    for rail in &rails.0 {
        let (count, span) = pieces(rail);
        for i in 0..count {
            world.spawn((
                RailPiece,
                Model3d::new(format!("{RAIL_PREFIX}{:08x}-{i}", rail.id)),
                Transform3d {
                    translation: rail.at((i as f32 + 0.5) * span),
                    ..Transform3d::IDENTITY
                },
            ));
        }
    }
}

/// Met à jour les voies et les parties mobiles des véhicules. À appeler avant de dessiner et
/// à chaque pas de la partie ; ne coûte rien sans engin terrestre.
pub fn refresh(world: &mut World) {
    refresh_rails(world);
    draw_rails(world);
    let shown = world
        .get_resource_mut::<ShownLand>()
        .map(|mut s| std::mem::take(&mut *s))
        .unwrap_or_default();
    sync_units(world, &shown.0);
    if !shown.0.is_empty() {
        world.insert_resource(shown);
    }
}

/// Modèle du tronçon `piece` (« empreinte-rang »).
pub(crate) fn rail_glb(path: &str, piece: &str) -> Option<Vec<u8>> {
    let (id, index) = piece.split_once('-')?;
    let id = u32::from_str_radix(id, 16).ok()?;
    let index: usize = index.parse().ok()?;
    let rail = KNOWN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&id)?
        .clone();
    let (count, span) = pieces(&rail);
    (index < count).then(|| {
        let mut sketch = Sketch::default();
        lay(&mut sketch, &rail, index as f32 * span, span);
        write_glb(path, &sketch.groups)
    })
}

/// Dessine `span` mètres de voie depuis l'abscisse `from`, autour de leur milieu.
fn lay(k: &mut Sketch, rail: &Rail, from: f32, span: f32) {
    const SLEEPER: [f32; 4] = [0.30, 0.28, 0.25, 1.0];
    const GRAVEL: [f32; 4] = [0.20, 0.18, 0.16, 1.0];
    let origin = rail.at(from + span * 0.5);
    let pose = |s: f32| {
        let ahead = rail.tangent(s);
        let side = ahead.cross(Vec3::Y).normalize_or(Vec3::X);
        Pose {
            at: rail.at(s) - origin,
            turn: Quat::from_mat3(&glam::Mat3::from_cols(side, side.cross(ahead), -ahead)),
        }
    };
    let half = rail.gauge * 0.5;
    let wide = half + 0.55;
    let steps = (span / 3.0).ceil() as u32;
    let each = span / steps as f32;
    for i in 0..steps {
        let (a, b) = (
            pose(from + i as f32 * each),
            pose(from + (i + 1) as f32 * each),
        );
        for side in [-1.0, 1.0] {
            let place = |p: &Pose| p.at + p.turn * Vec3::new(side * (half + 0.035), -0.08, 0.0);
            let (from, to) = (place(&a), place(&b));
            let along = to - from;
            let middle = Pose {
                at: (from + to) * 0.5,
                turn: a.turn.lerp(b.turn, 0.5),
            };
            k.block(middle, Vec3::new(0.07, 0.16, along.length() + 0.01), METAL);
        }
        // Ballast : dessus plat, deux talus.
        let edge = |p: &Pose, x: f32, y: f32| p.at + p.turn * Vec3::new(x, y, 0.0);
        let profile = [
            (-wide - 0.9, -0.85),
            (-wide - 0.15, -0.22),
            (wide + 0.15, -0.22),
            (wide + 0.9, -0.85),
        ];
        let mesh = k.mesh(GRAVEL);
        for pair in profile.windows(2) {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            quad(
                mesh,
                [
                    edge(&a, x0, y0),
                    edge(&a, x1, y1),
                    edge(&b, x1, y1),
                    edge(&b, x0, y0),
                ],
            );
        }
    }
    let sleepers = (span / 0.6).round().max(1.0) as u32;
    for i in 0..sleepers {
        let p = pose(from + (i as f32 + 0.5) * span / sleepers as f32);
        let at = p.at + p.turn * Vec3::Y * -0.22;
        k.block(Pose { at, ..p }, Vec3::new(2.0 * wide, 0.13, 0.24), SLEEPER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_is_drawn_once_and_follows_its_points() {
        let mut world = World::new();
        refresh(&mut world);
        assert!(world.get_resource::<Rails>().is_none());
        let track = |x: f32| {
            RailTrack::new(vec![Vec3::ZERO, Vec3::new(x, 0.0, -150.0)], false, 1.435).unwrap()
        };
        let entity = world.spawn(track(0.0)).id();
        let models = |world: &mut World| -> Vec<String> {
            world
                .query::<&Model3d>()
                .iter(world)
                .map(|m| m.model.clone())
                .collect()
        };
        refresh(&mut world);
        refresh(&mut world);
        let first = models(&mut world);
        assert_eq!(first.len(), 3);
        for path in &first {
            assert!(crate::workshop::model_glb(path).is_some_and(|g| g.len() > 10_000));
        }
        world.entity_mut(entity).insert(track(40.0));
        refresh(&mut world);
        let second = models(&mut world);
        assert_eq!(second.len(), 3);
        assert!(second.iter().all(|m| !first.contains(m)));
        world.despawn(entity);
        refresh(&mut world);
        assert!(models(&mut world).is_empty());
        assert!(crate::workshop::model_glb("@atelier/voie-1-2").is_none());
    }
}
