//! Passer un jeu solo en ligne : à partir d'une scène jouée seul, les fichiers que réclame une
//! partie à plusieurs (scène du serveur, `.seserver`, règles Luau, section `[multiplayer]`).
//!
//! Rien n'est écrit ici : l'éditeur reçoit les textes et les enregistre par ses commandes, donc
//! un seul Ctrl+Z annule tout. Le jeu solo n'est pas touché.

use serde_json::{Map, Value, json};

use crate::StarterError;

/// Relais des parties entre amis tenu par le projet SimpleEngine (phase 215), écrit dans les jeux
/// en ligne neufs : un code y marche par internet sans rien installer. Le retirer ou mettre le
/// sien ne demande que de changer la ligne du `.seproj`.
pub const PUBLIC_RELAY: &str = "serelais://se.simplegames.fr:4700/\
    024c8fd472f812f6807e35db6a9131657413fd3dc892f12875b0c405a31b0044\
    ?web=wss://se.simplegames.fr/relais";

/// `.seproj` d'un jeu neuf, avec [`PUBLIC_RELAY`] dans sa section `[multiplayer]` ; sans cette
/// section, il est rendu tel quel.
#[must_use]
pub fn with_public_relay(project: &str) -> String {
    let relay = format!(
        "[multiplayer]\n# Relais de SimpleEngine : les codes d'invitation marchent aussi par internet. Sans cette\n\
         # ligne, ils ne marchent que dans la même maison. On peut mettre le sien.\n\
         relay = {}\n",
        quoted(PUBLIC_RELAY)
    );
    project.replacen("[multiplayer]\n", &relay, 1)
}

/// Configuration du serveur créée, relative aux assets.
pub const ONLINE_SERVER: &str = "serveur.seserver";
/// Règles de la partie, relatives aux assets.
pub const ONLINE_RULES: &str = "resources/partie/server/main.luau";
const RULES: &str = include_str!("../online/main.luau");
const MANIFEST: &str = "version = 1\nname = \"partie\"\n\
    description = \"Règles de la partie en ligne\"\nresource_version = \"1.0.0\"\n\
    server_scripts = [\"server/main.luau\"]\n";
/// Pesanteur du moteur (m/s²).
const GRAVITY: f64 = 9.81;
/// Noms habituels d'un personnage joué.
const HERO_NAMES: [&str; 9] = [
    "heros",
    "héros",
    "hero",
    "joueur",
    "player",
    "personnage",
    "perso",
    "bille",
    "vaisseau",
];
/// Débuts de nom d'objets que l'on ramasse.
const PICKUP_NAMES: [&str; 14] = [
    "piece", "pièce", "cristal", "etoile", "étoile", "gemme", "fruit", "bonus", "tresor", "trésor",
    "coin", "star", "gem", "crystal",
];

/// Ce qu'il faut savoir du jeu solo.
pub struct SoloGame<'a> {
    /// Nom du jeu.
    pub name: &'a str,
    /// Texte du `.seproj`.
    pub project_text: &'a str,
    /// Scène à jouer à plusieurs, relative aux assets.
    pub scene_path: &'a str,
    /// Contenu de cette scène.
    pub scene: &'a Value,
    /// Nom du personnage du joueur ; `None` : trouvé d'après les noms et les scripts.
    pub hero: Option<&'a str>,
    /// Le jeu garde sa partie solo et propose le jeu en ligne par un bouton (action `online`).
    pub keep_solo: bool,
    /// Texte d'un script de scène (`heros.luau`), s'il existe.
    pub script: &'a dyn Fn(&str) -> Option<String>,
}

/// Comment les joueurs se déplacent en ligne.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnlineView {
    /// 2D vue de dessus : huit directions.
    TopDown,
    /// 2D vue de côté : marche, saut et pesanteur.
    Side,
    /// 3D.
    ThreeD,
}

impl OnlineView {
    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::TopDown => "2D vue de dessus",
            Self::Side => "2D vue de côté, avec saut",
            Self::ThreeD => "3D",
        }
    }
}

/// Fichiers d'une partie à plusieurs et ce qu'il reste à savoir.
#[derive(Debug, Clone, PartialEq)]
pub struct OnlineGame {
    /// Fichiers à créer : chemin relatif aux assets, texte.
    pub files: Vec<(String, String)>,
    /// Nouveau texte du `.seproj`.
    pub project_text: String,
    /// Scène jouée en ligne, relative aux assets.
    pub scene: String,
    /// Personnage dont les joueurs prennent l'apparence.
    pub hero: String,
    /// Déplacement choisi.
    pub view: OnlineView,
    /// Début du nom des objets qui rapportent un point, vide s'il n'y en a pas.
    pub pickup: String,
    /// Scripts du jeu solo qui ne tournent pas en ligne.
    pub idle_scripts: Vec<String>,
}

