//! Phase 140 par MCP : une IA règle la fluidité, mesure ce que voit un joueur avec 5 % de
//! pertes et 50 ms de variation, et reçoit le graphique. Avec `SE_SHOT_DIR=dossier`, écrit
//! `phase140_essai.png`.

#![allow(clippy::unwrap_used)]

mod common;

use common::with_ai;
use serde_json::json;

#[test]
fn an_ai_measures_a_bad_connection() {
    let game = with_ai(|ai| {
        let result = ai.request(
            "tools/call",
            json!({"name": "net_probe", "arguments": {"seconds": 12}}),
        );
        assert_eq!(result["isError"], false, "{result}");
        let text = result["content"][0]["text"].as_str().unwrap();
        let report: serde_json::Value = serde_json::from_str(text).unwrap();
        println!("{report:#}");
        assert_eq!(report["passed"], true, "{report:#}");
        assert_eq!(report["connection"]["loss_percent"], 5.0);
        assert_eq!(report["connection"]["jitter_ms"], 50.0);
        assert_eq!(report["seen"]["jumps"], 0);
        // Sans lissage, les paquets perdus figent l'image, puis la font sauter si l'arrêt a duré :
        // le tirage des pertes décide lequel des deux se voit.
        let rough = &report["without_smoothing"];
        let seen = ["jumps", "freezes"].map(|k| rough[k].as_u64().unwrap());
        assert!(seen.iter().sum::<u64>() > 0, "{report:#}");
        assert_eq!(result["content"][1]["type"], "image");
        assert_eq!(result["content"][1]["mimeType"], "image/png");
    });
    assert!(game.net_probe.is_none());
    assert!(game.admin.guard.detections(None).is_empty());
}

#[test]
fn an_ai_sets_the_smoothing_and_puts_it_back() {
    let game = with_ai(|ai| {
        let before = ai.call("net_smoothing", json!({}));
        assert_eq!(before["settings"]["max_delay_ms"], 200.0);
        assert_eq!(before["max_rewind_ms"], 400.0);
        let set = ai.call(
            "net_smoothing",
            json!({"max_delay_ms": 150, "extend_ms": 0}),
        );
        assert_eq!(set["settings"]["min_delay_ms"], 100.0);
        assert_eq!(set["max_rewind_ms"], 350.0);
        let error = ai.call_error("net_smoothing", json!({"max_delay_ms": 50}));
        assert!(error.contains("min_delay_ms = 100"), "{error}");
        let error = ai.call_error("net_probe", json!({"loss_percent": 80}));
        assert!(error.contains("0 à 50"), "{error}");
        let undone = ai.call("net_smoothing", set["previous"].clone());
        assert_eq!(undone["settings"], before["settings"]);
    });
    assert!(game.net.config().smoothing.is_default());
}
