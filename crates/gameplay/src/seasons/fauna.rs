//! `animals.scene` : une phrase devient des troupeaux, des nuées et un bois ; `animals.check` :
//! les mesures des biologistes, refaites sur les animaux de la scène.

use glam::Vec3;
use se_anim::beast::{BeastShape, measure};
use se_ecs::{Flock, Herd, Name, Planting, Transform3d, Water};
use se_seasons::breed::{Asked, Spot, describe};
use se_seasons::flock::wander;
use se_seasons::{Animal, FlockKind, FlockSim, Growth, animal, animals::ages, flock_kind, species};
use serde_json::{Map, Value, json};

use super::{ground, place, plants, round};
use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{GameComponent, Tx, staged};
use crate::{GameResult, GameplayError, service};

impl GameComponent for Water {
    const NAME: &'static str = "Water";
}

/// Distance (m) où un bois ou un lac déjà là sert de décor à la phrase.
const NEARBY: f32 = 300.0;

pub(super) fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "animals",
            "scene",
            Write,
            "Crée des animaux depuis une phrase : espèces, nombres, humeur (craintifs, apprivoisés), lieu (à l'orée du bois, au bord de l'eau), espèce inventée par sa taille, sa masse, ses pattes et sa couleur. Ex. « un troupeau de cerfs à l'orée du bois », « une nuée de 2000 étourneaux », « des gloutons rouges de 2 m et 300 kg à six pattes ». Un troupeau broute, écoute et s'enfuit sans autre réglage. Rend aussi les mesures.",
            [
                req(
                    "phrase",
                    "string",
                    "les animaux voulus, en français ou en anglais"
                ),
                opt("x", "number", "centre X"),
                opt(
                    "y",
                    "number",
                    "hauteur (défaut : le sol, le ciel ou l'eau selon l'espèce)"
                ),
                opt("z", "number", "centre Z"),
                opt(
                    "hunted",
                    "boolean",
                    "un rapace ou un gros poisson attaque les nuées et les bancs (défaut non)"
                ),
                opt("seed", "integer", "graine")
            ],
            s_scene
        ),
        service!(
            "animals",
            "check",
            Read,
            "Mesure les animaux de la scène, ou d'un groupe, et compare aux valeurs publiées : Froude du passage au trot et au galop, glissement des pieds posés ; pour une nuée, voisins suivis, distance au plus proche, vitesse, collisions. Prend une ou deux secondes.",
            [opt(
                "entity",
                "integer",
                "ID d'un groupe ou d'une nuée (défaut : tous)"
            )],
            s_check
        ),
    ]
}

/// Bord d'une plantation d'arbres le plus proche de `at`, juste en dehors.
fn wood_edge(tx: &mut Tx<'_>, at: Vec3, clear: f32) -> GameResult<Option<Vec3>> {
    let mut best: Option<(f32, Vec3)> = None;
    for id in tx.ids_with::<Planting>() {
        let (Some(wood), Some(t)) = (tx.get::<Planting>(id)?, tx.get::<Transform3d>(id)?) else {
            continue;
        };
        let trees =
            |name: &str| species(name).is_ok_and(|s| s.growth != Growth::Annual && s.height > 3.0);
        if !wood.plants.iter().any(|p| trees(&p.species)) {
            continue;
        }
        let half = Vec3::new(wood.area[0] / 2.0 + clear, 0.0, wood.area[1] / 2.0 + clear);
        let from = at - t.translation;
        // Point du tour du bois le plus proche : on garde le côté le moins loin.
        let inside = from.abs().cmplt(half);
        let mut to = from.clamp(-half, half);
        if inside.x && inside.z {
            if half.x - from.x.abs() < half.z - from.z.abs() {
                to.x = half.x.copysign(from.x);
            } else {
                to.z = half.z.copysign(from.z);
            }
        }
        let far = (to - from).with_y(0.0).length();
        if far < NEARBY && best.is_none_or(|b| far < b.0) {
            best = Some((far, (t.translation + to).with_y(at.y)));
        }
    }
    Ok(best.map(|b| b.1))
}

