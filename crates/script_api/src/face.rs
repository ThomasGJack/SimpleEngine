//! `face.*` : ce que dit et ressent le visage d'un personnage (`se_character`, phase 200).

use se_character::face::{Muscle, read_emotions};
use se_character::speech::Language;
use se_character::{Character, Expression, Line, world_time};
use se_ecs::ComponentRegistry;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_script::api;
use serde_json::{Value, json};

use crate::{Args, Functions, find, set_component};

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "face",
            "say",
            &[
                ("id", "EntityId"),
                ("text", "string"),
                ("emotion", "string?"),
                ("lang", "string?"),
            ],
            "number",
            "Fait dire une réplique à un personnage : bouche, sourcils et regard suivent le texte. Sans « emotion », le visage suit les mots. Renvoie la durée en secondes.",
            "local seconds = face.say(self, \"Je n'aurais jamais dû partir.\", \"avec colère puis regrette\")",
        ),
        say,
    ),
    (
        api(
            "face",
            "feel",
            &[
                ("id", "EntityId"),
                ("emotions", "string"),
                ("seconds", "number?"),
            ],
            "",
            "Donne une émotion au visage : joie, tristesse, peur, colère, surprise, dégoût, gêne, fatigue ; « un peu », « et » pour mélanger, « puis » pour enchaîner. Elle monte et retombe d'elle-même.",
            "face.feel(self, \"surprise puis joie\", 5)",
        ),
        feel,
    ),
    (
        api(
            "face",
            "calm",
            &[("id", "EntityId")],
            "",
            "Laisse retomber toutes les émotions d'un personnage.",
            "face.calm(self)",
        ),
        calm,
    ),
    (
        api(
            "face",
            "set",
            &[("id", "EntityId"), ("muscles", "{[string]: number}")],
            "",
            "Règle des muscles du visage, de 0 à 1, en plus des émotions : « sourire », « sourcil_bas_g »… 0 relâche. Les autres gardent leur réglage.",
            "face.set(self, { sourire_g = 0.6 })",
        ),
        set,
    ),
];

fn face(world: &mut World, args: &Args<'_>) -> Result<(Entity, Expression, f64), String> {
    let id = args.id("id")?;
    let entity = find(world, id)?;
    if world.get::<Character>(entity).is_none() {
        return Err(format!(
            "l'entité {id} n'a pas de visage : il lui faut le composant Character"
        ));
    }
    let face = world.get::<Expression>(entity).cloned().unwrap_or_default();
    Ok((entity, face, world_time(world)))
}

fn say(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Result<Value, String> {
    let (_, before, now) = face(world, args)?;
    let language = match args.text("lang") {
        "" => None,
        code => Some(Language::from_code(code).ok_or_else(|| {
            format!(
                "langue « {code} » inconnue ; langues : {}",
                Language::codes()
            )
        })?),
    };
    let line = Line {
        text: args.text("text"),
        language,
        tone: Some(args.text("emotion")),
        speed: 1.0,
    };
    let (lip, next) = line.perform(before, now)?;
    let id = args.id("id")?;
    set_component(world, registry, id, "LipSync", &lip)?;
    set_component(world, registry, id, "Expression", &next)?;
    Ok(json!(lip.duration()))
}

fn feel(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Result<Value, String> {
    let (_, mut next, now) = face(world, args)?;
    let steps = read_emotions(args.text("emotions"))?;
    let seconds = args.number("seconds").unwrap_or(4.0 * steps.len() as f32);
    if !(seconds > 0.0 && seconds.is_finite()) {
        return Err(format!(
            "« seconds » à {seconds} : un nombre positif est attendu"
        ));
    }
    next.play(&steps, now, seconds);
    set_component(world, registry, args.id("id")?, "Expression", &next)?;
    Ok(Value::Null)
}

fn calm(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Result<Value, String> {
    let (_, mut next, now) = face(world, args)?;
    next.calm(now);
    set_component(world, registry, args.id("id")?, "Expression", &next)?;
    Ok(Value::Null)
}

fn set(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Result<Value, String> {
    let (_, mut next, _) = face(world, args)?;
    let wanted = args.value("muscles").and_then(Value::as_object);
    for (name, value) in wanted.into_iter().flatten() {
        #[allow(clippy::cast_possible_truncation)]
        let v = value
            .as_f64()
            .ok_or_else(|| format!("muscle « {name} » : un nombre de 0 à 1 est attendu"))?
            as f32;
        if v == 0.0 && !Muscle::named(name).is_empty() {
            next.muscles.remove(name);
        } else {
            next.muscles.insert(name.clone(), v);
        }
    }
    next.validate().map_err(|e| e.to_string())?;
    set_component(world, registry, args.id("id")?, "Expression", &next)?;
    Ok(Value::Null)
}
