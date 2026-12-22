//! Animation qui agit (phase 125) : événements posés sur la timeline d'un clip et
//! déplacement porté par le clip (« root motion »).
//!
//! Un clip `.seclip` peut porter :
//!
//! - des [`ClipEvent`] : « à 0,42 s, `hit` », avec des données libres ;
//! - un [`RootMotion`] : de combien le personnage avance, se décale, monte ou tourne à
//!   chaque instant, écrit en clés ou extrait d'un os (`from_bone`).
//!
//! Tout ce qui joue un clip les applique : `Animator`, `Emote`, `AnimGraph`. L'autorité
//! (serveur, jeu local) déplace l'entité et dépose les événements dans [`AnimEvents`] au tick
//! où le clip les atteint ; un client les retrouve seul, au même instant du clip, pour ses
//! sons et ses effets.
//!
//! **Précision** : un événement garde l'instant exact du clip et la place exacte du
//! personnage à cet instant, même s'il tombe entre deux ticks.

use std::collections::VecDeque;

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{Quat, Vec3};
use se_command::EntityId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::pantin::Curve;
use crate::skeleton::AnimationClip;

/// Nombre d'événements gardés dans [`AnimEvents`].
pub const EVENT_CAPACITY: usize = 4096;
/// Retard au-delà duquel un client ne rejoue pas les événements passés d'un clip qu'il
/// découvre en cours (s).
const LATE: f32 = 0.25;

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// Événement posé sur la timeline d'un clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipEvent {
    /// Instant en secondes.
    pub t: f32,
    /// Nom reçu par les scripts (ex. `hit`, `pas`, `lancer`).
    pub name: String,
    /// Données libres (ex. `{"damage": 25, "reach": 1.6}`).
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub data: Value,
}

/// Place du personnage à un instant du clip, par rapport à son départ.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootKey {
    /// Instant en secondes.
    pub t: f32,
    /// Avancée, vers où regarde le personnage au départ du clip (m).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub forward: f32,
    /// Décalage vers sa droite (m).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub right: f32,
    /// Montée (m).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub up: f32,
    /// Rotation vers sa gauche (degrés, comme le lacet de `Transform3d`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub turn: f32,
    /// Courbe jusqu'à la clé suivante.
    #[serde(default, skip_serializing_if = "Curve::is_linear")]
    pub curve: Curve,
}

impl RootKey {
    fn pose(&self) -> RootPose {
        RootPose {
            offset: Vec3::new(self.right, self.up, -self.forward),
            yaw: self.turn,
        }
    }

    /// Clé qui place le personnage en `offset` (repère du modèle, avant = −Z).
    #[must_use]
    pub fn from_offset(t: f32, offset: Vec3) -> Self {
        Self {
            t,
            forward: -offset.z,
            right: offset.x,
            up: offset.y,
            ..Self::default()
        }
    }

    pub(crate) fn is_finite(&self) -> bool {
        [self.t, self.forward, self.right, self.up, self.turn]
            .iter()
            .all(|v| v.is_finite())
    }
}

/// Déplacement porté par un clip.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootMotion {
    /// Os dont le déplacement au sol devient celui du personnage (ex. `bassin`) ; il est
    /// alors retiré de la pose. S'ajoute aux clés.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_bone: Option<String>,
    /// Clés triées par instant ; avant la première, le personnage est à son départ.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<RootKey>,
}

/// Déplacement à un instant : décalage (repère du modèle au départ) et lacet (degrés).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RootPose {
    /// Décalage en mètres : X = droite, Y = haut, −Z = avant.
    pub offset: Vec3,
    /// Lacet en degrés.
    pub yaw: f32,
}

impl RootMotion {
    /// `true` si le clip ne déplace rien.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.from_bone.is_none()
    }

    /// Place à l'instant `t` (clés seules).
    #[must_use]
    pub fn sample(&self, t: f32) -> RootPose {
        let Some(first) = self.keys.first() else {
            return RootPose::default();
        };
        let next = self.keys.partition_point(|k| k.t <= t);
        let Some(prev) = next.checked_sub(1).and_then(|i| self.keys.get(i)) else {
            // Avant la première clé : du départ (clé implicite à 0) jusqu'à elle.
            let x = if first.t > 0.0 {
                (t / first.t).clamp(0.0, 1.0)
            } else {
                1.0
            };
            return lerp(RootPose::default(), first.pose(), x);
        };
        let Some(next) = self.keys.get(next) else {
            return prev.pose();
        };
        let x = prev.curve.apply((t - prev.t) / (next.t - prev.t));
        lerp(prev.pose(), next.pose(), x)
    }
}

fn lerp(a: RootPose, b: RootPose, x: f32) -> RootPose {
    RootPose {
        offset: a.offset.lerp(b.offset, x),
        yaw: a.yaw + (b.yaw - a.yaw) * x,
    }
}

