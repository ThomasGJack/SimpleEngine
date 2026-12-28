//! Projet complet : scène, modèles, sons, écrans, commandes, serveur et `.seproj`.

use glam::DVec3;
use serde_json::{Value, json};

use crate::brief::Brief;
use crate::layout::generate_nodes;
use crate::scene::{Built, BuiltFile, build_cars, build_road, ground_of};
use crate::settings::{RaceGame, RaceMode, is_night};
use crate::state::{RaceCamera, RaceHud, RaceState};
use crate::track::Node;
use crate::{HUD_NAME, RaceError};

/// Scène du jeu, relative aux assets.
pub const SCENE_FILE: &str = "scenes/course.sescene";
/// Serveur du jeu en ligne, relatif aux assets.
pub const SERVER_FILE: &str = "course.seserver";
/// Écran de menu, relatif aux assets.
pub const MENU_FILE: &str = "ui/course_menu.seui";

/// Écran du compteur, dans les assets.
pub const HUD_FILE: &str = "ui/course_hud.seui";

const HUD: &str = include_str!("../ui/course_hud.seui");
const PAUSE: &str = include_str!("../ui/course_pause.seui");
const RESULTS: &str = include_str!("../ui/course_resultats.seui");
const INPUT: &str = include_str!("input.toml");

/// Vue de l'éditeur à l'ouverture : derrière la grille, vers la ligne de départ. En jeu, la
/// caméra suit la voiture.
fn start_view(nodes: &[Node]) -> Value {
    const BEHIND: f64 = 32.0;
    const ABOVE: f64 = 10.0;
    let [first, second, ..] = nodes else {
        return json!({ "translation": [0.0, 30.0, 60.0] });
    };
    let mut ahead = second.position - first.position;
    ahead.y = 0.0;
    let ahead = ahead.normalize_or(-DVec3::Z);
    let eye = first.position - ahead * BEHIND + DVec3::Y * ABOVE;
    let yaw = (-ahead.x).atan2(-ahead.z).to_degrees();
    let round = |v: f64| (v * 100.0).round() / 100.0;
    json!({
        "translation": eye.to_array().map(round),
        "rotation": [-12.0, round(yaw), 0.0],
    })
}

/// Entités de la partie fixe du jeu : réglages, points, soleil, ciel, caméra.
fn base_entities(brief: &Brief, nodes: &[Node]) -> Vec<Value> {
    let night = is_night(brief.time_of_day);
    let mut list = vec![
        json!({
            "Name": HUD_NAME,
            "RaceGame": brief.game,
            "RaceState": RaceState::default(),
            "RaceHud": RaceHud::default(),
        }),
        json!({
            "Name": "Soleil",
            "DirectionalLight": {
                "direction": [-0.55, -0.75, -0.35],
                "color": [1.0, 0.96, 0.9],
                "intensity": if night { 0.6 } else { 3.2 },
            },
        }),
        json!({
            "Name": "Ciel",
            "Environment": {
                "time_of_day": brief.time_of_day,
                "day_length": 0.0,
                "weather": brief.weather,
                "wind": [3.0, 1.5],
            },
        }),
        json!({
            "Name": "Caméra",
            "Transform3d": start_view(nodes),
            "Camera3d": { "fov": 58.0, "near": 0.15, "far": 4000.0 },
            "AudioListener": {},
            "RaceCamera": RaceCamera::default(),
        }),
    ];
    let round = |v: f64| (v * 100.0).round() / 100.0;
    list.extend(nodes.iter().enumerate().map(|(i, n)| {
        json!({
            "Name": format!("Point {i}"),
            "TrackPoint": { "index": i },
            "Transform3d": { "translation": n.position.to_array().map(round) },
        })
    }));
    list
}

/// Points arrondis au centimètre, comme dans la scène.
#[must_use]
pub fn rounded(nodes: Vec<Node>) -> Vec<Node> {
    nodes
        .into_iter()
        .map(|mut n| {
            n.position = (n.position * 100.0).round() / 100.0;
            n
        })
        .collect()
}

