//! Les écrans `.seui` du dépôt se chargent, se construisent et se pilotent comme le ferait l'IA.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use glam::Vec2;
use se_ui::{DrawCmd, FlowEvent, Font, ScreenDoc, Theme, UiFlow, UiInput, UiValue};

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

fn flow_of(screens: &[&str]) -> UiFlow {
    let dir = std::env::temp_dir().join(format!(
        "se_ui_144_{}_{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut flow = UiFlow::new(
        &dir,
        Font::from_file(assets().join("fonts/Manrope.ttf")).unwrap(),
        Theme::forge_doux(),
    )
    .unwrap();
    for s in screens {
        flow.insert(ScreenDoc::parse(s, "test").unwrap()).unwrap();
    }
    flow
}

const GAME: &str = r#"{ "version": 1, "name": "jeu", "root": { "type": "panel", "children": [
    { "type": "bar", "id": "vie", "value": 100, "max": 100, "width": 200, "height": 10 },
    { "type": "minimap", "id": "carte", "value": 40 },
    { "type": "panel", "direction": "row", "children": [
        { "type": "choice", "id": "choix", "options": ["Un", "Deux"] } ] } ] } }"#;
const PAUSE: &str = r#"{ "version": 1, "name": "pause", "overlay": true,
    "transition": { "kind": "slide_up", "seconds": 0.2 },
    "root": { "type": "panel", "children": [ { "type": "text", "text": "Pause" } ] } }"#;

#[test]
fn screens_appear_and_leave_smoothly() {
    let size = Vec2::new(1280.0, 720.0);
    let mut flow = flow_of(&[GAME, PAUSE]);
    // Sans fenêtre, tout est posé tout de suite : les captures sont stables.
    flow.open("jeu").unwrap();
    assert!(!flow.in_transition());
    flow.advance(0.016);
    flow.open("pause").unwrap();
    flow.frame(&UiInput::default(), size).unwrap();
    let alpha = |f: &UiFlow| f.visible().last().unwrap().effect().alpha;
    assert_eq!(alpha(&flow), 0.0);
    flow.advance(0.1);
    let half = flow.visible().last().unwrap().effect();
    assert!(half.alpha > 0.5 && half.alpha < 1.0 && half.offset.y > 0.0);
    flow.advance(0.2);
    assert_eq!(alpha(&flow), 1.0);
    // Fermer rend la main tout de suite ; l'écran finit de disparaître par-dessus.
    assert!(flow.back());
    assert_eq!(flow.current(), Some("jeu"));
    assert_eq!(flow.visible().len(), 2);
    flow.advance(0.1);
    assert!(flow.in_transition());
    flow.advance(0.15);
    assert_eq!(flow.visible().len(), 1);

    // Mouvement réduit : aucune transition.
    flow.set_accessibility(&se_ui::AccessibilitySettings {
        reduced_motion: true,
        ..Default::default()
    })
    .unwrap();
    flow.open("pause").unwrap();
    assert_eq!(alpha(&flow), 1.0);
    flow.back();
    flow.advance(0.0);
    assert_eq!(flow.visible().len(), 1);
}

#[test]
fn bars_glide_to_their_value() {
    let mut flow = flow_of(&[GAME]);
    flow.open("jeu").unwrap();
    let size = Vec2::new(1280.0, 720.0);
    let width = |f: &mut UiFlow| {
        f.frame(&UiInput::default(), size).unwrap();
        let DrawCmd::RoundRect { rect, .. } = f.top().unwrap().draw_list()[1] else {
            panic!("barre attendue");
        };
        rect.w
    };
    flow.advance(0.016);
    assert_eq!(width(&mut flow), 200.0);
    flow.set_value("vie", UiValue::Number(50.0)).unwrap();
    flow.advance(0.05);
    let w = width(&mut flow);
    assert!(w > 110.0 && w < 190.0, "{w}");
    flow.advance(2.0);
    assert_eq!(width(&mut flow), 100.0);
}

#[test]
fn accessibility_reaches_every_screen() {
    let mut flow = flow_of(&[GAME, PAUSE]);
    flow.open("jeu").unwrap();
    flow.set_accessibility(&se_ui::AccessibilitySettings {
        text_scale: 2.0,
        high_contrast: true,
        ..Default::default()
    })
    .unwrap();
    // Écran déjà ouvert et écran ouvert ensuite.
    for _ in 0..2 {
        let ui = flow.top().unwrap();
        assert_eq!(ui.text_scale(), 2.0);
        assert!(ui.high_contrast());
        flow.open("pause").unwrap();
    }
    flow.back();
    flow.back();
    let ui = flow.top().unwrap();
    let choice = ui.rect(ui.find("choix").unwrap()).unwrap();
    assert_eq!(choice.h, 72.0);
    let sizes: Vec<f32> = ui
        .draw_list()
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Text { text, size, .. } if text == "Un" => Some(*size),
            _ => None,
        })
        .collect();
    assert_eq!(sizes, [30.0]);
}

