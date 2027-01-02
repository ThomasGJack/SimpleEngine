//! Fiches des technologies (`tech_guide`) : chaque recette est jouée telle quelle, par MCP, dans
//! l'éditeur, puis le jeu tourne une seconde sans erreur.
//!
//! `SE_FICHES_CAPTURES=<dossier>` écrit une image de chaque recette, pour la regarder.

#![allow(clippy::unwrap_used)]

mod commun;

use commun::Bench;
use editor::state::Severity;
use se_debug::blackbox::{Activity, Facts};
use se_debug::{BlackBox, FrameProfile};
use se_mcp::{TECH_GUIDES, TechGuide, ToolContent};
use serde_json::{Value, json};

/// Identifiant rendu par un outil.
fn id_of(content: &[ToolContent]) -> Option<u64> {
    content.iter().find_map(|part| {
        let value = match part {
            ToolContent::Json(v) => v.clone(),
            ToolContent::Text(t) => serde_json::from_str(t).ok()?,
            ToolContent::Png(_) => return None,
        };
        value["id"].as_u64()
    })
}

/// Une seconde de partie vue par la boîte noire : ici aucune fenêtre ne la tient.
fn record_a_second(bench: &mut Bench) {
    let recorder = BlackBox::default();
    recorder.start(None);
    recorder.begin(Activity::Playing, None);
    let image = FrameProfile {
        index: 0,
        start_us: 0.0,
        duration_us: 10_000.0,
        gpu_ms: None,
        scopes: Vec::new(),
    };
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        if recorder.frame(&image, 0.0, None).facts {
            recorder.complete(Facts {
                ram: Some(Vec::new()),
                ..Facts::default()
            });
        }
    }
    bench.state.engine.world.insert_resource(recorder);
}

fn play(guide: &TechGuide) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut bench = Bench::new("vide");
    bench.tool("new_scene", json!({ "confirm": true }));
    if (guide.recipe.iter()).any(|step| step.tool == "performance_report") {
        record_a_second(&mut bench);
    }
    let mut ids: Vec<Option<u64>> = Vec::new();
    for (i, step) in guide.recipe.iter().enumerate() {
        let place = format!("« {} », étape {} ({})", guide.topic, i + 1, step.tool);
        let mut args: Value = serde_json::from_str(step.args).unwrap();
        for value in args.as_object_mut().unwrap().values_mut() {
            let earlier = value
                .as_str()
                .and_then(|v| v.strip_prefix("<id de l'étape "))
                .and_then(|v| v.strip_suffix('>'))
                .map(|n| n.parse::<usize>().unwrap());
            if let Some(n) = earlier {
                match ids[n - 1] {
                    Some(id) => *value = json!(id),
                    None => wrong.push(format!("{place} : l'étape {n} n'a pas rendu d'id")),
                }
            }
        }
        match bench.state.run_tool(step.tool, args) {
            Ok(content) => ids.push(id_of(&content)),
            Err(e) => {
                ids.push(None);
                wrong.push(format!("{place} : {e}"));
            }
        }
    }
    if let Err(e) = bench.state.run_tool("step", json!({ "n": 20 })) {
        wrong.push(format!("« {} », une seconde de jeu : {e}", guide.topic));
    }
    bench.state.update(std::time::Duration::ZERO);
    for line in &bench.state.console {
        if line.severity == Severity::Error {
            wrong.push(format!("« {} », console : {}", guide.topic, line.text));
        }
    }
    if let Some(dir) = std::env::var_os("SE_FICHES_CAPTURES") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let shot = bench.state.run_tool(
            "screenshot",
            json!({ "width": 640, "height": 360, "eye": [8, 5, 14], "look_at": [0, 1.5, 0] }),
        );
        match shot {
            Ok(parts) => {
                for part in &parts {
                    if let ToolContent::Png(png) = part {
                        std::fs::write(dir.join(format!("{}.png", guide.topic)), png).unwrap();
                    }
                }
            }
            Err(e) => wrong.push(format!("« {} », capture : {e}", guide.topic)),
        }
    }
    wrong
}

#[test]
fn every_recipe_works_as_written() {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let wrong = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(guide) =
                    TECH_GUIDES.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let found = play(guide);
                    wrong.lock().unwrap().extend(found);
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
