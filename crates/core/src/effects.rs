//! Phase 123 : début des effets (feu, explosion, gerbe d'étincelles), noté dès que leur
//! composant est écrit, d'où qu'il vienne : scène, script, éditeur, MCP ou réseau.

use se_ecs::component::Component;
use se_ecs::lifecycle::HookContext;
use se_ecs::world::{DeferredWorld, World};
use se_ecs::{EffectStart, ParticleEmitter, SmokeFire};

use crate::{FixedStep, Tick};

/// Temps du jeu (s), celui de [`EffectStart`].
#[must_use]
pub fn effect_time(world: &World) -> f32 {
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    tick as f32 * world.get_resource::<FixedStep>().map_or(0.05, |s| s.0)
}

fn note(world: &mut DeferredWorld<'_>, ctx: &HookContext, enabled: bool) {
    let before = world.get::<EffectStart>(ctx.entity).copied();
    let after = EffectStart::updated(before, enabled, effect_time(world));
    if before != Some(after) {
        world.commands().entity(ctx.entity).insert(after);
    }
}

/// À appeler sur un monde neuf, avant de créer des entités.
pub(crate) fn note_starts(world: &mut World) {
    se_ecs::follow_creature_poses(world);
    fn watch<T: Component>(world: &mut World, hook: for<'w> fn(DeferredWorld<'w>, HookContext)) {
        world.register_component_hooks::<T>().on_insert(hook);
    }
    watch::<SmokeFire>(world, |mut world, ctx| {
        if let Some(enabled) = world.get::<SmokeFire>(ctx.entity).map(|f| f.enabled) {
            note(&mut world, &ctx, enabled);
        }
    });
    watch::<ParticleEmitter>(world, |mut world, ctx| {
        // Sur la même entité, le feu décide du départ de ses étincelles.
        if world.get::<SmokeFire>(ctx.entity).is_some() {
            return;
        }
        if let Some(p) = world.get::<ParticleEmitter>(ctx.entity)
            && p.burst > 0
        {
            let enabled = p.enabled;
            note(&mut world, &ctx, enabled);
        }
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn an_effect_starts_when_it_appears_and_when_it_is_relit() {
        let mut engine = crate::Engine::new(20.0).unwrap();
        engine.run_ticks(10);
        let id = engine.world.spawn(SmokeFire::explosion(1.0)).id();
        let start = |e: &crate::Engine| *e.world.get::<EffectStart>(id).unwrap();
        assert!((start(&engine).start - 0.5).abs() < 1e-4);
        engine.run_ticks(10);
        // Changer un réglage ne relance pas l'effet ; l'éteindre puis le rallumer, si.
        let mut fire = SmokeFire::explosion(2.0);
        engine.world.entity_mut(id).insert(fire);
        assert!((start(&engine).start - 0.5).abs() < 1e-4);
        fire.enabled = false;
        engine.world.entity_mut(id).insert(fire);
        assert_eq!(start(&engine).stop, Some(1.0));
        engine.run_ticks(20);
        fire.enabled = true;
        engine.world.entity_mut(id).insert(fire);
        assert_eq!((start(&engine).start, start(&engine).stop), (2.0, None));
    }
}
