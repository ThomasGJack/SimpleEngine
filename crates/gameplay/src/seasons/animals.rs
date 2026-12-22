//! `animals.*` : troupeaux, meutes et volées, et les animaux visibles près des joueurs.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::{FixedStep, Tick};
use se_ecs::{Herd, HerdMember, Model3d, Name, Transform3d, ensure_id};
use se_seasons::animals::{ages, take};
use se_seasons::{ANIMALS, Animal, SeasonViewers, animal, roll};
use serde_json::{Value, json};

use super::{between, ground, place, round};
use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{Tx, staged};
use crate::{GameResult, GameplayError, service};

/// Animaux visibles au plus par groupe, et en tout.
const SHOWN: u32 = 30;
const SHOWN_ALL: usize = 600;
/// Distance (m) aux joueurs où les animaux d'un groupe apparaissent.
const APPEAR: f32 = 220.0;
/// Taille d'un petit.
const YOUNG: f32 = 0.55;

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
            "État d'un groupe, ou de tous : nombre, petits, santé, naissances, morts, position.",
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
        groups.push(json!({
            "entity": id,
            "species": herd.species,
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

/// Un groupe pendant un tick.
struct Pack {
    id: u64,
    kind: &'static Animal,
    center: Vec3,
    seed: u64,
    adults: u32,
    shown: u32,
}

impl Pack {
    /// Rayon où les animaux se dispersent (m).
    fn spread(&self) -> f32 {
        3.0 + 2.6 * (self.shown as f32).sqrt()
    }

    /// Où l'animal `index` va brouter en ce moment.
    fn spot(&self, index: u32, tick: u64) -> Vec2 {
        let pause = 240 + (roll(self.seed, u64::from(index), 51) * 240.0) as u64;
        let turn = tick / pause;
        let dice = |channel| roll(self.seed ^ u64::from(index), turn, channel);
        Vec2::new(self.center.x, self.center.z)
            + Vec2::from_angle(dice(52) * std::f32::consts::TAU) * dice(53).sqrt() * self.spread()
    }
}

/// Système : fait apparaître les animaux des groupes proches d'un joueur (ou de tous, sans
/// joueur), les fait marcher, brouter et fuir, et les retire quand on s'éloigne.
pub fn herd_members_system(world: &mut World) {
    let mut herds = world.query::<(Entity, Option<&EntityId>, &Herd, &Transform3d)>();
    let mut members = world.query::<(Entity, &HerdMember, &Transform3d)>();
    if herds.iter(world).next().is_none() && members.iter(world).next().is_none() {
        return;
    }
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let viewers: Vec<Vec3> = world
        .get_resource::<SeasonViewers>()
        .map(|v| v.0.clone())
        .unwrap_or_default();
    let nearest = |p: Vec3| {
        viewers
            .iter()
            .map(|v| Vec2::new(v.x - p.x, v.z - p.z))
            .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
    };

    let mut packs: BTreeMap<u64, Pack> = BTreeMap::new();
    for (_, id, herd, t) in herds.iter(world) {
        let (Some(id), Ok(kind)) = (id, animal(&herd.species)) else {
            continue;
        };
        let close = nearest(t.translation).is_none_or(|d| d.length() < APPEAR);
        let count = herd.count();
        packs.insert(
            id.0,
            Pack {
                id: id.0,
                kind,
                center: t.translation,
                seed: herd.seed ^ (id.0 << 20),
                adults: count - herd.ages.first().copied().unwrap_or(0).min(count),
                shown: if close { count.min(SHOWN) } else { 0 },
            },
        );
    }

    let mut there: BTreeMap<u64, BTreeSet<u32>> = BTreeMap::new();
    let mut gone = Vec::new();
    let mut moves = Vec::new();
    for (entity, member, t) in members.iter(world) {
        let at = t.translation;
        let Some(pack) = packs.get(&member.herd) else {
            gone.push(entity);
            continue;
        };
        let away = nearest(at);
        let far = Vec2::new(at.x - pack.center.x, at.z - pack.center.z).length();
        let unseen = away.is_none_or(|d| d.length() > 60.0);
        if member.index >= pack.shown && unseen
            || far > 150.0 && unseen
            || !there.entry(member.herd).or_default().insert(member.index)
        {
            gone.push(entity);
            continue;
        }
        let here = Vec2::new(at.x, at.z);
        let spot = pack.spot(member.index, tick);
        let (way, speed) = match away {
            // `d` va de l'animal au joueur : il part à l'opposé.
            Some(d) if d.length() < pack.kind.shy => {
                (-d.normalize_or(Vec2::X) * 10.0, pack.kind.speed * 4.5)
            }
            _ => {
                let way = spot - here;
                let hurry = (way.length() / (pack.spread() * 2.0)).clamp(1.0, 4.0);
                (way, pack.kind.speed * hurry)
            }
        };
        if way.length() > 0.3 {
            moves.push((entity, *t, way, speed));
        }
    }
    for entity in gone {
        world.despawn(entity);
    }
    for (entity, mut t, way, speed) in moves {
        let wanted = (-way.x).atan2(-way.y).to_degrees();
        let turn = (wanted - t.rotation.y + 180.0).rem_euclid(360.0) - 180.0;
        let most = 260.0 * dt;
        t.rotation.y += turn.clamp(-most, most);
        // Il avance devant lui : il tourne avant de partir.
        let ahead = (1.0 - turn.abs() / 90.0).clamp(0.0, 1.0);
        let yaw = t.rotation.y.to_radians();
        let step = Vec2::new(-yaw.sin(), -yaw.cos()) * (speed * dt * ahead).min(way.length());
        t.translation.x += step.x;
        t.translation.z += step.y;
        if let Some(y) = se_physics::ground_height_3d(world, t.translation + Vec3::Y * 2.0) {
            t.translation.y = y;
        }
        if let Some(mut kept) = world.get_mut::<Transform3d>(entity) {
            *kept = t;
        }
    }

    if !tick.is_multiple_of(10) && !there.is_empty() {
        return;
    }
    let mut room = SHOWN_ALL.saturating_sub(there.values().map(BTreeSet::len).sum());
    for pack in packs.values() {
        let known = there.get(&pack.id);
        for index in 0..pack.shown {
            if room == 0 {
                return;
            }
            if known.is_some_and(|k| k.contains(&index)) {
                continue;
            }
            room -= 1;
            let spot = pack.spot(index, tick);
            let y = ground(world, spot.x, spot.y).unwrap_or(pack.center.y);
            let young = index % pack_ratio(pack) == 1 && pack.adults > 0;
            let scale = if young { YOUNG } else { 1.0 };
            let entity = world
                .spawn((
                    Name(pack.kind.label.to_owned()),
                    HerdMember {
                        herd: pack.id,
                        index,
                        young,
                    },
                    Transform3d {
                        translation: Vec3::new(spot.x, y, spot.y),
                        rotation: Vec3::new(
                            0.0,
                            roll(pack.seed, u64::from(index), 54) * 360.0,
                            0.0,
                        ),
                        scale: Vec3::splat(scale),
                        ..Transform3d::default()
                    },
                    Model3d::new(pack.kind.model),
                ))
                .id();
            ensure_id(world, entity);
        }
    }
}

/// Un visible sur combien est un petit, comme dans le groupe.
fn pack_ratio(pack: &Pack) -> u32 {
    let young = pack.shown.saturating_sub(pack.adults.min(pack.shown));
    if young == 0 {
        return u32::MAX;
    }
    (pack.shown / young).max(2)
}
