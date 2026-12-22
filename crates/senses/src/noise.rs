//! Bruits faits par les entités : pas, chocs, sources sonores qui se mettent en marche.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Or, With};
use bevy_ecs::world::World;
use glam::Vec3;
use se_audio::AudioEmitter;
use se_audio::contact::{WorldSoundKind, WorldSounds, step_on};
use se_command::{EntityId, Noise, Noises, SOUND_DB};
use se_ecs::{Transform, Transform3d, parent_of};
use se_physics::{BodyKind, RigidBody, RigidBody3d};
use se_script::Player;

use crate::component::NoiseMaker;

/// Niveau d'un pas à la marche, 1,4 m/s (dB à 1 m) : audible à 10 m dehors.
pub const STEP_DB: f32 = 50.0;
/// Vitesse de marche de référence (m/s).
const WALK_SPEED: f32 = 1.4;
/// En dessous, le personnage se balance sur place (m/s).
const MIN_SPEED: f32 = 0.2;
/// Au-dessus, il ne marche pas : véhicule, téléportation (m/s).
const MAX_SPEED: f32 = 12.0;
/// Au-dessus, il saute ou tombe (m/s).
const MAX_CLIMB: f32 = 3.0;
/// Vitesse de choc de référence (m/s).
const IMPACT_SPEED: f32 = 3.0;
/// Sans pas de l'animation pendant ce temps, ils sont de nouveau déduits du déplacement (s).
const ANIMATED_MEMORY: f32 = 1.5;
/// Changement de vitesse sous lequel un choc ne s'entend pas (m/s).
const MIN_IMPACT: f32 = 1.0;

/// Bus qui n'existent que pour le joueur : un PNJ n'entend ni la musique ni les menus. La voix
/// des joueurs passe par le réseau, l'ambiance fait partie du décor.
const UNHEARD_BUSES: [&str; 4] = ["music", "ui", "voice", "ambience"];

/// Suivi d'une entité bruyante (cache non enregistré, remis à zéro par les parties rejouables).
#[derive(Component, Debug, Clone, Copy, Default)]
pub(crate) struct NoiseTrack {
    position: Option<Vec3>,
    travelled: f32,
    velocity: Option<Vec3>,
    playing: Option<bool>,
    /// Secondes pendant lesquelles les pas viennent de l'animation.
    animated: f32,
}

/// Position et caractère plat (2D) d'une entité.
pub(crate) fn place(flat: Option<&Transform>, deep: Option<&Transform3d>) -> Option<(Vec3, bool)> {
    match (deep, flat) {
        (Some(t), _) => Some((t.translation, false)),
        (None, Some(t)) => Some((t.translation.extend(0.0), true)),
        (None, None) => None,
    }
}

/// Niveau d'un pas à la vitesse `speed` : 30·log₁₀, soit +9 dB quand la vitesse double.
fn step_level(base: f32, speed: f32) -> f32 {
    base + 30.0 * (speed / WALK_SPEED).log10()
}

/// Pas venu d'un événement de clip : son niveau reste à calculer.
pub(crate) fn is_animated_step(noise: &Noise) -> bool {
    noise.kind == "step" && noise.loudness <= 0.0
}

