//! Les écrans `.seui` du dépôt se chargent, se construisent et se pilotent comme le ferait l'IA.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use glam::Vec2;
use se_ui::{FlowEvent, Font, Theme, UiFlow, UiInput, UiValue};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn flow() -> UiFlow {
    let font = Font::from_file(assets().join("fonts/Manrope.ttf")).expect("police");
    UiFlow::new(assets().join("ui"), font, Theme::forge_doux()).expect("écrans")
}

const SIZE: Vec2 = Vec2::new(1280.0, 720.0);

#[test]
fn every_screen_loads_and_builds() {
    let mut flow = flow();
    assert!(flow.errors().is_empty(), "{:?}", flow.errors());
    let screens = flow.screens();
    for name in [
        "main",
        "servers",
        "loading",
        "pause",
        "options.graphics",
        "options.audio",
        "options.controls",
        "options.accessibility",
        "hud",
        "inventory",
        "chat",
        "radial",
        "map",
        "phone",
        "dialogue",
        "shop",
        "death",
    ] {
        assert!(screens.contains(&name.to_owned()), "écran {name} absent");
        flow.reset(name).expect(name);
        flow.frame(&UiInput::default(), SIZE).expect(name);
        let ui = flow.top().expect("écran ouvert");
        // Tout ce qui est focalisable reste dans l'écran virtuel.
        for w in ui.widgets_info() {
            let [x, y, width, height] = w.rect;
            assert!(
                x >= -1.0 && y >= -1.0 && x + width <= SIZE.x + 1.0 && y + height <= SIZE.y + 1.0,
                "{name} : {:?} hors écran {:?}",
                w.key,
                w.rect
            );
        }
        if name != "loading" && name != "hud" {
            assert!(ui.focus().is_some(), "{name} : aucun focus");
        }
    }
}

#[test]
fn menu_navigation_with_gamepad_like_input() {
    let mut flow = flow();
    flow.reset("main").unwrap();
    flow.frame(&UiInput::default(), SIZE).unwrap();
    let ui = flow.top().unwrap();
    assert_eq!(ui.key_of(ui.focus().unwrap()), Some("main.continue"));
    // Bas ×3 → Options, A → options.graphics.
    for _ in 0..3 {
        flow.frame(
            &UiInput {
                down: true,
                ..UiInput::default()
            },
            SIZE,
        )
        .unwrap();
    }
    let events = flow
        .frame(
            &UiInput {
                accept: true,
                ..UiInput::default()
            },
            SIZE,
        )
        .unwrap();
    assert!(
        events.contains(&FlowEvent::Opened {
            screen: "options.graphics".into()
        }),
        "{events:?}"
    );
    // B → retour au menu.
    flow.frame(
        &UiInput {
            back: true,
            ..UiInput::default()
        },
        SIZE,
    )
    .unwrap();
    assert_eq!(flow.current(), Some("main"));
}

#[test]
fn sliders_change_and_values_persist() {
    let mut flow = flow();
    flow.reset("options.audio").unwrap();
    flow.frame(&UiInput::default(), SIZE).unwrap();
    // Droite sur le volume général : +5.
    let events = flow
        .frame(
            &UiInput {
                right: true,
                ..UiInput::default()
            },
            SIZE,
        )
        .unwrap();
    assert!(
        events.contains(&FlowEvent::Changed {
            key: "options.audio.master".into(),
            value: UiValue::Number(85.0)
        }),
        "{events:?}"
    );
    // Comme l'IA : ui_set puis réouverture de l'écran.
    flow.set_value("options.audio.music", UiValue::Number(30.0))
        .unwrap();
    flow.reset("main").unwrap();
    flow.reset("options.audio").unwrap();
    assert_eq!(
        flow.value("options.audio.music").unwrap(),
        UiValue::Number(30.0)
    );
    assert_eq!(
        flow.value("options.audio.master").unwrap(),
        UiValue::Number(85.0)
    );
    // Erreur lisible.
    let err = flow.value("options.audio.mast").unwrap_err().to_string();
    assert!(err.contains("options.audio.master"), "{err}");
    let err = flow
        .set_value("options.audio.background", UiValue::Number(3.0))
        .unwrap_err()
        .to_string();
    assert!(err.contains("true ou false"), "{err}");
}

