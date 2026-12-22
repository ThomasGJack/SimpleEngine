//! Chasse aux bugs (phase 107) : une course reçue d'un serveur modifié, ou une scène au tracé
//! absurde, est construite vite ou refusée avec un message. Elle ne fige rien, n'épuise pas la
//! mémoire et n'écrit que dans le dossier des modèles de course.
//!
//! Tirages fixes : un échec se rejoue avec `SE_COURSE_GRAINE=N`.

#![allow(clippy::unwrap_used)]

use std::path::{Component, Path};
use std::time::{Duration, Instant};

use se_race::brief::Brief;
use se_race::layout::generate_nodes;
use se_race::net::Course;
use se_race::project::common_files;
use se_race::state::RaceCamera;
use serde_json::{Value, json};

/// Générateur minuscule (xorshift), suffisant pour des tirages reproductibles.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[(self.next() % items.len() as u64) as usize].clone()
    }
}

/// Valeurs terminales de `value` (chemins JSON).
fn leaves(value: &Value, path: &str, out: &mut Vec<String>) {
    match value {
        Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                leaves(v, &format!("{path}/{i}"), out);
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                leaves(v, &format!("{path}/{k}"), out);
            }
        }
        _ => out.push(path.to_owned()),
    }
}

fn absurd(rng: &mut Rng) -> Value {
    rng.pick(&[
        json!(0),
        json!(-1),
        json!(1e-30),
        json!(5000),
        json!(-1e6),
        json!(1e9),
        json!(3e38),
        json!(-3e38),
        json!(u32::MAX),
        json!(u64::MAX),
        json!("../../hors"),
        json!("x".repeat(3000)),
        json!(null),
        json!(true),
    ])
}

/// Construit la course comme le client, et vérifie ce qui en sort.
fn try_build(course: &Value, case: &str) {
    let Ok(course) = serde_json::from_value::<Course>(course.clone()) else {
        return;
    };
    let start = Instant::now();
    if let Ok((_, mut files)) = course.build() {
        files.extend(common_files(&course.game));
        for (path, _) in &files {
            let inside = Path::new(path)
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
            assert!(inside, "{case} écrit dans « {path} »");
        }
    }
    let took = start.elapsed();
    assert!(took < Duration::from_secs(10), "{case} : {took:?}");
}

#[test]
fn an_absurd_course_is_built_quickly_or_refused() {
    let seed = std::env::var("SE_COURSE_GRAINE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0x171_0001);
    let mut rng = Rng(seed);
    let brief = Brief::from_text("un circuit sur une île avec 4 voitures");
    let game = brief.game.clone();
    let nodes = generate_nodes(&brief.track, &game).unwrap();
    let course = serde_json::to_value(Course::new(game, RaceCamera::default(), &nodes)).unwrap();
    try_build(&course, "la course normale");
    let mut paths = Vec::new();
    leaves(&course, "", &mut paths);
    for round in 0..60 {
        let mut changed = course.clone();
        let mut case = format!("essai {round}");
        for _ in 0..1 + rng.next() % 3 {
            let path = rng.pick(&paths);
            let value = absurd(&mut rng);
            case.push_str(&format!(
                ", {path} = {}",
                value.to_string().chars().take(20).collect::<String>()
            ));
            *changed.pointer_mut(&path).unwrap() = value;
        }
        try_build(&changed, &case);
    }
}