/// Écran de menu : titre, règle, réglages et boutons.
#[must_use]
pub fn menu_screen(game: &RaceGame) -> String {
    let mut options = vec![1, 3, 5, 10];
    if !options.contains(&game.laps) {
        options.push(game.laps);
        options.sort_unstable();
    }
    let row = |label: &str, control: Value| {
        json!({
            "type": "panel", "direction": "row", "align": "center", "justify": "between", "width": 380,
            "children": [
                { "type": "panel", "width": 130, "children": [{ "type": "text", "text": label, "size": 17 }] },
                control,
            ],
        })
    };
    let mut children = vec![
        json!({ "type": "text", "id": "course.title", "text": game.title, "size": 46, "wrap": true, "width": 400, "bind": "Course.RaceHud.title" }),
        json!({ "type": "text", "id": "course.subtitle", "text": "", "size": 16, "color": "text_muted", "bind": "Course.RaceHud.subtitle" }),
        json!({ "type": "panel", "height": 22 }),
    ];
    let laps = game.closed && !matches!(game.mode, RaceMode::Pursuit | RaceMode::FreeRoam);
    if laps {
        children.push(row(
            "Longueur",
            json!({
                "type": "choice", "id": "race.laps", "width": 250,
                "options": options.iter().copied().map(lap_label).collect::<Vec<_>>(),
                "value": lap_label(game.laps),
            }),
        ));
    }
    if game.cars.len() > 1 {
        children.push(row(
            "Adversaires",
            json!({
                "type": "choice", "id": "race.difficulty", "width": 250,
                "options": DIFFICULTY_LABELS.map(|d| d.1),
                "value": DIFFICULTY_LABELS.iter().find(|d| d.0 == game.difficulty.name()).map_or("Normaux", |d| d.1),
            }),
        ));
    }
    children.extend([
        json!({ "type": "panel", "height": 14 }),
        json!({ "type": "button", "id": "race.play", "text": "Jouer", "action": "race.start", "variant": "primary", "width": 380 }),
        json!({ "type": "button", "id": "race.online", "text": "Jouer entre amis", "action": "open:entre_amis", "width": 380 }),
        json!({ "type": "button", "id": "race.quit", "text": "Quitter", "action": "quit", "width": 380 }),
        json!({ "type": "panel", "height": 10 }),
        json!({ "type": "text", "size": 13, "color": "text_muted", "text": "Flèches ou ZQSD : conduire · Espace : frein à main" }),
        json!({ "type": "text", "size": 13, "color": "text_muted", "text": "R : se replacer · C : changer de vue · Échap : pause" }),
    ]);
    let doc = json!({
        "version": 1,
        "name": "course_menu",
        "focus": "race.play",
        "back": "none",
        "root": {
            "type": "panel", "width": "100%", "height": "100%", "direction": "row",
            "children": [{
                "type": "panel", "width": 480, "height": "100%", "justify": "center",
                "padding": [0, 0, 0, 52], "gap": 12, "background": "#0c0d10@0.8",
                "children": children,
            }],
        },
    });
    pretty(&doc)
}

/// Nombre de tours au menu.
pub(crate) fn lap_label(laps: u32) -> String {
    format!("{laps} tour{}", if laps > 1 { "s" } else { "" })
}

/// Nom d'exécutable sans accent ni espace (« Grand Prix de l'île » → `GrandPrixDeLIle`).
#[must_use]
pub fn executable_name(title: &str) -> String {
    let folded = crate::brief::fold(title);
    let words = folded.split(|c: char| !c.is_ascii_alphanumeric());
    let name: String = words
        .filter_map(|w| w.chars().next().map(|c| (c.to_ascii_uppercase(), &w[1..])))
        .map(|(first, rest)| format!("{first}{rest}"))
        .collect();
    if name.is_empty() {
        "Jeu".to_owned()
    } else {
        name
    }
}

/// Le jeu change de titre : même texte de `.seproj` ou de `.seserver` avec le nouveau nom.
/// Un nom choisi à la main, différent de l'ancien titre, est gardé.
#[must_use]
pub fn renamed(text: &str, old: &str, new: &str) -> String {
    let pairs = [
        (format!("name = {old:?}"), format!("name = {new:?}")),
        (
            format!("executable = {:?}", executable_name(old)),
            format!("executable = {:?}", executable_name(new)),
        ),
    ];
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let end = &line[line.trim_end().len()..];
        match pairs.iter().find(|(from, _)| from == line.trim_end()) {
            Some((_, to)) => out.push_str(&format!("{to}{end}")),
            None => out.push_str(line),
        }
    }
    out
}

/// Places d'une configuration de serveur.
#[must_use]
pub fn slots_of(text: &str) -> Option<usize> {
    text.lines()
        .find_map(|l| l.strip_prefix("slots = "))
        .and_then(|v| v.trim().parse().ok())
}

