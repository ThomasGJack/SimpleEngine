//! Outils MCP des jeux de voiture (phase 171) : une phrase donne un jeu complet, puis chaque
//! outil retouche une partie (tracé, règles, voitures, décor) et refait ce qui en dépend.
//!
//! Chaque modification passe par une seule [`Command`] : `undo` rend l'état d'avant, modèles
//! compris. La scène du jeu est enregistrée après chaque retouche, pour que le jeu compilé et
//! le serveur aient toujours la dernière version.

use std::path::{Path, PathBuf};

use glam::DVec3;
use se_command::{Command, EntityId, assign_ids, existing_ids};
use se_ecs::prelude::With;
use se_ecs::{Environment, Transform3d};
use se_race::brief::{self, Brief, color_of};
use se_race::ground::sea_level;
use se_race::layout::{TrackRequest, generate_nodes};
use se_race::project::{self, HUD_FILE, MENU_FILE, SCENE_FILE, SERVER_FILE, build_project};
use se_race::scene::{Rebuild, ground_of, node_of, rebuild_commands, track_points};
use se_race::settings::{Family, MAX_CARS, MAX_POINTS, WATER_WIDTH, default_grid, is_night};
use se_race::sim::{TestDrive, test_drive, tune};
use se_race::track::Node;
use se_race::{
    CarSpec, CarStyle, Difficulty, Handling, Landscape, Phase, RaceGame, RaceMode, RaceState,
    Suspension, TrackPoint,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContext, ToolHints};

/// Ticks au plus d'une course jouée d'un coup par `race_control` (30 minutes de jeu).
const MAX_RUN_TICKS: u64 = 36_000;

/// Fichiers `.seproj` d'un dossier, par ordre alphabétique.
fn projects_in(root: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(root)?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "seproj"))
        .collect();
    found.sort();
    Ok(found)
}

fn names<T: Copy>(all: &[T], name: impl Fn(T) -> &'static str) -> Value {
    json!({ "type": "string", "enum": all.iter().map(|v| name(*v)).collect::<Vec<_>>() })
}

