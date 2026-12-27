//! `animals.*` : troupeaux, meutes et volées, et les animaux visibles près des joueurs.

use glam::Vec3;
use se_command::EntityId;
use se_ecs::{Herd, HerdMember, Name, Transform3d};
use se_seasons::animals::{ages, take};
use se_seasons::{ANIMALS, animal};
use serde_json::{Value, json};

use super::{HerdAlarm, between, place, round};
use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{Tx, staged};
use crate::{GameResult, GameplayError, service};

pub(super) fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "animals",
            "add",
            Write,
            "Ajoute un groupe d'animaux sauvages ou d'élevage. Il broute les plantations, a des petits au printemps, souffre du froid et de la faim, migre s'il a un quartier d'hiver ; les loups chassent les autres groupes. Les animaux apparaissent autour des joueurs.",
            [
                req(
                    "species",
                    "string",
                    "deer, sheep, cow, horse, rabbit, wolf ou goose"
                ),
                opt("x", "number", "centre X du domaine"),
                opt("y", "number", "hauteur (défaut : le sol)"),
                opt("z", "number", "centre Z du domaine"),
                opt("count", "integer", "animaux (défaut 12)"),
                opt("range", "number", "rayon du domaine (défaut 400 m)"),
                opt(
                    "winter_x",
                    "number",
                    "quartier d'hiver, X : le groupe y passe la mauvaise saison"
                ),
                opt("winter_z", "number", "quartier d'hiver, Z"),
                opt("seed", "integer", "graine"),
                opt("name", "string", "nom du groupe")
            ],
            s_add
        ),
        service!(
            "animals",
            "state",
            Read,
            "État d'un groupe, ou de tous : ce qu'il fait (grazes, listens, flees, hunts), nombre, petits, santé, naissances, morts, position.",
            [opt("entity", "integer", "ID d'un groupe (défaut : tous)")],
            s_state
        ),
        service!(
            "animals",
            "hunt",
            Write,
            "Tue des animaux : un animal visible (son ID), ou plusieurs d'un groupe. Rend la viande (kg).",
            [
                req("entity", "integer", "ID d'un animal visible ou d'un groupe"),
                opt("count", "integer", "nombre, pour un groupe (défaut 1)")
            ],
            s_hunt
        ),
        service!(
            "animals",
            "species",
            Read,
            "Liste des animaux : durée de vie, petits par an, nourriture, froid supporté.",
            [],
            s_species
        ),
    ]
}

fn s_add(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let kind = animal(a.str("species")?).map_err(GameplayError::Refused)?;
    let count = a.u64_or("count", 12)?;
    if !(1..=100_000).contains(&count) {
        return Err(GameplayError::arg("count", "de 1 à 100000 animaux"));
    }
    let at = place(tx, a)?;
    let given = |n: &str| a.value(n).is_some_and(|v| !v.is_null());
    let winter_home = match (given("winter_x"), given("winter_z")) {
        (false, false) => None,
        (true, true) => Some([
            between(a, "winter_x", 0.0, -1e6, 1e6)?,
            between(a, "winter_z", 0.0, -1e6, 1e6)?,
        ]),
        _ => {
            return Err(GameplayError::arg(
                "winter_x",
                "winter_x et winter_z ensemble",
            ));
        }
    };
    // Deux groupes posés sans graine ne vivent pas la même vie.
    let seed = a.u64_or("seed", tx.ids_with::<Herd>().len() as u64 + 1)?;
    let herd = Herd {
        species: kind.name.to_owned(),
        ages: ages(kind, count as u32, seed),
        condition: 1.0,
        home: [at.x, at.z],
        range: between(a, "range", 400.0, 10.0, 100_000.0)?,
        winter_home,
        day: 0,
        born: 0,
        died: 0,
        seed,
        shyness: 1.0,
        breed: None,
    };
    let name = a.opt_str("name")?.unwrap_or(kind.label).to_owned();
    let id = tx.create(vec![
        staged(Name(name)),
        staged(Transform3d {
            translation: at,
            ..Transform3d::default()
        }),
        staged(herd),
    ]);
    Ok(json!({ "entity": id, "species": kind.name, "count": count }))
}

fn s_state(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let ids = match a.opt_id("entity")? {
        Some(id) => vec![id],
        None => tx.ids_with::<Herd>(),
    };
    let mut groups = Vec::new();
    for id in ids {
        let herd: Herd = tx.require(id, "animals.add en crée un")?;
        let at = tx
            .get::<Transform3d>(id)?
            .map_or(Vec3::ZERO, |t| t.translation);
        let tick = tx.tick();
        let alarm = (se_ecs::find_entity(tx.world_mut(), id))
            .and_then(|e| tx.world().get::<HerdAlarm>(e).copied())
            .unwrap_or_default();
        let doing = if alarm.flees(tick) {
            "flees"
        } else if alarm.hunts(tick) {
            "hunts"
        } else if alarm.listens(tick) {
            "listens"
        } else {
            "grazes"
        };
        groups.push(json!({
            "entity": id,
            "species": herd.species,
            "breed": herd.breed.as_ref().map(|b| b.label.clone()),
            "doing": doing,
            "count": herd.count(),
            "young": herd.ages.first().copied().unwrap_or(0),
            "health": round(herd.condition, 2),
            "born": herd.born,
            "died": herd.died,
            "position": [round(at.x, 1), round(at.y, 1), round(at.z, 1)],
        }));
    }
    Ok(json!({ "groups": groups }))
}

fn s_hunt(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    tx.check(id)?;
    let (group, wanted) = match tx.get::<HerdMember>(id)? {
        Some(member) => {
            tx.delete(id)?;
            (EntityId(member.herd), 1)
        }
        None => (id, a.u64_or("count", 1)?.clamp(1, 100_000) as u32),
    };
    let mut herd: Herd = tx.require(group, "ID d'un animal visible ou d'un groupe attendu")?;
    let kind = animal(&herd.species).map_err(GameplayError::Refused)?;
    let killed = take(&mut herd, wanted);
    let left = herd.count();
    tx.set(group, herd)?;
    Ok(json!({
        "killed": killed,
        "left": left,
        "meat_kg": round(killed as f32 * kind.meat, 1),
        "group": group,
    }))
}

fn s_species(_: &mut Tx<'_>, _: &Args<'_>) -> GameResult<Value> {
    let list: Vec<Value> = ANIMALS
        .iter()
        .map(|k| {
            json!({
                "name": k.name,
                "label": k.label,
                "lifespan_years": k.lifespan,
                "young_per_year": k.litter,
                "food_kg_per_day": k.food,
                "cold_c": k.cold,
                "meat_kg": k.meat,
                "hunts": k.hunts,
            })
        })
        .collect();
    Ok(json!({ "species": list }))
}