/// Avance de la lecture d'un clip pendant un tick, de `from` à `to` secondes.
///
/// En boucle, les instants continuent au-delà de la durée. Un événement appartient à
/// `[from, to[` ; à la fin d'un clip sans boucle, l'instant final est compris.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    /// Instant avant le tick.
    pub from: f32,
    /// Instant après le tick.
    pub to: f32,
    /// Lecture en boucle.
    pub looping: bool,
}

impl Span {
    /// Instants du span où tombe `t` (un par tour en boucle).
    fn hits(self, t: f32, duration: f32) -> Vec<f32> {
        if self.to <= self.from {
            return Vec::new();
        }
        if !self.looping || duration <= 0.0 {
            let end = t >= duration && self.to >= duration && self.from < duration;
            let inside = t < duration && t >= self.from && t < self.to;
            return if inside || end { vec![t] } else { Vec::new() };
        }
        // Événement à la toute fin d'une boucle = au début du tour suivant, une seule fois.
        let t = if t >= duration { 0.0 } else { t };
        let first = ((self.from - t) / duration).ceil().max(0.0);
        let mut out = Vec::new();
        let mut at = t + first * duration;
        // Un tick ne fait pas plus de 32 tours : protège d'une vitesse absurde.
        while at < self.to && out.len() < 32 {
            out.push(at);
            at += duration;
        }
        out
    }
}

/// Déplacement cumulé à l'instant `t` d'un clip (tours de boucle compris).
fn root_at(root: &RootMotion, t: f32, duration: f32, looping: bool) -> RootPose {
    if !looping || duration <= 0.0 {
        return root.sample(t.clamp(0.0, duration));
    }
    // Appelé avec le début du tick ramené au premier tour : quelques tours au plus.
    let turns = (t / duration).floor().clamp(0.0, 64.0);
    let rest = root.sample((t - turns * duration).clamp(0.0, duration));
    if turns < 1.0 {
        return rest;
    }
    // Chaque tour repart de la place où le précédent s'est arrêté.
    let whole = root.sample(duration);
    let mut acc = RootPose::default();
    for _ in 0..turns as u32 {
        acc = compose(acc, whole);
    }
    compose(acc, rest)
}

fn rotate(yaw: f32, v: Vec3) -> Vec3 {
    Quat::from_rotation_y(yaw.to_radians()) * v
}

fn compose(a: RootPose, b: RootPose) -> RootPose {
    RootPose {
        offset: a.offset + rotate(a.yaw, b.offset),
        yaw: a.yaw + b.yaw,
    }
}

/// Place dans le monde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Position.
    pub position: Vec3,
    /// Lacet (degrés).
    pub yaw: f32,
}

/// Événement d'animation arrivé pendant un tick.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnimEvent {
    /// Tick où il est arrivé.
    pub tick: u64,
    /// Entité qui joue le clip.
    pub entity: EntityId,
    /// Nom de l'événement.
    pub event: String,
    /// Clip.
    pub clip: String,
    /// Instant exact dans le clip (s).
    pub time: f32,
    /// Position de l'entité à cet instant exact.
    pub position: [f32; 3],
    /// Lacet de l'entité à cet instant (degrés).
    pub yaw: f32,
    /// Données de l'événement.
    pub data: Value,
}

/// Journal circulaire des événements d'animation (ressource ECS), numéroté : chaque lecteur
/// (combat, scripts, sons, outils MCP) garde son curseur.
#[derive(Resource, Debug, Default)]
pub struct AnimEvents {
    last: u64,
    queue: VecDeque<AnimEvent>,
}

impl AnimEvents {
    /// Dépose un événement.
    pub fn push(&mut self, event: AnimEvent) {
        if self.queue.len() == EVENT_CAPACITY {
            self.queue.pop_front();
        }
        self.queue.push_back(event);
        self.last += 1;
    }

    /// Numéro du dernier événement : curseur de lecture.
    #[must_use]
    pub fn last_seq(&self) -> u64 {
        self.last
    }

    /// Événements déposés après `cursor`, dans l'ordre (les plus anciens ont pu être oubliés).
    pub fn since(&self, cursor: u64) -> impl Iterator<Item = &AnimEvent> {
        let unread = self.last.saturating_sub(cursor);
        let kept = self.queue.len();
        let skip = kept.saturating_sub(usize::try_from(unread).unwrap_or(usize::MAX));
        self.queue.iter().skip(skip)
    }
}

/// Règle des obstacles pour le déplacement porté par un clip : `(monde, entité, départ,
/// arrivée)` → arrivée corrigée. Branchée par le jeu (même principe que
/// [`crate::GroundProvider`]) ; absente, rien n'arrête le personnage.
#[derive(Resource, Clone, Copy)]
pub struct RootMotionRule(pub fn(&World, Entity, Vec3, Vec3) -> Vec3);