#[test]
fn overlay_keeps_hud_visible_and_click_runs_actions() {
    let mut flow = flow();
    flow.reset("hud").unwrap();
    flow.frame(
        &UiInput {
            back: true,
            ..UiInput::default()
        },
        SIZE,
    )
    .unwrap();
    assert_eq!(flow.stack(), vec!["hud", "pause"]);
    assert_eq!(
        flow.visible().len(),
        2,
        "la pause se dessine par-dessus le HUD"
    );
    flow.click("pause.resume").unwrap();
    assert_eq!(flow.stack(), vec!["hud"]);
    flow.open("pause").unwrap();
    let events = flow.click("pause.quit").unwrap();
    assert!(matches!(&events[0], FlowEvent::Action { action, .. } if action == "quit"));
}

#[test]
fn bindings_follow_ecs_values() {
    let mut flow = flow();
    flow.reset("hud").unwrap();
    assert!(
        flow.binding_paths()
            .contains(&"Joueur.Data.health".to_owned())
    );
    flow.apply_bindings(&|path| match path {
        "Joueur.Data.health" => Some(serde_json::json!(15)),
        "Joueur.Data.money" => Some(serde_json::json!("12 €")),
        _ => None,
    });
    assert_eq!(flow.value("hud.health").unwrap(), UiValue::Number(15.0));
    assert_eq!(
        flow.value("hud.money").unwrap(),
        UiValue::Text("12 €".into())
    );
}

#[test]
fn inventory_drag_and_drop_with_a_gamepad() {
    let mut flow = flow();
    flow.reset("inventory").unwrap();
    flow.frame(&UiInput::default(), SIZE).unwrap();
    // Focus sur la truite (bag.4) : A prend, droite, A pose sur le pain (bag.5) → échange.
    let a = UiInput {
        accept: true,
        ..UiInput::default()
    };
    let events = flow.frame(&a, SIZE).unwrap();
    assert!(
        events.contains(&FlowEvent::Picked {
            from: "inventory.bag.4".into()
        }),
        "{events:?}"
    );
    flow.frame(
        &UiInput {
            right: true,
            ..UiInput::default()
        },
        SIZE,
    )
    .unwrap();
    let events = flow.frame(&a, SIZE).unwrap();
    assert!(
        events.contains(&FlowEvent::Moved {
            from: "inventory.bag.4".into(),
            to: "inventory.bag.5".into()
        }),
        "{events:?}"
    );
    assert_eq!(
        flow.value("inventory.bag.5").unwrap(),
        UiValue::Item {
            item: "truite".into(),
            qty: 7
        }
    );
    assert_eq!(
        flow.value("inventory.bag.4").unwrap(),
        UiValue::Item {
            item: "pain".into(),
            qty: 5
        }
    );
    // Vers un emplacement vide, puis B annule une prise sans fermer l'écran.
    flow.click("inventory.bag.5").unwrap();
    flow.click("inventory.bag.8").unwrap();
    assert_eq!(
        flow.value("inventory.bag.8").unwrap(),
        UiValue::Item {
            item: "truite".into(),
            qty: 7
        }
    );
    flow.click("inventory.bag.0").unwrap();
    assert_eq!(flow.held(), Some("inventory.bag.0"));
    flow.frame(
        &UiInput {
            back: true,
            ..UiInput::default()
        },
        SIZE,
    )
    .unwrap();
    assert_eq!(flow.held(), None);
    assert_eq!(flow.current(), Some("inventory"));
}

