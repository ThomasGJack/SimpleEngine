//! Phase 200 : « dis cette phrase avec colère puis regrette », par MCP : une réplique, son jeu, un petit
//! film avec le son, et la mesure de l'accord entre la voix et les lèvres.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.assets.clone();
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }
}

fn table(reply: &[ToolContent]) -> Value {
    let texts = reply.iter().filter_map(|c| match c {
        ToolContent::Text(t) => serde_json::from_str(t).ok(),
        _ => None,
    });
    texts.into_iter().next().unwrap()
}

fn session() -> Session {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut engine = Engine::new(20.0).unwrap();
    se_character::install_character(&mut engine).unwrap();
    client::character_view::install_preview(&mut engine.world, assets.clone());
    Session {
        engine,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets,
    }
}

const LINE: &str = "Sors d'ici tout de suite ! Pardon, je ne voulais pas te blesser.";

#[test]
fn a_line_said_with_anger_then_regret() {
    let mut ia = session();
    let made = ia
        .call(
            "figure_create",
            json!({ "description": "homme de 50 ans barbu", "seed": 2 }),
        )
        .unwrap();
    let id = table(&made)["id"].clone();
    for _ in 0..5 {
        ia.engine.tick();
    }
    let said = ia
        .call(
            "lipsync_say",
            json!({ "id": id, "text": LINE, "emotion": "avec colère puis regrette" }),
        )
        .unwrap();
    let said = table(&said);
    assert_eq!(said["language"], "fr", "{said}");
    let felt = said["feelings"].as_array().unwrap();
    assert_eq!(felt[0]["emotion"], "colere", "{said}");
    assert!(
        felt.iter()
            .any(|f| f["emotion"] == "tristesse" && f["at_s"].as_f64().unwrap() > 1.0)
    );

    // Une réplique, une annulation.
    ia.history
        .undo(
            &mut ia.engine.world,
            &ia.engine.registry,
            se_command::CommandSource::Editor,
        )
        .unwrap();
    let world = &mut ia.engine.world;
    let speaking = world.query::<&se_character::LipSync>().iter(world).count();
    let feeling = world
        .query::<&se_character::Expression>()
        .iter(world)
        .count();
    assert_eq!((speaking, feeling), (0, 0));

    // Les erreurs disent ce qui existe.
    let error = ia
        .call(
            "face_muscles",
            json!({ "id": id, "muscles": { "oreille": 1.0 } }),
        )
        .unwrap_err();
    assert!(error.contains("sourire"), "{error}");
    let error = ia
        .call("face_feel", json!({ "id": id, "emotions": "zèle" }))
        .unwrap_err();
    assert!(error.contains("joie"), "{error}");
    ia.call(
        "face_feel",
        json!({ "id": id, "emotions": "un peu de joie", "keep": true }),
    )
    .unwrap();
    ia.call(
        "face_muscles",
        json!({ "id": id, "muscles": { "sourire_g": 0.5 }, "activity": "lecture" }),
    )
    .unwrap();
    let state = table(&ia.call("face_muscles", json!({ "id": id })).unwrap());
    assert_eq!(state["muscles"]["sourire_g"], 0.5, "{state}");
    assert_eq!(state["activity"], "lecture");
}

/// `SE_FILM_DIR` garde la planche.
#[test]
fn a_film_with_sound_measures_the_lips() {
    let dir = std::env::temp_dir().join(format!("se_film_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Le film s'écrit dans les assets du projet : un projet d'essai.
    let mut ia = Session {
        assets: dir.clone(),
        ..session()
    };
    let ask = json!({
        "text": "Pardon, maman.", "emotion": "regrette", "save": "videos/essai.avi",
        "width": 96, "height": 120, "fps": 12,
    });
    let shown = ia.call("face_film", ask.clone()).unwrap();
    let report = table(&shown);
    let ToolContent::Png(board) = &shown[0] else {
        panic!("planche attendue : {report}");
    };
    if let Ok(keep) = std::env::var("SE_FILM_DIR") {
        std::fs::write(Path::new(&keep).join("planche.png"), board).unwrap();
    }
    let image = image::load_from_memory(board).unwrap();
    assert_eq!((image.width(), image.height()), (384, 240));
    let sync = &report["sync"];
    assert!(sync["sounds_measured"].as_u64().unwrap() >= 2, "{sync}");
    assert_eq!(sync["holds"], true, "{sync}");
    let video = std::fs::read(dir.join("videos/essai.avi")).unwrap();
    let info = se_cine::inspect_avi(&video).unwrap();
    assert_eq!((info.width, info.height, info.fps), (96, 120, 12));
    assert_eq!(info.sound_rate, 24_000);
    assert!(f64::from(info.frames) / 12.0 > report["duration"].as_f64().unwrap());
    let error = ia.call("face_film", ask).unwrap_err();
    assert!(error.contains("confirm"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Critère « débutant » : une réplique donnée à un PNJ, par un dialogue ou par une IA, suffit à son visage.
#[test]
fn an_npc_that_receives_a_line_says_it_with_its_face() {
    let mut ia = session();
    let data = ia.assets.join("resources");
    let errors =
        se_gameplay::install(&mut ia.engine, se_gameplay::GameplayConfig::new(&data)).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let made = ia
        .call(
            "figure_create",
            json!({ "description": "vieil homme aux cheveux blancs", "seed": 4 }),
        )
        .unwrap();
    let elder = table(&made)["id"].clone();
    let player = ia
        .call(
            "create_entity",
            json!({ "components": { "Name": "joueur", "Inventory": { "capacity": 10 } } }),
        )
        .unwrap();
    let player = table(&player)["id"].clone();
    for _ in 0..3 {
        ia.engine.tick();
    }
    ia.call(
        "dialogue_start",
        json!({ "entity": player, "dialogue": "ancien", "npc": elder }),
    )
    .unwrap();
    let mut said = |ia: &mut Session| {
        let world = &mut ia.engine.world;
        let mut all = world.query::<(&se_character::LipSync, &se_character::Expression)>();
        let (lip, face) = all.single(world).unwrap();
        (lip.clone(), face.clone())
    };
    let (lip, _) = said(&mut ia);
    assert_eq!(lip.text, "Bienvenue au village, voyageur.");
    assert!(lip.duration() > 1.0);

    ia.call(
        "npc_spawn",
        json!({ "entity": elder, "brain": "villageois" }),
    )
    .unwrap();
    let text = "Hélas, mon frère est mort. Quel malheur !";
    ia.call("npc_say", json!({ "npc": elder, "text": text }))
        .unwrap();
    let (lip, face) = said(&mut ia);
    assert_eq!(lip.text, text);
    let sad = se_character::Emotion::Sadness as usize;
    let halfway = lip.start + f64::from(lip.duration()) * 0.5;
    assert!(face.levels(halfway)[sad] > 0.4, "{face:?}");
}