fn components(entity: &Value) -> Option<&Map<String, Value>> {
    entity.get("components")?.as_object()
}

fn name_of(entity: &Value) -> &str {
    components(entity)
        .and_then(|c| c.get("Name"))
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// Scripts de l'entité, le principal d'abord.
fn scripts_of(entity: &Value) -> Vec<&str> {
    let Some(script) = components(entity).and_then(|c| c.get("Script")) else {
        return Vec::new();
    };
    let more = script.get("more").and_then(Value::as_array);
    (script.get("path").into_iter())
        .chain(more.into_iter().flatten())
        .filter_map(Value::as_str)
        .collect()
}

/// Image ou modèle visible, et `true` en 3D.
fn look(entity: &Value) -> Option<(&str, bool)> {
    let c = components(entity)?;
    let text = |component: &str, field: &str| c.get(component)?.get(field)?.as_str();
    text("Model3d", "model")
        .map(|m| (m, true))
        .or_else(|| text("Sprite", "image").map(|i| (i, false)))
}

fn number(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|n| n.is_finite())
}

/// Nom sans son numéro : « piece 12 » → « piece ».
fn stem(name: &str) -> &str {
    name.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, ' ' | '_' | '-' | '#'))
}

fn find_hero<'a>(game: &SoloGame, entities: &'a [Value]) -> Result<&'a Value, StarterError> {
    let visible = || entities.iter().filter(|e| look(e).is_some());
    let known = || {
        // Une seule fois « piece » pour « piece 1 » à « piece 20 » : le personnage se verrait mal.
        let mut names: Vec<&str> = Vec::new();
        for name in visible().map(name_of).filter(|n| !n.is_empty()) {
            if !names.iter().any(|n| stem(n) == stem(name)) {
                names.push(name);
            }
        }
        if names.is_empty() {
            "aucune".to_owned()
        } else {
            names.join(", ")
        }
    };
    if let Some(wanted) = game.hero {
        return visible().find(|e| name_of(e) == wanted).ok_or_else(|| {
            StarterError::Online(format!(
                "aucune entité visible nommée « {wanted} » dans « {} » ; entités avec une image \
                 ou un modèle : {}",
                game.scene_path,
                known()
            ))
        });
    }
    let plays = |e: &Value| {
        (scripts_of(e).into_iter())
            .filter_map(|s| (game.script)(s))
            .any(|text| text.contains("input."))
    };
    let named = |e: &Value| HERO_NAMES.contains(&stem(&name_of(e).to_lowercase()));
    visible()
        .find(|e| plays(e) && named(e))
        .or_else(|| visible().find(|e| plays(e)))
        .or_else(|| visible().find(|e| named(e)))
        .ok_or_else(|| {
            StarterError::Online(format!(
                "personnage du joueur introuvable dans « {} » : donner son nom avec `hero` ; \
                 entités avec une image ou un modèle : {}",
                game.scene_path,
                known()
            ))
        })
}

/// Le personnage et ce qui lui est attaché : le serveur crée ceux des joueurs.
fn attached_to(hero: &Value, entities: &[Value]) -> Vec<u64> {
    let id = |e: &Value| e.get("id").and_then(Value::as_u64);
    let mut gone: Vec<u64> = id(hero).into_iter().collect();
    loop {
        let before = gone.len();
        for e in entities {
            let parent = components(e)
                .and_then(|c| c.get("Parent"))
                .and_then(|p| p.get("id"))
                .and_then(Value::as_u64);
            if let (Some(own), Some(parent)) = (id(e), parent)
                && gone.contains(&parent)
                && !gone.contains(&own)
            {
                gone.push(own);
            }
        }
        if gone.len() == before {
            return gone;
        }
    }
}

/// Scène du serveur : le décor et les textes fixes, sans héros, caméra ni script.
fn online_scene(scene: &Value, hero: &Value, entities: &[Value]) -> Value {
    let gone = attached_to(hero, entities);
    let mut kept: Vec<Value> = Vec::new();
    for e in entities {
        let id = e.get("id").and_then(Value::as_u64);
        let Some(c) = components(e) else { continue };
        let camera = c.contains_key("Camera2d") || c.contains_key("Camera3d");
        // Un texte tenu à jour par un script resterait figé.
        let live_text = c.contains_key("Script") && c.contains_key("UiLabel");
        if e == hero || id.is_some_and(|id| gone.contains(&id)) || camera || live_text {
            continue;
        }
        let mut e = e.clone();
        if let Some(c) = e.get_mut("components").and_then(Value::as_object_mut)
            && c.remove("Script").is_some()
        {
            c.remove("Data");
        }
        kept.push(e);
    }
    kept.push(json!({ "components": {
        "Name": "scores en ligne",
        "UiLabel": {
            "text": "En attente de joueurs", "position": [24, 24], "size": 24, "role": "score",
        },
    }}));
    let mut out = scene.clone();
    out["entities"] = Value::Array(kept);
    out
}

