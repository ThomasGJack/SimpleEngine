//! Regard des PNJ : la tête se tourne vers ce qu'ils voient ou entendent.
//!
//! Le moteur pose un [`LookAt`] marqué `auto`, que la tête suit (phase 127), et le retire quand
//! le PNJ se calme. Un regard posé par un script ou par le MCP n'est jamais touché.

use bevy_ecs::prelude::*;
use glam::Vec3;
use se_ecs::{LookAt, Model3d};

use crate::{Mood, Perception, Senses};

/// Un bruit ou une cible perdue garde le regard tant de secondes ; ensuite le PNJ regarde où il va.
const HOLD: f32 = 3.0;
/// Hauteur regardée au-dessus d'un endroit au sol (m) : là où serait un visage.
const FACE: f32 = 1.5;

/// Ce que `perception` donne à regarder, ou `None` s'il n'y a rien.
#[must_use]
pub(crate) fn wanted(senses: &Senses, perception: &Perception) -> Option<LookAt> {
    if !senses.gaze || perception.mood == Mood::Calm {
        return None;
    }
    let focus = perception.focus()?;
    let look = match focus.entity {
        Some(id) if focus.visible => LookAt::entity(id.0),
        _ if focus.age < HOLD => LookAt::point(focus.position + Vec3::Y * FACE),
        // Il cherche : ses yeux sont déjà à l'endroit qu'il va fouiller.
        _ => LookAt::point(perception.search? + Vec3::Y * FACE),
    };
    Some(LookAt { auto: true, ..look })
}

/// Pose, change ou retire le regard de chaque PNJ. À appeler après les sens.
pub(crate) fn gaze_step(world: &mut World) {
    let mut query =
        world.query_filtered::<(Entity, &Senses, &Perception, Option<&LookAt>), With<Model3d>>();
    let mut changes: Vec<(Entity, Option<LookAt>)> = query
        .iter(world)
        .filter(|(.., now)| now.is_none_or(|l| l.auto))
        .map(|(e, senses, perception, now)| (e, now.copied(), wanted(senses, perception)))
        .filter(|(_, now, next)| now != next)
        .map(|(e, _, next)| (e, next))
        .collect();
    // Sens retirés en plein regard : la tête revient.
    let mut left = world.query_filtered::<(Entity, &LookAt), Without<Senses>>();
    changes.extend(
        left.iter(world)
            .filter(|(_, l)| l.auto)
            .map(|(e, _)| (e, None)),
    );
    for (e, next) in changes {
        let mut entity = world.entity_mut(e);
        match next {
            Some(look) => entity.insert(look),
            None => entity.remove::<LookAt>(),
        };
    }
}
