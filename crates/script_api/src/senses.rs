//! `senses.*` : ce que les PNJ voient, entendent et retiennent (`se_senses`).

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use se_command::{EntityId, Noise, Noises, SOUND_DB};
use se_ecs::{ComponentRegistry, Transform, Transform3d};
use se_script::api;
use se_senses::{Body, PerceivedBy, Percept, Perception, Senses, look, place_names};
use serde_json::{Value, json};

use crate::{Args, Functions, Point, find, json as to_json, set_component};

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "senses",
            "give",
            &[
                ("id", "EntityId"),
                ("range", "number?"),
                ("angle", "number?"),
                ("detects", "{string}?"),
            ],
            "",
            "Donne la vue et l'ouïe à une entité, ou règle les siennes : portée en mètres (25), angle de vue en degrés (120), composants guettés ({ \"Player\" }).",
            "senses.give(self, 30, 110)",
        ),
        give,
    ),
    (
        api(
            "senses",
            "mood",
            &[("id", "EntityId")],
            "\"calm\" | \"curious\" | \"alert\" | \"searching\"",
            "État d'esprit : calme, curieux (a entendu un bruit), en alerte (voit sa cible) ou en pleine recherche.",
            "if senses.mood(self) == \"alert\" then log.info(\"intrus !\") end",
        ),
        mood,
    ),
    (
        api(
            "senses",
            "perceived",
            &[("id", "EntityId")],
            "{ entity: EntityId?, by: \"sight\" | \"hearing\", kind: string, position: Vec3, age: number, visible: boolean, certainty: number }?",
            "Ce qui occupe l'entité : dernière position connue, ancienneté en secondes, visible ou non, certitude de 0 à 1. nil si tout est calme.",
            "local cible = senses.perceived(self)\nif cible then log.info(\"vu il y a\", cible.age, \"s\") end",
        ),
        perceived,
    ),
    (
        api(
            "senses",
            "all",
            &[("id", "EntityId")],
            "{{ entity: EntityId?, by: \"sight\" | \"hearing\", kind: string, position: Vec3, age: number, visible: boolean }}",
            "Tous ses souvenirs, le plus important d'abord.",
            "for _, souvenir in senses.all(self) do\n    log.info(souvenir.by, souvenir.age)\nend",
        ),
        all,
    ),
    (
        api(
            "senses",
            "place",
            &[
                ("id", "EntityId"),
                (
                    "name",
                    "\"@perceived\" | \"@search\" | \"@home\" | \"@patrol\"",
                ),
            ],
            "Vec3?",
            "Un lieu calculé par les sens : dernière position de la cible, prochain endroit à fouiller, poste de départ ou point de ronde. nil s'il n'y en a pas.",
            "local ou_chercher = senses.place(self, \"@search\")\nif ou_chercher then nav.go_to(self, ou_chercher, 3) end",
        ),
        place,
    ),
    (
        api(
            "senses",
            "can_see",
            &[("id", "EntityId"), ("other", "EntityId")],
            "boolean",
            "L'entité peut-elle voir cette autre entité en ce moment : portée, angle et obstacles compris.",
            "local joueur = world.query(\"Player\")[1]\nif joueur and senses.can_see(self, joueur) then log.info(\"je te vois\") end",
        ),
        can_see,
    ),
    (
        api(
            "senses",
            "noise",
            &[
                ("position", "Vec2 | Vec3"),
                ("loudness", "number?"),
                ("kind", "string?"),
                ("source", "EntityId?"),
            ],
            "",
            "Fait un bruit que les PNJ peuvent entendre, sans rien jouer. Niveau en décibels à 1 m : pas 50, conversation 60 (défaut), cri 85, coup de feu 140.",
            "senses.noise({ 4, 0, 2 }, 85, \"cri\", self)",
        ),
        noise,
    ),
    (
        api(
            "senses",
            "forget",
            &[("id", "EntityId")],
            "",
            "L'entité oublie tout ce qu'elle a perçu et redevient calme.",
            "senses.forget(self)",
        ),
        forget,
    ),
];

fn perception(world: &mut World, id: EntityId) -> Result<(Entity, Perception), String> {
    let e = find(world, id)?;
    if world.get::<Senses>(e).is_none() {
        return Err(format!(
            "l'entité {id} n'a pas de sens : ajouter le composant Senses ou appeler senses.give"
        ));
    }
    Ok((e, world.get::<Perception>(e).cloned().unwrap_or_default()))
}