/// Définitions des outils.
#[must_use]
pub fn race_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scenes};
    let mode = names(RaceMode::ALL, RaceMode::name);
    let landscape = names(Landscape::ALL, Landscape::name);
    let difficulty = names(Difficulty::ALL, Difficulty::name);
    let style = names(CarStyle::ALL, CarStyle::name);
    let handling = names(Handling::ALL, Handling::name);
    let suspension = names(Suspension::ALL, Suspension::name);
    let weather =
        json!({ "type": "string", "enum": ["clear", "cloudy", "rain", "storm", "fog", "snow"] });
    let number = json!({ "type": "number" });
    let boolean = json!({ "type": "boolean" });
    let vec3 = json!({ "type": "array", "items": number, "minItems": 3, "maxItems": 3 });
    vec![
        ToolDef {
            name: "race_create",
            description: "Une phrase → un jeu de course complet et jouable, sans code, en voiture, en moto ou en bateau : circuit ou route, relief, décor, véhicules, adversaires, menu, compteur, classement, sons, partie en réseau. Ex. « une course de 8 voitures sur une île », « échapper à la police en ville la nuit », « du drift en montagne avec une muscle car noire », « une course réaliste de rallye » (pneus, freins et dégâts simulés), « une course de 6 motos en montagne », « une course de bateaux autour d'une île », « 5 jet-skis à la plage » (circuit sur l'eau, entre des bouées), « une moto contre 3 voitures ». Les autres arguments précisent ou corrigent ce que la phrase laisse libre. `notes` dans la réponse : ce que la phrase demande et que le jeu ne fait pas, à dire à l'utilisateur. L'IA fait un tour d'essai et règle les adversaires. Écrit la scène scenes/course.sescene et le projet, et remplace la scène ouverte (`confirm: true` si elle n'est pas vide). Ensuite : screenshot, race_control, puis race_track, race_rules, race_cars, race_scenery pour retoucher, build_game pour distribuer.",
            schema: object(
                json!({
                    "description": { "type": "string", "description": "Le jeu voulu, en langage courant" },
                    "title": { "type": "string" },
                    "mode": mode,
                    "laps": { "type": "integer", "minimum": 1, "maximum": 99 },
                    "cars": { "type": "integer", "minimum": 1, "maximum": MAX_CARS, "description": "Véhicules sur la grille, joueur compris" },
                    "landscape": landscape,
                    "difficulty": difficulty,
                    "length": { "type": "number", "description": "Longueur de la route (m), 300 à 6000" },
                    "closed": { "type": "boolean", "description": "Boucle (vrai) ou route d'un point à un autre (faux)" },
                    "players": { "type": "integer", "minimum": 1, "maximum": MAX_CARS, "description": "Joueurs en réseau au plus" },
                    "confirm": boolean
                }),
                &["description"],
            ),
            permission: Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "race_track",
            description: "Change le tracé du jeu de course. Nouveau tracé tiré au sort : `length` (m), `twisty` (0 larges courbes, 1 sinueux), `relief` (0 plat, 1 montées marquées), `seed`. Tracé dessiné : `points` [[x, y, z], …] (4 à 64, 25 m d'écart au moins, y = hauteur ; sur une île, un tracé dessiné sous la mer est remonté ; pour des bateaux la hauteur est ignorée). Réglages gardés avec le tracé actuel si eux seuls sont donnés : `width` (m), `banking` (relevé des virages, degrés), `barriers`, `closed`. Refait la route, le relief et le décor, et rend un tour d'essai. Annulable.",
            schema: object(
                json!({
                    "length": number, "twisty": number, "relief": number,
                    "seed": { "type": "integer", "minimum": 0 },
                    "points": { "type": "array", "items": vec3, "maxItems": MAX_POINTS },
                    "width": number, "banking": number, "barriers": boolean, "closed": boolean
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "race_track_point",
            description: "Retouche un seul point de la route (voir race_status) : `action` move (déplacer : `position` [x, y, z] ou `offset` ajouté), add (insérer après `index`, au milieu du morceau suivant sauf `position`), remove. `width` (m) et `bank` (degrés, positif = bord droit plus haut) règlent la route à cet endroit. Annulable.",
            schema: object(
                json!({
                    "index": { "type": "integer", "minimum": 0 },
                    "action": { "type": "string", "enum": ["move", "add", "remove"] },
                    "position": vec3, "offset": vec3,
                    "width": number, "bank": number
                }),
                &["index"],
            ),
            permission: Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "race_rules",
            description: "Change les règles : `title`, `mode`, `laps`, `duration` (s, poursuite), `countdown` (s), `difficulty`, `traffic` (voitures de circulation), `music` (fichier des assets, \"\" = aucune), `players` (places du serveur en ligne). Un nouveau mode adapte les voitures : adversaires ajoutés s'il n'y en avait pas, police pour une poursuite. Changer la difficulté fait régler les adversaires par un tour d'essai. Annulable.",
            schema: object(
                json!({
                    "title": { "type": "string" }, "mode": mode,
                    "laps": { "type": "integer", "minimum": 1, "maximum": 99 },
                    "duration": number, "countdown": number, "difficulty": difficulty,
                    "traffic": { "type": "integer", "minimum": 0, "maximum": 40 },
                    "music": { "type": "string" },
                    "players": { "type": "integer", "minimum": 1, "maximum": MAX_CARS }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "race_cars",
            description: "Change les voitures, motos ou bateaux : `count` (nombre sur la grille), et pour la voiture `car` (0 = joueur, défaut ; \"all\" = toutes, \"opponents\" = adversaires) : `name`, `style`, `color` (rouge, bleu… ou #rrggbb), `handling` (facile, normale, glissante, realiste : pneus, suspension, freins, moteur, boîte et dégâts simulés), `suspension` (souple : la caisse plonge et penche davantage ; normale ; ferme : elle reste à plat), `max_speed` (km/h), `tuning` (réglages fins d'une voiture réaliste, posés sur ceux du style : {\"mass\": 1350, \"power_kw\": 300, \"front_drive\": 0.4, \"tyre_grip\": 1.1}, mêmes noms que vehicle_set_params ; null retire un réglage), `vehicle` (fichier .sevehicle des assets : la voiture réaliste reprend tous ses réglages et son modèle), `model` (.glb des assets à la place du modèle fourni, \"\" pour y revenir ; ses roues tournent et braquent si leurs objets s'appellent wheel_fl, wheel_fr, wheel_rl et wheel_rr), `engine` (bruit du moteur : berline, citadine, sportive, gt, muscle, rallye, police, piste, tout_terrain, camion, moto, diesel, electrique, ou un objet `{\"preset\": \"muscle\", \"crackle\": 0.8}` ; détail des réglages dans vehicle_sound), `tyres` (pneus qui glissent : `{\"sound\": 0.5, \"smoke\": 2, \"dust\": 1, \"marks\": 1}`, ou \"auto\" ; voir vehicle_tyres). `garage` : voitures que le joueur peut choisir au menu et en ligne, ex. [{\"name\": \"Orvane\", \"model\": \"models/orvane.glb\", \"style\": \"gt\"}] (liste vide : celles de la grille). Ex. « une petite sportive rouge facile à conduire » → style sportive, color rouge, handling facile. Motos : moto, moto-sport, moto-cross, scooter, mélangeables avec des voitures. Bateaux : hors-bord, vedette, jet-ski ; donner un bateau au joueur ou à `all` met tout le monde sur l'eau et le circuit entre des bouées (tracé gardé s'il reste praticable), une voiture ou une moto ramène sur la terre. Annulable.",
            schema: object(
                json!({
                    "count": { "type": "integer", "minimum": 1, "maximum": MAX_CARS },
                    "car": { "description": "Numéro, nom du pilote, \"all\" ou \"opponents\"" },
                    "name": { "type": "string" }, "style": style,
                    "color": { "type": "string" }, "handling": handling, "suspension": suspension,
                    "max_speed": number, "model": { "type": "string" },
                    "tuning": { "type": "object", "additionalProperties": { "type": ["number", "null"] } },
                    "vehicle": { "type": "string" },
                    "engine": { "description": "Bruit du moteur : un nom, \"auto\" (celui du style) ou un objet de réglages" },
                    "tyres": { "description": "Pneus qui glissent : objet { sound, smoke, dust, marks } ou \"auto\"" },
                    "garage": { "type": "array", "maxItems": MAX_CARS, "items": { "type": "object" } }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "race_scenery",
            description: "Change le paysage du jeu de course : `landscape`, `decor` (densité 0 à 1), `seed` (autre relief et autre décor), `time_of_day` (0 à 24 h), `weather`, `lights` (route éclairée ; suit l'heure sans ce réglage). Les objets ajoutés à la main restent en place. Annulable.",
            schema: object(
                json!({
                    "landscape": landscape, "decor": number,
                    "seed": { "type": "integer", "minimum": 0 },
                    "time_of_day": number, "weather": weather, "lights": boolean
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "race_test_drive",
            description: "L'IA conduit le circuit seule, sans rien afficher : le tour se termine-t-il, en combien de temps, où est le passage le plus lent, a-t-elle quitté la route ? `laps` (défaut 1). `tune: true` règle aussi les adversaires pour que la difficulté choisie soit juste sur ce circuit et cette voiture.",
            schema: object(
                json!({
                    "laps": { "type": "integer", "minimum": 1, "maximum": 10 },
                    "tune": boolean
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "race_control",
            description: "Conduit la partie comme un joueur : `action` start (départ), menu (retour au menu), pause, resume, autopilot (`on` : l'IA tient le volant du joueur), finish (l'IA termine la course tout de suite et rend le classement).",
            schema: object(
                json!({
                    "action": { "type": "string", "enum": ["start", "menu", "pause", "resume", "autopilot", "finish"] },
                    "on": boolean
                }),
                &["action"],
            ),
            permission: Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "race_status",
            description: "État du jeu de course : réglages, points de la route (index, position, largeur), véhicules, étape de la partie, classement et temps.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

fn parse<T: for<'a> Deserialize<'a>>(args: &Map<String, Value>) -> Result<T, String> {
    serde_json::from_value(Value::Object(args.clone())).map_err(|e| format!("arguments : {e}"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateArgs {
    description: String,
    title: Option<String>,
    mode: Option<RaceMode>,
    laps: Option<u32>,
    cars: Option<usize>,
    landscape: Option<Landscape>,
    difficulty: Option<Difficulty>,
    length: Option<f32>,
    closed: Option<bool>,
    players: Option<u32>,
    #[serde(rename = "confirm")]
    _confirm: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrackArgs {
    length: Option<f32>,
    twisty: Option<f32>,
    relief: Option<f32>,
    seed: Option<u64>,
    points: Option<Vec<[f64; 3]>>,
    width: Option<f32>,
    banking: Option<f32>,
    barriers: Option<bool>,
    closed: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PointArgs {
    index: usize,
    action: Option<String>,
    position: Option<[f64; 3]>,
    offset: Option<[f64; 3]>,
    width: Option<f32>,
    bank: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesArgs {
    title: Option<String>,
    mode: Option<RaceMode>,
    laps: Option<u32>,
    duration: Option<f32>,
    countdown: Option<f32>,
    difficulty: Option<Difficulty>,
    traffic: Option<u32>,
    music: Option<String>,
    players: Option<u32>,
}

/// Réglages fins et modèle.
type RealCarFile = (std::collections::BTreeMap<String, f32>, Option<String>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CarsArgs {
    count: Option<usize>,
    car: Option<Value>,
    name: Option<String>,
    style: Option<CarStyle>,
    color: Option<String>,
    handling: Option<Handling>,
    suspension: Option<Suspension>,
    max_speed: Option<f32>,
    tuning: Option<std::collections::BTreeMap<String, Option<f32>>>,
    vehicle: Option<String>,
    model: Option<String>,
    engine: Option<Value>,
    tyres: Option<Value>,
    garage: Option<Vec<CarSpec>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneryArgs {
    landscape: Option<Landscape>,
    decor: Option<f32>,
    seed: Option<u64>,
    time_of_day: Option<f32>,
    weather: Option<String>,
    lights: Option<bool>,
}

/// Jeu de la scène, prêt à être retouché.
struct Open {
    id: EntityId,
    game: RaceGame,
    points: Vec<(EntityId, TrackPoint, Transform3d)>,
}

impl Open {
    fn nodes(&self) -> Vec<Node> {
        let node = |(_, p, t): &(EntityId, TrackPoint, Transform3d)| node_of(&self.game, p, t);
        self.points.iter().map(node).collect()
    }
}

fn drive_json(drive: &TestDrive) -> Value {
    json!({
        "finished": drive.finished,
        "laps_s": drive.laps,
        "average_kmh": drive.average_kmh.round(),
        "top_kmh": drive.top_kmh.round(),
        "off_road_s": drive.off_road_s,
        "stuck_at_m": drive.stuck_at_m,
        "slowest": drive.slowest,
    })
}

/// Composant à remplacer.
fn set(id: EntityId, name: &str, value: Value) -> Command {
    Command::SetComponent {
        id,
        name: name.to_owned(),
        value,
    }
}

/// Hauteur minimale d'une route au bord de la mer (m).
const DRY: f32 = 2.0;

/// Point le plus bas, si la mer passe au-dessus de lui ou l'effleure.
fn under_the_sea(game: &RaceGame, nodes: &[Node]) -> Option<usize> {
    if game.on_water() {
        return None;
    }
    let sea = sea_level(game.landscape)?;
    let height = |n: &Node| n.position.y as f32;
    let (index, low) = nodes
        .iter()
        .enumerate()
        .min_by(|a, b| height(a.1).total_cmp(&height(b.1)))?;
    (height(low) < sea + DRY * 0.5).then_some(index)
}

/// Remonte tout le tracé si la mer en couvre une partie : un tracé dessiné à plat (y = 0) reste
/// praticable sur une île.
fn lift_above_sea(game: &RaceGame, nodes: &mut [Node]) -> bool {
    let (Some(sea), Some(low)) = (sea_level(game.landscape), under_the_sea(game, nodes)) else {
        return false;
    };
    let lift = f64::from(sea + DRY) - nodes[low].position.y;
    for node in nodes {
        node.position.y += lift;
    }
    true
}

/// Famille du véhicule du joueur.
fn family(game: &RaceGame) -> Family {
    game.cars.first().map_or(Family::Car, |c| c.style.family())
}

/// L'IA finit un tour de ce tracé.
fn drivable(game: &RaceGame, nodes: &[Node]) -> bool {
    ground_of(game, nodes)
        .is_ok_and(|ground| test_drive(&ground, &game.cars[0].params(), 0.8, 1).finished)
}

/// Le jeu passe de la terre à l'eau, ou l'inverse : tous les véhicules suivent celui du joueur,
/// la largeur aussi, et le tracé est gardé s'il reste praticable. Rend le nouveau tracé.
fn change_ground(
    before: &RaceGame,
    game: &mut RaceGame,
    nodes: &[Node],
) -> Result<Vec<Node>, String> {
    let water = game.on_water();
    let (lead, count) = (game.cars[0].clone(), game.cars.len());
    let grid = default_grid(count, family(game));
    for (car, fresh) in game.cars.iter_mut().zip(grid) {
        if (car.style.family() == Family::Boat) != water {
            car.style = lead.style;
            car.max_speed_kmh = lead.max_speed_kmh;
            car.model = None;
            if car.color.eq_ignore_ascii_case(POLICE_COLOR) && game.mode != RaceMode::Pursuit {
                car.color = fresh.color;
            }
        }
    }
    let mut nodes = nodes.to_vec();
    game.width = if water { WATER_WIDTH } else { 12.0 };
    for node in &mut nodes {
        node.width = game.width;
        node.bank = None;
    }
    lift_above_sea(game, &mut nodes);
    if drivable(game, &nodes) {
        return Ok(nodes);
    }
    let length = ground_of(before, &nodes).map_or(1800.0, |g| g.track.length);
    for attempt in 0..6 {
        let request = TrackRequest {
            length: length.clamp(25.0 * game.width, 6000.0),
            twisty: if water { 0.35 } else { 0.5 },
            relief: 0.45,
            seed: game.seed + attempt,
        };
        let nodes = project::rounded(generate_nodes(&request, game).map_err(|e| e.to_string())?);
        if drivable(game, &nodes) {
            return Ok(nodes);
        }
    }
    Err("rien n'a changé : aucun circuit praticable trouvé pour ces véhicules ; refaire le tracé avec race_track, puis réessayer".to_owned())
}

/// Couleur des voitures de police.
const POLICE_COLOR: &str = "#f1f1ee";

/// Points de la route, à recréer dans l'ordre.
fn point_commands(old: &[(EntityId, TrackPoint, Transform3d)], new: &[Node]) -> Vec<Command> {
    let mut out: Vec<Command> = old
        .iter()
        .map(|(id, ..)| Command::DeleteEntity { id: *id })
        .collect();
    for (index, node) in new.iter().enumerate() {
        let point = json!({
            "Name": format!("Point {index}"),
            "TrackPoint": { "index": index },
            "Transform3d": { "translation": node.position.to_array() },
        });
        if let Value::Object(map) = point {
            out.push(Command::CreateEntity {
                id: None,
                components: map.into_iter().collect(),
                scene_order: None,
            });
        }
    }
    out
}

impl ToolContext<'_> {
    fn race_file(&self, rel: &str) -> PathBuf {
        self.assets_root.join(rel)
    }

    /// Réglages et modèle d'une voiture réaliste décrite par un `.sevehicle` des assets.
    fn real_car_file(&self, rel: &str) -> Result<RealCarFile, String> {
        let file = se_vehicle::VehicleType::load(self.race_file(rel)).map_err(|e| e.to_string())?;
        let Some(p) = file.params.real_car() else {
            return Err(format!(
                "« {rel} » n'est pas une voiture réaliste ([params.real_car])"
            ));
        };
        let tuning = serde_json::to_value(p)
            .and_then(serde_json::from_value)
            .map_err(|e| e.to_string())?;
        Ok((tuning, file.model))
    }

    fn write(&self, rel: &str, contents: Vec<u8>) -> Option<Command> {
        let path = self.race_file(rel);
        (!std::fs::read(&path).is_ok_and(|old| old == contents)).then(|| Command::WriteFile {
            path: path.to_string_lossy().into_owned(),
            contents: Some(contents),
        })
    }

    /// Installe les composants et les règles si l'hôte ne l'a pas fait.
    fn race_ready(&mut self) -> Result<(), String> {
        se_race::install(self.engine).map_err(|e| e.to_string())?;
        assign_ids(&mut self.engine.world, &self.engine.registry);
        Ok(())
    }

    fn race_open(&mut self) -> Result<Open, String> {
        self.race_ready()?;
        let world = &mut self.engine.world;
        let (id, game) = world
            .query::<(&EntityId, &RaceGame)>()
            .iter(world)
            .next()
            .map(|(id, g)| (*id, g.clone()))
            .ok_or("pas de jeu de voiture dans la scène : le créer avec race_create, ou ouvrir sa scène avec load_scene")?;
        let points = track_points(world)
            .into_iter()
            .filter_map(|(id, p, t)| Some((id?, p, t)))
            .collect();
        Ok(Open { id, game, points })
    }

    /// Exécute une retouche : réglages, puis ce qui en dépend, d'un bloc. Rend la réponse
    /// commune (tour d'essai si la route ou la voiture ont changé).
    fn race_apply(
        &mut self,
        (client, tool): (&str, &str),
        open: &Open,
        mut game: RaceGame,
        nodes: &[Node],
        what: Option<Rebuild>,
        mut extra: Vec<Command>,
    ) -> Out {
        game.validate().map_err(|e| e.to_string())?;
        let mut drive = None;
        if what.is_some() || game.skill.is_none() {
            let ground = ground_of(&game, nodes).map_err(|e| e.to_string())?;
            let params = game
                .cars
                .first()
                .map(CarSpec::params)
                .unwrap_or_else(|| CarSpec::default().params());
            let result = test_drive(&ground, &params, 0.8, 1);
            if !result.finished {
                if let Some(low) = under_the_sea(&game, nodes) {
                    return Err(format!(
                        "rien n'a changé : la route passe dans la mer au point {low} ; la remonter à {DRY} m de hauteur au moins"
                    ));
                }
                return Err(format!(
                    "rien n'a changé : l'IA n'arrive pas au bout de ce circuit (arrêtée à {:.0} m). Élargir la route, adoucir le virage à cet endroit ou réduire le relief. Essai : {}",
                    result.stuck_at_m.unwrap_or_default(),
                    drive_json(&result)
                ));
            }
            drive = Some(result);
            game.skill = tune(&ground, &params, game.difficulty).map(|t| t.0);
        }
        // La partie en cours est quittée : une retouche s'applique au menu.
        if se_race::systems::race_world(&mut self.engine.world).is_some() {
            let _ = se_race::return_to_menu(&mut self.engine.world);
        }
        // Un titre donné d'office suit le jeu ; un titre choisi reste.
        if game.title == brief::title(open.game.mode, open.game.landscape, family(&open.game)) {
            game.title = brief::title(game.mode, game.landscape, family(&game));
        }
        if game.cars.len() != open.game.cars.len()
            && let Ok(text) = std::fs::read_to_string(self.race_file(SERVER_FILE))
            && let Some(slots) = project::slots_of(&text)
        {
            let seats = project::seats_for(slots, open.game.cars.len(), game.cars.len());
            let text = project::with_slots(&text, seats);
            extra.extend(self.write(SERVER_FILE, text.into_bytes()));
        }
        let mut commands = vec![set(
            open.id,
            "RaceGame",
            serde_json::to_value(&game).map_err(|e| e.to_string())?,
        )];
        commands.append(&mut extra);
        if game.title != open.game.title {
            self.race_renamed(&open.game.title, &game.title, &mut commands);
        }
        if let Some(what) = what {
            let root = self.assets_root.to_path_buf();
            let world = &mut self.engine.world;
            commands.extend(
                rebuild_commands(world, &game, nodes, what, &|rel| root.join(rel))
                    .map_err(|e| e.to_string())?,
            );
        }
        if self.race_file(MENU_FILE).is_file() {
            commands.extend(self.write(MENU_FILE, project::menu_screen(&game).into_bytes()));
        }
        // Le compteur retouché à la main reste tel quel tant que le classement ne change pas.
        if game.ranked() != open.game.ranked() && self.race_file(HUD_FILE).is_file() {
            commands.extend(self.write(HUD_FILE, project::hud_screen(&game).into_bytes()));
        }
        self.execute(
            client,
            tool,
            Command::Batch {
                label: format!("{tool} : {}", game.title),
                commands,
            },
        )?;
        self.race_save()?;
        let summary = format!(
            "« {} » : {}, {} voiture(s), {}",
            game.title,
            game.mode.name(),
            game.cars.len(),
            if game.closed {
                format!("{} tour(s)", game.lap_count())
            } else {
                "un trajet".to_owned()
            }
        );
        let mut answer =
            json!({ "summary": summary, "scene": SCENE_FILE, "opponent_skill": game.skill });
        if let Some(drive) = &drive {
            answer["test_drive"] = drive_json(drive);
        }
        Ok((vec![json_text(&answer)], summary))
    }

    /// Enregistre la scène du jeu, si elle vient de `race_create`.
    fn race_save(&mut self) -> Result<(), String> {
        let path = self.race_file(SCENE_FILE);
        if path.is_file() {
            self.engine.save_scene(&path).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn race_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let a: CreateArgs = parse(args)?;
        self.race_ready()?;
        let ids = existing_ids(&mut self.engine.world);
        let replaces = !ids.is_empty() || self.race_file(SCENE_FILE).exists();
        if replaces && !confirmed(args) {
            return Err(format!(
                "confirmation requise : la scène ouverte ({} entités) et {SCENE_FILE} seront remplacées. Enregistrer la scène avec save_scene si elle compte, puis rappeler race_create avec \"confirm\": true (annulable avec undo)",
                ids.len()
            ));
        }
        let mut brief = Brief::from_text(&a.description);
        let game = &mut brief.game;
        if let Some(mode) = a.mode {
            game.mode = mode;
        }
        if let Some(closed) = a.closed {
            game.closed = closed;
        }
        if let Some(laps) = a.laps {
            game.laps = laps;
        }
        if let Some(count) = a.cars {
            resize_cars(game, count)?;
        }
        if let Some(landscape) = a.landscape {
            game.landscape = landscape;
        }
        if let Some(difficulty) = a.difficulty {
            game.difficulty = difficulty;
        }
        if let Some(title) = a.title {
            game.title = title;
        }
        if let Some(length) = a.length {
            brief.track.length = length;
        }
        if let Some(players) = a.players {
            brief.players = players;
            if game.cars.len() < players as usize {
                resize_cars(game, players as usize)?;
            }
        }
        // Un joueur sans voiture resterait à pied au bord de la route.
        brief.players = brief.players.min(brief.game.cars.len() as u32);
        brief.game.validate().map_err(|e| e.to_string())?;
        brief.track.validate().map_err(|e| e.to_string())?;
        // Le tour d'essai départage les tracés : un circuit livré se termine toujours.
        let seed = brief.track.seed;
        let mut ready = None;
        for attempt in 0..6 {
            brief.track.seed = seed + attempt;
            let nodes = project::rounded(
                generate_nodes(&brief.track, &brief.game).map_err(|e| e.to_string())?,
            );
            let ground = ground_of(&brief.game, &nodes).map_err(|e| e.to_string())?;
            let params = brief.game.cars[0].params();
            let drive = test_drive(&ground, &params, 0.8, 1);
            if drive.finished {
                brief.game.skill = tune(&ground, &params, brief.game.difficulty).map(|t| t.0);
                ready = Some(drive);
                break;
            }
        }
        let drive = ready.ok_or(
            "aucun circuit praticable trouvé pour cette demande : essayer une autre longueur ou un relief plus doux",
        )?;
        let built = build_project(&brief).map_err(|e| e.to_string())?;

        let mut commands: Vec<Command> = ids
            .into_iter()
            .map(|id| Command::DeleteEntity { id })
            .collect();
        for (rel, bytes) in built.files.into_iter().chain(built.scene.files) {
            // Des commandes déjà réglées par le créateur du jeu restent les siennes.
            if rel == "input.toml" && self.keeps_input(&rel) {
                continue;
            }
            commands.extend(self.write(&rel, bytes));
        }
        let project_note = match self.race_project(&brief) {
            Ok(command) => {
                commands.extend(command);
                None
            }
            Err(note) => Some(note),
        };
        let count = built.scene.entities.len();
        commands.extend(built.scene.entities.into_iter().enumerate().map(|(i, c)| {
            Command::CreateEntity {
                id: None,
                components: c,
                scene_order: Some(i as u64),
            }
        }));
        self.execute(
            client,
            "race_create",
            Command::Batch {
                label: format!("créer « {} »", brief.game.title),
                commands,
            },
        )?;
        self.race_save()?;
        self.reload_race_screens();
        let game = &brief.game;
        let summary = format!(
            "« {} » créé : {}, {:.0} m, {} voiture(s), {count} entités",
            game.title,
            game.mode.name(),
            built.length,
            game.cars.len(),
        );
        let answer = json!({
            "summary": summary,
            "scene": SCENE_FILE,
            "server": SERVER_FILE,
            "game": game,
            "track": { "length_m": built.length.round(), "points": built.nodes.len() },
            "sky": { "time_of_day": brief.time_of_day, "weather": brief.weather },
            "players": brief.players,
            "notes": brief.notes,
            "test_drive": drive_json(&drive),
            "project": project_note,
            "next": [
                "screenshot pour voir le menu, puis race_control start et screenshot pour voir la course",
                "race_track, race_track_point, race_rules, race_cars, race_scenery pour retoucher",
                "race_control finish : l'IA termine la course",
                "build_game pour obtenir le jeu à distribuer",
            ],
        });
        Ok((vec![json_text(&answer)], summary))
    }

    /// `input.toml` du projet contient déjà les actions de conduite.
    fn keeps_input(&self, rel: &str) -> bool {
        std::fs::read_to_string(self.race_file(rel)).is_ok_and(|t| t.contains("race_throttle"))
    }

    /// Nouveau titre dans le `.seproj` et le `.seserver` du jeu. Un fichier déjà réécrit par
    /// `commands` garde ce changement.
    fn race_renamed(&self, old: &str, new: &str, commands: &mut Vec<Command>) {
        let root = self.assets_root.parent().unwrap_or(Path::new("."));
        let mut files = projects_in(root).unwrap_or_default();
        files.push(self.race_file(SERVER_FILE));
        for file in files {
            let file = file.to_string_lossy().into_owned();
            let pending = commands.iter_mut().find_map(|c| match c {
                Command::WriteFile {
                    path,
                    contents: Some(bytes),
                } if *path == file => Some(bytes),
                _ => None,
            });
            if let Some(bytes) = pending {
                *bytes = project::renamed(&String::from_utf8_lossy(bytes), old, new).into_bytes();
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            let next = project::renamed(&text, old, new);
            if next != text {
                commands.push(Command::WriteFile {
                    path: file,
                    contents: Some(next.into_bytes()),
                });
            }
        }
    }

    /// `.seproj` du dossier du projet, créé ou complété pour ce jeu.
    fn race_project(&self, brief: &Brief) -> Result<Option<Command>, String> {
        let root = self.assets_root.parent().unwrap_or(Path::new("."));
        let found = projects_in(root).map_err(|e| e.to_string())?;
        let assets = self
            .assets_root
            .file_name()
            .map_or_else(|| "assets".to_owned(), |n| n.to_string_lossy().into_owned());
        let (path, text) = match found.as_slice() {
            [] => (
                root.join("jeu.seproj"),
                se_starter::with_public_relay(&project::project_text(&brief.game.title, &assets)),
            ),
            [only] => {
                let mut file = se_build::ProjectFile::load(only).map_err(|e| e.to_string())?;
                SCENE_FILE.clone_into(&mut file.start_scene);
                for keep in project::KEEP {
                    if !file.pipeline.keep.iter().any(|k| k == keep) {
                        file.pipeline.keep.push(keep.to_owned());
                    }
                }
                let known = file.multiplayer.take();
                file.multiplayer = Some(se_build::MultiplayerSettings {
                    names: true,
                    server: SERVER_FILE.to_owned(),
                    address: known
                        .as_ref()
                        .map_or_else(|| "127.0.0.1:5000".to_owned(), |m| m.address.clone()),
                    menu: true,
                    friends: false,
                    // Un jeu déjà en ligne garde son choix, y compris celui de ne pas en avoir.
                    relay: known.as_ref().map_or_else(
                        || Some(se_starter::PUBLIC_RELAY.to_owned()),
                        |m| m.relay.clone(),
                    ),
                    page: known.and_then(|m| m.page),
                });
                (only.clone(), file.to_toml().map_err(|e| e.to_string())?)
            }
            _ => {
                return Err(format!(
                    "plusieurs .seproj dans « {} » : aucun n'a été modifié ; y mettre start_scene = \"{SCENE_FILE}\"",
                    root.display()
                ));
            }
        };
        Ok(Some(Command::WriteFile {
            path: path.to_string_lossy().into_owned(),
            contents: Some(text.into_bytes()),
        }))
    }

    /// Relit les écrans du jeu tout de suite (l'hôte ne les surveille que deux fois par seconde).
    fn reload_race_screens(&mut self) {
        if let Some(mut flow) = self.engine.world.get_non_send_mut::<se_ui::UiFlow>() {
            let _ = flow.scan();
        }
    }

    fn race_track(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let a: TrackArgs = parse(args)?;
        let open = self.race_open()?;
        let mut game = open.game.clone();
        if let Some(width) = a.width {
            game.width = width;
        }
        if let Some(banking) = a.banking {
            game.banking = banking;
        }
        if let Some(barriers) = a.barriers {
            game.barriers = barriers;
        }
        let closed_changed = a.closed.is_some_and(|c| c != game.closed);
        if let Some(closed) = a.closed {
            game.closed = closed;
        }
        let drawn = a.points.is_some();
        let nodes = if let Some(points) = a.points {
            let mut nodes: Vec<Node> = points
                .into_iter()
                .map(|p| Node {
                    position: DVec3::from(p),
                    width: game.width,
                    bank: None,
                })
                .collect();
            lift_above_sea(&game, &mut nodes);
            nodes
        } else if a.length.is_some() || a.twisty.is_some() || a.relief.is_some() || a.seed.is_some()
        {
            let old = ground_of(&open.game, &open.nodes()).map_err(|e| e.to_string())?;
            let request = TrackRequest {
                length: a.length.unwrap_or(old.track.length.round()),
                twisty: a.twisty.unwrap_or(0.5),
                relief: a.relief.unwrap_or(0.45),
                seed: a.seed.unwrap_or(game.seed),
            };
            let mut nodes = generate_nodes(&request, &game).map_err(|e| e.to_string())?;
            // Le nouveau tracé reste dans la même région du monde.
            for node in &mut nodes {
                node.position += old.track.origin;
            }
            project::rounded(nodes)
        } else if a.width.is_none()
            && a.banking.is_none()
            && a.barriers.is_none()
            && !closed_changed
        {
            return Err("rien à changer : donner length, twisty, relief, seed, points, width, banking, barriers ou closed".to_owned());
        } else {
            let mut nodes = open.nodes();
            if a.width.is_some() {
                for node in &mut nodes {
                    node.width = game.width;
                }
            }
            nodes
        };
        // Points gardés : les réglages de chacun aussi.
        let kept = !drawn && nodes.len() == open.points.len() && {
            let same = |(n, (_, _, t)): (&Node, &(EntityId, TrackPoint, Transform3d))| {
                n.position == t.position()
            };
            nodes.iter().zip(&open.points).all(same)
        };
        let extra = if kept {
            let wide = |(id, p, _): &(EntityId, TrackPoint, Transform3d)| {
                let point = TrackPoint { width: None, ..*p };
                let value = serde_json::to_value(point).unwrap_or_default();
                (a.width.is_some() && p.width.is_some()).then(|| set(*id, "TrackPoint", value))
            };
            open.points.iter().filter_map(wide).collect()
        } else {
            point_commands(&open.points, &nodes)
        };
        self.race_apply(
            (client, "race_track"),
            &open,
            game,
            &nodes,
            Some(Rebuild::All),
            extra,
        )
    }

    fn race_track_point(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let a: PointArgs = parse(args)?;
        let open = self.race_open()?;
        let count = open.points.len();
        let Some((id, point, transform)) = open.points.get(a.index).cloned() else {
            return Err(format!(
                "point {} introuvable ; points : 0 à {}",
                a.index,
                count.saturating_sub(1)
            ));
        };
        let mut nodes = open.nodes();
        let mut extra = Vec::new();
        let renumber = |extra: &mut Vec<Command>, from: usize, shift: i64| {
            for (i, (id, p, _)) in open.points.iter().enumerate().skip(from) {
                let index = (i as i64 + shift) as u32;
                let value = serde_json::to_value(TrackPoint { index, ..*p }).unwrap_or_default();
                extra.push(set(*id, "TrackPoint", value));
                extra.push(set(*id, "Name", json!(format!("Point {index}"))));
            }
        };
        match a.action.as_deref().unwrap_or("move") {
            "move" => {
                let mut t = transform;
                if let Some(p) = a.position {
                    t.set_position(DVec3::from(p));
                }
                if let Some(o) = a.offset {
                    t.set_position(t.position() + DVec3::from(o));
                }
                let p = TrackPoint {
                    index: point.index,
                    width: a.width.or(point.width),
                    bank: a.bank.or(point.bank),
                };
                if (p, t) == (point, transform) {
                    return Err(
                        "rien à changer : donner position, offset, width ou bank".to_owned()
                    );
                }
                nodes[a.index] = node_of(&open.game, &p, &t);
                extra.push(set(
                    id,
                    "TrackPoint",
                    serde_json::to_value(p).map_err(|e| e.to_string())?,
                ));
                extra.push(set(
                    id,
                    "Transform3d",
                    serde_json::to_value(t).map_err(|e| e.to_string())?,
                ));
            }
            "add" => {
                let next = &nodes[(a.index + 1) % count];
                let middle = if a.index + 1 == count && !open.game.closed {
                    // Prolonge la route dans sa direction.
                    let before = nodes[count.saturating_sub(2)].position;
                    nodes[a.index].position + (nodes[a.index].position - before)
                } else {
                    (nodes[a.index].position + next.position) * 0.5
                };
                let position = a.position.map_or(middle, DVec3::from)
                    + a.offset.map_or(DVec3::ZERO, DVec3::from);
                let p = TrackPoint {
                    index: a.index as u32 + 1,
                    width: a.width,
                    bank: a.bank,
                };
                let t = Transform3d::at(position);
                nodes.insert(a.index + 1, node_of(&open.game, &p, &t));
                renumber(&mut extra, a.index + 1, 1);
                let point = json!({
                    "Name": format!("Point {}", a.index + 1),
                    "TrackPoint": p,
                    "Transform3d": t,
                });
                if let Value::Object(map) = point {
                    extra.push(Command::CreateEntity {
                        id: None,
                        components: map.into_iter().collect(),
                        scene_order: None,
                    });
                }
            }
            "remove" => {
                nodes.remove(a.index);
                extra.push(Command::DeleteEntity { id });
                renumber(&mut extra, a.index + 1, -1);
            }
            other => {
                return Err(format!(
                    "action « {other} » inconnue ; actions : move, add, remove"
                ));
            }
        }
        let game = open.game.clone();
        self.race_apply(
            (client, "race_track_point"),
            &open,
            game,
            &nodes,
            Some(Rebuild::All),
            extra,
        )
    }

    fn race_rules(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let a: RulesArgs = parse(args)?;
        if args.is_empty() {
            return Err("rien à changer : donner title, mode, laps, duration, countdown, difficulty, traffic, music ou players".to_owned());
        }
        let open = self.race_open()?;
        let mut game = open.game.clone();
        let mut what = None;
        if let Some(title) = a.title {
            if title.trim().is_empty() {
                return Err("`title` vide : donner le nom du jeu".to_owned());
            }
            game.title = title;
        }
        if let Some(laps) = a.laps {
            game.laps = laps;
        }
        if let Some(duration) = a.duration {
            game.duration = duration;
        }
        if let Some(countdown) = a.countdown {
            game.countdown = countdown;
        }
        if let Some(music) = a.music {
            if !music.is_empty() && !self.race_file(&music).is_file() {
                return Err(format!("musique « {music} » introuvable dans les assets"));
            }
            game.music = music;
        }
        if let Some(difficulty) = a.difficulty {
            game.difficulty = difficulty;
            game.skill = None;
        }
        if let Some(mode) = a.mode
            && mode != game.mode
        {
            game.mode = mode;
            suit_cars(&mut game, open.game.mode)?;
            what = Some(Rebuild::All);
        }
        if let Some(traffic) = a.traffic
            && traffic != game.traffic
        {
            game.traffic = traffic;
            what = what.or(Some(Rebuild::Cars));
        }
        let mut extra = Vec::new();
        if let Some(players) = a.players {
            if !(1..=MAX_CARS as u32).contains(&players) {
                return Err(format!("players = {players} hors limites (1 à {MAX_CARS})"));
            }
            if game.cars.len() < players as usize {
                return Err(format!(
                    "{players} joueurs pour {} voiture(s) : ajouter des voitures d'abord (race_cars, count)",
                    game.cars.len()
                ));
            }
            let text = match std::fs::read_to_string(self.race_file(SERVER_FILE)) {
                Ok(text) if project::slots_of(&text).is_some() => {
                    project::with_slots(&text, players as usize)
                }
                _ => project::server_config(&game.title, players),
            };
            extra.extend(self.write(SERVER_FILE, text.into_bytes()));
        }
        let nodes = open.nodes();
        self.race_apply((client, "race_rules"), &open, game, &nodes, what, extra)
    }

    pub(crate) fn race_cars(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let a: CarsArgs = parse(args)?;
        let open = self.race_open()?;
        let mut game = open.game.clone();
        if let Some(count) = a.count {
            resize_cars(&mut game, count)?;
        }
        let total = game.cars.len();
        let range = match &a.car {
            None => 0..1,
            Some(Value::String(s)) if s == "all" => 0..total,
            Some(Value::String(s)) if s == "opponents" => 1..total,
            Some(v) => {
                let named = |s: &str| {
                    let is = |c: &CarSpec| c.name.to_lowercase() == s.trim().to_lowercase();
                    game.cars.iter().position(is).map(|i| i as u64)
                };
                let n = v
                    .as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok().or_else(|| named(s))))
                    .ok_or_else(|| {
                        let names: Vec<&str> = game.cars.iter().map(|c| c.name.as_str()).collect();
                        format!(
                            "`car` : numéro de voiture (0 = joueur), \"all\", \"opponents\" ou un nom parmi : {}",
                            names.join(", ")
                        )
                    })? as usize;
                if n >= total {
                    return Err(format!(
                        "voiture {n} introuvable ; voitures : 0 (joueur) à {}",
                        total - 1
                    ));
                }
                n..n + 1
            }
        };
        if let Some(garage) = a.garage {
            for car in &garage {
                if let Some(model) = &car.model
                    && !self.race_file(model).is_file()
                {
                    return Err(format!("modèle « {model} » introuvable dans les assets"));
                }
            }
            game.garage = garage;
        }
        let color = a.color.as_deref().map(color_of).transpose()?;
        if let Some(model) = a.model.as_deref().filter(|m| !m.is_empty())
            && !self.race_file(model).is_file()
        {
            return Err(format!("modèle « {model} » introuvable dans les assets"));
        }
        let vehicle = a
            .vehicle
            .as_deref()
            .map(|path| self.real_car_file(path))
            .transpose()?;
        let single = range.len() == 1 && a.count.is_none();
        let first = range.start;
        for car in &mut game.cars[range] {
            if let Some(name) = &a.name {
                car.name.clone_from(name);
            }
            if let Some(style) = a.style {
                // La vitesse d'une voiture ne va pas à un scooter ni à un bateau.
                if style != car.style
                    && (style.family(), car.style.family()) != (Family::Car, Family::Car)
                {
                    car.max_speed_kmh = None;
                }
                car.style = style;
            }
            if let Some(color) = &color {
                car.color.clone_from(color);
            }
            if let Some(handling) = a.handling {
                car.handling = handling;
            }
            if let Some(suspension) = a.suspension {
                car.suspension = suspension;
            }
            if let Some(speed) = a.max_speed {
                car.max_speed_kmh = Some(speed);
            }
            if let Some((tuning, model)) = &vehicle {
                car.handling = Handling::Realistic;
                car.tuning.clone_from(tuning);
                if model.is_some() {
                    car.model.clone_from(model);
                }
            }
            for (name, value) in a.tuning.iter().flatten() {
                match value {
                    Some(v) => car.tuning.insert(name.clone(), *v),
                    None => car.tuning.remove(name),
                };
            }
            if let Some(model) = &a.model {
                car.model = (!model.is_empty()).then(|| model.clone());
            }
            if let Some(engine) = &a.engine {
                car.engine_sound = match engine {
                    Value::String(name) if name == "auto" => None,
                    _ => {
                        let base = car
                            .engine_sound
                            .clone()
                            .or_else(|| se_audio::EngineSound::preset(car.style.name()).ok());
                        Some(crate::engine_sound::wanted_sound(
                            engine,
                            &base.unwrap_or_default(),
                        )?)
                    }
                };
            }
            if let Some(tyres) = &a.tyres {
                car.tyre_effects = match tyres {
                    Value::String(name) if name == "auto" => None,
                    Value::Object(wanted) => Some(crate::tyres::wanted_effects(
                        wanted,
                        &car.tyre_effects.unwrap_or_default(),
                    )?),
                    _ => {
                        return Err(
                            "`tyres` : objet attendu, ex. {\"smoke\": 2}, ou \"auto\"".into()
                        );
                    }
                };
            }
        }
        // La voiture qui avait déjà cette couleur prend l'ancienne : deux voitures ne se
        // confondent pas.
        if let (true, Some(color)) = (single, &color)
            && let Some(old) = open.game.cars.get(first).map(|c| c.color.clone())
            && let Some((_, twin)) = game
                .cars
                .iter_mut()
                .enumerate()
                .find(|(i, c)| *i != first && c.color == *color)
        {
            twin.color = old;
        }
        if game.cars == open.game.cars && game.garage == open.game.garage {
            return Err(
                "rien à changer : donner count, name, style, color, handling, suspension, max_speed, tuning, vehicle, model, engine, tyres ou garage"
                    .to_owned(),
            );
        }
        // La taille de la grille change le décor du départ ; une couleur, non.
        let mut what = if game.cars.len() == open.game.cars.len() {
            Rebuild::Cars
        } else {
            Rebuild::All
        };
        let mut nodes = open.nodes();
        let mut extra = Vec::new();
        if game.on_water() != open.game.on_water() {
            what = Rebuild::All;
            nodes = change_ground(&open.game, &mut game, &nodes)?;
            extra = point_commands(&open.points, &nodes);
        }
        self.race_apply(
            (client, "race_cars"),
            &open,
            game,
            &nodes,
            Some(what),
            extra,
        )
    }

    fn race_scenery(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let a: SceneryArgs = parse(args)?;
        let open = self.race_open()?;
        let mut game = open.game.clone();
        if let Some(landscape) = a.landscape {
            game.landscape = landscape;
        }
        if let Some(decor) = a.decor {
            game.decor = decor;
        }
        if let Some(seed) = a.seed {
            game.seed = seed;
        }
        let mut extra = Vec::new();
        if a.time_of_day.is_some() || a.weather.is_some() {
            let world = &mut self.engine.world;
            let (id, mut sky) = world
                .query::<(&EntityId, &Environment)>()
                .iter(world)
                .next()
                .map(|(id, e)| (*id, *e))
                .ok_or("pas de ciel (composant Environment) dans la scène")?;
            if let Some(time) = a.time_of_day {
                if !(0.0..=24.0).contains(&time) {
                    return Err(format!("time_of_day = {time} hors limites (0 à 24)"));
                }
                sky.time_of_day = time;
                game.lit = is_night(time);
            }
            if let Some(weather) = a.weather {
                sky.weather = serde_json::from_value(json!(weather)).map_err(|_| {
                    format!("météo « {weather} » inconnue ; météos : clear, cloudy, rain, storm, fog, snow")
                })?;
            }
            extra.push(set(
                id,
                "Environment",
                serde_json::to_value(sky).map_err(|e| e.to_string())?,
            ));
        }
        if let Some(lights) = a.lights {
            game.lit = lights;
        }
        let what = (game != open.game).then_some(Rebuild::All);
        if what.is_none() && extra.is_empty() {
            return Err(
                "rien à changer : donner landscape, decor, seed, time_of_day, weather ou lights"
                    .to_owned(),
            );
        }
        let mut nodes = open.nodes();
        if lift_above_sea(&game, &mut nodes) {
            for ((id, _, t), node) in open.points.iter().zip(&nodes) {
                let mut t = *t;
                t.set_position(node.position);
                extra.push(set(
                    *id,
                    "Transform3d",
                    serde_json::to_value(t).map_err(|e| e.to_string())?,
                ));
            }
        }
        self.race_apply((client, "race_scenery"), &open, game, &nodes, what, extra)
    }

    fn race_test(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let laps = args
            .get("laps")
            .and_then(Value::as_u64)
            .unwrap_or(1)
            .clamp(1, 10) as u32;
        let wants_tune = args.get("tune").and_then(Value::as_bool) == Some(true);
        let open = self.race_open()?;
        let mut game = open.game.clone();
        let nodes = open.nodes();
        let ground = ground_of(&game, &nodes).map_err(|e| e.to_string())?;
        let params = game
            .cars
            .first()
            .map(CarSpec::params)
            .unwrap_or_else(|| CarSpec::default().params());
        let drive = test_drive(&ground, &params, 0.8, laps);
        let mut answer = drive_json(&drive);
        answer["length_m"] = json!(ground.track.length.round());
        answer["tightest_radius_m"] = json!(ground.track.tightest_radius().round());
        let mut summary = if drive.finished {
            format!("circuit terminé, {:.0} km/h de moyenne", drive.average_kmh)
        } else {
            format!(
                "circuit non terminé, arrêtée à {:.0} m",
                drive.stuck_at_m.unwrap_or_default()
            )
        };
        if wants_tune {
            let (skill, reference, lap) = tune(&ground, &params, game.difficulty)
                .ok_or("réglage impossible : le circuit ne se termine pas")?;
            answer["tuned"] = json!({
                "difficulty": game.difficulty.name(),
                "opponent_skill": skill,
                "best_lap_s": reference,
                "opponent_lap_s": lap,
            });
            game.skill = Some(skill);
            self.race_apply(
                (client, "race_test_drive"),
                &open,
                game,
                &nodes,
                None,
                Vec::new(),
            )?;
            summary.push_str(", adversaires réglés");
        }
        Ok((vec![json_text(&answer)], summary))
    }

    fn race_control(&mut self, args: &Map<String, Value>) -> Out {
        self.race_open()?;
        let action = arg_str(args, "action")?;
        let world = &mut self.engine.world;
        let mut note = String::new();
        match action {
            "start" => {
                se_race::start_race(world)?;
                if self.run.paused {
                    note = " (moteur en pause : run ou step pour avancer)".to_owned();
                }
            }
            "menu" => se_race::return_to_menu(world)?,
            "pause" | "resume" => {
                let paused = action == "pause";
                if let Some(mut flow) = world.get_non_send_mut::<se_ui::UiFlow>() {
                    let screen = if paused { "course_pause" } else { "course_hud" };
                    let open = if paused {
                        flow.open(screen)
                    } else {
                        flow.reset(screen)
                    };
                    open.map_err(|e| e.to_string())?;
                }
                self.race_state(|s| s.paused = paused);
            }
            "autopilot" => {
                let on = args.get("on").and_then(Value::as_bool).unwrap_or(true);
                self.race_state(|s| s.autopilot = on);
            }
            "finish" => note = self.race_finish()?,
            other => {
                return Err(format!(
                    "action « {other} » inconnue ; actions : start, menu, pause, resume, autopilot, finish"
                ));
            }
        }
        let report = se_race::race_report(&mut self.engine.world).ok_or("partie introuvable")?;
        Ok((
            vec![json_text(&report)],
            format!("jeu de voiture : {action}{note}"),
        ))
    }

    fn race_state(&mut self, change: impl Fn(&mut RaceState)) {
        let world = &mut self.engine.world;
        let mut games = world.query_filtered::<&mut RaceState, With<RaceGame>>();
        for mut state in games.iter_mut(world) {
            change(&mut state);
        }
    }

    fn race_phase(&mut self) -> Phase {
        let world = &mut self.engine.world;
        let mut games = world.query_filtered::<&RaceState, With<RaceGame>>();
        games.iter(world).next().map_or(Phase::Menu, |s| s.phase)
    }

    /// L'IA prend le volant et joue la course jusqu'au bout, sans attendre le temps réel.
    fn race_finish(&mut self) -> Result<String, String> {
        let (_, game) =
            se_race::systems::race_game(&mut self.engine.world).ok_or("partie introuvable")?;
        if game.mode == RaceMode::FreeRoam {
            return Err(
                "la conduite libre n'a pas d'arrivée : utiliser race_test_drive".to_owned(),
            );
        }
        if matches!(self.race_phase(), Phase::Menu | Phase::Finished) {
            se_race::start_race(&mut self.engine.world)?;
        }
        self.race_state(|s| {
            s.autopilot = true;
            s.paused = false;
        });
        let begin = self.engine.tick_count();
        while self.race_phase() != Phase::Finished {
            if self.engine.tick_count() - begin > MAX_RUN_TICKS {
                self.race_state(|s| s.autopilot = false);
                return Err("la course n'est pas terminée après 30 minutes de jeu : voir race_status et race_test_drive".to_owned());
            }
            self.engine.run_ticks(20);
        }
        self.race_state(|s| s.autopilot = false);
        let seconds = (self.engine.tick_count() - begin) as f64 * self.engine.step().as_secs_f64();
        Ok(format!(" : course jouée en {seconds:.0} s de jeu"))
    }

    fn race_status(&mut self) -> Out {
        let open = self.race_open()?;
        let nodes = open.nodes();
        let points: Vec<Value> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                json!({
                    "index": i,
                    "id": open.points[i].0.0,
                    "position": n.position.to_array(),
                    "width": n.width,
                    "bank": n.bank.map(f32::to_degrees),
                })
            })
            .collect();
        let track = match ground_of(&open.game, &nodes) {
            Ok(g) => json!({
                "length_m": g.track.length.round(),
                "climb_m": g.track.climb().round(),
                "tightest_radius_m": g.track.tightest_radius().round(),
            }),
            Err(e) => json!({ "problem": e.to_string() }),
        };
        let stale = se_race::scene::is_stale(&mut self.engine.world);
        let report = se_race::race_report(&mut self.engine.world);
        let answer = json!({
            "id": open.id.0,
            "game": open.game,
            "track": track,
            "points": points,
            "road_up_to_date": !stale,
            "race": report,
        });
        let summary = format!("« {} », {} points de route", open.game.title, nodes.len());
        Ok((vec![json_text(&answer)], summary))
    }

    /// Aiguille les outils `race_*` (`None` : autre outil).
    pub(crate) fn call_race(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "race_create" => self.race_create(client, args),
            "race_track" => self.race_track(client, args),
            "race_track_point" => self.race_track_point(client, args),
            "race_rules" => self.race_rules(client, args),
            "race_cars" => self.race_cars(client, args),
            "race_scenery" => self.race_scenery(client, args),
            "race_test_drive" => self.race_test(client, args),
            "race_control" => self.race_control(args),
            "race_status" => self.race_status(),
            _ => return None,
        })
    }
}

/// Voitures qui vont avec le nouveau mode : des adversaires s'il n'y en avait pas, la police
/// derrière un fugitif, et des pilotes ordinaires quand la poursuite finit.
fn suit_cars(game: &mut RaceGame, before: RaceMode) -> Result<(), String> {
    let wanted = match game.mode {
        RaceMode::Race => 8,
        RaceMode::Pursuit => 4,
        _ => 1,
    };
    if game.cars.len() == 1 && wanted > 1 {
        resize_cars(game, wanted)?;
    }
    let water = game.on_water();
    let ordinary = default_grid(game.cars.len(), family(game));
    for (i, car) in game.cars.iter_mut().enumerate().skip(1) {
        // Un modèle du projet est un choix : il reste.
        if car.model.is_some() {
            continue;
        }
        if game.mode == RaceMode::Pursuit {
            if !water {
                car.style = CarStyle::Police;
                car.max_speed_kmh = None;
            }
            POLICE_COLOR.clone_into(&mut car.color);
            car.name = format!("Police {i}");
        } else if before == RaceMode::Pursuit && car.color == POLICE_COLOR {
            car.style = ordinary[i].style;
            car.max_speed_kmh = ordinary[i].max_speed_kmh;
            car.color.clone_from(&ordinary[i].color);
            car.name.clone_from(&ordinary[i].name);
        }
    }
    Ok(())
}

/// Ajoute des voitures d'autres couleurs, ou retire les dernières.
fn resize_cars(game: &mut RaceGame, count: usize) -> Result<(), String> {
    if !(1..=MAX_CARS).contains(&count) {
        return Err(format!("{count} voitures : de 1 à {MAX_CARS}"));
    }
    let old = game.cars.len();
    if count > old {
        let model = game.cars.last().cloned().unwrap_or_default();
        game.cars.extend(
            default_grid(count, model.style.family())
                .into_iter()
                .skip(old)
                .map(|c| CarSpec {
                    style: if old > 1 { model.style } else { c.style },
                    max_speed_kmh: if old > 1 {
                        model.max_speed_kmh
                    } else {
                        c.max_speed_kmh
                    },
                    handling: model.handling,
                    suspension: model.suspension,
                    tuning: model.tuning.clone(),
                    ..c
                }),
        );
    }
    game.cars.truncate(count);
    Ok(())
}