/// Étendue d'eau la plus proche : surface au centre, demi-côtés, profondeur.
fn water(tx: &mut Tx<'_>, at: Vec3) -> GameResult<Option<(Vec3, Vec3, f32)>> {
    let mut best: Option<(f32, (Vec3, Vec3, f32))> = None;
    for id in tx.ids_with::<Water>() {
        let (Some(w), Some(t)) = (tx.get::<Water>(id)?, tx.get::<Transform3d>(id)?) else {
            continue;
        };
        let half = Vec3::new(w.size[0], 0.0, w.size[1]) / 2.0;
        let from = (at - t.translation).with_y(0.0);
        let far = (from - from.clamp(-half, half)).length();
        if far < NEARBY && best.is_none_or(|b| far < b.0) {
            best = Some((far, (t.translation, half, w.depth)));
        }
    }
    Ok(best.map(|b| b.1))
}

fn s_scene(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let phrase = a.str("phrase")?.to_owned();
    let asked = describe(&phrase).map_err(|e| GameplayError::arg("phrase", &e))?;
    let mut at = place(tx, a)?;
    let high = a.value("y").is_some();
    let seed = a.u64_or("seed", tx.ids_with::<Herd>().len() as u64 + 1)?;
    let hunted = a.bool_or("hunted", false)?;
    let mut notes: Vec<String> = Vec::new();
    let mut wood = None;
    let widest = (asked.groups.iter())
        .map(|g| match g {
            Asked::Herd { count, .. } => 3.0 + 2.6 * (*count.min(&60) as f32).sqrt(),
            Asked::Flock { .. } => 0.0,
        })
        .fold(0.0, f32::max);
    match asked.spot {
        Some(Spot::WoodEdge) => {
            if let Some(edge) = wood_edge(tx, at, 4.0 + widest * 0.7)? {
                at = edge;
            } else {
                // Pas de bois ici : on en plante un derrière eux.
                let mut args = Map::new();
                let behind = at.z - 60.0 - 4.0 - widest * 0.7;
                for (name, value) in [
                    ("kind", json!("forest")),
                    ("width", json!(160.0)),
                    ("length", json!(120.0)),
                    ("x", json!(at.x)),
                    ("z", json!(behind)),
                    ("seed", json!(seed)),
                ] {
                    args.insert(name.to_owned(), value);
                }
                let made = plants::s_create(tx, &Args(&args))?;
                wood = made.get("entity").cloned();
                notes.push("bois planté derrière eux : il n'y en avait pas à 300 m".to_owned());
            }
        }
        Some(Spot::Water) => match water(tx, at)? {
            Some((centre, half, _)) => {
                let from = (at - centre).with_y(0.0);
                let out = 3.0 + widest * 0.7;
                let shore = from.clamp(-half, half);
                let side = if half.x - shore.x.abs() < half.z - shore.z.abs() {
                    Vec3::new((half.x + out).copysign(from.x), 0.0, shore.z)
                } else {
                    Vec3::new(shore.x, 0.0, (half.z + out).copysign(from.z))
                };
                at = (centre + side).with_y(at.y);
            }
            None => notes.push("aucune eau à moins de 300 m : groupe posé ici".to_owned()),
        },
        None => {}
    }
    if !high {
        at.y = ground(tx.world(), at.x, at.z).unwrap_or(at.y);
    }
    let mut groups = Vec::new();
    for (i, group) in asked.groups.iter().enumerate() {
        let seed = seed.wrapping_add(i as u64);
        // Les groupes suivants se posent à côté, à portée de vue du premier.
        let beside = Vec3::new(i as f32 * (widest + 28.0), 0.0, 0.0);
        groups.push(match group {
            Asked::Herd { kind, count, breed } => {
                let mut here = at + beside;
                if !high {
                    here.y = ground(tx.world(), here.x, here.z).unwrap_or(here.y);
                }
                let label = breed.as_ref().map_or(kind.label, |b| &b.label).to_owned();
                let herd = Herd {
                    species: kind.name.to_owned(),
                    ages: ages(kind, *count, seed),
                    condition: 1.0,
                    home: [here.x, here.z],
                    // Un lieu dit dans la phrase se garde : ils n'en partent pas brouter ailleurs.
                    range: if asked.spot.is_some() { 30.0 } else { 200.0 },
                    winter_home: None,
                    day: 0,
                    born: 0,
                    died: 0,
                    seed,
                    shyness: asked.mood.shyness(),
                    breed: breed.clone(),
                };
                let shoulder = breed.as_ref().map_or(kind.shoulder, |b| b.shoulder);
                let mass = breed.as_ref().map_or(kind.mass, |b| b.mass);
                let measures = check_beast(kind, model_of(&herd, kind));
                let id = tx.create(vec![
                    staged(Name(label.clone())),
                    staged(Transform3d {
                        translation: here,
                        ..Transform3d::default()
                    }),
                    staged(herd),
                ]);
                json!({
                    "entity": id, "kind": "herd", "species": kind.name, "label": label,
                    "count": count, "shoulder_m": round(shoulder, 2), "mass_kg": round(mass, 1),
                    "position": [round(here.x, 1), round(here.y, 1), round(here.z, 1)],
                    "measures": measures,
                })
            }
            Asked::Flock { kind, count } => {
                let (centre, radius) = if kind.swims {
                    let lake = water(tx, at)?;
                    if lake.is_none() && !high {
                        notes.push(
                            "aucune eau à moins de 300 m : le banc nage au-dessus du sol ; créer un lac, puis le refaire"
                                .to_owned(),
                        );
                    }
                    match lake {
                        Some((top, half, depth)) if !high => {
                            let radius = (half.min_element_xz() * 0.8).clamp(4.0, 60.0);
                            (top - Vec3::Y * (depth * 0.5).clamp(0.6, 20.0), radius)
                        }
                        _ => (at + Vec3::Y * if high { 0.0 } else { 4.0 }, 20.0),
                    }
                } else {
                    let radius = if kind.vee { 400.0 } else { 90.0 };
                    let up = if high { 0.0 } else if kind.vee { 80.0 } else { 55.0 };
                    (at + Vec3::Y * up, radius)
                };
                let flock = Flock {
                    species: kind.name.to_owned(),
                    count: (*count).min(20_000),
                    radius,
                    seed,
                    hunted,
                };
                let measures = check_flock(kind, &flock);
                let id = tx.create(vec![
                    staged(Name(kind.label.to_owned())),
                    staged(Transform3d {
                        translation: centre,
                        ..Transform3d::default()
                    }),
                    staged(flock),
                ]);
                json!({
                    "entity": id, "kind": "flock", "species": kind.name, "label": kind.label,
                    "count": count, "radius_m": round(radius, 1),
                    "position": [round(centre.x, 1), round(centre.y, 1), round(centre.z, 1)],
                    "measures": measures,
                })
            }
        });
    }
    Ok(json!({
        "groups": groups,
        "mood": asked.mood.label(),
        "wood": wood,
        "notes": notes,
    }))
}