/// Dépose les bruits de ce tick dans [`Noises`].
pub(crate) fn make_noises(world: &mut World, dt: f32) {
    type Item<'a> = (
        Entity,
        &'a EntityId,
        Option<&'a Transform>,
        Option<&'a Transform3d>,
        Option<&'a NoiseMaker>,
        Option<&'a Player>,
        Option<&'a RigidBody>,
        Option<&'a RigidBody3d>,
        Option<&'a AudioEmitter>,
        Option<&'a NoiseTrack>,
    );
    let mut query =
        world.query_filtered::<Item, Or<(With<Player>, With<NoiseMaker>, With<AudioEmitter>)>>();
    // Pieds posés par une animation au tick précédent : position exacte.
    let feet: Vec<(EntityId, Vec3)> = world
        .get_resource::<Noises>()
        .map(|n| n.pending().1)
        .unwrap_or_default()
        .iter()
        .filter(|n| is_animated_step(n))
        .filter_map(|n| Some((n.source?, n.position)))
        .collect();
    let mut noises = Vec::new();
    // Pas de ce tick, pour leur donner le son du sol : entité, position, vitesse.
    let mut footsteps = Vec::new();
    let mut tracks = Vec::new();
    for (entity, id, flat, deep, maker, player, body2, body3, emitter, track) in query.iter(world) {
        let Some((position, is_flat)) = place(flat, deep) else {
            continue;
        };
        let mut now = track.copied().unwrap_or_default();
        let push = |noises: &mut Vec<Noise>, kind: &str, loudness: f32| {
            if loudness > 0.0 {
                noises.push(Noise {
                    position,
                    loudness,
                    kind: kind.to_owned(),
                    source: Some(*id),
                    flat: is_flat,
                });
            }
        };
        let velocity = match (body3, body2) {
            (Some(b), _) if b.kind == BodyKind::Dynamic => Some(b.velocity),
            (None, Some(b)) if b.kind == BodyKind::Dynamic => Some(b.velocity.extend(0.0)),
            _ => None,
        };
        // Pas : un joueur, ou une entité réglée exprès qui n'est pas un objet physique.
        let walks = player.is_some() || (maker.is_some() && velocity.is_none());
        let settings = maker.copied().unwrap_or_default();
        if let Some(before) = now.position.filter(|_| walks && settings.steps > 0.0)
            && parent_of(world, entity).is_none()
        {
            let mut moved = position - before;
            let climb = if is_flat { 0.0 } else { moved.y.abs() / dt };
            if !is_flat {
                moved.y = 0.0;
            }
            let speed = moved.length() / dt;
            now.animated -= dt;
            for (_, foot) in feet.iter().filter(|f| f.0 == *id) {
                now.animated = ANIMATED_MEMORY;
                let speed = speed.clamp(MIN_SPEED, MAX_SPEED);
                footsteps.push((entity, *foot, speed));
                noises.push(Noise {
                    position: *foot,
                    loudness: step_level(settings.steps, speed).max(0.1),
                    kind: "step".to_owned(),
                    source: Some(*id),
                    flat: false,
                });
            }
            if (MIN_SPEED..MAX_SPEED).contains(&speed) && climb < MAX_CLIMB && now.animated <= 0.0 {
                now.travelled += moved.length();
                // La foulée s'allonge en courant.
                let stride = settings.stride.max(0.1) * (speed / WALK_SPEED).sqrt().max(1.0);
                if now.travelled >= stride {
                    now.travelled = (now.travelled - stride).min(stride);
                    push(&mut noises, "step", step_level(settings.steps, speed));
                    if !is_flat {
                        footsteps.push((entity, position, speed));
                    }
                }
            } else {
                now.travelled = 0.0;
            }
        }
        // Choc : la vitesse change plus brusquement que par la gravité.
        if let (Some(before), Some(after)) = (now.velocity, velocity)
            && settings.impact > 0.0
        {
            let change = (after - before).length() - 9.81 * dt;
            if change > MIN_IMPACT {
                let level = settings.impact + 20.0 * (change / IMPACT_SPEED).log10();
                push(&mut noises, "impact", level);
            }
        }
        if let Some(e) = emitter {
            // Une source en boucle déjà en marche au départ fait partie du décor.
            let was = now.playing.unwrap_or(e.looping);
            if e.playing && !was && !UNHEARD_BUSES.contains(&e.bus.as_str()) && e.volume > 0.0 {
                push(&mut noises, "sound", SOUND_DB + 20.0 * e.volume.log10());
            }
            now.playing = Some(e.playing);
        }
        now.position = Some(position);
        now.velocity = velocity;
        tracks.push((entity, now));
    }
    noises.extend(knocks(world));
    noises.sort_by_key(|n| n.source);
    world.insert_batch(tracks);
    footsteps.sort_by_key(|f| f.0);
    let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
    for (entity, position, speed) in footsteps {
        #[allow(clippy::cast_possible_truncation)]
        let seed = (tick as u32).wrapping_mul(7) ^ entity.index().index();
        step_on(world, entity, position, speed, seed);
    }
    let mut journal = world.get_resource_or_insert_with(Noises::default);
    for noise in noises {
        journal.push(noise);
    }
}

/// Objets qui se sont cognés ou ont cassé à ce tick, au niveau calculé d'après leur matière. Un objet dont
/// [`NoiseMaker::impact`] est réglé garde ce réglage.
fn knocks(world: &mut World) -> Vec<Noise> {
    let heard: Vec<Noise> = world
        .get_resource::<WorldSounds>()
        .map(WorldSounds::this_tick)
        .unwrap_or_default()
        .iter()
        // Les gaz annoncent eux-mêmes leurs explosions aux PNJ.
        .filter(|s| !matches!(s.kind, WorldSoundKind::Step | WorldSoundKind::Blast))
        .map(|s| Noise {
            position: s.position,
            loudness: s.level,
            kind: if s.kind == WorldSoundKind::Break {
                "break"
            } else {
                "impact"
            }
            .to_owned(),
            source: s.source,
            flat: false,
        })
        .collect();
    heard
        .into_iter()
        .filter(|n| {
            n.source
                .and_then(|id| se_ecs::find_entity(world, id))
                .and_then(|e| world.get::<NoiseMaker>(e))
                .is_none_or(|m| m.impact <= 0.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_is_louder_than_walking() {
        assert!((step_level(STEP_DB, WALK_SPEED) - STEP_DB).abs() < 1e-4);
        assert!((step_level(STEP_DB, 2.8) - STEP_DB - 9.03).abs() < 0.01);
        assert!(step_level(STEP_DB, 0.7) < 41.0);
    }
}
