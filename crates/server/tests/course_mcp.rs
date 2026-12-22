//! Course à pied réglée par MCP : l'IA la lit, la change, se trompe et revient en arrière.

#![allow(clippy::unwrap_used)]

mod common;

use common::with_ai;
use serde_json::json;

#[test]
fn une_ia_regle_la_course_et_revient_en_arriere() {
    let game = with_ai(|ai| {
        let before = ai.call("walk_settings", json!({}));
        assert_eq!(before["settings"]["sprint_speed"], 1.0);
        assert_eq!(before["run_speed"], before["walk_speed"]);
        let set = ai.call(
            "walk_settings",
            json!({"sprint_speed": 2.5, "acceleration": 8, "braking": 12, "stamina": 6}),
        );
        assert_eq!(
            set["run_speed"].as_f64().unwrap(),
            2.5 * set["walk_speed"].as_f64().unwrap()
        );
        let error = ai.call_error("walk_settings", json!({"sprint_speed": 0.5}));
        assert!(error.contains("entre 1"), "{error}");
        let error = ai.call_error("walk_settings", json!({"speed": 5}));
        assert!(error.contains("sprint_speed"), "{error}");
        let undone = ai.call("walk_settings", set["previous"].clone());
        assert_eq!(undone["settings"], before["settings"]);
        ai.call("walk_settings", json!({"sprint_speed": 2}));
    });
    // L'anti-triche admet la vitesse de course, pas plus.
    let walk = game.net.config().player_speed;
    assert!((game.net.top_speed() - 2.0 * walk).abs() < 1e-4);
}
