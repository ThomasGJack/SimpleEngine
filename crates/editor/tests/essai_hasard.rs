//! Les mêmes gestes au hasard, faits pendant une partie puis gardés, ou faits sans jouer : la scène
//! doit finir pareille. `SE_GRAINE=<n>` rejoue une seule suite, `SE_SUITES=<n>` en joue davantage.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::time::Duration;

use editor::moving::Change;
use editor::state::EditorState;
use glam::{DVec3, Vec3};
use se_command::{Command, EntityId};
use se_ecs::Transform3d;
use serde_json::{Value, json};

/// Tirage simple et toujours pareil.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % sides
    }
}

/// Un geste, qui désigne les objets par leur nom : leur numéro change d'une scène à l'autre.
#[derive(Debug, Clone)]
enum Gesture {
    Create(String, Option<String>, [i32; 3]),
    Delete(String),
    Move(String, [i32; 3]),
    Turn(String, i32),
    Grow(String),
    Attach(String, Option<String>),
    Paint(String, i32),
    Strip(String),
    Together(Vec<Gesture>),
    Undo,
    Redo,
    Copy(String),
    Group(String, String, String),
}

fn gestures(seed: u64) -> Vec<Gesture> {
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut names: Vec<String> = ["A", "B", "C", "D", "E"].map(str::to_owned).to_vec();
    let mut out = Vec::new();
    for k in 0..4 + dice.roll(14) {
        let one = |dice: &mut Dice, names: &mut Vec<String>, k: usize| {
            let name = names[dice.roll(names.len())].clone();
            let other = names[dice.roll(names.len())].clone();
            let by = [0, 1, 2].map(|_| dice.roll(9) as i32 - 4);
            match dice.roll(13) {
                0 | 1 => {
                    let new = format!("N{k}");
                    names.push(new.clone());
                    Gesture::Create(new, (dice.roll(2) == 0).then_some(other), by)
                }
                2 => Gesture::Delete(name),
                3 | 4 => Gesture::Move(name, by),
                5 => Gesture::Turn(name, 30 * (1 + dice.roll(5) as i32)),
                6 => Gesture::Grow(name),
                7 | 8 => Gesture::Attach(name, Some(other)),
                9 => Gesture::Attach(name, None),
                10 => Gesture::Paint(name, dice.roll(5) as i32),
                11 => Gesture::Strip(name),
                _ => Gesture::Move(other, by),
            }
        };
        out.push(match dice.roll(12) {
            0 | 1 => Gesture::Undo,
            2 => Gesture::Redo,
            3 if dice.roll(2) == 0 => Gesture::Copy(names[dice.roll(names.len())].clone()),
            3 => {
                let pair = [0, 1].map(|_| names[dice.roll(names.len())].clone());
                let new = format!("G{k}");
                names.push(new.clone());
                let [a, b] = pair;
                Gesture::Group(a, b, new)
            }
            4 => Gesture::Together(vec![
                one(&mut dice, &mut names, 100 + 2 * k),
                one(&mut dice, &mut names, 101 + 2 * k),
            ]),
            _ => one(&mut dice, &mut names, k),
        });
    }
    out
}

