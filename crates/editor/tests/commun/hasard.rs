//! Modifications au hasard d'une scène, par les mêmes chemins que l'interface et l'IA.

#![allow(dead_code)]

use editor::state::{EditorState, ObjectKind};
use serde_json::{Value, json};

pub fn shot(state: &mut EditorState) -> Value {
    let world = &mut state.engine.world;
    json!(se_command::world_snapshot(world, &state.engine.registry).unwrap())
}

/// Premiers endroits où deux scènes diffèrent.
pub fn gaps(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
    gaps_beyond(a, b, 0.0, path, out);
}

/// Comme [`gaps`], en acceptant entre deux nombres un écart d'arrondi.
pub fn gaps_beyond(a: &Value, b: &Value, tolerance: f64, path: &str, out: &mut Vec<String>) {
    if a == b || out.len() > 4 {
        return;
    }
    if let (Value::Object(x), Value::Object(y)) = (a, b) {
        let keys: std::collections::BTreeSet<_> = x.keys().chain(y.keys()).collect();
        for k in keys {
            let path = format!("{path}/{k}");
            match (x.get(k), y.get(k)) {
                (Some(p), Some(q)) => gaps_beyond(p, q, tolerance, &path, out),
                (Some(p), None) => out.push(format!("{path} perdu ({p:.200})")),
                (_, q) => out.push(format!("{path} apparu ({:.200})", q.unwrap())),
            }
        }
        return;
    }
    if let (Value::Array(x), Value::Array(y)) = (a, b)
        && x.len() == y.len()
    {
        for (k, (p, q)) in x.iter().zip(y).enumerate() {
            gaps_beyond(p, q, tolerance, &format!("{path}/{k}"), out);
        }
        return;
    }
    if let (Some(x), Some(y)) = (a.as_f64(), b.as_f64())
        && (x - y).abs() <= tolerance * x.abs().max(1.0)
    {
        return;
    }
    out.push(format!("{path} : {a:.120} → {b:.120}"));
}

/// Tirages reproductibles (xorshift).
pub struct Rng(pub u64);

impl Rng {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from((self.0 >> 11) % n.max(1) as u64).unwrap()
    }

    pub fn coord(&mut self) -> f64 {
        self.below(200) as f64 / 10.0 - 10.0
    }
}

fn tool(state: &mut EditorState, name: &str, args: Value) -> Result<String, String> {
    state.run_tool(name, args).map(|out| match out.first() {
        Some(se_mcp::ToolContent::Text(t)) => t.clone(),
        _ => String::new(),
    })
}

/// Composants posés au hasard, avec des valeurs qui marchent.
fn component(rng: &mut Rng) -> (&'static str, Value) {
    let all = [
        ("PointLight", json!({ "intensity": 3 })),
        ("RigidBody3d", json!({})),
        ("Health", json!({ "current": 50, "max": 100 })),
        ("Heat", json!({})),
        ("RealMaterial", json!({ "material": "bois" })),
        ("Name", json!(format!("objet {}", rng.below(5)))),
        ("Water", json!({ "size": [5, 5] })),
        ("SmokeFire", json!({})),
        ("UiLabel", json!({ "text": "a", "position": [1, 2] })),
    ];
    all[rng.below(all.len())].clone()
}

/// Une modification au hasard, par les mêmes chemins que l'interface et l'IA. Un refus est
/// permis (objet déjà supprimé par un autre) : seul compte ce que la scène devient.
pub fn edit(state: &mut EditorState, rng: &mut Rng) -> String {
    let ids = se_command::existing_ids(&mut state.engine.world);
    let pick = |rng: &mut Rng| ids.get(rng.below(ids.len())).copied();
    let id = pick(rng);
    if ids.len() < 4 || rng.below(9) == 0 {
        let kinds = [
            ObjectKind::Cube,
            ObjectKind::Light,
            ObjectKind::Square,
            ObjectKind::Text,
        ];
        let at = glam::Vec3::new(rng.coord() as f32, 1.0, rng.coord() as f32);
        state.create_object(kinds[rng.below(kinds.len())], at);
        return "créer".to_owned();
    }
    let id = id.unwrap();
    state.selected = Some(id);
    match rng.below(9) {
        0 => {
            let args = json!({ "id": id.0, "confirm": true });
            format!("supprimer {id} : {:?}", tool(state, "delete_entity", args))
        }
        1 => {
            state.duplicate_selected();
            format!("dupliquer {id}")
        }
        2 | 3 => {
            let (name, value) = component(rng);
            let args = json!({ "id": id.0, "name": name, "value": value });
            format!("{name} sur {id} : {:?}", tool(state, "set_component", args))
        }
        4 => {
            let name = match rng.below(5) {
                0 => "Transform3d",
                1 => "Parent",
                _ => component(rng).0,
            };
            state.component_on_selection(name, None);
            format!("retirer {name} de {id}")
        }
        5 => {
            let parent = pick(rng).unwrap();
            let args = json!({ "id": id.0, "parent": parent.0 });
            format!(
                "{id} attaché à {parent} : {:?}",
                tool(state, "attach_entity", args)
            )
        }
        6 => {
            let args = json!({ "id": id.0 });
            format!("détacher {id} : {:?}", tool(state, "detach_entity", args))
        }
        _ => {
            let place = json!({ "translation": [rng.coord(), rng.coord(), rng.coord()] });
            let args = json!({ "id": id.0, "name": "Transform3d", "value": place });
            format!("déplacer {id} : {:?}", tool(state, "set_component", args))
        }
    }
}

pub fn seeds(default: u64) -> std::ops::Range<u64> {
    let read = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    match read("SE_CHASSE_GRAINE") {
        Some(seed) => seed..seed + 1,
        None => 1..1 + read("SE_CHASSE_SUITES").unwrap_or(default),
    }
}