trait MinXz {
    fn min_element_xz(self) -> f32;
}
impl MinXz for Vec3 {
    fn min_element_xz(self) -> f32 {
        self.x.min(self.z)
    }
}

fn model_of(herd: &Herd, kind: &Animal) -> String {
    (herd.breed.as_ref()).map_or_else(|| kind.model.to_owned(), |b| b.model.clone())
}

/// Une mesure, sa plage publiée et son verdict.
fn line(value: f32, digits: i32, low: f32, high: f32, source: &str) -> Value {
    json!({
        "value": round(value, digits),
        "expected": [low, high],
        "ok": (low..=high).contains(&value),
        "source": source,
    })
}

fn check_beast(kind: &Animal, model: String) -> Value {
    let Some(shape) = BeastShape::of(&model) else {
        return json!({ "note": format!("{} : modèle sans pas calculés", kind.label) });
    };
    let m = measure(shape);
    let mut out = json!({
        "hip_m": round(m.hip, 2),
        "slip_mm": line(m.slip * 1000.0, 1, 0.0, 10.0, "critère du moteur : moins d'un centimètre par appui"),
        "stances": m.stances,
    });
    if let Some((froude, speed)) = m.trot {
        out["trot_froude"] = line(froude, 2, 0.28, 0.42, "Griffin et coll. 2004 : 0,35");
        out["trot_speed"] = json!(round(speed, 2));
    }
    if let Some((froude, speed)) = m.gallop {
        out["gallop_froude"] = line(froude, 2, 2.0, 3.0, "Alexander et Jayes 1983 : 2 à 3");
        out["gallop_speed"] = json!(round(speed, 2));
    }
    out
}