/// Section `[character]` d'un personnage vu de côté ou en 3D : sa taille et son saut, calculés
/// depuis ceux du jeu solo.
fn character(hero: &Value, script: &str, view: OnlineView) -> String {
    let c = components(hero);
    let get = |name: &str| c.and_then(|c| c.get(name));
    let shape = get("Collider").and_then(|v| v.get("shape"));
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let body = if view == OnlineView::ThreeD {
        "RigidBody3d"
    } else {
        "RigidBody"
    };
    // Le modèle 3D crée son corps dans son script : la pesanteur s'y lit aussi.
    let scale = number(get(body).and_then(|b| b.get("gravity_scale")))
        .or_else(|| {
            let after = script.split_once("gravity_scale = ")?.1;
            let end = after.find(|c: char| !c.is_ascii_digit() && c != '.')?;
            after[..end].parse().ok()
        })
        .filter(|s| *s > 0.0)
        .unwrap_or(1.0);
    let gravity = GRAVITY * scale;
    let mut lines = vec![format!("gravity = {:?}", round(gravity))];
    if let Some(jump) = number(get("Data").and_then(|d| d.get("jump"))).filter(|j| *j > 0.0) {
        // Hauteur atteinte par un saut lancé à cette vitesse.
        lines.push(format!(
            "jump_height = {:?}",
            round((jump * jump / (2.0 * gravity)).min(20.0))
        ));
    }
    if view == OnlineView::Side {
        lines.insert(0, "view = \"side\"".to_owned());
        let half = shape
            .and_then(|s| s.get("box"))
            .and_then(|b| b.get("half_extents"))
            .map(|h| (number(h.get(0)), number(h.get(1))));
        if let Some((Some(x), Some(y))) = half
            && x > 0.05
            && y > 0.1
        {
            lines.push(format!("height = {:?}", round(y * 2.0)));
            lines.push(format!(
                "crouch_height = {:?}",
                round((y * 1.4).max(x.min(y) * 2.0))
            ));
            lines.push(format!("radius = {:?}", round(x.min(y))));
        }
    }
    format!(
        "\n# Le personnage : taille, saut et pesanteur du jeu en solo.\n[character]\n{}\n",
        lines.join("\n")
    )
}

/// Plus bas point du décor solide, en 2D ou en 3D.
fn lowest_ground(entities: &[Value], place: &str, collider: &str) -> Option<f64> {
    entities
        .iter()
        .filter_map(|e| {
            let c = components(e)?;
            c.get(collider)?;
            number(c.get(place)?.get("translation")?.get(1))
        })
        .reduce(f64::min)
}

fn quoted(text: &str) -> String {
    toml::Value::String(text.to_owned()).to_string()
}

