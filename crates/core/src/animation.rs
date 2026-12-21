//! Avance des animations squelettiques (phase 18) : le temps de chaque [`Animator`] vit dans
//! l'ECS et progresse à pas fixe, comme le reste de la logique.

use bevy_ecs::system::{Query, Res};
use se_ecs::Animator;

use crate::FixedStep;

/// Système à pas fixe : `time += dt × speed` pour chaque [`Animator`].
/// Installé par défaut par [`crate::Engine::new`].
///
/// Phase 99 : une entité avec [`crate::SimLod`] n'avance qu'à ses ticks, du temps écoulé
/// depuis son dernier passage.
pub fn advance_animators(
    step: Res<FixedStep>,
    mut animators: Query<(&mut Animator, Option<&crate::SimLod>)>,
) {
    for (mut animator, lod) in &mut animators {
        let ticks = crate::sim_ticks(lod);
        if animator.speed != 0.0 && ticks > 0 {
            animator.time += step.0 * ticks as f32 * animator.speed;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Engine;
    use se_ecs::Animator;

    #[test]
    fn animators_advance_with_fixed_ticks() {
        let mut engine = Engine::new(20.0).unwrap();
        let walking = engine.world.spawn(Animator::new("marche")).id();
        let frozen = engine
            .world
            .spawn(Animator {
                speed: 0.0,
                ..Animator::new("repos")
            })
            .id();
        engine.run_ticks(20);
        let t = engine.world.get::<Animator>(walking).unwrap().time;
        assert!((t - 1.0).abs() < 1e-5, "{t}");
        assert_eq!(engine.world.get::<Animator>(frozen).unwrap().time, 0.0);
    }
}
