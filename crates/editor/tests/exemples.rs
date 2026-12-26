//! Validation phase 109 : les exemples commentés s'ouvrent, se jouent et se gagnent avec les
//! outils MCP de l'éditeur, et le jeu du wiki « Créer son jeu de zéro » est bien l'exemple
//! `attrape-etoiles`.
#![allow(clippy::unwrap_used)]

mod commun;

use commun::Bench;
use serde_json::json;

#[test]
fn stars_fall_and_give_points() {
    const T: &str = "Transform";
    let mut b = Bench::example("attrape-etoiles");
    // Le panier suit l'étoile et l'attrape.
    for _ in 0..60 {
        let gap = b.at("étoile", T, 0) - b.at("panier", T, 0);
        let action = if gap > 0.3 {
            "move_right"
        } else if gap < -0.3 {
            "move_left"
        } else {
            ""
        };
        let actions = [action];
        b.press(if action.is_empty() { &[] } else { &actions }, 3);
    }
    let points = b.component("score", "Data")["points"].as_f64().unwrap();
    assert!(points >= 2.0, "{points}");
    let text = b.component("score", "UiLabel")["text"].to_string();
    assert!(text.contains("Score : "), "{text}");
    b.capture("attrape-etoiles");
}

/// Le code du wiki est celui de l'exemple : ce que lit le débutant marche.
#[test]
fn the_wiki_shows_the_code_of_the_example() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let page = std::fs::read_to_string(root.join("docs/wiki/Creer-son-jeu-de-zero.md")).unwrap();
    let page = page.replace("\r\n", "\n");
    for script in ["panier", "etoile"] {
        let file = root.join(format!(
            "examples/attrape-etoiles/assets/scripts/{script}.luau"
        ));
        let code = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n");
        assert!(
            page.contains(code.trim_end()),
            "{script}.luau diffère du wiki"
        );
    }
}

#[test]
fn a_car_finishes_a_lap() {
    const T: &str = "Transform3d";
    let mut b = Bench::example("circuit");
    b.press(&[], 5);
    b.capture("circuit-depart");
    let mut captured = false;
    for _ in 0..600 {
        let race = b.component("course", "Data");
        if race["lap"] == 2 {
            assert!(race["best"].as_f64().unwrap() > 5.0, "{race}");
            b.capture("circuit-tour");
            return;
        }
        let next = race["next"].as_u64().unwrap();
        if next == 3 && !captured {
            captured = true;
            b.capture("circuit");
        }
        // Volant vers un point un peu plus loin sur l'ellipse de la route.
        let (x, z) = (b.at("voiture", T, 0), b.at("voiture", T, 2));
        let angle = (z / 20.0).atan2(x / 34.0) - 0.35;
        let (dx, dz) = (34.0 * angle.cos() - x, 20.0 * angle.sin() - z);
        let wanted = (-dx).atan2(-dz).to_degrees();
        let yaw = b.component("voiture", T)["rotation"][1].as_f64().unwrap();
        let turn = (wanted - yaw + 180.0).rem_euclid(360.0) - 180.0;
        let speed = b.component("voiture", "Data")["speed"].as_f64().unwrap();
        let mut actions = Vec::new();
        if speed < 13.0 {
            actions.push("move_up");
        }
        if turn > 4.0 {
            actions.push("move_left");
        } else if turn < -4.0 {
            actions.push("move_right");
        }
        b.press(&actions, 2);
    }
    panic!("tour non terminé : {}", b.component("course", "Data"));
}

/// Vu sur un téléphone : la voiture sortie du terrain roulait dans le vide, et la consigne parlait
/// du clavier.
#[test]
fn a_car_off_the_ground_comes_back_and_fingers_get_their_own_hint() {
    const T: &str = "Transform3d";
    let mut b = Bench::example("circuit");
    b.press(&[], 5);
    let mut far = false;
    let mut back = false;
    for _ in 0..80 {
        b.press(&["move_up"], 5);
        far |= b.at("voiture", T, 2) < -45.0;
        back |= far && b.at("voiture", T, 2) > -10.0;
    }
    assert!(far && back, "sortie : {far}, retour : {back}");

    let hint = |b: &mut Bench| b.component("consigne", "UiLabel")["text"].to_string();
    assert!(hint(&mut b).contains("ZQSD"));
    b.tool(
        "touch_play",
        json!({ "fingers": [{ "at": [0.15, 0.75], "to": [0.15, 0.6] }], "ticks": 5 }),
    );
    let text = hint(&mut b);
    assert!(text.contains("Manche"), "{text}");
}