/// Fait voler la nuée trente secondes à part. Au-delà de 800 individus, un échantillon suffit :
/// chacun ne regarde que ses sept voisins.
fn check_flock(kind: &'static FlockKind, flock: &Flock) -> Value {
    let count = flock.count.clamp(2, 800) as usize;
    let radius = flock.radius.max(1.0);
    let path = |t: f64| wander(kind, flock.seed, radius, t);
    let mut sim = FlockSim::new(kind, count, flock.seed, path(0.0));
    let mut closest = f32::MAX;
    for i in 0..600 {
        let t = f64::from(i) * 0.05;
        let goal = path(t);
        sim.step(0.05, goal, (path(t + 0.1) - goal) / 0.1, None);
        if i > 200 && i % 40 == 0 {
            closest = closest.min(sim.measure().closest);
        }
    }
    let m = sim.measure();
    let mut out = json!({
        "measured": count,
        "speed": round(m.speed, 2),
        "together": round(m.whole, 2),
        "nearest_m": round(m.nearest, 2),
        "collisions": closest < 0.4 * kind.body,
    });
    if kind.name == "starling" {
        let source = "Ballerini et coll. 2008";
        out["followed"] = line(m.followed, 1, 5.6, 7.4, source);
        out["nearest_m"] = line(m.nearest, 2, 0.68, 1.51, source);
        out["speed"] = line(m.speed, 1, 9.35, 12.65, source);
    }
    out
}

fn s_check(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let ids = match a.opt_id("entity")? {
        Some(id) => vec![id],
        None => {
            let mut all = tx.ids_with::<Herd>();
            all.extend(tx.ids_with::<Flock>());
            all
        }
    };
    let (total, mut groups) = (ids.len(), Vec::new());
    // Deux troupeaux de la même espèce ont les mêmes pas : une mesure par corps suffit.
    let mut known: Vec<(String, Value)> = Vec::new();
    for id in ids {
        if groups.len() >= 12 {
            break;
        }
        if let Some(herd) = tx.get::<Herd>(id)? {
            let kind = animal(&herd.species).map_err(GameplayError::Refused)?;
            let model = model_of(&herd, kind);
            let measures = match known.iter().find(|k| k.0 == model) {
                Some((_, done)) => done.clone(),
                None => {
                    let done = check_beast(kind, model.clone());
                    known.push((model, done.clone()));
                    done
                }
            };
            groups.push(json!({ "entity": id, "species": herd.species, "measures": measures }));
        } else {
            let flock: Flock = tx.require(id, "animals.scene en crée un")?;
            let kind = flock_kind(&flock.species).map_err(GameplayError::Refused)?;
            let measures = check_flock(kind, &flock);
            groups.push(json!({ "entity": id, "species": flock.species, "measures": measures }));
        }
    }
    let ok = !groups.iter().any(|g| {
        (g["measures"].as_object()).is_some_and(|m| {
            let is = |v: Option<&Value>, want: bool| v.and_then(Value::as_bool) == Some(want);
            is(m.get("collisions"), true) || m.values().any(|v| is(v.get("ok"), false))
        })
    });
    Ok(json!({ "groups": groups, "ok": ok, "not_measured": total.saturating_sub(12) }))
}
