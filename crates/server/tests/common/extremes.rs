//! Phase 107 : valeurs extrêmes dans les scènes, partagé par les tests `valeurs_extremes` de
//! l'éditeur et du serveur (leurs moteurs ne connaissent pas les mêmes composants).

#![allow(dead_code, clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use se_core::Engine;
use serde_json::{Map, Value, json};

/// Moteur étudié : de quoi en faire un neuf après une panique, et avancer d'un tick.
pub trait Target {
    fn fresh(&self) -> Self;
    fn engine(&mut self) -> &mut Engine;
    fn tick(&mut self);
    /// Une scène vient d'être chargée.
    fn loaded(&mut self) {}
    /// Composants trop imbriqués pour être devinés, écrits à la main.
    fn extra_samples(&self) -> Vec<Map<String, Value>> {
        Vec::new()
    }
}

/// Valeurs essayées à la place d'un nombre.
fn extremes() -> [Value; 9] {
    [
        json!(0),
        json!(-1),
        json!(1e-30),
        json!(-1e9),
        json!(3e9),
        json!(3e38),
        json!(-3e38),
        json!(i64::MAX),
        json!(u64::MAX),
    ]
}

/// Les plus grands nombres que les champs entiers acceptent, essayés en plus sur eux.
fn whole_extremes() -> [Value; 3] {
    [json!(u8::MAX), json!(u16::MAX), json!(u32::MAX)]
}

fn scene_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            scene_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "sescene") {
            out.push(path);
        }
    }
}

/// Chemins JSON de tous les nombres de `value` (un seul élément par liste de même forme).
fn numbers(value: &Value, path: &str, out: &mut Vec<String>) {
    match value {
        Value::Number(_) => out.push(path.to_owned()),
        Value::Array(items) => {
            let shown = if items.first().is_some_and(Value::is_number) {
                items.len().min(4)
            } else {
                items.len().min(1)
            };
            for (i, item) in items.iter().take(shown).enumerate() {
                numbers(item, &format!("{path}/{i}"), out);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                let key = key.replace('~', "~0").replace('/', "~1");
                numbers(item, &format!("{path}/{key}"), out);
            }
        }
        _ => {}
    }
}

type Components = Map<String, Value>;

/// Le composant `name` avec le moins de champs possible : les champs obligatoires sont
/// devinés d'après les messages d'erreur du registre.
fn smallest(engine: &Engine, name: &str) -> Option<Value> {
    let error = |value: &Value| {
        engine
            .registry
            .decode(name, &value.to_string())
            .err()
            .map(|e| e.to_string())
    };
    let missing = |message: &str| {
        let after = message.split("missing field `").nth(1)?;
        Some(after.split('`').next()?.to_owned())
    };
    for scalar in [
        json!(1),
        json!([1.0, 0.0]),
        json!([1.0, 0.0, 0.0]),
        json!("a"),
    ] {
        if error(&scalar).is_none() {
            return Some(scalar);
        }
    }
    let mut value = json!({});
    for _ in 0..60 {
        let Some(message) = error(&value) else {
            return Some(value);
        };
        let field = missing(&message)?;
        value[&field] = json!("?");
        // « unknown variant `?`, expected `base` or … » : la première variante.
        let variant = error(&value)
            .filter(|m| m.contains("unknown variant"))
            .and_then(|m| Some(m.split('`').nth(3)?.to_owned()));
        let candidates = [
            json!(variant.unwrap_or_default()),
            json!(1),
            json!([]),
            json!({}),
            json!("a"),
            json!(false),
            json!([1, 0]),
            json!([1, 0, 0]),
        ];
        let found = candidates.into_iter().find(|candidate| {
            value[&field] = candidate.clone();
            // Accepté si l'erreur disparaît ou porte sur le champ suivant.
            error(&value).is_none_or(|m| missing(&m).is_some_and(|f| f != field))
        })?;
        value[&field] = found;
    }
    None
}

/// Garde `components` si aucune entité n'a encore le même jeu de composants.
fn push_new(seen: &mut BTreeSet<Vec<String>>, found: &mut Vec<Components>, components: Components) {
    if seen.insert(components.keys().cloned().collect()) {
        found.push(components);
    }
}