fn give(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("id")?;
    let e = find(world, id)?;
    let mut senses = world.get::<Senses>(e).cloned().unwrap_or_default();
    if let Some(range) = a.number("range") {
        if !(0.0..=1000.0).contains(&range) {
            return Err(format!("range = {range} (entre 0 et 1000 m)"));
        }
        senses.sight.range = range;
    }
    if let Some(angle) = a.number("angle") {
        if !(0.0..=360.0).contains(&angle) {
            return Err(format!("angle = {angle} (entre 0 et 360 degrés)"));
        }
        senses.sight.angle = angle;
    }
    if let Some(names) = a.value("detects").and_then(Value::as_array) {
        senses.detects = names
            .iter()
            .filter_map(|n| n.as_str().map(str::to_owned))
            .collect();
        if let Some(unknown) = senses.detects.iter().find(|n| !registry.contains(n)) {
            return Err(format!(
                "detects : composant « {unknown} » inconnu, composants existants : {}",
                registry.names().join(", ")
            ));
        }
    }
    set_component(world, registry, id, "Senses", &senses)?;
    Ok(Value::Null)
}

fn mood(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    Ok(perception(world, a.id("id")?)?.1.mood.name().into())
}

fn describe(p: &Percept) -> Value {
    json!({
        "entity": p.entity,
        "by": p.by,
        "kind": p.kind,
        "position": p.position,
        "age": p.age,
        "visible": p.visible,
    })
}

fn perceived(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let (_, p) = perception(world, a.id("id")?)?;
    Ok(p.focus().map_or(Value::Null, |f| {
        let mut v = describe(f);
        v["certainty"] = json!(p.certainty);
        v
    }))
}

fn all(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let (_, p) = perception(world, a.id("id")?)?;
    Ok(p.percepts
        .iter()
        .filter(|q| q.seen || q.by == PerceivedBy::Hearing)
        .map(describe)
        .collect())
}

fn place(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let (e, p) = perception(world, a.id("id")?)?;
    let name = a.text("name");
    if !place_names().iter().any(|(n, _)| *n == name) {
        let known: Vec<&str> = place_names().iter().map(|(n, _)| *n).collect();
        return Err(format!(
            "lieu « {name} » inconnu, lieux existants : {}",
            known.join(", ")
        ));
    }
    to_json(p.place(name, world.get::<Senses>(e)))
}

fn can_see(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let (id, other) = (a.id("id")?, a.id("other")?);
    let (e, _) = perception(world, id)?;
    let target = find(world, other)?;
    let sight = world.get::<Senses>(e).map(|s| s.sight).unwrap_or_default();
    let (Some(viewer), Some(target)) = (Body::of(world, e), Body::of(world, target)) else {
        return Err(format!(
            "les entités {id} et {other} doivent avoir une position (Transform ou Transform3d)"
        ));
    };
    Ok((look(world, &sight, &viewer, &target).visible > 0.0).into())
}

fn noise(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let (position, flat): (Vec3, bool) = match a.point("position")? {
        Point::Plane(p) => (p.extend(0.0), true),
        Point::Space(p) => (p, false),
    };
    let loudness = a.number("loudness").unwrap_or(SOUND_DB);
    if !(0.0..=200.0).contains(&loudness) {
        return Err(format!("loudness = {loudness} (entre 0 et 200 dB)"));
    }
    let source = a.opt_id("source")?;
    if let Some(id) = source {
        let e = find(world, id)?;
        let deep = world.get::<Transform3d>(e).is_some();
        if flat == deep && (deep || world.get::<Transform>(e).is_some()) {
            return Err("position : 2 nombres dans un monde 2D, 3 dans un monde 3D".to_owned());
        }
    }
    let kind = a.value("kind").and_then(Value::as_str).unwrap_or("noise");
    world
        .get_resource_or_insert_with(Noises::default)
        .push(Noise {
            position,
            loudness,
            kind: kind.to_owned(),
            source,
            flat,
        });
    Ok(Value::Null)
}

fn forget(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("id")?;
    let (_, before) = perception(world, id)?;
    let calm = Perception {
        home: before.home,
        patrol: before.patrol,
        last_position: before.last_position,
        facing: before.facing,
        ..Perception::default()
    };
    set_component(world, registry, id, "Perception", &calm)?;
    Ok(Value::Null)
}
