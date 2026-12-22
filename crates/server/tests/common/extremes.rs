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
    let extra = target.extra_samples();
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

/// L'entité étudiée et une voisine.
fn load(engine: &mut Engine, components: &Components) -> Result<(), String> {
    let scene = json!({ "version": se_core::SCENE_VERSION, "entities": [
        { "components": components },
        { "components": { "Name": "voisin", "Transform": {"translation": [1.0, 0.0]},
            "Transform3d": {"translation": [1.0, 1.0, 0.0]} } },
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
/// composant, `SE_EXTREMES_VERBEUX=1` écrit chaque cas avant de l'essayer.
pub fn check(mut target: impl Target) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let only = std::env::var("SE_EXTREMES_COMPOSANT").ok();
    let mut tried = BTreeSet::new();
    let mut failures = Vec::new();
    let mut cases = 0_u32;
    for sample in samples(&mut target, &root) {
        for (component, value) in &sample {
            if only.as_ref().is_some_and(|o| o != component) {
                continue;
            }
            // Les réglages d'une voiture et d'un avion passent par un calcul différent.
            let kind = value
                .pointer("/params/kind")
                .map_or_else(String::new, |k| format!(" ({k})"));
            let mut paths = Vec::new();
            numbers(value, "", &mut paths);
            for path in paths {
                // Un même champ n'est essayé que dans la première entité qui le porte.
                if !tried.insert(format!("{component}{kind}{path}")) {
                    continue;
                }
                for extreme in extremes() {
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
                    let outcome = catch_unwind(AssertUnwindSafe(|| {
                        if load(target.engine(), &changed).is_ok() {
                            target.loaded();
                            for _ in 0..3 {
                                target.tick();
                            }
                        }
                    }));
                    let took = start.elapsed();
                    if outcome.is_err() {
                        failures.push(format!("panique : {case}"));
                        target = target.fresh();
                    } else if let Some(fault) = target.engine().take_new_faults().first() {
                        // Phase 111 : une panique arrête le système au lieu de remonter ici.
                        failures.push(format!("{fault} : {case}"));
                        target = target.fresh();
                    } else if took > Duration::from_secs(5) {
                        failures.push(format!("{} s : {case}", took.as_secs()));
                        target = target.fresh();
                    }
                }
            }
        }
    }
    assert!(only.is_some() || cases > 1000, "{cases} cas seulement");
    assert!(
        failures.is_empty(),
        "{} échec(s) sur {cases} cas :\n{}",
        failures.len(),
        failures.join("\n")
    );
}