fn open(tag: &str, seed: u64) -> EditorState {
    let dir = std::env::temp_dir().join(format!("se_hasard_{tag}_{seed}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    let mut state = EditorState::new(dir.clone(), dir.join("mcp.toml")).unwrap();
    for (name, parent, at) in [
        ("A", None, [0, 1, 0]),
        ("B", Some("A"), [2, 1, 0]),
        ("C", Some("B"), [2, 3, 1]),
        ("D", None, [-4, 0, 2]),
        ("E", None, [5, 5, 5]),
    ] {
        let gesture = Gesture::Create(name.to_owned(), parent.map(str::to_owned), at);
        assert!(play(&mut state, &gesture));
    }
    state.scene_path = Some(dir.join("scenes/essai.sescene"));
    state.save_scene();
    state
}

fn command(state: &mut EditorState, gesture: &Gesture) -> Option<Command> {
    let id = |state: &mut EditorState, name: &String| state.id_by_name(name);
    let set = |id: EntityId, name: &str, value: Value| Command::SetComponent {
        id,
        name: name.to_owned(),
        value,
    };
    Some(match gesture {
        Gesture::Create(name, parent, at) => {
            let mut components = json!({
                "Name": name,
                "Transform3d": { "translation": at },
            });
            if let Some(parent) = parent {
                components["Parent"] = json!({ "id": id(state, parent)?.0 });
            }
            Command::CreateEntity {
                id: None,
                components: serde_json::from_value(components).unwrap(),
                scene_order: None,
            }
        }
        Gesture::Delete(name) => Command::DeleteEntity {
            id: id(state, name)?,
        },
        Gesture::Attach(name, Some(parent)) => set(
            id(state, name)?,
            "Parent",
            json!({ "id": id(state, parent)?.0 }),
        ),
        Gesture::Attach(name, None) => Command::RemoveComponent {
            id: id(state, name)?,
            name: "Parent".to_owned(),
        },
        Gesture::Paint(name, shade) => set(
            id(state, name)?,
            "Material3d",
            json!({ "roughness": f64::from(*shade) * 0.2 }),
        ),
        Gesture::Strip(name) => Command::RemoveComponent {
            id: id(state, name)?,
            name: "Material3d".to_owned(),
        },
        Gesture::Move(name, at) => set(
            id(state, name)?,
            "Transform3d",
            json!({ "translation": at }),
        ),
        Gesture::Together(list) => Command::Batch {
            label: "ensemble".to_owned(),
            commands: list.iter().filter_map(|g| command(state, g)).collect(),
        },
        _ => return None,
    })
}

/// Joue un geste. Rend `true` s'il a changé quelque chose.
fn play(state: &mut EditorState, gesture: &Gesture) -> bool {
    let change = match gesture {
        // Rien à annuler ensuite : le geste ne compte pas.
        Gesture::Move(_, [0, 0, 0]) => return false,
        Gesture::Move(_, by) => Change {
            by: DVec3::from(by.map(f64::from)),
            ..Change::default()
        },
        Gesture::Turn(_, degrees) => Change {
            turn: *degrees as f32,
            ..Change::default()
        },
        Gesture::Grow(_) => Change {
            scale: Vec3::new(1.5, 1.0, 1.0),
            ..Change::default()
        },
        Gesture::Copy(name) => {
            let Some(id) = state.id_by_name(name) else {
                return false;
            };
            // Les copies des enfants gardent leur nom, qui ne dirait plus de qui il s'agit.
            let entity = state.entity(id).unwrap();
            if !se_ecs::descendants_of(&state.engine.world, entity).is_empty() {
                return false;
            }
            return !state.duplicate(&[id], 1, DVec3::X).is_empty();
        }
        Gesture::Group(a, b, name) => {
            let (Some(a), Some(b)) = (state.id_by_name(a), state.id_by_name(b)) else {
                return false;
            };
            return state.group(&[a, b], name).is_ok();
        }
        _ => {
            return command(state, gesture).is_some_and(|c| state.execute(c).is_some());
        }
    };
    let (Gesture::Move(name, _) | Gesture::Turn(name, _) | Gesture::Grow(name)) = gesture else {
        return false;
    };
    let Some(id) = state.id_by_name(name) else {
        return false;
    };
    state.change_places(&[id], &change, "bouger") > 0
}

/// La scène, sans les numéros : composants de chaque objet, liens donnés par leur nom.
fn scene(state: &mut EditorState) -> BTreeMap<String, Value> {
    let world = &mut state.engine.world;
    let mut query = world.query::<(se_ecs::entity::Entity, &EntityId)>();
    let all: Vec<_> = query.iter(world).map(|(e, id)| (e, *id)).collect();
    let registry = state.engine.registry.clone();
    let mut names = BTreeMap::new();
    let mut parts = Vec::new();
    for (entity, id) in all {
        let components = registry
            .serialize_entity(&state.engine.world, entity)
            .unwrap();
        let name = components
            .get("Name")
            .and_then(Value::as_str)
            .map_or_else(|| format!("#{id}"), str::to_owned);
        names.insert(id.0, name.clone());
        parts.push((name, components));
    }
    parts
        .into_iter()
        .map(|(name, components)| {
            let mut value = serde_json::to_value(components).unwrap();
            if let Some(id) = value.pointer("/Parent/id").and_then(Value::as_u64) {
                value["Parent"]["id"] = json!(names.get(&id));
            }
            (name, value)
        })
        .collect()
}

/// Premier écart entre deux valeurs, arrondis mis à part.
fn gap(path: &str, a: &Value, b: &Value) -> Option<String> {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            ((x - y).abs() > 1e-3 * x.abs().max(1.0)).then(|| format!("{path} : {x} et {y}"))
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            // Des angles différents peuvent donner la même rotation.
            if path.ends_with("/rotation") {
                let turn = |v: &Value| {
                    let place = serde_json::from_value::<Transform3d>(json!({ "rotation": v }));
                    place.unwrap().quat()
                };
                let same = turn(a).dot(turn(b)).abs() > 0.9999;
                return (!same).then(|| format!("{path} : {a} et {b}"));
            }
            (x.iter().zip(y).enumerate()).find_map(|(i, (x, y))| gap(&format!("{path}/{i}"), x, y))
        }
        (Value::Object(x), Value::Object(y)) => x.keys().chain(y.keys()).find_map(|k| {
            let none = &Value::Null;
            gap(
                &format!("{path}/{k}"),
                x.get(k).unwrap_or(none),
                y.get(k).unwrap_or(none),
            )
        }),
        _ => (a != b).then(|| format!("{path} : {a} et {b}")),
    }
}