/// Configuration avec `slots` places ; le reste, port compris, ne change pas.
#[must_use]
pub fn with_slots(text: &str, slots: usize) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if line.starts_with("slots = ") {
            let end = &line[line.trim_end().len()..];
            out.push_str(&format!("slots = {slots}{end}"));
        } else {
            out.push_str(line);
        }
    }
    out
}

/// Places du serveur quand la grille passe de `before` à `after` voitures : jamais plus que de
/// voitures, sinon un joueur resterait à pied au bord de la route.
#[must_use]
pub fn seats_for(slots: usize, before: usize, after: usize) -> usize {
    // Une grille trop petite limitait les places : elles reviennent avec les voitures.
    let wanted = if slots >= before { slots.max(4) } else { slots };
    wanted.min(after).max(1)
}

/// Fichiers cités par aucune scène, à garder dans le jeu compilé.
pub const KEEP: [&str; 2] = ["ui", "audio/race"];

/// Sections du `.seproj` propres au jeu : fichiers gardés, partie en ligne.
pub const SECTIONS: &str = r#"# Écrans et sons, lus par le moteur : gardés dans le jeu compilé.
[pipeline]
keep = ["ui", "audio/race"]

# Partie en ligne, proposée par le menu du jeu : réglages du serveur et adresse.
[multiplayer]
server = "course.seserver"
address = "127.0.0.1:5000"
menu = true
"#;

/// Fichier `.seproj` d'un jeu dont les assets sont dans `assets`.
#[must_use]
pub fn project_text(title: &str, assets: &str) -> String {
    format!(
        "version = 1\nname = {title:?}\ngame_version = \"0.1.0\"\nexecutable = {:?}\nassets = {assets:?}\n\
         start_scene = \"{SCENE_FILE}\"\nfilter = \"linear\"\n\n{SECTIONS}",
        executable_name(title)
    )
}

/// Difficultés et leur nom au menu.
pub const DIFFICULTY_LABELS: [(&str, &str); 3] = [
    ("facile", "Tranquilles"),
    ("normale", "Normaux"),
    ("difficile", "Redoutables"),
];

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default() + "\n"
}

/// Configuration du serveur de jeu.
#[must_use]
pub fn server_config(title: &str, players: u32) -> String {
    format!(
        "# Partie en ligne : cargo run --release -p server -- --config assets/{SERVER_FILE}\n\
         # Les places sans joueur sont tenues par l'IA.\n\
         version = 1\nname = {title:?}\nbind = \"0.0.0.0\"\nport = 5000\nslots = {players}\n\
         tick_rate = 20.0\nscene = {SCENE_FILE:?}\nplayer_speed = 5.0\n\
         aoi_cell_size = 400.0\n"
    )
}

/// Jeu complet, prêt à écrire.
#[derive(Debug, Clone)]
pub struct RaceProject {
    /// Points de la route.
    pub nodes: Vec<Node>,
    /// Composants de toutes les entités de la scène.
    pub scene: Built,
    /// Autres fichiers, relatifs aux assets (scène comprise).
    pub files: Vec<BuiltFile>,
    /// Longueur de la route (m).
    pub length: f32,
}

/// Texte d'une scène `.sescene`.
#[must_use]
pub fn scene_text(entities: &[se_ecs::SerializedComponents]) -> String {
    let entities: Vec<Value> = entities
        .iter()
        .enumerate()
        .map(|(i, c)| json!({ "id": i + 1, "components": c }))
        .collect();
    pretty(&json!({ "version": se_core::SCENE_VERSION, "entities": entities }))
}

/// Compteur affiché en course : sans classement, ni place ni liste (pas de cadre vide).
#[must_use]
pub fn hud_screen(game: &RaceGame) -> String {
    if game.ranked() {
        return HUD.to_owned();
    }
    let Ok(mut screen) = serde_json::from_str::<Value>(HUD) else {
        return HUD.to_owned();
    };
    if let Some(corner) = screen
        .pointer_mut("/root/children/0/children")
        .and_then(Value::as_array_mut)
    {
        corner.truncate(1);
        if let Some(lines) = corner
            .first_mut()
            .and_then(|panel| panel.get_mut("children"))
            .and_then(Value::as_array_mut)
        {
            lines.retain(|l| l["id"] == "course.lap");
        }
    }
    pretty(&screen)
}

