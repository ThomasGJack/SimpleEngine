//! Écrans d'un joueur commandés par le serveur.
//!
//! Un script du serveur ouvre, ferme ou remplit les écrans d'un joueur (`ui.open(…, joueur)`),
//! et apprend ce qu'il y fait (`net.on("ui.action", …)`). Ces messages empruntent ceux des
//! scripts (`{"name": …, "data": …}`), sous des noms réservés : le client PC et le navigateur,
//! qui n'exécute pas de script, leur obéissent de la même façon.

use serde_json::{Value, json};

use crate::{FlowEvent, UiFlow, UiValue};

/// Dans une liaison `.seui`, le joueur devant cet écran (`@joueur.Name`). En ligne, seuls
/// les composants envoyés aux joueurs se lisent ainsi ; `Data` reste au serveur, qui donne ce
/// qu'il veut montrer avec `ui.set`.
pub const PLAYER: &str = "@joueur";

/// Ouvre un écran : `{"screen": …, "replace": …}`.
pub const OPEN: &str = "ui.open";
/// Ferme l'écran du dessus.
pub const CLOSE: &str = "ui.close";
/// Change la valeur d'un élément : `{"key": …, "value": …}`.
pub const SET: &str = "ui.set";
/// Le joueur a pressé un bouton : `{"action": …, "screen": …}`.
pub const ACTION: &str = "ui.action";
/// Le joueur a changé une valeur : `{"key": …, "value": …}`.
pub const CHANGE: &str = "ui.change";

/// Réglages du joueur, qui restent chez lui.
const PRIVATE: &str = "options.";

/// Exécute un ordre du serveur. `None` : ce message n'en est pas un.
pub fn obey(flow: &mut UiFlow, message: &Value) -> Option<Result<(), String>> {
    let name = message.get("name")?.as_str()?;
    let data = message.get("data").unwrap_or(&Value::Null);
    let text = |key: &str| data.get(key).and_then(Value::as_str).unwrap_or_default();
    let result = match name {
        OPEN => {
            let replace = data.get("replace").and_then(Value::as_bool);
            if replace == Some(true) {
                flow.replace(text("screen"))
            } else if flow.current() == Some(text("screen")) {
                // Demandé deux fois : l'écran est déjà là.
                Ok(())
            } else {
                flow.open(text("screen"))
            }
        }
        CLOSE => {
            flow.close_top();
            Ok(())
        }
        SET => {
            let value = data.get("value").cloned().unwrap_or_default();
            match serde_json::from_value::<UiValue>(value) {
                Ok(value) => flow.set_value_quietly(text("key"), value),
                Err(e) => return Some(Err(format!("valeur illisible : {e}"))),
            }
        }
        _ => return None,
    };
    Some(result.map_err(|e| e.to_string()))
}

/// Vrai si ce message est un ordre pour les écrans.
#[must_use]
pub fn is_order(message: &Value) -> bool {
    let name = message.get("name").and_then(Value::as_str);
    name.is_some_and(|n| [OPEN, CLOSE, SET].contains(&n))
}

/// Ce que le serveur apprend des gestes du joueur ; ses réglages (`options.*`) restent chez lui.
#[must_use]
pub fn report(events: &[FlowEvent]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for event in events {
        let (name, data) = match event {
            FlowEvent::Action { action, screen, .. } if !screen.starts_with(PRIVATE) => {
                (ACTION, json!({ "action": action, "screen": screen }))
            }
            FlowEvent::Changed { key, value } if !key.starts_with(PRIVATE) => {
                (CHANGE, json!({ "key": key, "value": value }))
            }
            FlowEvent::MapClicked { key, position } => {
                (CHANGE, json!({ "key": key, "value": position }))
            }
            _ => continue,
        };
        out.push(json!({ "name": name, "data": data }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Font, ScreenDoc, Theme};

    fn flow() -> UiFlow {
        let (file, bytes) = crate::engine_fonts().next().unwrap();
        let font = Font::from_bytes(bytes.to_vec(), file).unwrap();
        let mut flow = UiFlow::new("absent", font, Theme::forge_doux()).unwrap();
        for text in [
            r#"{"version":1,"name":"score","hud":true,"root":{"type":"text","id":"score.points","text":"0"}}"#,
            r#"{"version":1,"name":"menu","pause":true,"root":{"type":"button","id":"menu.go","text":"Jouer","action":"jouer"}}"#,
        ] {
            flow.insert(ScreenDoc::parse(text, "test").unwrap())
                .unwrap();
        }
        flow
    }

    #[test]
    fn the_server_opens_fills_and_closes_screens() {
        let mut flow = flow();
        assert_eq!(
            (flow.main_hud(), flow.main_menu()),
            (Some("score"), Some("menu"))
        );
        let order = |name: &str, data: Value| json!({ "name": name, "data": data });
        let mut obey = |message: Value| obey(&mut flow, &message);
        for _ in 0..2 {
            assert_eq!(
                obey(order(OPEN, json!({ "screen": "score" }))),
                Some(Ok(()))
            );
        }
        let points = json!({ "key": "score.points", "value": "12" });
        assert_eq!(obey(order(SET, points)), Some(Ok(())));
        let error = obey(order(OPEN, json!({ "screen": "scor" })))
            .unwrap()
            .unwrap_err();
        assert!(error.contains("menu, score"), "{error}");
        assert_eq!(obey(order("bienvenue", Value::Null)), None);
        assert_eq!(flow.stack(), ["score"]);
        assert_eq!(
            flow.value("score.points").unwrap(),
            UiValue::Text("12".into())
        );
        super::obey(&mut flow, &order(CLOSE, Value::Null));
        assert!(flow.stack().is_empty());
    }

    #[test]
    fn a_score_is_filled_under_a_menu_and_before_its_screen_opens() {
        let mut flow = flow();
        let points =
            |text: &str| json!({ "name": SET, "data": { "key": "score.points", "value": text } });
        assert_eq!(obey(&mut flow, &points("3")), Some(Ok(())));
        flow.open("score").unwrap();
        assert_eq!(
            flow.value("score.points").unwrap(),
            UiValue::Text("3".into())
        );
        flow.open("menu").unwrap();
        assert_eq!(obey(&mut flow, &points("4")), Some(Ok(())));
        flow.close_top();
        assert_eq!(
            flow.value("score.points").unwrap(),
            UiValue::Text("4".into())
        );
        assert!(flow.take_events().is_empty(), "le joueur n'a rien changé");
        let wrong = json!({ "name": SET, "data": { "key": "score.point", "value": "5" } });
        let error = obey(&mut flow, &wrong).unwrap().unwrap_err();
        assert!(error.contains("score.points"), "{error}");
    }

    #[test]
    fn the_server_hears_the_buttons_but_not_the_settings() {
        let mut flow = flow();
        flow.open("menu").unwrap();
        let mut events = flow.click("menu.go").unwrap();
        events.push(FlowEvent::Changed {
            key: "options.audio.master".into(),
            value: UiValue::Number(10.0),
        });
        let told = report(&events);
        assert_eq!(
            told,
            [json!({ "name": ACTION, "data": { "action": "jouer", "screen": "menu" } })]
        );
    }
}