/// Prépare la partie à plusieurs du jeu `game`.
///
/// # Errors
/// [`StarterError::Online`] : jeu déjà en ligne, personnage introuvable, scène illisible.
pub fn make_online(game: &SoloGame) -> Result<OnlineGame, StarterError> {
    let project: toml::Table = game
        .project_text
        .parse()
        .map_err(|e| StarterError::Online(format!("fichier .seproj illisible : {e}")))?;
    if project.contains_key("multiplayer") {
        return Err(StarterError::Online(format!(
            "« {} » se joue déjà à plusieurs : play_multiplayer, ou le bouton « Jouer à \
             plusieurs », l'essaie sur cet ordinateur",
            game.name
        )));
    }
    let entities = game
        .scene
        .get("entities")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            StarterError::Online(format!(
                "« {} » n'a pas de liste d'entités",
                game.scene_path
            ))
        })?;
    let hero = find_hero(game, entities)?;
    let Some((image, three_d)) = look(hero) else {
        return Err(StarterError::Online(
            "personnage sans image ni modèle".to_owned(),
        ));
    };
    let c = components(hero);
    let get = |component: &str, field: &str| c.and_then(|c| c.get(component)?.get(field));
    let falls = get("RigidBody", "kind").and_then(Value::as_str) == Some("dynamic")
        && number(get("RigidBody", "gravity_scale")) != Some(0.0);
    let view = match (three_d, falls) {
        (true, _) => OnlineView::ThreeD,
        (false, true) => OnlineView::Side,
        (false, false) => OnlineView::TopDown,
    };
    let (place, collider) = if three_d {
        ("Transform3d", "Collider3d")
    } else {
        ("Transform", "Collider")
    };
    let at =
        |i: usize| number(get(place, "translation").and_then(|t| t.get(i))).unwrap_or_default();

    let base = game.scene_path.trim_end_matches(".sescene");
    let scene = format!("{base}-en-ligne.sescene");
    let mut idle_scripts: Vec<String> = entities
        .iter()
        .flat_map(scripts_of)
        .map(str::to_owned)
        .collect();
    idle_scripts.sort();
    idle_scripts.dedup();
    let pickup = entities
        .iter()
        .filter(|e| *e != hero && look(e).is_some() && !scripts_of(e).is_empty())
        .map(|e| stem(name_of(e)))
        .find(|s| PICKUP_NAMES.contains(&s.to_lowercase().as_str()))
        .unwrap_or_default()
        .to_owned();

    // Le serveur compte la profondeur à l'envers : son plan est (X, −Z).
    let spawn = [at(0), if three_d { -at(2) } else { at(1) }];
    let speed = number(get("Data", "speed"))
        .filter(|s| *s > 0.0)
        .unwrap_or(5.0);
    let mut server = format!(
        "# Réglages du serveur. Le bouton « Jouer à plusieurs » de l'éditeur le lance.\n\
         version = 1\nname = {}\nbind = \"0.0.0.0\"\nport = 5000\nslots = 16\n\
         tick_rate = 20.0\nscene = {}\n{} = {}\nplayer_speed = {speed:?}\n\
         spawn = [{:?}, {:?}]\nrespawn_mode = \"spawn\"\n",
        quoted(game.name),
        quoted(&scene),
        if three_d {
            "player_model"
        } else {
            "player_sprite"
        },
        quoted(image),
        spawn[0],
        spawn[1],
    );
    if view != OnlineView::TopDown {
        let scripts = scripts_of(hero).into_iter();
        let text: Vec<String> = scripts.filter_map(|s| (game.script)(s)).collect();
        server.push_str(&character(hero, &text.join("\n"), view));
    }

    let fall = (view != OnlineView::TopDown)
        .then(|| lowest_ground(entities, place, collider))
        .flatten()
        .map_or_else(|| "nil".to_owned(), |y| format!("{:?}", (y - 6.0).round()));
    let start = if three_d {
        format!("{{ {:?}, {:?}, {:?} }}", at(0), at(1), at(2))
    } else {
        format!("{{ {:?}, {:?} }}", at(0), at(1))
    };
    let rules = RULES
        .replace("@PICKUP@", &json!(pickup).to_string())
        .replace("@START@", &start)
        .replace("@FALL@", &fall)
        .replace("@PLACE@", &json!(place).to_string());

    let mut project_text = game.project_text.trim_end().to_owned();
    project_text.push_str(&format!(
        "\n\n# Partie en ligne : réglages du serveur (dans assets/) et adresse que rejoint le jeu \
         compilé.\n[multiplayer]\nserver = {}\naddress = \"127.0.0.1:5000\"\n",
        quoted(ONLINE_SERVER)
    ));
    if game.keep_solo {
        project_text.push_str(
            "# Le jeu s'ouvre en solo ; un bouton d'écran d'action « online » rejoint le serveur.\n\
             menu = true\n",
        );
    } else {
        project_text.push_str(
            "# Le jeu compilé s'ouvre sur « Inviter des amis » ou « Rejoindre avec un code ».\n\
             friends = true\n",
        );
    }
    let mut project_text = with_public_relay(&project_text);
    if !project.contains_key("pipeline") {
        project_text.push_str(&format!(
            "\n# Images et modèles de la scène en ligne : gardés dans le jeu compilé.\n\
             [pipeline]\nkeep = [{}]\n",
            quoted(&scene)
        ));
    }

    let mut scene_text = serde_json::to_string_pretty(&online_scene(game.scene, hero, entities))
        .map_err(|e| StarterError::Online(e.to_string()))?;
    scene_text.push('\n');
    Ok(OnlineGame {
        files: vec![
            (scene.clone(), scene_text),
            (ONLINE_SERVER.to_owned(), server),
            (
                "resources/partie/partie.seres".to_owned(),
                MANIFEST.to_owned(),
            ),
            (ONLINE_RULES.to_owned(), rules),
        ],
        project_text,
        scene,
        hero: name_of(hero).to_owned(),
        view,
        pickup,
        idle_scripts,
    })
}
