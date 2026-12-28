//! Véhicules et montures SimpleEngine (phase 30) : voitures, motos, bateaux, avions,
//! chevaux.
//!
//! - [`physics`] : une fonction pure et déterministe par sorte ([`physics::step`]), la même
//!   côté serveur (autorité) et côté client (prédiction du conducteur).
//! - [`params`] / [`file`] : paramètres en texte (`.sevehicle`, TOML versionné).
//! - [`components`] / [`seats`] : état dans l'ECS, monter / descendre, conducteur et passagers.
//! - [`systems`] : pas fixe des véhicules sans conducteur réseau, bots, passagers.
//! - [`net`] : conduite par les entrées réseau (serveur), prédiction et réconciliation
//!   lissée (client), habillage des véhicules distants interpolés.
//! - [`bots`] : bots conducteurs pour la charge.
//! - [`ground`] : trait [`Ground`] (hauteur, normale, eau), à brancher sur le terrain.
//! - [`solid`] : sol, murs et chocs dans le monde physique commun (phase 114).
//! - [`flight`] : lois du vol, ailes, rotors, hélices, ballons (phase 169).
//! - [`instruments`] : tableau de bord d'un aéronef ; [`wash`] : souffle de ses rotors.
//! - [`real`] : voitures réalistes, pièce par pièce (phase 118).
//! - [`workshop`] : véhicules créés pièce par pièce (phase 166).
//! - [`machine`] : leur physique, une force par pièce, et leur banc d'essai.
//! - [`naval`] / [`sonar`] / [`wake`] : tableau de bord, écoute et sillage des bateaux
//!   (phase 168).
//! - [`lights`] : phares, clignotants, feux de frein et de recul.
//! - [`mechanics`] : moteur visible, vues, pièces démontées, pannes (phase 183).
//! - [`equipment`] : portières, vitres, capot, essuie-glaces, boîte manuelle, boutons.
//! - [`mechanism`] : moteur, boîte, direction et suspension animés d'après les noms du modèle.
//! - [`righting`] : remettre sur ses roues une voiture retournée.
//! - [`hull`] : forme de collision tirée du modèle ; [`flat`] : contours vus de dessus.
//! - [`sway`] : plongée et roulis de la caisse.
//! - [`sound`] : bruit des moteurs et des pneus, à chaque image.
//! - [`collide`] / [`impact`] : chocs entre véhicules et contre le décor.
//! - [`damage`] : tôle froissée, pièces cassées et arrachées, feu du moteur.
//! - [`models`] : modèles `.glb` simples générés sans dépendance.

pub mod block;
pub mod bots;
pub mod cabin;
pub mod collide;
pub mod components;
pub mod controls;
pub mod damage;
pub mod dashboard;
pub mod equipment;
pub mod error;
pub mod file;
pub mod flat;
pub mod flight;
pub mod ground;
pub mod horn;
pub mod hull;
pub mod impact;
pub mod instruments;
pub mod land;
pub mod lights;
pub mod machine;
pub mod mechanics;
pub mod mechanism;
pub mod models;
pub mod naval;
pub mod net;
pub mod occupants;
pub mod paint;
pub mod params;
pub mod parked;
pub mod physics;
pub mod puddles;
pub mod rain_trial;
pub mod real;
pub mod righting;
pub mod road;
pub mod seats;
mod skid;
pub mod soft;
pub mod solid;
pub mod sonar;
pub mod sound;
pub mod state;
pub mod surface;
pub mod sway;
pub mod systems;
pub mod wake;
pub mod wash;
pub mod wheels;
mod wind;
pub mod workshop;

pub use block::EngineHeat;
pub use bots::{ai_input, bot_start};
pub use cabin::{Cabin, SeatPlace};
pub use collide::{VehicleHit, VehicleHits, vehicle_collisions};
pub use components::{
    InputEdge, ScriptedMotion, Seated, Seats, Vehicle, VehicleAi, VehicleControls,
    register_vehicle_components, seat_offset,
};
pub use damage::{
    BlackBox, EngineTrouble, Shock, VehicleDamage, VehicleDebris, VehicleShell,
    step::{Crashes, LastCrashes, damage_system},
};
pub use dashboard::Dashboard;
pub use equipment::{Gearbox, VehicleEquipment, Wipers};
pub use error::VehicleError;
pub use file::{VEHICLE_TYPE_EXTENSION, VEHICLE_TYPE_VERSION, VehicleType, default_model_path};
pub use ground::{Ground, GroundResource, Lake, SimpleGround, Wall, water_depth};
pub use horn::{foresee_horn, horn_name, horn_of};
pub use hull::{Placed, VehicleHull};
pub use instruments::Instruments;
pub use land::rail::{Rail, RailTrack, Rails};
pub use land::{LandState, Rigging, ShownLand, VehicleUnit};
pub use lights::{Beam, Turn, VehicleLights};
pub use machine::Built;
pub use mechanics::{Faults, Health, VehicleGears, VehicleMechanics};
pub use net::{
    ShownDrive, VehicleClient, VehicleControlHook, VehiclePredictionStats, install_net_server,
    set_local_controls, world_ground,
};
pub use params::{
    BoatParams, CarParams, HorseParams, MotoParams, PlaneParams, VehicleKind, VehicleParams,
};
pub use physics::{GRAVITY, initial_state, resting_height, step, step_hull};
pub use puddles::Puddles;
pub use rain_trial::{RainMoment, RainReport, RainTrial, rain_trial};
pub use real::{CarState, PRESETS, RealCarParams};
pub use road::road_weather;
pub use seats::{
    ENTER_REACH, EnterPlan, ExitPlan, MAX_EXIT_SPEED, ensure_id, enter_vehicle, entity_of,
    exit_vehicle, nearest_free_vehicle, plan_enter, plan_exit, seat_transform, vehicle_of,
};
pub use skid::{TyreContact, TyreEffects, Tyres, refresh_tyres, update_tyres};
pub use solid::{Recoil, WorldGround, default_collider, ensure_vehicle_bodies, mass, recoil};
pub use sound::{EngineHint, VehicleHush, engine_sound_of, update_vehicle_sounds};
pub use state::{
    FLAG_AIDS_OFF, FLAG_CRASHED, FLAG_ENGINE_OFF, FLAG_EXHAUSTED, FLAG_GROUNDED, FLAG_IN_WATER,
    FLAG_STALL, MAX_PARTS, MachineState, STATE_BYTES, VehicleState,
};
pub use surface::{Surface, SurfaceGrip};
pub use systems::{
    REPLICATED_COMPONENTS, add_replication, apply_step, install, install_server, place_passengers,
    replicate_vehicles, vehicle_step_system,
};
pub use wheels::{WHEEL_LABELS, WheelReport, WheelView, Wheels, compare_to_reference, felt_shake};
pub use workshop::{Design, PartKind};