/// Un exemple de chaque composant : ceux des scènes du dépôt, sinon le plus petit possible.
/// Les valeurs par défaut absentes du fichier sont écrites par un aller-retour.
fn samples(target: &mut impl Target, root: &Path) -> Vec<Components> {
    let mut files = Vec::new();
    scene_files(&root.join("assets"), &mut files);
    scene_files(&root.join("examples"), &mut files);
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    for file in files {
        let scene: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        for entity in scene["entities"].as_array().into_iter().flatten() {
            if let Some(components) = entity["components"].as_object() {
                push_new(&mut seen, &mut found, components.clone());
            }
        }
    }
    let extra: Vec<Components> = target
        .extra_samples()
        .into_iter()
        .chain(joints())
        .chain(liquids())
        .chain(gases())
        .chain(broken())
        .collect();
    for sample in &extra {
        if let Err(e) = load(target.engine(), sample) {
            panic!("exemple refusé : {e}\n{}", json!(sample));
        }
    }
    let known: BTreeSet<String> = extra.iter().flat_map(|c| c.keys().cloned()).collect();
    found.extend(extra);
    let mut unknown = Vec::new();
    for name in target.engine().registry.names() {
        let Some(value) = smallest(target.engine(), name) else {
            if !known.contains(name) {
                unknown.push(name);
            }
            continue;
        };
        for around in [
            json!({}),
            json!({"Transform": {"translation": [0, 0]}}),
            json!({"Transform3d": {"translation": [0, 1, 0]}}),
        ] {
            let mut components = around.as_object().unwrap().clone();
            components
                .entry(name.to_owned())
                .or_insert_with(|| value.clone());
            push_new(&mut seen, &mut found, components);
        }
    }
    if !unknown.is_empty() {
        eprintln!("composants sans exemple : {}", unknown.join(", "));
    }
    found
        .into_iter()
        .filter_map(|components| {
            let engine = target.engine();
            load(engine, &components).ok()?;
            let text = se_core::scene_to_string(&mut engine.world, &engine.registry).ok()?;
            let scene: Value = serde_json::from_str(&text).ok()?;
            scene["entities"][0]["components"].as_object().cloned()
        })
        .collect()
}

/// Un corps mobile et son articulation, de chaque genre, avec tous les réglages permis.
fn joints() -> impl Iterator<Item = Components> {
    let options = json!({
        "fixed": { "break_force": 500 },
        "hinge": { "limits": [-90, 90], "motor": { "speed": 90, "position": 10, "max_force": 50 } },
        "slider": { "limits": [0, 1], "friction": 2, "collide": true },
        "ball": { "rest": [0, 10, 0] },
        "spring": { "length": 1, "stiffness": 20, "damping": 1 },
        "rope": { "length": 1, "motor": { "speed": -1 } },
    });
    let kinds = options.as_object().unwrap().clone();
    kinds.into_iter().flat_map(|(kind, options)| {
        [("3d", json!([1, 0, 0])), ("", json!([1, 0]))]
            .into_iter()
            // Pas de rotule en 2D.
            .filter(|(d, _)| kind != "ball" || *d == "3d")
            .map(|(d, at)| {
                let list = if d == "3d" { "Joints3d" } else { "Joints2d" };
                let mut joint = json!({ "kind": kind, "anchor": at, "to_anchor": at });
                let map = joint.as_object_mut().unwrap();
                map.extend(options.as_object().unwrap().clone());
                let sample = json!({
                    "Transform": { "translation": [0, 0] },
                    "Transform3d": { "translation": [0, 1, 0] },
                    format!("RigidBody{d}"): {},
                    list: { "links": [joint] },
                });
                sample.as_object().unwrap().clone()
            })
            .collect::<Vec<_>>()
    })
}

/// Une cuve à deux liquides qui se vide, un lac qui coule et un objet mouillé qui flotte.
fn liquids() -> impl Iterator<Item = Components> {
    let at = json!({ "translation": [0, 1, 0] });
    [
        json!({ "Transform3d": at, "LiquidTank": { "size": [1, 1, 1],
            "layers": [{ "liquid": "water", "volume": 0.4 },
                       { "liquid": "sunflower_oil", "volume": 0.2 }],
            "outlet": { "diameter": 0.02, "length": 0.1, "height": 0.1, "into": 2 } } }),
        json!({ "Transform3d": at, "Water": { "size": [20, 20], "flow": [1, 0], "depth": 3,
            "color": [0.1, 0.2, 0.3] } }),
        json!({ "Transform3d": at, "RigidBody3d": {}, "WetFilm": { "liquid": "honey", "seconds": 5 },
            "Collider3d": { "shape": { "box": { "half_extents": [0.2, 0.2, 0.2] } } } }),
    ]
    .into_iter()
    .map(|sample| sample.as_object().unwrap().clone())
}

