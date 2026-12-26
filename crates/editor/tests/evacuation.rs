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
    // Une première partie de l'évacuation, puis la fin filmée.
    let first = bench.tool("crowd_evacuate", json!({ "seconds": 25 }));
    assert!(report(&first)["total_s"].is_null(), "il en reste à 25 s");
    keep(&mut bench, "stade_3d", [18.0, 14.0, 22.0], [0.0, 0.0, -8.0]);
    keep(&mut bench, "porte_3d", [3.5, 3.2, -9.0], [0.0, 0.8, -16.0]);
    let film = bench.tool("crowd_evacuate", json!({ "seconds": 10, "view": "3d" }));
    let film = report(&film);
    assert!(film["video"]["frames"].as_u64().unwrap() > 5, "{film}");
}