/// Joue la suite. `playing` : pendant une partie, gardée ensuite.
fn run(seed: u64, list: &[Gesture], playing: bool) -> BTreeMap<String, Value> {
    let mut state = open(if playing { "partie" } else { "calme" }, seed);
    if playing {
        state.play();
    }
    let (mut done, mut undone) = (0, 0);
    for gesture in list {
        match gesture {
            Gesture::Undo if done > 0 => {
                state.undo();
                (done, undone) = (done - 1, undone + 1);
            }
            Gesture::Redo if undone > 0 => {
                state.redo();
                (done, undone) = (done + 1, undone - 1);
            }
            Gesture::Undo | Gesture::Redo => {}
            _ => {
                if play(&mut state, gesture) {
                    (done, undone) = (done + 1, 0);
                }
            }
        }
        if playing {
            state.update(Duration::from_millis(50));
        }
    }
    if playing {
        state.stop();
        let before = scene(&mut state);
        let changes = state.play_changes();
        if std::env::var_os("SE_GRAINE").is_some() {
            eprintln!("{changes:#?}");
        }
        if let Err(why) = state.keep_play_changes(|_| true) {
            panic!("graine {seed} : {why}\n{changes:#?}\n{list:#?}");
        }
        let after = scene(&mut state);
        if before != after {
            state.undo();
            let back = scene(&mut state);
            let gap = gap("", &json!(before), &json!(back));
            assert!(
                gap.is_none(),
                "graine {seed}, annulation : {gap:?}\n{list:#?}"
            );
            state.redo();
        }
    }
    let scene = scene(&mut state);
    if let Some(dir) = state.scene_path.as_ref().and_then(|p| p.parent()?.parent()) {
        let _ = std::fs::remove_dir_all(dir);
    }
    scene
}

#[test]
fn gestures_kept_from_a_game_give_the_same_scene_as_without_playing() {
    let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let seeds = match number("SE_GRAINE") {
        Some(seed) => seed..seed + 1,
        None => 1..1 + number("SE_SUITES").unwrap_or(25),
    };
    let mut wrong = Vec::new();
    for seed in seeds {
        let list = gestures(seed);
        let (calm, played) = (run(seed, &list, false), run(seed, &list, true));
        if let Some(gap) = gap("", &json!(calm), &json!(played)) {
            wrong.push(format!("graine {seed} : {gap} ({} gestes)", list.len()));
            if number("SE_GRAINE").is_some() {
                eprintln!("{list:#?}");
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "sans jouer, puis en jouant :\n{}",
        wrong.join("\n")
    );
}
