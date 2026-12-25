//! Objets mouillés : le liquide change leur aspect et leur frottement, puis sèche.

use se_core::FixedStep;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{EntityId, RealMaterial, WetFilm};
use se_matter::{Library, Property};
use serde_json::Value;

use crate::{Cache, Touched};

/// Séchage à l'air calme d'un film d'eau de 50 µm (environ 0,05 g par m² et par seconde).
const DRYING: f32 = 1000.0;
/// Au-dessus de cette tension de surface (N/m), le liquide perle au lieu de mouiller : mercure,
/// métaux et verres en fusion.
const BEADS: f64 = 0.1;
/// Un liquide qui bout sous 20 °C s'évapore avant de mouiller (azote liquide).
const ROOM: f64 = 293.15;
/// Au-dessus de ce point d'ébullition (K), il ne sèche pas de lui-même : huiles, glycérine.
const VOLATILE: f64 = 425.0;

/// Durée de séchage : `None` si le liquide ne mouille pas, `Some(None)` s'il reste.
fn film(library: &Library, liquid: &str) -> Option<Option<f32>> {
    let m = library.material(liquid).ok()?;
    if m.value(Property::SurfaceTension).is_some_and(|t| t > BEADS) {
        return None;
    }
    match m.value(Property::BoilingPoint) {
        Some(t) if t <= ROOM => None,
        Some(t) if t <= VOLATILE => Some(Some(DRYING)),
        _ => Some(None),
    }
}

/// Mouille les objets au contact d'un liquide.
pub(crate) fn soak(world: &mut World, cache: &Cache, touched: &[Touched]) {
    let Some(library) = &cache.library else {
        return;
    };
    for Touched {
        entity,
        liquid,
        whole,
    } in touched
    {
        if world.get::<RealMaterial>(*entity).is_none() {
            continue;
        }
        let Some(seconds) = film(library, liquid) else {
            continue;
        };
        let fresh = WetFilm {
            liquid: liquid.clone(),
            seconds,
        };
        if world.get::<WetFilm>(*entity) == Some(&fresh) {
            continue;
        }
        if *whole {
            set_wet(world, cache, library, *entity, true);
        }
        if let Ok(mut e) = world.get_entity_mut(*entity) {
            e.insert(fresh);
        }
    }
}

/// Fait sécher les objets sortis du liquide. À la fin de chaque tick : un objet encore plongé
/// retrouvera son film entier au tick suivant.
pub(crate) fn dry(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let mut done = Vec::new();
    let mut query = world.query::<(Entity, &mut WetFilm)>();
    for (entity, mut film) in query.iter_mut(world) {
        if let Some(left) = &mut film.seconds {
            *left -= dt;
            if *left <= 0.0 {
                done.push(entity);
            }
        }
    }
    if done.is_empty() {
        return;
    }
    done.sort();
    world.resource_scope(|world, cache: se_ecs::change_detection::Mut<Cache>| {
        for entity in done {
            if let Some(library) = &cache.library {
                set_wet(world, &cache, library, entity, false);
            }
            if let Ok(mut e) = world.get_entity_mut(entity) {
                e.remove::<WetFilm>();
            }
        }
    });
}

/// Passe un objet de sec à mouillé (ou l'inverse). Un composant réglé à la main, donc différent
/// de ce que donne la matière seule, n'est pas touché.
fn set_wet(world: &mut World, cache: &Cache, library: &Library, entity: Entity, wet: bool) {
    let (Some(matter), true) = (
        world.get::<RealMaterial>(entity).cloned(),
        world.get::<EntityId>(entity).is_some(),
    ) else {
        return;
    };
    if matter.wet == wet {
        return;
    }
    let Ok(present) = cache.registry.serialize_entity(world, entity) else {
        return;
    };
    let present: serde_json::Map<String, Value> = present.into_iter().collect();
    let plan = |wet| {
        se_matter::plan_object(
            library,
            &present,
            &matter.material,
            Some(&matter.finish),
            wet,
        )
    };
    let (Ok(old), Ok(new)) = (plan(!wet), plan(wet)) else {
        return;
    };
    for ((name, before), (_, after)) in old.components.iter().zip(new.components) {
        let own = present.get(*name).is_some_and(|now| same(now, before));
        if own && cache.registry.contains(name) {
            let _ = world
                .get_entity_mut(entity)
                .map(|mut e| cache.registry.insert(&mut e, name, after));
        }
    }
    if let Some(mut m) = world.get_mut::<RealMaterial>(entity) {
        m.wet = wet;
    }
}

/// Même valeur, aux arrondis de `f32` près ; les champs absents de `planned` sont ignorés.
fn same(now: &Value, planned: &Value) -> bool {
    match (now, planned) {
        (Value::Object(a), Value::Object(b)) => {
            b.iter().all(|(k, v)| a.get(k).is_none_or(|n| same(n, v)))
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y))
        }
        (Value::Number(a), Value::Number(b)) => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => (a - b).abs() <= 1e-5 * a.abs().max(b.abs()).max(1e-6),
            _ => a == b,
        },
        _ => now == planned,
    }
}