#[test]
fn a_theme_file_changes_open_screens() {
    let mut flow = flow_of(&[GAME]);
    flow.open("jeu").unwrap();
    let file = flow.dir().join(se_ui::THEME_FILE);
    std::fs::write(&file, "version = 1\nbase = \"parchment\"\n").unwrap();
    flow.scan().unwrap();
    let wanted = Theme::preset("parchment").unwrap();
    assert_eq!(flow.top().unwrap().theme(), &wanted);
    // Fichier cassé : l'erreur est dite, le thème reste.
    std::fs::write(&file, "version = 1\nbase = \"rose bonbon\"\n").unwrap();
    flow.scan().unwrap();
    assert!(
        flow.errors()[0].contains("parchment"),
        "{:?}",
        flow.errors()
    );
    assert_eq!(flow.theme(), &wanted);
    std::fs::remove_file(&file).unwrap();
    flow.scan().unwrap();
    assert_eq!(flow.theme(), &Theme::forge_doux());
}

#[test]
fn a_map_shows_what_the_game_gives_and_answers_clicks() {
    let mut flow = flow_of(&[GAME]);
    flow.open("jeu").unwrap();
    let size = Vec2::new(1280.0, 720.0);
    let view = se_ui::MapView {
        center: glam::Vec2::new(100.0, 50.0),
        range: 40.0,
        ..Default::default()
    };
    let mut asked = Vec::new();
    flow.update_maps(&mut |r| {
        asked.push((r.screen.to_owned(), r.range, r.source.follow.clone()));
        view.clone()
    });
    assert_eq!(asked, [("jeu".to_owned(), 40.0, None)]);
    flow.frame(&UiInput::default(), size).unwrap();
    let ui = flow.top().unwrap();
    let rect = ui.rect(ui.find("carte").unwrap()).unwrap();
    assert_eq!((rect.w, rect.h), (180.0, 180.0));
    let click = UiInput {
        // À mi-chemin du bord droit : 20 m à l'est.
        pointer: Some(rect.center() + glam::Vec2::new(45.0, 0.0)),
        click: true,
        ..UiInput::default()
    };
    let events = flow.frame(&click, size).unwrap();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, FlowEvent::MapClicked { key, position }
            if key == "carte" && (position[0] - 120.0).abs() < 0.01 && position[1] == 50.0)),
        "{events:?}"
    );
    // `ui_set` règle la portée.
    flow.set_value("carte", UiValue::Number(200.0)).unwrap();
    assert_eq!(flow.value("carte").unwrap(), UiValue::Number(200.0));
}

/// Écran d'un bouton, avec les réglages `extra`.
fn one_button(name: &str, extra: &str) -> ScreenDoc {
    let text = format!(
        r#"{{"version":1,"name":"{name}",{extra}"root":{{"type":"panel","children":[
            {{"type":"button","id":"ok","text":"Reprendre","action":"back"}}]}}}}"#
    );
    ScreenDoc::parse(&text, name).unwrap()
}

#[test]
fn a_menu_opened_alone_can_be_closed_but_a_main_menu_stays() {
    let mut flow = flow();
    flow.insert(one_button("seul", r#""overlay":true,"#))
        .unwrap();
    flow.insert(one_button("principal", "")).unwrap();
    let back = UiInput {
        back: true,
        ..UiInput::default()
    };
    let size = Vec2::new(1280.0, 720.0);
    // Bouton « Reprendre », puis Échap, sur une pause ouverte seule.
    flow.open("seul").unwrap();
    flow.click("ok").unwrap();
    assert!(flow.stack().is_empty());
    flow.open("seul").unwrap();
    flow.frame(&back, size).unwrap();
    assert!(flow.stack().is_empty());
    // Échap ne laisse pas un écran vide à la place du menu principal.
    flow.open("principal").unwrap();
    flow.frame(&back, size).unwrap();
    assert_eq!(flow.stack(), ["principal"]);
    assert!(flow.close_top());
    assert!(!flow.close_top());
}

#[test]
fn a_game_display_leaves_the_keys_to_the_game() {
    let mut flow = flow();
    flow.insert(one_button("score", r#""hud":true,"#)).unwrap();
    flow.insert(one_button("menu", "")).unwrap();
    flow.open("score").unwrap();
    assert!(!flow.takes_input());
    let size = Vec2::new(1280.0, 720.0);
    let accept = UiInput {
        accept: true,
        ..UiInput::default()
    };
    assert!(flow.frame(&accept, size).unwrap().is_empty());
    // Le doigt touche quand même son bouton.
    let ui = flow.top().unwrap();
    let at = ui.rect(ui.find("ok").unwrap()).unwrap().center();
    let touch = UiInput {
        pointer: Some(at),
        click: true,
        ..UiInput::default()
    };
    let events = flow.frame(&touch, size).unwrap();
    assert!(events.iter().any(|e| matches!(e, FlowEvent::Action { .. })));
    flow.open("score").unwrap();
    flow.open("menu").unwrap();
    assert!(flow.takes_input());
    flow.close_menus();
    assert_eq!(flow.stack(), ["score"]);
}

#[test]
fn a_slider_written_backwards_does_not_crash() {
    let dir = std::env::temp_dir().join(format!("se_ui_envers_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = std::fs::read_to_string(assets().join("ui/options.audio.seui")).unwrap();
    assert!(text.contains("\"min\": 0"), "{text}");
    let text = text.replace("\"min\": 0", "\"min\": 1000");
    std::fs::write(dir.join("options.audio.seui"), text).unwrap();
    let font = Font::from_file(assets().join("fonts/Manrope.ttf")).expect("police");
    let mut flow = UiFlow::new(dir.clone(), font, Theme::forge_doux()).expect("écrans");
    flow.reset("options.audio").unwrap();
    for right in [false, true, true] {
        let input = UiInput {
            right,
            ..UiInput::default()
        };
        flow.frame(&input, SIZE).unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
