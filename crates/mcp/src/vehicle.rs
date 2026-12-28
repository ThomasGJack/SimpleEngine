//! Outils MCP des véhicules et montures (phase 30) : `vehicle_spawn`, `vehicle_set_params`,
//! `vehicle_create_type`, `vehicle_enter`, `vehicle_exit`, `vehicle_drive`, `vehicle_status`,
//! et le banc d'essai des voitures réalistes `vehicle_bench` (phase 118).
//!
//! Chaque modification passe par une [`Command`] (annulable avec `undo`). Les véhicules
//! sont des composants ECS (`Vehicle`, `VehicleState`, `Seats`…) : le système de pas fixe
//! de `se_vehicle` (installé au premier appel) les fait avancer, côté éditeur comme côté
//! serveur.

use glam::Vec2;
use se_command::{Command, EntityId};
use se_ecs::world::World;
use se_ecs::{Name, Transform3d};
use se_vehicle::controls::{BUTTON_NAMES, button_bit};
use se_vehicle::damage::tools::mend_commands;
use se_vehicle::equipment::tools;
use se_vehicle::real::bench::{Bench, Road};
use se_vehicle::real::reference::{Trial, drive};
use se_vehicle::seats::{entity_of, plan_enter, plan_exit, vehicle_ids, vehicle_of};
use se_vehicle::workshop::edit;
use se_vehicle::workshop::{Place, edit::components_at};
use se_vehicle::{
    Built, FLAG_AIDS_OFF, FLAG_CRASHED, FLAG_ENGINE_OFF, FLAG_EXHAUSTED, FLAG_GROUNDED,
    FLAG_IN_WATER, FLAG_STALL, Ground, PRESETS, RealCarParams, Seated, Surface,
    VEHICLE_TYPE_EXTENSION, Vehicle, VehicleAi, VehicleControls, VehicleKind, VehicleLights,
    VehicleParams, VehicleState, VehicleType, WHEEL_LABELS, WheelReport, WheelView, Wheels,
    WorldGround, compare_to_reference,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContext, ToolHints};

/// Dossier des types de véhicules (relatif aux assets).
pub const VEHICLE_TYPES_DIR: &str = "vehicles";