/// Applique `span` de `clip` à une entité placée en `at` : renvoie sa nouvelle place (sans
/// obstacle) et les événements atteints.
#[must_use]
pub fn advance(
    clip: &AnimationClip,
    span: Span,
    at: Place,
    move_root: bool,
) -> (Place, Vec<(ClipEvent, Place)>) {
    let root = clip.root.as_ref().filter(|r| move_root && !r.is_empty());
    // Tours déjà faits : sans effet sur le déplacement de ce tick.
    let done = if span.looping && clip.duration > 0.0 {
        (span.from / clip.duration).floor() * clip.duration
    } else {
        0.0
    };
    let place = |t: f32| -> Place {
        let Some(root) = root else {
            return at;
        };
        let from = root_at(root, span.from - done, clip.duration, span.looping);
        let to = root_at(root, t - done, clip.duration, span.looping);
        // Le repère du départ du clip se déduit du lacet actuel.
        Place {
            position: at.position + rotate(at.yaw - from.yaw, to.offset - from.offset),
            yaw: at.yaw + (to.yaw - from.yaw),
        }
    };
    let mut events: Vec<(f32, ClipEvent, Place)> = clip
        .events
        .iter()
        .flat_map(|e| {
            span.hits(e.t, clip.duration)
                .into_iter()
                .map(move |t| (t, e.clone()))
        })
        .map(|(t, e)| (t, e, place(t)))
        .collect();
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    (
        place(span.to),
        events.into_iter().map(|(_, e, p)| (e, p)).collect(),
    )
}

/// `from` d'un client qui découvre un clip en cours : les événements trop anciens ne sont pas
/// rejoués.
pub(crate) fn skip_late(from: f32, to: f32) -> f32 {
    from.max(to - LATE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(events: &[f32], keys: Vec<RootKey>) -> AnimationClip {
        AnimationClip {
            name: "x".into(),
            duration: 1.0,
            events: events
                .iter()
                .map(|t| ClipEvent {
                    t: *t,
                    name: format!("e{t}"),
                    data: Value::Null,
                })
                .collect(),
            root: Some(RootMotion {
                from_bone: None,
                keys,
            }),
            ..AnimationClip::default()
        }
    }

    const START: Place = Place {
        position: Vec3::ZERO,
        yaw: 0.0,
    };

    /// Lit le clip à `rate` ticks par seconde pendant `seconds`.
    fn run(clip: &AnimationClip, rate: f32, seconds: f32, looping: bool) -> (Place, Vec<String>) {
        let mut at = START;
        let mut names = Vec::new();
        for i in 0..(seconds * rate).round() as u32 {
            let span = Span {
                from: i as f32 / rate,
                to: (i + 1) as f32 / rate,
                looping,
            };
            let (next, events) = advance(clip, span, at, true);
            names.extend(events.into_iter().map(|(e, _)| e.name));
            at = next;
        }
        (at, names)
    }

    #[test]
    fn each_event_fires_once_whatever_the_tick_rate() {
        let c = clip(&[0.0, 0.42, 0.5, 1.0], vec![]);
        for rate in [10.0, 20.0, 30.0, 60.0, 144.0] {
            assert_eq!(run(&c, rate, 1.5, false).1, ["e0", "e0.42", "e0.5", "e1"]);
        }
        // En boucle, la fin d'un tour et le début du suivant sont le même instant.
        let c = clip(&[0.25, 1.0], vec![]);
        assert_eq!(
            run(&c, 20.0, 2.5, true).1,
            ["e1", "e0.25", "e1", "e0.25", "e1", "e0.25"]
        );
    }

    #[test]
    fn root_motion_gives_the_same_place_at_any_rate() {
        let c = clip(
            &[],
            vec![
                RootKey {
                    t: 0.2,
                    curve: Curve::Smooth,
                    ..RootKey::default()
                },
                RootKey {
                    t: 0.6,
                    forward: 1.0,
                    turn: 90.0,
                    ..RootKey::default()
                },
                RootKey {
                    t: 1.0,
                    forward: 1.5,
                    right: 0.5,
                    turn: 90.0,
                    ..RootKey::default()
                },
            ],
        );
        for rate in [10.0, 20.0, 60.0] {
            let (end, _) = run(&c, rate, 1.0, false);
            assert!(
                (end.position - Vec3::new(0.5, 0.0, -1.5)).length() < 1e-4 && end.yaw == 90.0,
                "{end:?}"
            );
        }
        // Deux tours : le second part dans la nouvelle direction (avant −Z tourné → −X).
        let (end, _) = run(&c, 20.0, 2.0, true);
        assert!(
            (end.position - Vec3::new(-1.0, 0.0, -2.0)).length() < 1e-3,
            "{end:?}"
        );
    }

    #[test]
    fn event_knows_the_exact_place_between_two_ticks() {
        let c = clip(
            &[0.42],
            vec![RootKey {
                t: 1.0,
                forward: 1.0,
                ..RootKey::default()
            }],
        );
        let at = Place {
            position: Vec3::new(0.0, 0.0, -0.4),
            yaw: 0.0,
        };
        let span = Span {
            from: 0.4,
            to: 0.45,
            looping: false,
        };
        let (_, events) = advance(&c, span, at, true);
        assert!((events[0].1.position.z + 0.42).abs() < 1e-6, "{events:?}");
    }
}
