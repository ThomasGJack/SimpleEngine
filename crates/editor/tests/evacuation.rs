//! Phase 203 : « remplis le stade puis déclenche l'alarme », dans l'éditeur, filmé en 3D.
//!
//! `SE_CAPTURES=<dossier>` garde la vidéo et des images, pour les regarder.

#![allow(clippy::unwrap_used)]

mod commun;

use commun::Bench;
use se_mcp::ToolContent;
use serde_json::{Value, json};

fn report(parts: &[ToolContent]) -> Value {
    parts
        .iter()
        .rev()
        .find_map(|p| match p {
            ToolContent::Json(v) => Some(v.clone()),
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            ToolContent::Png(_) => None,
        })
        .unwrap()
}

#[test]
fn a_stadium_empties_on_film() {
    let mut bench = Bench::new("vide");
    let keep = |bench: &mut Bench, name: &str, eye: [f32; 3], look: [f32; 3]| {
        let Some(dir) = std::env::var_os("SE_CAPTURES") else {
            return;
        };
        let shot = json!({ "width": 1280, "height": 720, "eye": eye, "look_at": look });
        for part in bench.tool("screenshot", shot) {
            if let ToolContent::Png(png) = part {
                std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), png)
                    .unwrap();
            }
        }
    };
    bench.tool("new_scene", json!({ "confirm": true }));
    bench.tool("crowd_venue", json!({ "kind": "stadium" }));
    bench.tool("crowd_fill", json!({ "count": 600, "guides": 4 }));
    // Partie lancée : l'essai s'y joue et ne revient pas en arrière.
    bench.tool("step", json!({ "count": 1 }));
    // Une première partie de l'évacuation, puis la fin filmée.
    let first = bench.tool("crowd_evacuate", json!({ "seconds": 25 }));
    assert!(report(&first)["total_s"].is_null(), "il en reste à 25 s");
    keep(&mut bench, "stade_3d", [18.0, 14.0, 22.0], [0.0, 0.0, -8.0]);
    keep(&mut bench, "porte_3d", [3.5, 3.2, -9.0], [0.0, 0.8, -16.0]);
    let film = bench.tool("crowd_evacuate", json!({ "seconds": 10, "view": "3d" }));
    let film = report(&film);
    assert!(film["video"]["frames"].as_u64().unwrap() > 5, "{film}");
}

#[test]
fn a_trial_in_the_editor_leaves_people_in_place() {
    let mut bench = Bench::new("vide");
    bench.tool("new_scene", json!({ "confirm": true }));
    let ask = json!({ "venue": "room", "people": 60 });
    let first = report(&bench.tool("crowd_evacuate", ask.clone()));
    assert!(first["total_s"].as_f64().is_some(), "{first}");
    // Le lieu et les gens restent, l'alarme n'a pas sonné : le même essai donne le même temps.
    let again = report(&bench.tool("crowd_evacuate", ask));
    assert_eq!(first["people"], again["people"]);
    assert_eq!(first["total_s"], again["total_s"]);
}