/// Fichiers d'un jeu de voiture qui ne dépendent pas du circuit : sons, écrans, commandes.
#[must_use]
pub fn common_files(game: &RaceGame) -> Vec<BuiltFile> {
    let mut files = crate::sounds::sound_files();
    files.push((HUD_FILE.to_owned(), hud_screen(game).into_bytes()));
    files.extend(
        [
            ("ui/course_pause.seui", PAUSE),
            ("ui/course_resultats.seui", RESULTS),
            ("input.toml", INPUT),
        ]
        .map(|(path, text)| (path.to_owned(), text.as_bytes().to_vec())),
    );
    files
}

/// Construit le jeu décrit par `brief`.
///
/// # Errors
/// Réglages hors limites ou aucun tracé possible.
pub fn build_project(brief: &Brief) -> Result<RaceProject, RaceError> {
    brief.game.validate()?;
    build_project_on(brief, generate_nodes(&brief.track, &brief.game)?)
}

/// Comme [`build_project`], sur une route dessinée à la main : `brief.track` ne sert pas.
///
/// # Errors
/// Réglages hors limites, ou route trop serrée, trop raide ou qui se croise.
pub fn build_project_on(brief: &Brief, nodes: Vec<Node>) -> Result<RaceProject, RaceError> {
    brief.game.validate()?;
    let nodes = rounded(nodes);
    let ground = ground_of(&brief.game, &nodes)?;
    let mut scene = Built::default();
    for value in base_entities(brief, &nodes) {
        if let Value::Object(map) = value {
            scene.entities.push(map.into_iter().collect());
        }
    }
    for part in [
        build_cars(&brief.game, &ground)?,
        build_road(&brief.game, &nodes, &ground),
    ] {
        scene.entities.extend(part.entities);
        scene.files.extend(part.files);
    }
    let mut files = common_files(&brief.game);
    let text = |path: &str, text: String| (path.to_owned(), text.into_bytes());
    files.extend([
        text(MENU_FILE, menu_screen(&brief.game)),
        text(SERVER_FILE, server_config(&brief.game.title, brief.players)),
        text(SCENE_FILE, scene_text(&scene.entities)),
    ]);
    Ok(RaceProject {
        nodes,
        scene,
        files,
        length: ground.track.length,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_never_a_player_without_a_car() {
        assert_eq!(seats_for(4, 8, 2), 2);
        assert_eq!(seats_for(1, 1, 8), 4);
        assert_eq!(seats_for(3, 8, 12), 3);
        assert_eq!(seats_for(8, 8, 12), 8);
        // Le port choisi à la main reste.
        let text = server_config("Course", 4).replace("5000", "6000");
        let text = with_slots(&text, 2);
        assert_eq!(slots_of(&text), Some(2));
        assert!(text.contains("port = 6000"));
    }

    #[test]
    fn a_new_title_reaches_the_project_files() {
        assert_eq!(executable_name("Grand Prix de l'île"), "GrandPrixDeLIle");
        assert_eq!(executable_name("★"), "Jeu");
        let text = project_text("Grand Prix de l'île", "assets");
        assert_eq!(
            renamed(&text, "Grand Prix de l'île", "Turbo Island"),
            project_text("Turbo Island", "assets")
        );
        let server = server_config("Turbo Island", 8);
        assert_eq!(renamed(&server, "Autre", "Nouveau"), server);
    }

    #[test]
    fn a_sentence_gives_a_loadable_project() {
        let brief = Brief::from_text("fais-moi un jeu de course avec 8 voitures sur une île");
        let project = build_project(&brief).unwrap();
        let mut engine = se_core::Engine::new(20.0).unwrap();
        crate::systems::install(&mut engine).unwrap();
        se_audio::register_audio_components(&mut engine.registry).unwrap();
        let scene = project.files.iter().find(|(p, _)| p == SCENE_FILE).unwrap();
        let dir = std::env::temp_dir().join(format!("se_race_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("course.sescene");
        std::fs::write(&path, &scene.1).unwrap();
        let count = engine.load_scene(&path).unwrap();
        assert_eq!(count, project.scene.entities.len());
        assert!(!crate::scene::is_stale(&mut engine.world));
        // Chaque modèle cité est produit.
        for e in &project.scene.entities {
            if let Some(m) = e.get("Model3d") {
                let m = m["model"].as_str().unwrap();
                assert!(project.scene.files.iter().any(|(p, _)| p == m), "{m}");
            }
        }
        for name in [
            "course_menu",
            "course_hud",
            "course_pause",
            "course_resultats",
        ] {
            let (path, bytes) = project
                .files
                .iter()
                .find(|(p, _)| *p == format!("ui/{name}.seui"))
                .unwrap();
            se_ui::ScreenDoc::parse(std::str::from_utf8(bytes).unwrap(), path).unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