/// Un réservoir qui fuit, sa fuite, un ballon, un vérin et une charge.
fn gases() -> impl Iterator<Item = Components> {
    let at = json!({ "translation": [0, 1, 0] });
    let slider = json!({ "links": [{ "kind": "slider", "axis": [0, 1, 0], "limits": [0, 0.3] }] });
    [
        json!({ "Transform3d": at, "GasVolume": { "size": [1, 1, 1], "shape": "cylinder",
            "contents": [{ "gas": "air", "mass": 5 }, { "gas": "propane", "mass": 0.2 }],
            "temperature": 300, "heating": 100, "pressure": 5e5,
            "shell": { "material": "steel", "thickness": 0.003 },
            "flame": { "burnt": 0.1, "yield_share": 0.8, "expansion": 7 } } }),
        json!({ "Transform3d": at, "RigidBody3d": {},
            "Collider3d": { "shape": { "sphere": { "radius": 0.5 } }, "density": 0.3 },
            "GasVolume": { "size": [1, 1, 1], "shape": "sphere", "flexible": true,
                "contents": [{ "gas": "helium_gas", "mass": 0.05 }] } }),
        json!({ "Transform3d": at, "GasVolume": { "size": [1, 1, 1] }, "GasLink": { "from": 1,
            "diameter": 0.1, "length": 1, "open": 0.5,
            "pump": { "flow": 0.1, "max_pressure": 1e5 } } }),
        json!({ "Transform3d": at, "RigidBody3d": {}, "Joints3d": slider,
            "Collider3d": { "shape": { "box": { "half_extents": [0.2, 0.2, 0.2] } } },
            "GasPiston": { "diameter": 0.05, "rod": 0.02, "stroke": 0.3, "pressure": 6e5,
                "flow": 0.001, "drive": 1 } }),
        json!({ "Transform3d": at, "GasVolume": { "size": [1, 1, 1],
            "contents": [{ "gas": "air", "mass": 5 }] }, "GasBlast": { "tnt": 1 } }),
    ]
    .into_iter()
    .map(|sample| sample.as_object().unwrap().clone())
}

/// Un mur brisé, une caisse creuse en morceaux et un coussin.
fn broken() -> impl Iterator<Item = Components> {
    let at = json!({ "translation": [0, 1, 0] });
    let whole = json!({ "box": { "half_extents": [1, 1, 0.1] } });
    let rubble = |shell: Value| {
        json!({ "shape": whole, "offset": [0, 0, 0], "pieces": 12, "origin": [0.1, 0.1, 0],
            "seed": 3, "shell": shell, "anchors": "bottom", "strength": 1, "joint": 0.5,
            "density": 2000, "friction": 0.6, "broken_at": 1, "tint": [1, 1, 1, 1],
            "movable": true })
    };
    [
        json!({ "Transform3d": at, "Rubble": rubble(json!(null)), "RubbleShards": { "loose": [
            { "shard": 2, "position": [0, 2, 0], "rotation": [0, 0, 0, 1],
              "velocity": [1, 0, 0], "spin": [0, 1, 0], "resting": false }], "gone": [3] } }),
        json!({ "Transform3d": at, "Rubble": rubble(json!(0.02)) }),
        json!({ "Transform3d": at, "RealMaterial": { "material": "flexible_foam" },
            "SoftBody": { "shape": whole, "cells": 4, "young": 0.1, "poisson": 0.3,
                "density": 40, "friction": 0.5, "damping": 0.2, "strength": 1, "pinned": false } }),
    ]
    .into_iter()
    .map(|sample| sample.as_object().unwrap().clone())
}

/// Boule d'acier en chute libre, loin de l'entité étudiée : même un ouragan ne la porte pas.
const WITNESS: &str = "témoin";

/// Le témoin tombe comme si de rien n'était : une valeur absurde ailleurs n'a pas gagné tout
/// le monde physique.
fn witness_falls(engine: &mut Engine, ticks: u16) -> bool {
    let fallen = 5.0 * (f32::from(ticks + 2) / 20.0).powi(2);
    let world = &mut engine.world;
    let mut query = world.query::<(&se_ecs::Name, &se_ecs::Transform3d)>();
    let mut found = query.iter(world).filter(|(n, _)| n.0 == WITNESS);
    found.next().is_some_and(|(_, t)| {
        t.translation.is_finite() && (499.0 - fallen..500.0).contains(&t.translation.y)
    })
}