#[test]
fn a_survivor_eats_cuts_wood_and_lights_a_fire() {
    const T: &str = "Transform";
    let mut b = Bench::example("survie");
    b.press(&[], 5);
    b.capture("survie");
    // Un arbre : trois coups donnent trois bois.
    let (x, y) = (b.at("arbre 1", T, 0), b.at("arbre 1", T, 1));
    b.walk(T, 0, x, "move_left", "move_right");
    b.walk(T, 1, y, "move_down", "move_up");
    for _ in 0..3 {
        b.press(&["use"], 1);
        b.press(&[], 1);
    }
    let hero = b.component("heros", "Data");
    assert_eq!(hero["wood"], 3, "{hero}");
    assert!(hero["hunger"].as_f64().unwrap() < 99.0);
    b.press(&["build"], 1);
    b.press(&[], 1);
    assert_eq!(b.component("heros", "Data")["wood"], 0);
    // Un buisson rend de la faim.
    let hungry = b.component("heros", "Data")["hunger"].as_f64().unwrap();
    let (x, y) = (b.at("buisson 1", T, 0), b.at("buisson 1", T, 1));
    b.walk(T, 0, x, "move_left", "move_right");
    b.walk(T, 1, y, "move_down", "move_up");
    b.press(&["use"], 1);
    assert_eq!(b.component("buisson 1", "Data")["berries"], 0);
    assert!(b.component("heros", "Data")["hunger"].as_f64().unwrap() > hungry);
    // La nuit tombe et les loups arrivent ; ils finissent par mordre.
    b.press(&[], 600);
    assert_eq!(b.component("loup", "Script")["path"], "loup.luau");
    b.capture("survie-nuit");
    b.press(&[], 300);
    assert!(b.component("heros", "Data")["health"].as_f64().unwrap() < 100.0);
    // R relance la partie.
    b.press(&["restart"], 1);
    b.press(&[], 1);
    assert_eq!(b.component("heros", "Data")["health"], 100);
    assert_eq!(b.component("monde", "Data")["day"], 1);
}

#[test]
fn the_playground_opens() {
    let mut b = Bench::example("loup");
    b.tool("run", json!({ "ticks": 2 }));
    b.capture("loup");
}

/// Le double saut du tutoriel 2D : les deux blocs de code du wiki s'appliquent au modèle.
#[test]
fn the_double_jump_of_the_wiki_works() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let page =
        std::fs::read_to_string(root.join("docs/wiki/Tutoriel-jeu-de-plateforme-2D.md")).unwrap();
    let page = page.replace("\r\n", "\n");
    let blocks: Vec<&str> = page
        .split("```lua\n")
        .skip(1)
        .map(|b| b.split("```").next().unwrap())
        .collect();
    let mut b = Bench::new("plateforme-2d");
    let file = b.state.assets_root.join("scripts/heros.luau");
    let script = std::fs::read_to_string(&file)
        .unwrap()
        .replace("\r\n", "\n");
    assert!(
        script.contains(blocks[0]),
        "lignes citées absentes du modèle"
    );
    std::fs::write(&file, script.replacen(blocks[0], blocks[1], 1)).unwrap();

    // Hauteur atteinte avec un saut, puis avec deux.
    let mut top = |second: bool| {
        b.press(&[], 40);
        let mut top = f64::MIN;
        for tick in 0..40 {
            let jump = tick == 0 || (second && tick == 4);
            b.press(if jump { &["jump"] } else { &[] }, 1);
            top = top.max(b.at("heros", "Transform", 1));
        }
        top
    };
    let (one, two) = (top(false), top(true));
    assert!(two > one + 1.0, "un saut : {one}, deux sauts : {two}");
}