/// Définitions des outils véhicules.
#[must_use]
pub fn vehicle_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scenes};
    let kinds = VehicleKind::ALL.map(VehicleKind::name).join(", ");
    let buttons = BUTTON_NAMES
        .iter()
        .map(|(n, _)| *n)
        .collect::<Vec<_>>()
        .join(", ");
    let presets = PRESETS.map(|(name, _)| name);
    let cars = PRESETS
        .map(|(name, what)| format!("{name} ({what})"))
        .join(" ; ");
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let mut defs = vec![
        ToolDef {
            name: "vehicle_spawn",
            description: leak(format!(
                "Crée un véhicule ou une monture (sortes : {kinds}) : `kind` ou `type` (fichier .sevehicle relatif aux assets, ex. vehicles/sportive.sevehicle), `position` [x, y, z] (y ignoré sauf avion, hélicoptère ou vaisseau en vol : altitude), `yaw` (degrés, 0 = vers −Z). Voiture ou camion réaliste, simulé pièce par pièce (pneus, suspension, freins, moteur, boîte, dégâts) : `preset` à la place de `kind`, parmi {cars}. `arcade` de 0 (réaliste, défaut) à 1 (facile) mêle les deux conduites. Modèle .glb par défaut généré dans models/vehicles/ s'il manque. `bot: true` le fait conduire par une IA dans la zone `area` [demi-largeur x, demi-longueur z] (défaut 60 m). Annulable."
            )),
            schema: object(
                json!({
                    "kind": { "type": "string", "enum": VehicleKind::ALL.map(VehicleKind::name) },
                    "type": { "type": "string" },
                    "preset": { "type": "string", "enum": presets },
                    "arcade": { "type": "number", "minimum": 0, "maximum": 1 },
                    "position": vec3,
                    "yaw": { "type": "number" },
                    "name": { "type": "string" },
                    "bot": { "type": "boolean" },
                    "area": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "vehicle_set_params",
            description: "Modifie les paramètres physiques d'un véhicule `id` : `params` = champs à changer (ex. {\"max_speed\": 60, \"grip\": 9}) ; un champ inconnu renvoie la liste des champs de sa sorte (vehicle_status les montre). Valeurs vérifiées (positives, bornées). `preset` change la voiture : un modèle réaliste (voir vehicle_spawn) ou « arcade » pour revenir à la conduite simple. Champs utiles d'une voiture réaliste : arcade (0 réaliste à 1 facile), tyre_grip, tyre_softness, tyre_pressure, tyre_winter, suspension (spring_front et spring_rear en Hz, 1,2 souple à 2,2 ferme ; damper_bump, damper_rebound ; antiroll_front, antiroll_rear ; suspension_travel en m ; vehicle_bench donne la plongée et le roulis dans body_deg), brake_force, brake_bias, abs, traction_control, stability_control, power_kw, torque_nm, front_drive, downforce_rear, damage_rate. Voiture simple : body_lean (souplesse de la caisse à l'écran, 0 = ne penche pas, 1 = berline, 2 = très souple). Véhicule fait de pièces : {\"parts\": {\"moteur\": {\"power_kw\": 200}}, \"assist\": 0.5} (vehicle_part pour une seule pièce). `repair: true` remet le véhicule à neuf (toutes les pièces, pneus, freins, tôle, vitres, plein). `lights` allume les feux d'une voiture ou d'une moto : `beam` = auto (à la nuit), off, low (croisement) ou high (pleins phares) ; `turn` = none, left, right ou hazard (détresse). Les feux de frein et de recul suivent la conduite. En jeu : C phares, Q et E clignotants (course : L, Q et E, à la manette croix du haut et sticks enfoncés). Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "params": { "type": "object" },
                    "preset": { "type": "string" },
                    "repair": { "type": "boolean" },
                    "lights": {
                        "type": "object",
                        "properties": {
                            "beam": { "type": "string", "enum": ["auto", "off", "low", "high"] },
                            "turn": { "type": "string", "enum": ["none", "left", "right", "hazard"] }
                        }
                    }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "vehicle_mechanics",
            description: "Montre et règle la mécanique visible de la voiture `id` : moteur, boîte, différentiel, échappement et roulements calculés d'après ses réglages ; toute voiture en a une, rien à assembler. `view` suffit pour commencer : closed (rien), hood (capot ouvert), transparent, section (carters coupés du côté de l'œil), exploded (pièces écartées et nommées) ; une voiture sans conducteur tourne alors au banc et au ralenti. `gear` : -1 marche arrière, 0 point mort, 1 à 8 (passe en boîte manuelle). `slow_motion` : 0.001 à 1, vitesse de la mécanique à l'écran. `focus` : engine, gearbox, differential, exhaust, bearings ou all, groupe montré seul ; `exploded` : 0 à 1 ; `section`, `transparent`, `labels` (noms des pièces dans la langue du joueur), `flow` (trajet du couple en orange, temps de chaque cylindre en couleur), `bench` (moteur en marche sans conducteur, roues motrices dans le vide) : true ou false. Choisir : `cylinders` de 1 à 16 (12 en ligne) et `layout` en_ligne, v, a_plat ou electrique (own : celui de la voiture), l'image et le bruit changent, pas la puissance ; `gears` : démultiplications de la boîte, ex. [3.5, 2.0, 1.37, 1.0, 0.82]. Démonter : `remove` et `refit` (nom ou liste, refit \"all\" remonte tout), `replace` : {\"flywheel\": \"models/volant.glb\"}. Pannes : `faults` {\"dead_cylinders\": [3], \"belt\": true, \"timing\": true, \"mount\": true, \"gear\": 2}, qui changent l'image, le bruit et la conduite ; `repair: true` remet tout à neuf. Sans champ : lit l'état (cylindrée, ordre d'allumage, dents, vitesse de chaque arbre, santé, noms des pièces) ; `parts` : engine, gearbox, differential, exhaust, bearings ou all, donne en plus l'état et la vitesse de chaque pièce. Se placer ensuite avec screenshot (`eye`, `look_at`). Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "view": { "type": "string", "enum": ["closed", "hood", "transparent", "section", "exploded"] },
                    "gear": { "type": "integer", "minimum": -1, "maximum": 8 },
                    "slow_motion": { "type": "number", "minimum": 0.001, "maximum": 1 },
                    "focus": { "type": "string", "enum": ["all", "engine", "gearbox", "differential", "exhaust", "bearings"] },
                    "exploded": { "type": "number", "minimum": 0, "maximum": 1 },
                    "section": { "type": "boolean" },
                    "transparent": { "type": "boolean" },
                    "hood": { "type": "number", "minimum": 0, "maximum": 1 },
                    "labels": { "type": "boolean" },
                    "flow": { "type": "boolean" },
                    "bench": { "type": "boolean" },
                    "cylinders": { "type": "integer", "minimum": 0, "maximum": 16 },
                    "layout": { "type": "string", "enum": ["own", "en_ligne", "v", "a_plat", "electrique"] },
                    "gears": { "type": "array", "items": { "type": "number" }, "minItems": 1, "maxItems": 8 },
                    "gearbox": { "type": "string", "enum": ["automatic", "manual"] },
                    "remove": {},
                    "refit": {},
                    "replace": { "type": "object" },
                    "faults": { "type": "object" },
                    "repair": { "type": "boolean" },
                    "parts": { "type": "string", "enum": ["all", "engine", "gearbox", "differential", "exhaust", "bearings"] }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "vehicle_equip",
            description: "Ouvre, règle ou commande l'équipement de la voiture `id` ; un champ absent ne change pas, et chaque mouvement prend le temps d'une vraie voiture. `doors` et `windows` : nombre de 0 (fermé) à 1 (ouvert) pour les quatre, liste [avant gauche, avant droite, arrière gauche, arrière droite], ou {\"fl\": 1, \"rr\": 0.5} ; `hood` et `trunk` : 0 à 1 ; `wipers` : auto (au capteur de pluie, par défaut), off, pause, slow, fast ; `rear_wiper` ; `parking_brake` ; `aids: false` coupe les aides à la conduite (antiblocage, antipatinage, correcteur de trajectoire, volant retenu au clavier ; en jeu, touche G). `gearbox` : automatic ou manual (voiture réaliste) ; en manuelle, `gear` : -1 marche arrière, 0 point mort, 1 à 8. `engine` : false coupe le moteur ; `horn` : true klaxonne jusqu'à false (le choisir : horn_sound). `switches` : {\"sport\": true} et `knobs` : {\"volume\": 0.4}, par nom de bouton du modèle ; `press` enfonce un bouton et fait ce qu'il commande (window_fl, trunk, start, hazard, lights…). `cutaway: true` : carrosserie et carters transparents, pour voir vilebrequin, bielles, soupapes, pignons, direction et ressorts ; `slow_motion` : 0.01 montre le moteur cent fois plus lent sans changer la conduite. Sans champ : lit l'équipement. Renvoie l'équipement et les boutons du modèle (`controls`). Tout modèle dont les objets portent les bons noms s'anime : voir la page « Mécanique visible » du wiki. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "doors": {},
                    "windows": {},
                    "hood": { "type": "number", "minimum": 0, "maximum": 1 },
                    "trunk": { "type": "number", "minimum": 0, "maximum": 1 },
                    "wipers": { "type": "string", "enum": ["auto", "off", "pause", "slow", "fast"] },
                    "rear_wiper": { "type": "boolean" },
                    "parking_brake": { "type": "boolean" },
                    "aids": { "type": "boolean" },
                    "gearbox": { "type": "string", "enum": ["automatic", "manual"] },
                    "gear": { "type": "integer", "minimum": -1, "maximum": 8 },
                    "engine": { "type": "boolean" },
                    "horn": { "type": "boolean" },
                    "switches": { "type": "object" },
                    "knobs": { "type": "object" },
                    "press": { "type": "string" },
                    "cutaway": { "type": "boolean" },
                    "slow_motion": { "type": "number", "minimum": 0.001, "maximum": 1 }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "vehicle_create_type",
            description: leak(format!(
                "Écrit un type de véhicule réutilisable vehicles/<name>.sevehicle (TOML versionné) : `kind` ({kinds}) ou `preset` (voiture réaliste : {}), `params` (champs à changer par rapport aux valeurs par défaut de la sorte), `seats` (places, conducteur compris), `model` (.glb), `cabin` (habitacle, mêmes champs que vehicle_cabin). Écraser un type existant demande `confirm: true`. Annulable. Utiliser ensuite vehicle_spawn avec `type`.",
                presets.join(", ")
            )),
            schema: object(
                json!({
                    "name": { "type": "string" },
                    "kind": { "type": "string", "enum": VehicleKind::ALL.map(VehicleKind::name) },
                    "preset": { "type": "string", "enum": presets },
                    "params": { "type": "object" },
                    "seats": { "type": "integer", "minimum": 1, "maximum": 16 },
                    "model": { "type": "string" },
                    "cabin": { "type": "object" },
                    "confirm": { "type": "boolean" }
                }),
                &["name"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "vehicle_tyre",
            description: "Crève, gonfle ou change un pneu d'une voiture réaliste `id`. `wheel` : « avant gauche », « avant droite », « arrière gauche », « arrière droite » ou « toutes » (défaut). Sans autre argument : crève le pneu (trou de 3 mm). `hole_mm` : trou de 0,1 à 25 mm ; le pneu se vide selon la vraie loi de fuite, la voiture tire de son côté puis roule sur la jante. `pressure` : pression à froid en bars (gonfler ou dégonfler ; plus de quatre fois la pression normale : il éclate). `repair: true` : pneu neuf, gonflé. `measured: true` : monte des pneus mesurés sur toute la voiture, adaptés à elle sans rien régler (chaleur en surface et au cœur, usure réelle, soit 1 mm pour 10 000 km : `tyre_wear_rate` de vehicle_set_params l'accélère) ; `false` : pneus d'origine. `wear` : usure (0 neuf, 1 au témoin légal). Pneu mesuré seulement : `bulge` (hernie, 0 à 1) et `flat_mm` (méplat laissé par une roue bloquée). vehicle_status montre la pression et l'état ; tyre_bench trace les courbes. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "wheel": { "type": "string" },
                    "hole_mm": { "type": "number", "minimum": 0.1, "maximum": 25 },
                    "pressure": { "type": "number", "minimum": 0, "maximum": 50 },
                    "repair": { "type": "boolean" },
                    "measured": { "type": "boolean" },
                    "wear": { "type": "number", "minimum": 0, "maximum": 1 },
                    "bulge": { "type": "number", "minimum": 0, "maximum": 1 },
                    "flat_mm": { "type": "number", "minimum": 0, "maximum": 10 }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "vehicle_enter",
            description: "Fait monter l'entité `passenger` (joueur, PNJ ; ID d'entité ou nom du joueur) dans le véhicule `id`, à la place `seat` (0 = conducteur ; défaut : première libre en commençant par le volant). Le passager suit le véhicule. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "passenger": { "type": ["integer", "string"], "minimum": 1 },
                    "seat": { "type": "integer", "minimum": 0 }
                }),
                &["id", "passenger"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "vehicle_exit",
            description: "Fait descendre l'entité `passenger` de son véhicule ; elle est posée au sol à côté. Refusé au-delà de 2,5 m/s sauf `force: true`. Annulable.",
            schema: object(
                json!({
                    "passenger": { "type": ["integer", "string"], "minimum": 1 },
                    "force": { "type": "boolean" }
                }),
                &["passenger"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "vehicle_drive",
            description: leak(format!(
                "Commandes tenues d'un véhicule `id` sans conducteur réseau (les joueurs connectés conduisent avec leurs touches) : `throttle` -1/0/1 (avant / frein-arrière ; avion : manche), `steer` -1/0/1 (+1 = droite ; avion : roulis), `buttons` parmi {buttons}. Aéronef : throttle_up / throttle_down règlent les gaz ou le collectif (montgolfière : brûleur), yaw_left / yaw_right le palonnier ; `config` (un appui) change volets et train ou ouvre le parachute, `engine` (un appui) coupe ou relance le moteur : relâcher le bouton entre deux appuis. `horn: true` klaxonne. Voiture retournée et arrêtée : `righting` tenu 1 s la remet sur ses roues. Restent appliquées à chaque tick jusqu'au prochain appel ; `throttle: 0, steer: 0` arrête. Désactive le bot du véhicule. Annulable."
            )),
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "throttle": { "type": "integer", "minimum": -1, "maximum": 1 },
                    "steer": { "type": "integer", "minimum": -1, "maximum": 1 },
                    "buttons": { "type": "array", "items": { "type": "string" } },
                    "horn": { "type": "boolean" }
                }),
                &["id"],
            ),
            permission: Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "vehicle_status",
            description: "État des véhicules (ou du seul `id`) : sorte, type, position, vitesse (m/s et km/h), cap (degrés), altitude, au sol / dans l'eau / accidenté / épuisé, gaz, endurance, allure, places (occupants, conducteur), commandes tenues, bot, feux (`lights` : phares, clignotants, frein, recul), aéronef (`instruments` : vitesse dans l'air et au sol, hauteur, montée, assiette, rotor, volets, train, givre, vitesse de décrochage, alertes), moto (inclinaison, cabrage, chute), remorques (angles), bras, train, voiture réaliste (régime, rapport, températures des pneus et des freins, usure, dégâts, carburant, route mouillée), bateau ou sous-marin (`naval` : tirant d'eau, stabilité, gîte limite, profondeur et profondeur de rupture, eau et trou de chaque compartiment, ballasts, air comprimé), et la liste des paramètres modifiables. 100 véhicules au plus.",
            schema: object(json!({ "id": { "type": "integer", "minimum": 1 } }), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "vehicle_bench",
            description: leak(format!(
                "Banc d'essai, sans rien changer à la scène : `id` (véhicule de la scène), `type` (.sevehicle) ou `preset` ({}), réglages à essayer dans `params`. Véhicule fait de pièces (vehicle_design), toutes familles : accélération, freinage, virage, soufflerie, bassin, vol stationnaire, inclinaison d'une moto, oscillation d'une remorque, arrêt d'un train, pivot d'une chenille ou levage d'un bras selon la famille, chaque mesure face à sa loi, et les courbes. Voiture réaliste, ou voiture en pièces avec une route précisée : mesure l'accélération, le freinage, le virage à fond et `stops` freinages de suite (10 par défaut, 20 au plus) à `speed_kmh` (100 par défaut) sur `surface` ({}), route mouillée `wet` et enneigée `snow` de 0 à 1. Le freinage et le virage sont comparés aux lois du mouvement (v²/2µg pour l'arrêt, µg moins le report de charge en virage). Changer un réglage, relancer, comparer : c'est ainsi qu'on règle une voiture. `reference: true` compare la voiture à la vidéo de référence (berline à propulsion, preset « propulsion ») : charge, dérive et braquage roue par roue, accélération et passages de rapport, freinage, virage à 54 km/h et dos-d'âne, un tableau avec la valeur attendue et ce qui sort de la tolérance ; `trial` ({}) rend en plus chaque instant d'un de ses essais.",
                presets.join(", "),
                Surface::ALL.map(Surface::name).join(", "),
                Trial::ALL.map(Trial::name).join(", ")
            )),
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "type": { "type": "string" },
                    "preset": { "type": "string", "enum": presets },
                    "params": { "type": "object" },
                    "speed_kmh": { "type": "number", "minimum": 20, "maximum": 250 },
                    "surface": { "type": "string", "enum": Surface::ALL.map(Surface::name) },
                    "wet": { "type": "number", "minimum": 0, "maximum": 1 },
                    "snow": { "type": "number", "minimum": 0, "maximum": 1 },
                    "stops": { "type": "integer", "minimum": 1, "maximum": 20 },
                    "reference": { "type": "boolean" },
                    "trial": { "type": "string", "enum": Trial::ALL.map(Trial::name) }
                }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "vehicle_show",
            description: "Dessine sous chaque roue des voitures réalistes sa charge, ou la cache (touche F4 en jeu et dans l'éditeur) : une flèche d'autant plus haute que la roue porte, bleue quand elle est allégée, grise au repos, rouge quand elle est surchargée. Roues braquées, les axes des roues se dessinent jusqu'au centre du virage. Prendre ensuite un `screenshot`. Sans `on` : bascule. Ne change rien à la scène.",
            schema: object(
                json!({ "on": { "type": "boolean", "description": "true : montrer, false : cacher" } }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::CHANGE,
        },
    ];
    defs.extend(crate::workshop::workshop_tool_defs());
    defs.extend(crate::naval::naval_tool_defs());
    defs.extend(crate::vehicle_damage::damage_tool_defs());
    defs.extend(crate::cabin::cabin_tool_defs());
    defs.extend(crate::engine_sound::engine_sound_tool_defs());
    defs.extend(crate::engine_block::engine_block_tool_defs());
    defs.extend(crate::tyres::tyre_tool_defs());
    defs.extend(crate::vehicle_compare::compare_tool_defs());
    defs
}

/// Les descriptions sont `&'static str` : construites une seule fois par processus.
pub(crate) fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

pub(crate) fn arg_entity(args: &Map<String, Value>, name: &str) -> Result<EntityId, String> {
    args.get(name)
        .and_then(Value::as_u64)
        .filter(|id| *id >= 1)
        .map(EntityId)
        .ok_or_else(|| format!("argument « {name} » manquant ou invalide (ID d'entité ≥ 1)"))
}

fn axis(args: &Map<String, Value>, name: &str) -> Result<i8, String> {
    match args.get(name) {
        None => Ok(0),
        Some(v) => v
            .as_i64()
            .filter(|a| (-1..=1).contains(a))
            .map(|a| a as i8)
            .ok_or_else(|| format!("argument « {name} » invalide : {v} (-1, 0 ou 1 attendu)")),
    }
}

pub(crate) fn round2(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

/// Nombre facultatif, borné.
pub(crate) fn arg_between(
    args: &Map<String, Value>,
    name: &str,
    default: f32,
    range: std::ops::RangeInclusive<f32>,
) -> Result<f32, String> {
    match args.get(name) {
        None => Ok(default),
        Some(v) => v
            .as_f64()
            .map(|n| n as f32)
            .filter(|n| range.contains(n))
            .ok_or_else(|| {
                format!(
                    "argument « {name} » invalide : {v} ({} à {} attendu)",
                    range.start(),
                    range.end()
                )
            }),
    }
}

/// Pression d'un pneu au manomètre (bars), à sa température du moment.
fn tyre_pressure(p: &RealCarParams, c: &se_vehicle::CarState, wheel: usize) -> f64 {
    if c.is_burst(wheel) {
        return 0.0;
    }
    let air = c.tyre_air[wheel];
    let temperature = if p.has_measured_tyres() {
        c.rubber.air[wheel]
    } else {
        c.tyre_temp[wheel]
    };
    round2(se_vehicle::real::tyre::hot_pressure(
        p.tyre_pressure,
        air,
        temperature,
    ))
}

/// État d'une voiture réaliste, en unités parlantes.
fn car_status(p: &RealCarParams, s: &VehicleState) -> Value {
    let c = &s.car;
    let round = |a: [f32; 4]| a.map(|v| f64::from(v.round()));
    let percent = |a: [f32; 4]| a.map(|v| f64::from((v * 100.0).round()));
    let measured = p.has_measured_tyres().then(|| {
        let r = &c.rubber;
        json!({
            "outside_c": round2(r.ambient),
            "skin_c": round(c.tyre_temp),
            "core_c": round(r.core),
            "air_c": round(r.air),
            "lost_mm": std::array::from_fn::<_, 4, _>(|i| r.lost_mm(i).map(|v| (f64::from(v) * 1e4).round() / 1e4)),
            "bands": ["côté caisse", "centre", "côté extérieur"],
            "flat_spot_mm": std::array::from_fn::<_, 4, _>(|i| round2(r.flat_mm(i))),
            "bulge_percent": r.bulge.map(|b| f64::from((f32::from(b) / 2.55).round())),
            "on_rim": (0..4).filter(|i| r.on_rim(*i)).collect::<Vec<_>>(),
            "shake": std::array::from_fn::<_, 4, _>(|i| {
                let (mm, hertz) = r.shake(i, c.wheel_speed[i]);
                json!({ "mm": round2(mm), "hertz": round2(hertz) })
            }),
        })
    });
    json!({
        "measured_tyres": measured,
        "gear": c.gear,
        "rpm": f64::from(c.rpm.round()),
        "gas": round2(c.gas),
        "brake": round2(c.brake),
        "wheel_order": WHEEL_LABELS,
        "wheel_kmh": c.wheel_speed.map(|w| round2(w * p.wheel_radius * 3.6)),
        "tyre_temp_c": round(c.tyre_temp),
        "tyre_wear_percent": percent(c.tyre_wear),
        "tyre_pressure_bars": std::array::from_fn::<f64, 4, _>(|i| tyre_pressure(p, c, i)),
        "tyre_hole_mm": c.tyre_hole.map(|h| f64::from(h) / 10.0),
        "burst_tyres": (0..4).filter(|i| c.is_burst(*i)).collect::<Vec<_>>(),
        "brake_temp_c": round(c.brake_temp),
        "damage_percent": {
            "front": percent(c.damage)[0],
            "rear": percent(c.damage)[1],
            "left": percent(c.damage)[2],
            "right": percent(c.damage)[3],
        },
        "energy_left": round2((p.fuel_capacity - c.fuel_used).max(0.0)),
        "energy_unit": if p.electric > 0.5 { "kWh" } else { "L" },
        "road_wet": round2(c.wet),
        "road_snow": round2(c.snow),
        "arcade": round2(p.arcade),
    })
}

pub(crate) fn to_value<T: serde::Serialize>(v: &T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

/// Nombres arrondis au centième, partout dans `v`.
pub(crate) fn rounded(mut v: Value) -> Value {
    match &mut v {
        Value::Number(n) => {
            if let Some(f) = n.as_f64().filter(|_| n.is_f64()) {
                v = json!((f * 100.0).round() / 100.0);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| *x = rounded(x.take())),
        Value::Object(o) => o.values_mut().for_each(|x| *x = rounded(x.take())),
        _ => {}
    }
    v
}

fn flag_names(flags: u8) -> Vec<&'static str> {
    [
        (FLAG_GROUNDED, "grounded"),
        (FLAG_IN_WATER, "in_water"),
        (FLAG_CRASHED, "crashed"),
        (FLAG_EXHAUSTED, "exhausted"),
        (FLAG_ENGINE_OFF, "engine_off"),
        (FLAG_STALL, "stalled"),
        (FLAG_AIDS_OFF, "aids_off"),
    ]
    .into_iter()
    .filter(|(f, _)| flags & f != 0)
    .map(|(_, n)| n)
    .collect()
}

/// Moto, remorques, bras et train.
fn land_status(b: &Built, state: &VehicleState, value: &mut Value) {
    let land = &b.land;
    let degrees = |v: f32| round2(v.to_degrees());
    if land.bike.is_some() {
        value["lean_deg"] = json!(degrees(state.roll.abs()));
        value["wheelie_deg"] = json!(degrees(state.pitch.max(0.0)));
        value["fallen"] = json!(state.land.fallen);
    }
    if !land.trailers.is_empty() {
        let tows = state.land.tows.iter().take(land.trailers.len());
        value["trailers"] = tows
            .map(|t| {
                json!({
                    "yaw_deg": degrees(t.turn.x),
                    "pitch_deg": degrees(t.turn.y),
                    "roll_deg": degrees(t.turn.z),
                })
            })
            .collect();
    }
    if let Some(arm) = &land.arm {
        let links = state.land.arm.links.iter().take(arm.links.len());
        value["arm"] = json!({
            "slew_deg": degrees(state.land.arm.slew),
            "links_deg": links.map(|a| degrees(*a)).collect::<Vec<_>>(),
            "payload_kg": round2(state.land.arm.payload),
            "soil_kg": arm.digger.map(|_| state.land.arm.soil.round()),
            "bucket_m3": arm.digger.map(|d| round2(d.capacity)),
            "lift_limit_kg": round2(arm.lift_limit(&state.land.arm)),
            "pressure_bar": arm.pressures(&state.land.arm).iter().map(|p| (p * 1e-5).round()).collect::<Vec<_>>(),
        });
    }
    if let Some(train) = &land.train {
        value["train"] = json!({
            "wagons": train.cars.len().saturating_sub(1),
            "on_rail": state.land.rail.rail != 0,
            "distance_m": round2(state.land.rail.at),
            "overturned": state.land.rail.tipped != 0.0,
        });
    }
}

/// Feux demandés par l'IA : les champs absents ne changent pas.
fn asked_lights(
    params: &VehicleParams,
    old: VehicleLights,
    asked: &Value,
) -> Result<VehicleLights, String> {
    if !se_vehicle::lights::has_lights(params) {
        return Err(format!(
            "`lights` ne vaut que pour une voiture ou une moto ; ce véhicule est de sorte « {} »",
            params.kind().name()
        ));
    }
    let asked = asked
        .as_object()
        .ok_or("argument « lights » invalide : objet attendu, ex. {\"beam\": \"high\"}")?;
    let mut value = to_value(&old)?;
    for (key, v) in asked {
        if key != "beam" && key != "turn" {
            return Err(format!(
                "feu « {key} » inconnu ; champs de `lights` : beam, turn"
            ));
        }
        value[key.as_str()] = v.clone();
    }
    serde_json::from_value(value).map_err(|e| format!("argument « lights » invalide : {e}"))
}

fn status_of(world: &mut World, id: EntityId) -> Result<Value, String> {
    let (entity, vehicle, state, seats) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let controls = world.get::<VehicleControls>(entity).copied();
    let bot = world.get::<VehicleAi>(entity).is_some();
    let name = world.get::<Name>(entity).map(|n| n.0.clone());
    let speed = state.velocity.length();
    let mut value = json!({
        "id": id.0,
        "name": name,
        "kind": vehicle.kind().name(),
        "type": vehicle.type_name,
        "position": [round2(state.position.x), round2(state.position.y), round2(state.position.z)],
        "speed_ms": round2(speed),
        "speed_kmh": round2(speed * 3.6),
        "heading_deg": round2(state.yaw.to_degrees()),
        "pitch_deg": round2(state.pitch.to_degrees()),
        "roll_deg": round2(state.roll.to_degrees()),
        "flags": flag_names(state.flags),
        "seats": seats.occupants.iter().map(|o| o.map(|i| i.0)).collect::<Vec<_>>(),
        "driver": seats.driver().map(|i| i.0),
        "bot": bot,
        "controls": controls.map(|c| json!({"throttle": c.throttle, "steer": c.steer, "buttons": c.buttons})),
        "param_fields": vehicle.params.fields(),
    });
    if se_vehicle::lights::has_lights(&vehicle.params) {
        let lights = world.get::<VehicleLights>(entity).copied();
        value["lights"] = to_value(&lights.unwrap_or_default())?;
    }
    if let Some(w) = Wheels::read(world, entity) {
        value["wheels"] = rounded(to_value(&WheelReport::all(&w.params, &w.wheels))?);
    }
    match &vehicle.params {
        VehicleParams::Plane(_) => {
            value["throttle"] = json!(round2(state.throttle));
            value["altitude"] = json!(round2(state.position.y));
        }
        VehicleParams::RealCar(p) => value["car"] = car_status(p, &state),
        VehicleParams::Built(b) => {
            if let Some(p) = vehicle.params.real_car() {
                value["car"] = car_status(p, &state);
            } else {
                value["throttle"] = json!(round2(state.throttle));
                value["altitude"] = json!(round2(state.position.y));
                value["ballast_percent"] = json!((state.machine.ballast * 100.0).round());
                value["energy_left_percent"] = json!(((1.0 - state.machine.used) * 100.0).round());
            }
            let ground = WorldGround::new(world, Some(entity));
            if let Some(i) = se_vehicle::Instruments::read(b, &state, &ground) {
                value["instruments"] = rounded(to_value(&i)?);
            }
            let level = ground.water_level(state.position.x, state.position.z);
            if let Some(n) = se_vehicle::naval::status(b, &state, level) {
                value["naval"] = rounded(to_value(&n)?);
            }
            value["mass_kg"] = json!(round2(b.masses.mass));
            value["parts"] = crate::workshop::parts_health(b, &state);
            land_status(b, &state, &mut value);
        }
        VehicleParams::Horse(_) => {
            value["stamina"] = json!(round2(state.stamina));
            value["gait"] = json!(
                ["arrêt", "pas", "trot", "galop", "recul"]
                    .get(usize::from(state.gait))
                    .copied()
                    .unwrap_or("?")
            );
        }
        _ => {}
    }
    Ok(value)
}

/// Tableau de `params` face à la vidéo de référence, et les instants d'un essai demandé.
fn against_reference(name: &str, params: &VehicleParams, args: &Map<String, Value>) -> Out {
    let table = compare_to_reference(params)?;
    let held = table.lines.iter().filter(|l| l.ok).count();
    let summary = format!(
        "{name} : {held} mesures sur {} dans la tolérance de la référence",
        table.lines.len()
    );
    let mut value = rounded(to_value(&table)?);
    value["vehicle"] = json!(name);
    value["summary"] = json!(summary);
    if let (Some(trial), Some(car)) = (args.get("trial").and_then(Value::as_str), params.real_car())
    {
        let moments: Vec<Value> = drive(car, Trial::named(trial)?, false)
            .iter()
            .step_by(if matches!(trial, "bump" | "one_wheel") {
                4
            } else {
                2
            })
            .map(|m| {
                let mut v = to_value(m)?;
                v["wheels"] = to_value(&WheelReport::all(car, &m.wheels))?;
                Ok(rounded(v))
            })
            .collect::<Result<_, String>>()?;
        value["trial"] = json!({ "name": trial, "moments": moments });
    }
    Ok((vec![json_text(&value)], summary))
}

impl ToolContext<'_> {
    pub(crate) fn call_vehicle(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        if !tool.starts_with("vehicle_") {
            return None;
        }
        // Composants et système de pas fixe des véhicules, au premier usage.
        if let Err(e) = se_vehicle::install(self.engine) {
            return Some(Err(format!("installation des véhicules impossible : {e}")));
        }
        Some(match tool {
            "vehicle_spawn" => self.vehicle_spawn(client, args),
            "vehicle_set_params" => self.vehicle_set_params(client, args),
            "vehicle_create_type" => self.vehicle_create_type(client, args),
            "vehicle_tyre" => self.vehicle_tyre(client, args),
            "vehicle_enter" => self.vehicle_enter(client, args),
            "vehicle_exit" => self.vehicle_exit(client, args),
            "vehicle_cabin" => self.vehicle_cabin(client, args),
            "vehicle_drive" => self.vehicle_drive(client, args),
            "vehicle_status" => self.vehicle_status(args),
            "vehicle_bench" => self.vehicle_bench(args),
            "vehicle_show" => self.vehicle_show(args),
            "vehicle_damage" => self.vehicle_damage(args),
            "vehicle_equip" => self.vehicle_equip(client, args),
            "vehicle_mechanics" => self.vehicle_mechanics(client, args),
            "vehicle_damage_settings" => self.vehicle_damage_settings(client, args),
            "vehicle_crash" => self.vehicle_crash(client, args),
            "vehicle_black_box" => self.vehicle_black_box(args),
            other => return self.call_workshop(client, other, args),
        })
    }

    fn vehicle_spawn(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let preset = args.get("preset").and_then(Value::as_str);
        let mut ty = match (args.get("type").and_then(Value::as_str), args.get("kind")) {
            (None, _) if preset.is_some() => VehicleType::preset(preset.unwrap_or_default())?,
            (Some(rel), _) => {
                let path = safe_path(self.assets_root, rel, VEHICLE_TYPE_EXTENSION)?;
                VehicleType::load(&path).map_err(|e| e.to_string())?
            }
            (None, Some(kind)) => {
                let kind = VehicleKind::parse(kind.as_str().unwrap_or_default())?;
                VehicleType::builtin(kind)
            }
            (None, None) => {
                return Err(format!(
                    "argument « kind », « preset » ou « type » manquant ; sortes : {} ; voitures réalistes : {}",
                    VehicleKind::ALL.map(VehicleKind::name).join(", "),
                    PRESETS.map(|(name, _)| name).join(", ")
                ));
            }
        };
        if args.contains_key("arcade") {
            let arcade = arg_between(args, "arcade", 0.0, 0.0..=1.0)?;
            ty.params = ty
                .params
                .merged(&json!({ "arcade": arcade }))
                .map_err(|e| {
                    format!("« arcade » ne vaut que pour une voiture réaliste (`preset`) : {e}")
                })?;
        }
        self.spawn_type(client, "vehicle_spawn", &ty, args, Vec::new())
    }

    /// Pose un véhicule de type `ty` selon `args` (`position`, `yaw`, `name`, `bot`…) ;
    /// `commands` passe avant, dans la même annulation.
    pub(crate) fn spawn_type(
        &mut self,
        client: &str,
        tool: &str,
        ty: &VehicleType,
        args: &Map<String, Value>,
        mut commands: Vec<Command>,
    ) -> Out {
        let kind = ty.params.kind();
        let position = args
            .get("position")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_f64)
                    .map(|v| v as f32)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let (x, y, z) = match position.as_slice() {
            [x, y, z] => (*x, *y, *z),
            [] => (0.0, 0.0, 0.0),
            _ => return Err("argument « position » invalide : [x, y, z] attendu".into()),
        };
        let yaw = args
            .get("yaw")
            .and_then(Value::as_f64)
            .map_or(0.0, |d| (d as f32).to_radians());
        let vehicle = ty.component();
        let model = ty
            .model
            .clone()
            .unwrap_or_else(|| se_vehicle::default_model_path(kind));
        let model_path = safe_path(self.assets_root, &model, "glb")?;
        let written = |c: &Command| matches!(c, Command::WriteFile { path, .. } if *path == model_path.display().to_string());
        if !model_path.exists() && !commands.iter().any(written) {
            commands.push(Command::WriteFile {
                path: model_path.display().to_string(),
                contents: Some(ty.default_glb()),
            });
        }
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .map_or_else(|| ty.name.clone(), str::to_owned);
        let place = Place {
            name: name.clone(),
            at: Vec2::new(x, z),
            altitude: Some(y),
            yaw,
        };
        let (mut components, state, rails) =
            components_at(&mut self.engine.world, &vehicle, &model, &place)?;
        // Un train posé loin de toute voie apporte la sienne.
        commands.extend(rails);
        if args.get("bot").and_then(Value::as_bool) == Some(true) {
            let half = args
                .get("area")
                .and_then(Value::as_array)
                .and_then(|a| {
                    Some(Vec2::new(
                        a.first()?.as_f64()? as f32,
                        a.get(1)?.as_f64()? as f32,
                    ))
                })
                .unwrap_or(Vec2::splat(60.0))
                .abs();
            let centre = Vec2::new(x, z);
            let seed = self.engine.tick_count() ^ (x.to_bits() as u64) << 7 ^ (z.to_bits() as u64);
            let ai = VehicleAi::new(seed, centre - half, centre + half);
            components.insert("VehicleAi".into(), to_value(&ai)?);
        }
        // « Une vieille voiture rouillée » naît vieille et rouillée.
        let worn = args.get("text").and_then(Value::as_str).and_then(|text| {
            let at = glam::Vec3::from(state.position.to_array()).as_dvec3();
            se_wear::request::described(&self.engine.world, &vehicle.params, at, text)
        });
        if let Some((wear, _)) = &worn {
            components.insert("Wear".into(), to_value(wear)?);
        }
        commands.push(Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        });
        let out = self.execute(
            client,
            tool,
            Command::Batch {
                label: format!("véhicule « {name} » créé"),
                commands,
            },
        )?;
        let id = out["id"].clone();
        let mut value = json!({
            "id": id,
            "kind": kind.name(),
            "type": ty.name,
            "model": model,
            "position": [round2(state.position.x), round2(state.position.y), round2(state.position.z)],
            "seats": vehicle.seat_count(),
            "summary": out["summary"],
        });
        if let Some((wear, story)) = &worn {
            value["wear"] = json!({ "read": story, "state": se_wear::state::summary(wear) });
        }
        let summary = format!("{} « {name} » créé (entité {id})", kind.name());
        Ok((vec![json_text(&value)], summary))
    }

    fn vehicle_equip(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let mut asked = args.clone();
        asked.remove("id");
        let done = if asked.is_empty() {
            None
        } else {
            let command = tools::equip_command(&mut self.engine.world, id, &asked)?;
            Some(self.execute(client, "vehicle_equip", command)?)
        };
        let mut value = tools::report(&mut self.engine.world, id)?;
        value["id"] = json!(id.0);
        let summary = match done {
            Some(out) => {
                value["summary"] = out["summary"].clone();
                format!("véhicule {id} équipé")
            }
            None => format!("équipement du véhicule {id}"),
        };
        Ok((vec![json_text(&value)], summary))
    }

    fn vehicle_mechanics(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        use se_vehicle::mechanics::tools::{mechanics_command, mechanics_report};
        let id = arg_entity(args, "id")?;
        let mut asked = args.clone();
        asked.remove("id");
        let parts = asked.remove("parts").filter(|v| !v.is_null());
        let parts = parts.as_ref().map(|v| v.as_str().unwrap_or_default());
        let done = if asked.is_empty() {
            None
        } else {
            let command = mechanics_command(&mut self.engine.world, id, &asked)?;
            Some(self.execute(client, "vehicle_mechanics", command)?)
        };
        let mut value = mechanics_report(&mut self.engine.world, id, parts)?;
        value["id"] = json!(id.0);
        let summary = match done {
            Some(out) => {
                value["summary"] = out["summary"].clone();
                format!("mécanique du véhicule {id} réglée")
            }
            None => format!("mécanique du véhicule {id}"),
        };
        Ok((vec![json_text(&value)], summary))
    }

    fn vehicle_set_params(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let patch = args.get("params");
        let preset = args.get("preset").and_then(Value::as_str);
        let repair = args.get("repair").and_then(Value::as_bool) == Some(true);
        let lights = args.get("lights");
        if patch.is_none() && preset.is_none() && !repair && lights.is_none() {
            return Err("rien à changer : donner « params » (objet, ex. {\"max_speed\": 60}), « preset », « repair » ou « lights » (ex. {\"beam\": \"high\"})".into());
        }
        let (entity, mut vehicle, mut state, _) =
            vehicle_of(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        if let Some(name) = preset {
            if vehicle.kind() != VehicleKind::Car {
                return Err(format!(
                    "`preset` ne vaut que pour une voiture ; le véhicule {id} est de sorte « {} »",
                    vehicle.kind().name()
                ));
            }
            vehicle.params = match (name, vehicle.params) {
                ("arcade", VehicleParams::RealCar(p)) => {
                    VehicleParams::Car(p.as_arcade(p.top_speed()))
                }
                ("arcade", other) => other,
                _ => VehicleParams::RealCar(
                    RealCarParams::preset(name).map_err(|e| format!("{e}, arcade"))?,
                ),
            };
        }
        if let Some(patch) = patch {
            vehicle.params = vehicle.params.merged(patch)?;
        }
        let params = to_value(&vehicle.params)?;
        let mut commands = match &vehicle.params {
            // Fait de pièces : le modèle et l'état de chaque pièce suivent le nouveau plan.
            VehicleParams::Built(built) if patch.is_some() => {
                let label = format!("réglages du véhicule {id}");
                let world = &mut self.engine.world;
                vec![edit::refit_command(world, id, built.clone(), label)?]
            }
            _ => vec![Command::SetComponent {
                id,
                name: "Vehicle".into(),
                value: to_value(&vehicle)?,
            }],
        };
        if repair || preset.is_some() {
            state.car = se_vehicle::CarState::default();
            state.machine = se_vehicle::MachineState {
                spin: state.machine.spin,
                ..se_vehicle::MachineState::default()
            };
            let world = &mut self.engine.world;
            commands.extend(mend_commands(world, id, entity, &mut state, None)?);
            commands.push(Command::SetComponent {
                id,
                name: "VehicleState".into(),
                value: to_value(&state)?,
            });
        }
        if let Some(asked) = lights {
            let old = self.engine.world.get::<VehicleLights>(entity).copied();
            commands.push(Command::SetComponent {
                id,
                name: "VehicleLights".into(),
                value: to_value(&asked_lights(
                    &vehicle.params,
                    old.unwrap_or_default(),
                    asked,
                )?)?,
            });
        }
        let out = self.execute(
            client,
            "vehicle_set_params",
            Command::Batch {
                label: format!("réglages du véhicule {id}"),
                commands,
            },
        )?;
        let value = json!({ "id": id.0, "params": params, "summary": out["summary"] });
        Ok((
            vec![json_text(&value)],
            format!("paramètres du véhicule {id} modifiés"),
        ))
    }

    fn vehicle_tyre(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let (_, mut vehicle, mut state, _) =
            vehicle_of(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let VehicleParams::RealCar(p) = &mut vehicle.params else {
            return Err(format!(
                "le véhicule {id} n'est pas une voiture réaliste : lui donner un modèle réaliste avec vehicle_set_params (`preset`, ex. « berline »)"
            ));
        };
        let wheel = args
            .get("wheel")
            .and_then(Value::as_str)
            .unwrap_or("toutes");
        let wheels = match WHEEL_LABELS.iter().position(|n| *n == wheel.trim()) {
            Some(i) => i..i + 1,
            None if wheel.trim() == "toutes" => 0..4,
            None => {
                return Err(format!(
                    "roue « {wheel} » inconnue ; choix : {}, toutes",
                    WHEEL_LABELS.join(", ")
                ));
            }
        };
        let repair = args.get("repair").and_then(Value::as_bool) == Some(true);
        let filled = args.contains_key("pressure");
        let pressure = arg_between(args, "pressure", p.tyre_pressure, 0.0..=50.0)?;
        let hole = arg_between(args, "hole_mm", 3.0, 0.1..=25.0)?;
        let measured = args.get("measured").and_then(Value::as_bool);
        if let Some(on) = measured {
            p.tyre_measured = f32::from(on);
        }
        let p = &*p;
        let given = |name: &str, most: f32| -> Result<Option<f32>, String> {
            let value = arg_between(args, name, 0.0, 0.0..=most)?;
            Ok(args.contains_key(name).then_some(value))
        };
        let (wear, bulge, flat) = (
            given("wear", 1.0)?,
            given("bulge", 1.0)?,
            given("flat_mm", 10.0)?,
        );
        if (bulge.is_some() || flat.is_some()) && !p.has_measured_tyres() {
            return Err(
                "`bulge` et `flat_mm` demandent un pneu mesuré : ajouter `measured: true`".into(),
            );
        }
        let marked = wear.is_some() || bulge.is_some() || flat.is_some();
        let punctured =
            args.contains_key("hole_mm") || !(repair || filled || marked || measured.is_some());
        let new = se_vehicle::CarState::default();
        for i in wheels {
            let car = &mut state.car;
            if repair {
                car.burst &= !(1 << i);
                car.tyre_hole[i] = 0;
                car.tyre_wear[i] = 0.0;
                car.tyre_temp[i] = new.tyre_temp[i];
                car.tyre_air[i] = 1.0;
                car.rubber.renew(i);
            }
            if let Some(w) = wear {
                car.tyre_wear[i] = w;
                car.rubber.set_wear(i, [w; 3]);
            }
            car.rubber.hurt(i, bulge, flat);
            if filled {
                if car.is_burst(i) {
                    return Err(format!(
                        "le pneu {} est éclaté : ajouter `repair: true` pour le changer",
                        WHEEL_LABELS[i]
                    ));
                }
                car.tyre_air[i] = se_vehicle::real::tyre::air_for(p.tyre_pressure, pressure);
            }
            if punctured {
                car.tyre_hole[i] = (hole * 10.0).round() as u8;
            }
        }
        let status = car_status(p, &state);
        let mut commands = vec![Command::SetComponent {
            id,
            name: "VehicleState".into(),
            value: to_value(&state)?,
        }];
        if measured.is_some() {
            commands.push(Command::SetComponent {
                id,
                name: "Vehicle".into(),
                value: to_value(&vehicle)?,
            });
        }
        let label = format!("pneus du véhicule {id}");
        self.execute(client, "vehicle_tyre", Command::Batch { label, commands })?;
        let value = json!({ "id": id.0, "car": status });
        Ok((
            vec![json_text(&value)],
            format!("pneus du véhicule {id} modifiés"),
        ))
    }

    fn vehicle_create_type(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let name = arg_str(args, "name")?.trim().to_owned();
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!(
                "nom « {name} » refusé : lettres, chiffres, « _ » et « - » seulement"
            ));
        }
        let mut ty = match args.get("preset").and_then(Value::as_str) {
            Some(preset) => VehicleType::preset(preset)?,
            None => VehicleType::builtin(VehicleKind::parse(
                arg_str(args, "kind")
                    .map_err(|e| format!("{e} ; ou « preset » pour une voiture réaliste"))?,
            )?),
        };
        let kind = ty.params.kind();
        ty.name = name.clone();
        if let Some(patch) = args.get("params") {
            ty.params = ty.params.merged(patch)?;
        }
        if let Some(seats) = args.get("seats") {
            ty.seats = seats
                .as_u64()
                .filter(|s| (1..=16).contains(s))
                .map(|s| s as u8)
                .ok_or_else(|| format!("argument « seats » invalide : {seats} (1 à 16)"))?;
        }
        if let Some(model) = args.get("model").and_then(Value::as_str) {
            safe_path(self.assets_root, model, "glb")?;
            ty.model = Some(model.to_owned());
        }
        if let Some(cabin) = args.get("cabin") {
            ty.cabin = serde_json::from_value(cabin.clone())
                .map_err(|e| format!("argument « cabin » invalide : {e}"))?;
        }
        let text = ty.to_toml();
        // Relecture : le fichier écrit doit être valide.
        VehicleType::from_toml(&text, &name).map_err(|e| e.to_string())?;
        let rel = format!("{VEHICLE_TYPES_DIR}/{name}.{VEHICLE_TYPE_EXTENSION}");
        let path = safe_path(self.assets_root, &rel, VEHICLE_TYPE_EXTENSION)?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "« {rel} » existe déjà : rappeler vehicle_create_type avec \"confirm\": true pour l'écraser"
            ));
        }
        let out = self.execute(
            client,
            "vehicle_create_type",
            Command::WriteFile {
                path: path.display().to_string(),
                contents: Some(text.clone().into_bytes()),
            },
        )?;
        let value =
            json!({ "path": rel, "kind": kind.name(), "toml": text, "summary": out["summary"] });
        Ok((vec![json_text(&value)], format!("type « {rel} » écrit")))
    }

    /// Entité citée par son ID ou, pour un joueur, par son nom.
    fn arg_player(&mut self, args: &Map<String, Value>, name: &str) -> Result<EntityId, String> {
        let Some(wanted) = args.get(name).and_then(Value::as_str) else {
            return arg_entity(args, name);
        };
        let world = &mut self.engine.world;
        se_command::assign_ids(world, &self.engine.registry);
        let mut players: Vec<(String, EntityId)> = world
            .query::<(&se_script::Player, &EntityId)>()
            .iter(world)
            .map(|(p, id)| (p.name.clone(), *id))
            .collect();
        players.sort();
        if let Some((_, id)) = players.iter().find(|(n, _)| n == wanted) {
            return Ok(*id);
        }
        let known: Vec<String> = players
            .iter()
            .map(|(n, id)| format!("« {n} » (ID {id})"))
            .collect();
        Err(format!(
            "joueur « {wanted} » introuvable ; joueurs présents : {}",
            if known.is_empty() {
                "aucun".to_owned()
            } else {
                known.join(", ")
            }
        ))
    }

    fn vehicle_enter(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let passenger = self.arg_player(args, "passenger")?;
        se_command::entity_by_id(&mut self.engine.world, passenger).map_err(|e| e.to_string())?;
        let seat = match args.get("seat") {
            None => None,
            Some(v) => Some(
                v.as_u64()
                    .map(|s| s as usize)
                    .ok_or_else(|| format!("argument « seat » invalide : {v}"))?,
            ),
        };
        let plan =
            plan_enter(&mut self.engine.world, passenger, id, seat).map_err(|e| e.to_string())?;
        let mut transform = plan.transform;
        transform.rotation.x = 0.0;
        transform.rotation.z = 0.0;
        transform.scale = self.size_of(passenger);
        let seat = plan.seated.seat;
        let out = self.execute(
            client,
            "vehicle_enter",
            Command::Batch {
                label: format!("entité {passenger} monte dans le véhicule {id}"),
                commands: vec![
                    Command::SetComponent {
                        id,
                        name: "Seats".into(),
                        value: to_value(&plan.seats)?,
                    },
                    Command::SetComponent {
                        id: passenger,
                        name: "Seated".into(),
                        value: to_value(&plan.seated)?,
                    },
                    Command::SetComponent {
                        id: passenger,
                        name: "Transform3d".into(),
                        value: to_value(&transform)?,
                    },
                ],
            },
        )?;
        let role = if seat == 0 { "conducteur" } else { "passager" };
        let value = json!({ "vehicle": id.0, "passenger": passenger.0, "seat": seat, "role": role, "summary": out["summary"] });
        Ok((
            vec![json_text(&value)],
            format!("entité {passenger} {role} du véhicule {id} (place {seat})"),
        ))
    }

    /// Échelle d'une personne : elle la garde en montant et en descendant.
    fn size_of(&mut self, person: EntityId) -> glam::Vec3 {
        let world = &mut self.engine.world;
        entity_of(world, person)
            .and_then(|e| world.get::<Transform3d>(e))
            .map_or(glam::Vec3::ONE, |t| t.scale)
    }

    fn vehicle_exit(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let passenger = self.arg_player(args, "passenger")?;
        let force = args.get("force").and_then(Value::as_bool) == Some(true);
        let mut plan =
            plan_exit(&mut self.engine.world, passenger, force).map_err(|e| e.to_string())?;
        plan.transform.scale = self.size_of(passenger);
        let out = self.execute(
            client,
            "vehicle_exit",
            Command::Batch {
                label: format!("entité {passenger} descend du véhicule {}", plan.vehicle),
                commands: vec![
                    Command::SetComponent {
                        id: plan.vehicle,
                        name: "Seats".into(),
                        value: to_value(&plan.seats)?,
                    },
                    Command::RemoveComponent {
                        id: passenger,
                        name: "Seated".into(),
                    },
                    Command::SetComponent {
                        id: passenger,
                        name: "Transform3d".into(),
                        value: to_value(&plan.transform)?,
                    },
                ],
            },
        )?;
        let p = plan.transform.translation;
        let value = json!({
            "vehicle": plan.vehicle.0,
            "passenger": passenger.0,
            "position": [round2(p.x), round2(p.y), round2(p.z)],
            "summary": out["summary"],
        });
        Ok((
            vec![json_text(&value)],
            format!("entité {passenger} descendue du véhicule {}", plan.vehicle),
        ))
    }

    fn vehicle_drive(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let (entity, _, _, _) =
            vehicle_of(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let mut buttons = 0u8;
        if let Some(list) = args.get("buttons") {
            let list = list
                .as_array()
                .ok_or("argument « buttons » invalide : liste de noms attendue")?;
            for b in list {
                buttons |= button_bit(b.as_str().unwrap_or_default())?;
            }
        }
        let controls = VehicleControls {
            steer: axis(args, "steer")?,
            throttle: axis(args, "throttle")?,
            buttons,
            horn: args.get("horn").and_then(Value::as_bool) == Some(true),
        };
        let mut commands = vec![Command::SetComponent {
            id,
            name: "VehicleControls".into(),
            value: to_value(&controls)?,
        }];
        // Les commandes de l'IA remplacent le bot (annulable : le bot revient).
        if self.engine.world.get::<VehicleAi>(entity).is_some() {
            commands.push(Command::RemoveComponent {
                id,
                name: "VehicleAi".into(),
            });
        }
        let out = self.execute(
            client,
            "vehicle_drive",
            Command::Batch {
                label: format!("commandes du véhicule {id}"),
                commands,
            },
        )?;
        let value =
            json!({ "id": id.0, "controls": to_value(&controls)?, "summary": out["summary"] });
        Ok((
            vec![json_text(&value)],
            format!(
                "véhicule {id} : gaz {}, direction {}",
                controls.throttle, controls.steer
            ),
        ))
    }

    /// Banc d'essai d'une voiture réaliste (lecture seule).
    fn vehicle_bench(&mut self, args: &Map<String, Value>) -> Out {
        let (name, params) = if args.contains_key("id") {
            let id = arg_entity(args, "id")?;
            let (_, vehicle, _, _) =
                vehicle_of(&mut self.engine.world, id).map_err(|e| e.to_string())?;
            (format!("véhicule {id}"), vehicle.params)
        } else if let Some(rel) = args.get("type").and_then(Value::as_str) {
            let path = safe_path(self.assets_root, rel, VEHICLE_TYPE_EXTENSION)?;
            let ty = VehicleType::load(&path).map_err(|e| e.to_string())?;
            (ty.name, ty.params)
        } else {
            let name = args
                .get("preset")
                .and_then(Value::as_str)
                .unwrap_or("berline");
            let ty = VehicleType::preset(name)?;
            (ty.name, ty.params)
        };
        let params = match args.get("params") {
            Some(patch) => params.merged(patch)?,
            None => params,
        };
        if args.get("reference").and_then(Value::as_bool) == Some(true)
            || args.contains_key("trial")
        {
            return against_reference(&name, &params, args);
        }
        let road_test = ["surface", "wet", "snow", "stops"]
            .iter()
            .any(|a| args.contains_key(*a));
        if let VehicleParams::Built(b) = &params
            && !(road_test && params.real_car().is_some())
        {
            let kmh = arg_between(args, "speed_kmh", 0.0, 0.0..=250.0)?;
            return crate::workshop::bench_out(&name, b, kmh);
        }
        let Some(&car) = params.real_car() else {
            return Err(format!(
                "« {name} » suit l'ancienne conduite simple, sans banc : vehicle_convert le traduit en pièces, ou vehicle_set_params avec `preset` pour une voiture (modèles : {})",
                PRESETS.map(|(name, _)| name).join(", ")
            ));
        };
        let road = Road {
            surface: match args.get("surface").and_then(Value::as_str) {
                Some(name) => Surface::parse(name)?,
                None => Surface::Asphalt,
            },
            wet: arg_between(args, "wet", 0.0, 0.0..=1.0)?,
            snow: arg_between(args, "snow", 0.0, 0.0..=1.0)?,
        };
        let kmh = arg_between(args, "speed_kmh", 100.0, 20.0..=250.0)?;
        let stops = arg_between(args, "stops", 10.0, 1.0..=20.0)? as usize;
        let report = Bench::new(car, road).report(kmh, stops);
        let summary = format!(
            "{name} : {:.0} km/h à l'arrêt en {:.1} m (loi {:.1} m), virage à {:.2} g (loi {:.2})",
            kmh,
            report.stop_m.measured,
            report.stop_m.law,
            report.corner_g.measured,
            report.corner_g.law
        );
        let mut value = to_value(&report)?;
        value["vehicle"] = json!(name);
        value["surface"] = json!(road.surface.name());
        value["summary"] = json!(summary);
        Ok((vec![json_text(&value)], summary))
    }

    fn vehicle_show(&mut self, args: &Map<String, Value>) -> Out {
        let world = &mut self.engine.world;
        let on = match args.get("on").filter(|v| !v.is_null()) {
            Some(v) => v
                .as_bool()
                .ok_or("argument « on » invalide : true ou false attendu")?,
            None => !WheelView::is_on(world),
        };
        world.insert_resource(WheelView(on));
        let what = if on { "affichées" } else { "cachées" };
        Ok((
            vec![json_text(&json!({ "on": on }))],
            format!("charges des roues {what}"),
        ))
    }

    fn vehicle_status(&mut self, args: &Map<String, Value>) -> Out {
        let world = &mut self.engine.world;
        if let Some(v) = args.get("id") {
            let id = v
                .as_u64()
                .filter(|i| *i >= 1)
                .map(EntityId)
                .ok_or_else(|| format!("argument « id » invalide : {v}"))?;
            let status = status_of(world, id)?;
            return Ok((vec![json_text(&status)], format!("véhicule {id}")));
        }
        let mut ids: Vec<EntityId> = world
            .query::<(&EntityId, &Vehicle)>()
            .iter(world)
            .map(|(i, _)| *i)
            .collect();
        ids.sort_unstable();
        let total = ids.len();
        let seated = world.query::<&Seated>().iter(world).count();
        let mut rows = Vec::new();
        for id in ids.into_iter().take(100) {
            rows.push(status_of(world, id)?);
        }
        let value = json!({
            "total": total,
            "shown": rows.len(),
            "seated": seated,
            "vehicles": rows,
            "existing_ids": vehicle_ids(world),
        });
        Ok((
            vec![json_text(&value)],
            format!("{total} véhicules, {seated} occupants"),
        ))
    }
}
