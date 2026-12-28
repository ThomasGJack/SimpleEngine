//! Budget de temps commun (phase 184), côté image : la cadence de l'écran donne le temps à
//! partager, le temps mesuré du rendu et du tick dit ce qui reste aux simulations.

use std::time::Duration;

use se_core::TickProfile;
use se_detail::{Detail, Other, Pool};
use se_ecs::world::World;
use se_render::{PostSettings, RenderProfile};

/// Temps d'une image à la cadence de l'écran.
pub(crate) fn set_screen(world: &mut World, refresh: Duration) {
    if let Some(mut detail) = world.get_resource_mut::<Detail>() {
        detail.set_target(refresh.as_secs_f32() * 1000.0);
    }
}

/// Avant chaque image : un seul réglage de temps pour le rendu et les simulations, et la mesure de
/// l'image précédente. La fenêtre du jeu l'appelle ; un banc hors écran aussi, sinon rien ne s'allège.
pub fn follow(world: &mut World, post: &mut PostSettings, last: &RenderProfile) {
    let tick = world
        .get_resource::<TickProfile>()
        .map_or(0.0, |p| p.mean_ms() as f32);
    let Some(mut detail) = world.get_resource_mut::<Detail>() else {
        return;
    };
    // Le temps d'image du créateur vaut aussi pour la qualité automatique du rendu (phase 94).
    if detail.settings().everything {
        post.budget.enabled = false;
    } else if let Some(ms) = detail.settings().frame_ms {
        post.budget.enabled = true;
        post.budget.target_ms = ms;
    } else if post.budget.enabled {
        detail.set_target(post.budget.target_ms);
    }
    // L'image où tombe un tick le paie en entier : c'est elle qui doit tenir.
    detail.measured(Pool::Cpu, last.cpu_ms + tick);
    if last.gpu_timing {
        detail.measured(Pool::Gpu, last.gpu_ms);
    }
    let reductions = &last.budget.reductions;
    detail.announce(Other {
        name: "render",
        label: "image",
        ms: if last.gpu_timing {
            last.gpu_ms
        } else {
            last.cpu_ms
        },
        eased: (!reductions.is_empty()).then(|| reductions.join(", ")),
    });
}