#[test]
fn graphics_quality_preset_sets_several_options() {
    let mut flow = flow();
    flow.reset("options.graphics").unwrap();
    flow.frame(&UiInput::default(), SIZE).unwrap();
    flow.set_value("options.graphics.preset", UiValue::Text("Bas".into()))
        .unwrap();
    assert_eq!(
        flow.value("options.graphics.shadows").unwrap(),
        UiValue::Text("Désactivées".into())
    );
    assert_eq!(
        flow.value("options.graphics.view").unwrap(),
        UiValue::Number(150.0)
    );
    // Le jeu reçoit chaque changement.
    let events = flow.frame(&UiInput::default(), SIZE).unwrap();
    assert!(
        events.contains(&FlowEvent::Changed {
            key: "options.graphics.scale".into(),
            value: UiValue::Number(70.0)
        }),
        "{events:?}"
    );
    // Un clic sur le préréglage passe à l'option suivante, « Moyen » : ombres moyennes.
    flow.click("options.graphics.preset").unwrap();
    assert_eq!(
        flow.value("options.graphics.shadows").unwrap(),
        UiValue::Text("Moyennes".into())
    );
}

#[test]
fn right_to_left_mirrors_screens_and_input() {
    let mut flow = flow();
    let doc = se_ui::ScreenDoc::parse(
        r##"{"version": 1, "name": "rtl", "root": {"type": "panel", "padding": 40, "gap": 10,
            "children": [
              {"type": "slider", "id": "volume", "value": 20, "width": 400},
              {"type": "input", "id": "nom", "text": "@nom", "value": "abc", "max": 5, "width": 400},
              {"type": "button", "id": "ok", "text": "@ok", "width": 200}]}}"##,
        "test",
    )
    .unwrap();
    flow.insert(doc).unwrap();
    flow.open("rtl").unwrap();
    let texts = [("ok".to_owned(), "موافق".to_owned())].into();
    flow.set_language(texts, true).unwrap();
    flow.frame(&UiInput::default(), SIZE).unwrap();
    let ui = flow.top().unwrap();
    assert_eq!(ui.text_of(ui.find("ok").unwrap()), Some("موافق"));
    let ok = ui.rect(ui.find("ok").unwrap()).unwrap();
    assert!((ok.x + ok.w - 1240.0).abs() < 0.5, "{ok:?}");
    // Le curseur se remplit vers la gauche : la flèche gauche augmente.
    let left = UiInput {
        left: true,
        ..UiInput::default()
    };
    flow.frame(&left, SIZE).unwrap();
    assert_eq!(flow.value("volume").unwrap(), UiValue::Number(21.0));
    // Clic près du bord gauche de la piste : presque au maximum.
    let bar = flow.top().unwrap();
    let r = bar.rect(bar.find("volume").unwrap()).unwrap();
    let click = UiInput {
        pointer: Some(Vec2::new(r.x + 95.0, r.y + r.h * 0.5)),
        click: true,
        ..UiInput::default()
    };
    flow.frame(&click, SIZE).unwrap();
    assert!(
        matches!(flow.value("volume").unwrap(), UiValue::Number(v) if v > 90.0),
        "{:?}",
        flow.value("volume")
    );
    // Champ de texte : cinq lettres au plus, valeur gardée quand la langue change.
    let field = flow.top().unwrap().find("nom");
    flow.top_mut().unwrap().set_focus(field);
    assert!(flow.edit_text(&se_ui::TextEdit::Insert("日本語".into())));
    assert_eq!(flow.value("nom").unwrap(), UiValue::Text("abc日本".into()));
    let caret = flow.top().unwrap().caret_rect().unwrap();
    assert!(caret.x > 1200.0 && caret.x < 1240.0, "{caret:?}");
    flow.set_language(std::collections::BTreeMap::new(), false)
        .unwrap();
    assert_eq!(flow.value("nom").unwrap(), UiValue::Text("abc日本".into()));
}