/// L'entité étudiée, une voisine et le témoin.
fn load(engine: &mut Engine, components: &Components) -> Result<(), String> {
    let mut neighbour = json!({ "Name": "voisin", "Transform": {"translation": [1.0, 0.0]},
        "Transform3d": {"translation": [1.0, 1.0, 0.0]} });
    // Un liquide ne calcule presque rien si aucun objet n'y trempe.
    if ["LiquidTank", "Water"]
        .iter()
        .any(|c| components.contains_key(*c))
    {
        neighbour["Transform3d"] = components.get("Transform3d").cloned().unwrap_or_default();
        neighbour["RigidBody3d"] = json!({});
        neighbour["Collider3d"] =
            json!({"shape": {"cylinder": {"half_height": 0.2, "radius": 0.1}}, "density": 500});
    }
    let scene = json!({ "version": se_core::SCENE_VERSION, "entities": [
        { "components": components },
        { "components": neighbour },
        { "components": { "Name": WITNESS, "Transform3d": {"translation": [60.0, 500.0, 60.0]},
            "RigidBody3d": {}, "Collider3d": {"shape": {"sphere": {"radius": 0.5}}, "density": 8000} } },
    ]});
    se_core::load_scene_str(
        &mut engine.world,
        &engine.registry,
        &scene.to_string(),
        "valeurs extrêmes",
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Essaie toutes les valeurs dans tous les nombres. `SE_EXTREMES_COMPOSANT=<nom>` limite à un
/// composant, `SE_EXTREMES_TICKS=40` joue chaque cas plus longtemps, `SE_EXTREMES_VERBEUX=1`
/// écrit chaque cas avant de l'essayer.
pub fn check(target: impl Target) {
    check_part(target, 0, 1);
}

/// Un champ sur `parts`, à partir du `part`-ième : les parties se jouent en même temps.
pub fn check_part(mut target: impl Target, part: usize, parts: usize) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let only = std::env::var("SE_EXTREMES_COMPOSANT").ok();
    let ticks = std::env::var("SE_EXTREMES_TICKS")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(3_u16);
    let mut tried = BTreeSet::new();
    let mut failures = Vec::new();
    let (mut cases, mut accepted) = (0_u32, 0_u32);
    for sample in samples(&mut target, &root) {
        for (component, value) in &sample {
            if only.as_ref().is_some_and(|o| o != component) {
                continue;
            }
            // Les réglages d'une voiture et d'un avion passent par un calcul différent, ceux
            // d'une charnière et d'une corde aussi.
            let kind = value
                .pointer("/params/kind")
                .or_else(|| value.pointer("/links/0/kind"))
                .map_or_else(String::new, |k| format!(" ({k})"));
            let mut paths = Vec::new();
            numbers(value, "", &mut paths);
            for path in paths {
                // Un même champ n'est essayé que dans la première entité qui le porte.
                if !tried.insert(format!("{component}{kind}{path}")) {
                    continue;
                }
                if tried.len() % parts != part {
                    continue;
                }
                let whole = value
                    .pointer(&path)
                    .is_some_and(|v| v.is_u64() || v.is_i64());
                let mut tried_values = extremes().to_vec();
                if whole {
                    tried_values.extend(whole_extremes());
                }
                for extreme in tried_values {
                    let mut changed = sample.clone();
                    let Some(leaf) = changed
                        .get_mut(component)
                        .and_then(|c| c.pointer_mut(&path))
                    else {
                        continue;
                    };
                    *leaf = extreme.clone();
                    let case = format!("{component}{path} = {extreme}");
                    if std::env::var_os("SE_EXTREMES_VERBEUX").is_some() {
                        eprintln!("{case}");
                    }
                    cases += 1;
                    let start = Instant::now();
                    let mut loaded = false;
                    let outcome = catch_unwind(AssertUnwindSafe(|| {
                        loaded = load(target.engine(), &changed).is_ok();
                        if loaded {
                            target.loaded();
                            for _ in 0..ticks {
                                target.tick();
                            }
                        }
                    }));
                    let took = start.elapsed();
                    accepted += u32::from(loaded);
                    if outcome.is_err() {
                        failures.push(format!("panique : {case}"));
                        target = target.fresh();
                    } else if let Some(fault) = target.engine().take_new_faults().first() {
                        // Phase 111 : une panique arrête le système au lieu de remonter ici.
                        failures.push(format!("{fault} : {case}"));
                        target = target.fresh();
                    } else if loaded && !witness_falls(target.engine(), ticks) {
                        failures.push(format!("le témoin ne tombe plus : {case}"));
                        target = target.fresh();
                    } else if took > Duration::from_secs(5) {
                        failures.push(format!("{} s : {case}", took.as_secs()));
                        target = target.fresh();
                    }
                }
            }
        }
    }
    eprintln!("{cases} cas, dont {accepted} scènes acceptées");
    assert!(
        only.is_some() || accepted > 1000 / parts as u32,
        "{accepted} scènes acceptées seulement"
    );
    assert!(
        failures.is_empty(),
        "{} échec(s) sur {cases} cas :\n{}",
        failures.len(),
        failures.join("\n")
    );
}
