//! Casse à la demande : lire l'état d'un véhicule, régler sa tôle, le frapper pour essai, le
//! réparer. L'éditeur, le MCP et Luau partagent ces fonctions ; chaque changement est une
//! [`Command`], donc annulable.

use glam::{Vec2, Vec3};
use se_command::{Command, EntityId, Signal, Signals};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{SerializedComponents, Transform3d};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::crush::absorbed;
use super::parts::{Layout, Named, Parts, Role, named};
use super::step::{Subject, bends, fallen_piece, feel, mend, metal};
use super::strike::{dent_of, strike};
use super::trials::{Trial, TrialReport, WALL};
use super::{BlackBox, Crash, EngineTrouble, Shock, VehicleDamage, VehicleDebris, VehicleShell};
use crate::components::Vehicle;
use crate::impact::{Obstacle, WallHit, hit_wall};
use crate::params::VehicleParams;
use crate::seats::{ensure_id, vehicle_ids, vehicle_of};
use crate::state::{MachineState, VehicleState};

/// Message reçu par les scripts (`message.on`) quand un véhicule s'abîme.
pub const DAMAGE_MESSAGE: &str = "vehicle_damage";

/// Vitesse la plus grande d'un choc d'essai (km/h).
const MOST_KMH: f32 = 400.0;

/// Nombre arrondi au centième, sans les chiffres en trop d'un `f32`.
fn short(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

fn to_value<T: Serialize>(v: &T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

fn set<T: Serialize>(id: EntityId, name: &str, v: &T) -> Result<Command, String> {
    Ok(Command::SetComponent {
        id,
        name: name.into(),
        value: to_value(v)?,
    })
}

/// Dégâts qui changent la conduite, par côté (%).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
#[allow(missing_docs)]
pub struct Driving {
    pub front: f64,
    pub rear: f64,
    pub left: f64,
    pub right: f64,
}

impl Driving {
    fn of(state: &VehicleState) -> Self {
        let [front, rear, left, right] = state.car.damage.map(|d| f64::from((d * 100.0).round()));
        Self {
            front,
            rear,
            left,
            right,
        }
    }
}

/// Ce qui vient de casser : contenu du message [`DAMAGE_MESSAGE`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct News {
    /// Vitres et feux cassés.
    pub broken: Vec<Role>,
    /// Pièces qui se mettent à pendre.
    pub hanging: Vec<Role>,
    /// Pièces tombées.
    pub fallen: Vec<Role>,
    /// Moteur.
    pub engine: EngineTrouble,
    /// Changement de vitesse subi (km/h) ; 0 : le vent, une balle, un souffle ou le feu.
    pub jolt_kmh: f64,
    /// Effet sur la conduite.
    pub driving_percent: Driving,
}

impl News {
    fn between(
        before: &VehicleDamage,
        after: &VehicleDamage,
        state: &VehicleState,
        jolt: f32,
    ) -> Self {
        let new = |old: Parts, now: Parts| Parts(now.0 & !old.0).iter().collect();
        Self {
            broken: new(before.broken, after.broken),
            hanging: new(before.loose, after.loose),
            fallen: new(before.gone, after.gone),
            engine: after.engine,
            jolt_kmh: short(jolt * 3.6),
            driving_percent: Driving::of(state),
        }
    }
}

/// Prévient les scripts abonnés à [`DAMAGE_MESSAGE`] ; l'expéditeur est le véhicule.
pub(super) fn announce(
    world: &mut World,
    entity: Entity,
    before: &VehicleDamage,
    after: &VehicleDamage,
    jolt: f32,
) {
    let Some(id) = world.get::<EntityId>(entity).copied() else {
        return;
    };
    let state = world
        .get::<VehicleState>(entity)
        .copied()
        .unwrap_or_default();
    tell(world, id, &News::between(before, after, &state, jolt));
}

/// Dépose le message [`DAMAGE_MESSAGE`] du véhicule `id`, reçu par les scripts au prochain tick.
pub fn tell(world: &mut World, id: EntityId, news: &News) {
    let Ok(data) = to_value(news) else {
        return;
    };
    world
        .get_resource_or_insert_with(Signals::default)
        .push(Signal::Message {
            name: DAMAGE_MESSAGE.to_owned(),
            data,
            from: Some(id),
            to: None,
        });
}

/// Un enfoncement, en mots et en centimètres.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DentReport {
    /// Face touchée : `front`, `rear`, `left`, `right`, `roof` ou `belly`.
    pub face: &'static str,
    /// Enfoncement (cm).
    pub depth_cm: f64,
    /// Largeur touchée (cm).
    pub width_cm: f64,
    /// Hauteur touchée (cm).
    pub height_cm: f64,
    /// Milieu de la surface touchée, dans le repère du véhicule (m).
    pub at: [f64; 3],
}

/// Pièce tombée, encore dans la scène.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fallen {
    /// Entité.
    pub id: EntityId,
    /// Pièce.
    pub part: Role,
    /// Place dans le monde (m).
    pub position: [f64; 3],
}

/// État de la carrosserie d'un véhicule.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BodyReport {
    /// Rien d'abîmé.
    pub intact: bool,
    /// Pourquoi ce véhicule ne se casse pas, s'il ne se casse pas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unbreakable: Option<String>,
    /// Enfoncements.
    pub dents: Vec<DentReport>,
    /// Vitres et feux cassés.
    pub broken: Vec<Role>,
    /// Pièces qui pendent.
    pub hanging: Vec<Role>,
    /// Pièces tombées.
    pub fallen: Vec<Role>,
    /// Impacts sur le pare-brise.
    pub cracks: usize,
    /// Moteur.
    pub engine: EngineTrouble,
    /// Effet sur la conduite.
    pub driving_percent: Driving,
    /// Pièces nommées par le modèle ; vide : un seul bloc, qui se plie sans perdre de pièce.
    pub known_parts: Vec<Role>,
    /// Pièces de ce véhicule encore au sol.
    pub on_ground: Vec<Fallen>,
    /// Réglages de la casse.
    pub shell: VehicleShell,
}

/// Face poussée vers `push`.
fn face_name(push: Vec3) -> &'static str {
    let a = push.abs();
    if a.y > a.x.max(a.z) {
        if push.y < 0.0 { "roof" } else { "belly" }
    } else if a.x > a.z {
        if push.x > 0.0 { "left" } else { "right" }
    } else if push.z > 0.0 {
        "front"
    } else {
        "rear"
    }
}

/// Raison pour laquelle un véhicule ne se casse pas.
fn unbreakable(vehicle: &Vehicle, shell: &VehicleShell) -> Option<String> {
    if !bends(&vehicle.params) {
        return Some(format!(
            "un véhicule de sorte « {} » n'a pas de tôle qui se plie",
            vehicle.kind().name()
        ));
    }
    if !shell.enabled {
        return Some(
            "sa casse est coupée : remettre `enabled` à true (vehicle_damage_settings, \
             vehicle.shell)"
                .into(),
        );
    }
    let car = vehicle.params.real_car()?;
    (car.damage_rate <= 0.0)
        .then(|| "son réglage `damage_rate` vaut 0 : le remonter (vehicle_set_params)".into())
}

fn shell_of(world: &World, entity: Entity) -> VehicleShell {
    world
        .get::<VehicleShell>(entity)
        .cloned()
        .unwrap_or_default()
}

/// Pièces de `owner` encore dans la scène, avec leur identifiant.
fn on_ground(world: &mut World, owner: EntityId) -> Vec<Fallen> {
    let mut query = world.query::<(Entity, &VehicleDebris, &Transform3d)>();
    let found: Vec<(Entity, Role, [f64; 3])> = query
        .iter(world)
        .filter(|(_, d, _)| d.owner == Some(owner))
        .map(|(e, d, t)| (e, d.part, t.translation.to_array().map(short)))
        .collect();
    let mut list: Vec<Fallen> = found
        .into_iter()
        .map(|(e, part, position)| Fallen {
            id: ensure_id(world, e),
            part,
            position,
        })
        .collect();
    list.sort_by_key(|f| f.id);
    list
}

/// Lit la carrosserie du véhicule `id`.
///
/// # Errors
/// Véhicule inconnu, avec la liste de ceux qui existent.
pub fn report(world: &mut World, id: EntityId) -> Result<BodyReport, String> {
    let (entity, vehicle, state, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let damage = world
        .get::<VehicleDamage>(entity)
        .cloned()
        .unwrap_or_default();
    let shell = shell_of(world, entity);
    let layout = world
        .get::<se_ecs::Model3d>(entity)
        .map_or_else(Default::default, |m| Layout::of_model(&m.model));
    let cm = |m: f32| f64::from((m * 100.0).round());
    let dents = damage
        .sound_dents()
        .map(|d| DentReport {
            face: face_name(d.push),
            depth_cm: cm(d.depth),
            width_cm: cm(d.width * 2.0),
            height_cm: cm(d.height * 2.0),
            at: d.at.to_array().map(short),
        })
        .collect();
    Ok(BodyReport {
        intact: damage.is_none(),
        unbreakable: unbreakable(&vehicle, &shell),
        dents,
        broken: damage.broken.iter().collect(),
        hanging: damage.loose.iter().collect(),
        fallen: damage.gone.iter().collect(),
        cracks: damage.cracks.len(),
        engine: damage.engine,
        driving_percent: Driving::of(&state),
        known_parts: layout.places.keys().copied().collect(),
        on_ground: on_ground(world, id),
        shell,
    })
}

/// Change les réglages de casse (`patch` : champs de [`VehicleShell`]) du véhicule `id`, ou de
/// tous avec `None`. Renvoie aussi les nouveaux réglages de chacun.
///
/// # Errors
/// Véhicule, réglage ou matière inconnus, valeur hors de sa plage.
pub fn shell_command(
    world: &mut World,
    id: Option<EntityId>,
    patch: &Map<String, Value>,
) -> Result<(Command, Vec<(EntityId, VehicleShell)>), String> {
    let fields = to_value(&VehicleShell::default())?;
    let known = fields
        .as_object()
        .map(|o| o.keys().cloned().collect::<Vec<_>>().join(", "))
        .unwrap_or_default();
    if patch.is_empty() {
        return Err(format!("aucun réglage donné ; réglages : {known}"));
    }
    if let Some(name) = patch.keys().find(|k| fields.get(k.as_str()).is_none()) {
        return Err(format!("réglage « {name} » inconnu ; réglages : {known}"));
    }
    let targets: Vec<(EntityId, Entity)> = match id {
        Some(id) => vec![(id, vehicle_of(world, id).map_err(|e| e.to_string())?.0)],
        None => {
            let mut query = world.query::<(Entity, &EntityId, &Vehicle)>();
            let all = query.iter(world).filter(|(_, _, v)| bends(&v.params));
            let mut all: Vec<_> = all.map(|(e, id, _)| (*id, e)).collect();
            all.sort_unstable();
            all
        }
    };
    if targets.is_empty() {
        return Err(format!(
            "aucun véhicule à régler dans la scène (véhicules : {})",
            vehicle_ids(world)
        ));
    }
    let mut commands = Vec::new();
    let mut done = Vec::new();
    for (id, entity) in targets {
        let mut value = to_value(&shell_of(world, entity))?;
        for (name, v) in patch {
            value[name.as_str()] = v.clone();
        }
        let shell: VehicleShell =
            serde_json::from_value(value).map_err(|e| format!("réglages de casse : {e}"))?;
        shell.validate().map_err(|e| e.to_string())?;
        metal(world, &shell.material)?;
        commands.push(set(id, "VehicleShell", &shell)?);
        done.push((id, shell));
    }
    let label = match id {
        Some(id) => format!("casse du véhicule {id} réglée"),
        None => format!("casse de {} véhicules réglée", done.len()),
    };
    Ok((Command::Batch { label, commands }, done))
}

/// Choc d'essai demandé. Sans rien : un mur de face à 50 km/h.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CrashWish {
    /// Côté frappé : voir [`SIDES`].
    pub side: Option<String>,
    /// Point frappé, dans le repère du véhicule (m ; x à droite, y en haut, −z devant).
    pub point: Option<[f32; 3]>,
    /// Vers où la tôle est poussée, dans le même repère.
    pub direction: Option<[f32; 3]>,
    /// Vitesse du choc contre un obstacle fixe (km/h).
    pub speed_kmh: Option<f32>,
    /// Énergie que la tôle absorbe (kJ), à la place de la vitesse.
    pub energy_kj: Option<f32>,
    /// Largeur de l'obstacle (m) : 4 un mur (défaut), 0,3 un poteau.
    pub width: Option<f32>,
    /// Essai normalisé ([`Trial`]), à la place de tout le reste : le rapport compare la
    /// voiture à de vrais essais.
    pub trial: Option<String>,
}

/// Côtés d'un choc d'essai : nom, nom français, et vers où la tôle est poussée.
pub const SIDES: [(&str, &str, [f32; 3]); 9] = [
    ("front", "avant", [0.0, 0.0, 1.0]),
    ("rear", "arriere", [0.0, 0.0, -1.0]),
    ("left", "gauche", [1.0, 0.0, 0.0]),
    ("right", "droite", [-1.0, 0.0, 0.0]),
    ("roof", "toit", [0.0, -1.0, 0.0]),
    // Mur de biais à 30°, comme l'essai d'angle de la NHTSA.
    ("front_left", "avant_gauche", [0.5, 0.0, 0.866]),
    ("front_right", "avant_droite", [-0.5, 0.0, 0.866]),
    ("rear_left", "arriere_gauche", [0.5, 0.0, -0.866]),
    ("rear_right", "arriere_droite", [-0.5, 0.0, -0.866]),
];

/// Résultat d'un choc d'essai.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CrashReport {
    /// Vitesse contre un obstacle fixe (km/h).
    pub speed_kmh: f64,
    /// Énergie absorbée par la tôle (kJ).
    pub energy_kj: f64,
    /// Face touchée.
    pub face: &'static str,
    /// Enfoncement ajouté par ce choc (cm) ; 0 : une éraflure.
    pub depth_cm: f64,
    /// Ce que la voiture a mesuré : décélération, durée, rebond, énergies, courbes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub black_box: Option<Shock>,
    /// Comparaison à de vrais essais, si un essai normalisé était demandé.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trial: Option<TrialReport>,
    /// Ce qui a cassé.
    #[serde(flatten)]
    pub news: News,
}

fn within(name: &str, v: f32, low: f32, high: f32) -> Result<f32, String> {
    if (low..=high).contains(&v) {
        return Ok(v);
    }
    Err(format!("« {name} » vaut {v}, de {low} à {high} attendu"))
}

/// Point frappé et sens de la poussée, dans le repère du véhicule.
fn aim(wish: &CrashWish, low: Vec3, high: Vec3) -> Result<(Vec3, Vec3), String> {
    let (center, half) = ((low + high) * 0.5, (high - low) * 0.5);
    if wish.point.is_none() && wish.direction.is_none() {
        let asked = wish.side.as_deref().unwrap_or("front");
        let name = se_core::blades::plain_name(asked.trim());
        let side = SIDES
            .iter()
            .find(|(en, fr, _)| *en == name || *fr == name)
            .ok_or_else(|| {
                let names: Vec<&str> = SIDES.iter().map(|s| s.0).collect();
                format!("côté « {asked} » inconnu ; côtés : {}", names.join(", "))
            })?;
        let push = Vec3::from(side.2).normalize();
        // Milieu de la face, ou le coin que le mur de biais touche d'abord.
        let toward = Vec3::from(side.2.map(|v| if v == 0.0 { 0.0 } else { v.signum() }));
        return Ok((center - toward * half, push));
    }
    if wish.side.is_some() {
        return Err("donner `side`, ou `point` et `direction`, pas les deux".into());
    }
    let push = match wish.direction {
        Some(d) => Some(Vec3::from(d).try_normalize().ok_or_else(|| {
            format!("« direction » vaut {d:?} : un vecteur non nul est attendu, ex. [0, 0, 1]")
        })?),
        None => None,
    };
    let Some(point) = wish.point.map(Vec3::from) else {
        // La direction seule vise le milieu de la caisse.
        let push = push.unwrap_or(Vec3::Z);
        let reach = (half / push.abs().max(Vec3::splat(1e-4))).min_element();
        return Ok((center - push * reach, push));
    };
    let margin = Vec3::splat(0.3);
    if !(point.cmpge(low - margin) & point.cmple(high + margin)).all() {
        return Err(format!(
            "« point » {point} est hors de la caisse, qui va de {low:.2} à {high:.2} (repère \
             du véhicule : x à droite, y en haut, −z devant)"
        ));
    }
    let push = push.unwrap_or_else(|| {
        // Vers l'intérieur, depuis la face la plus proche.
        let from = (point - center) / half.max(Vec3::splat(0.01));
        let a = from.abs();
        if a.y > a.x.max(a.z) {
            Vec3::Y * -from.y.signum()
        } else if a.x > a.z {
            Vec3::X * -from.x.signum()
        } else {
            Vec3::Z * -from.z.signum()
        }
    });
    Ok((point.clamp(low, high), push))
}

/// Lance le véhicule à `speed` m/s contre un obstacle fixe large de `width` m, sans le déplacer.
/// `at`, `push`, `way` : point touché, poussée de la tôle et sens du mouvement, dans son repère.
/// Renvoie ce que la tôle encaisse, et l'état avec les dégâts de conduite. C'est le calcul des vrais
/// chocs ([`hit_wall`]).
fn hit(
    params: &VehicleParams,
    state: &VehicleState,
    body: (Vec3, Vec3),
    (at, push, way): (Vec3, Vec3, Vec3),
    width: f32,
    speed: f32,
) -> (WallHit, VehicleState) {
    let level = VehicleState {
        pitch: 0.0,
        roll: 0.0,
        yaw_rate: 0.0,
        ..*state
    };
    let turn = level.rotation();
    let out = turn * push;
    let flat = Vec2::new(out.x, out.z).try_normalize();
    let (Some(normal), true) = (flat.filter(|_| push.y.abs() <= 0.7), params.breaks()) else {
        // Chute sur le toit, ou véhicule sans dégâts de conduite.
        let hit = WallHit {
            closing: speed,
            energy: absorbed(speed, 1.0 / params.mass().max(1.0)),
            jolt: speed,
            told: None,
        };
        return (hit, *state);
    };
    let mut trial = VehicleState {
        velocity: turn * way * speed,
        ..level
    };
    let point = trial.position + turn * at;
    let wall = Obstacle {
        point: Vec2::new(point.x, point.z),
        normal,
        reach: (-0.5 * width, 0.5 * width),
    };
    let hit = hit_wall(params, &mut trial, body, wall);
    let mut hurt = *state;
    hurt.car.damage = trial.car.damage;
    hurt.car.burst = trial.car.burst;
    hurt.machine = MachineState {
        spin: state.machine.spin,
        ..trial.machine
    };
    (hit, hurt)
}

/// Essai normalisé demandé par `wish`.
fn trial_of(
    world: &World,
    entity: Entity,
    id: EntityId,
    wish: &CrashWish,
) -> Result<Option<Trial>, String> {
    let Some(name) = &wish.trial else {
        return Ok(None);
    };
    let trial = Trial::named(name)?;
    let alone = CrashWish {
        trial: wish.trial.clone(),
        ..CrashWish::default()
    };
    if *wish != alone {
        return Err("`trial` fixe déjà le côté, la vitesse et la largeur : le donner seul".into());
    }
    if world
        .get::<VehicleDamage>(entity)
        .is_some_and(|d| !d.is_none())
    {
        return Err(format!(
            "un essai se fait sur une voiture neuve : réparer d'abord le véhicule {id}"
        ));
    }
    Ok(Some(trial))
}

/// Frappe le véhicule `id` pour essai, sans le conduire ni le déplacer. Passer ensuite
/// `report.news` à [`tell`] prévient les scripts.
///
/// # Errors
/// Véhicule inconnu ou qui ne se casse pas, côté inconnu, valeur hors de sa plage.
pub fn crash_command(
    world: &mut World,
    id: EntityId,
    wish: &CrashWish,
) -> Result<(Command, CrashReport), String> {
    let (entity, vehicle, state, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    if let Some(why) = unbreakable(&vehicle, &shell_of(world, entity)) {
        return Err(format!("le véhicule {id} ne se casse pas : {why}"));
    }
    let subject =
        Subject::of(world, entity).ok_or_else(|| format!("le véhicule {id} ne se casse pas"))?;
    let trial = trial_of(world, entity, id, wish)?;
    let aimed = match trial {
        Some(t) => t.aim(subject.low, subject.high),
        None => {
            let (at, push) = aim(wish, subject.low, subject.high)?;
            (at, push, -push)
        }
    };
    let wide = trial.map_or(wish.width.unwrap_or(WALL), Trial::width);
    let width = within("width", wide, 0.05, 20.0)?;
    let body = (subject.low, subject.high);
    let try_at = |speed: f32| hit(&vehicle.params, &state, body, aimed, width, speed);
    let speed = match (wish.speed_kmh, wish.energy_kj) {
        (Some(_), Some(_)) => {
            return Err("donner `speed_kmh` ou `energy_kj`, pas les deux".into());
        }
        (None, Some(kj)) => {
            let most = MOST_KMH / 3.6;
            within("energy_kj", kj, 0.1, try_at(most).0.energy / 1000.0)?;
            // L'énergie croît avec la vitesse : 30 moitiés suffisent.
            let (mut low, mut high) = (0.0, most);
            for _ in 0..30 {
                let middle = 0.5 * (low + high);
                if try_at(middle).0.energy < kj * 1000.0 {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            high
        }
        (kmh, None) => {
            let usual = trial.map_or(50.0, Trial::speed_kmh);
            within("speed_kmh", kmh.unwrap_or(usual), 1.0, MOST_KMH)? / 3.6
        }
    };
    let (hit, mut hurt) = try_at(speed);
    let (energy, jolt) = (hit.energy, hit.jolt);
    let crash = Crash {
        at: aimed.0,
        push: aimed.1,
        energy,
        jolt,
        reach: (-0.5 * width, 0.5 * width),
        closing: hit.closing,
        told: hit.told,
        ..Crash::default()
    };
    let before = world
        .get::<VehicleDamage>(entity)
        .cloned()
        .unwrap_or_default();
    let mut damage = before.clone();
    let depth = dent_of(&subject.frame(), &before.dents, &crash).map_or(0.0, |d| d.depth);
    let out = strike(&subject.frame(), &mut damage, &crash);
    feel(&mut hurt, &damage, &out.fallen);
    let mut commands = vec![set(id, "VehicleState", &hurt)?];
    let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
    let dt = world
        .get_resource::<se_core::FixedStep>()
        .map_or(0.05, |s| s.0);
    let shock = Shock::of(&crash, tick, dt);
    if let Some(shock) = &shock {
        let mut kept = world.get::<BlackBox>(entity).cloned().unwrap_or_default();
        kept.note(shock.clone());
        commands.push(set(id, "BlackBox", &kept)?);
    }
    if out.changed {
        commands.push(set(id, "VehicleDamage", &damage)?);
    }
    for role in &out.fallen {
        let Some((piece, pose, collider, body)) = fallen_piece(world, &subject, &damage, *role)
        else {
            continue;
        };
        let mut components = SerializedComponents::new();
        components.insert("VehicleDebris".into(), to_value(&piece)?);
        components.insert("Transform3d".into(), to_value(&pose)?);
        components.insert("Collider3d".into(), to_value(&collider)?);
        components.insert("RigidBody3d".into(), to_value(&body)?);
        commands.push(Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        });
    }
    let trial = trial.zip(shock.as_ref()).map(|(t, shock)| {
        let ground = -vehicle.params.standing_height();
        t.compare(&subject.frame(), ground, shock, &damage)
    });
    let report = CrashReport {
        speed_kmh: short(speed * 3.6),
        energy_kj: short(energy / 1000.0),
        face: face_name(aimed.1),
        depth_cm: f64::from((depth * 100.0).round()),
        trial,
        black_box: shock,
        news: News::between(&before, &damage, &hurt, jolt),
    };
    let label = format!("choc de {:.0} km/h sur le véhicule {id}", speed * 3.6);
    Ok((Command::Batch { label, commands }, report))
}

/// Fait passer l'essai `trial` à un véhicule neuf de ces réglages, hors de toute partie : banc,
/// tableau de fidélité.
///
/// # Errors
/// Voir [`crash_command`].
pub fn try_out(params: &VehicleParams, trial: Trial) -> Result<CrashReport, String> {
    let mut world = World::new();
    let id = EntityId(1);
    let vehicle = Vehicle {
        params: params.clone(),
        ..Vehicle::new(params.kind())
    };
    let state = VehicleState {
        position: Vec3::Y * params.standing_height(),
        ..VehicleState::default()
    };
    world.spawn((id, vehicle, state.transform(&Transform3d::IDENTITY), state));
    let wish = CrashWish {
        trial: Some(trial.name().to_owned()),
        ..CrashWish::default()
    };
    Ok(crash_command(&mut world, id, &wish)?.1)
}

/// Chocs notés par la boîte noire du véhicule `id`, du plus ancien au plus récent ; vide :
/// aucun depuis sa dernière réparation.
///
/// # Errors
/// Véhicule inconnu.
pub fn black_box(world: &mut World, id: EntityId) -> Result<Vec<Shock>, String> {
    let (entity, ..) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    Ok(world
        .get::<BlackBox>(entity)
        .map(|b| b.shocks.clone())
        .unwrap_or_default())
}

/// Pièces de carrosserie désignées par un nom français ou anglais (`hood`, « portière avant
/// gauche », « vitres »…) ; vide si le nom est inconnu.
#[must_use]
pub fn roles_named(name: &str) -> Vec<Role> {
    match named(name.trim()) {
        Some(Named::One(role)) => vec![role],
        Some(Named::Several(group)) => group.roles().to_vec(),
        Some(Named::Hub(_)) | None => Vec::new(),
    }
}

/// Commandes qui redressent la tôle du véhicule `id` : les pièces `which`, ou tout avec
/// `None`, et leurs morceaux tombés sur la route. `state` retrouve ses roues ; l'appelant
/// l'écrit.
///
/// # Errors
/// Composant impossible à écrire.
pub fn mend_commands(
    world: &mut World,
    id: EntityId,
    entity: Entity,
    state: &mut VehicleState,
    which: Option<&[Role]>,
) -> Result<Vec<Command>, String> {
    let known = world.get::<VehicleDamage>(entity).cloned();
    let mut damage = known.clone().unwrap_or_default();
    match which {
        None => mend(&mut damage, state, None),
        Some(roles) => {
            for role in roles {
                mend(&mut damage, state, Some(*role));
            }
        }
    }
    damage.lost = [state.car.damage[0], state.car.damage[1]];
    let mut commands = Vec::new();
    if known.is_some() {
        commands.push(if damage.is_none() {
            Command::RemoveComponent {
                id,
                name: "VehicleDamage".into(),
            }
        } else {
            set(id, "VehicleDamage", &damage)?
        });
    }
    if which.is_none() && world.get::<BlackBox>(entity).is_some() {
        commands.push(Command::RemoveComponent {
            id,
            name: "BlackBox".into(),
        });
    }
    for piece in on_ground(world, id) {
        if which.is_none_or(|roles| roles.contains(&piece.part)) {
            commands.push(Command::DeleteEntity { id: piece.id });
        }
    }
    Ok(commands)
}

/// Répare la pièce `part` (pièce de l'atelier ou de carrosserie), ou tout le véhicule, plein
/// compris. Renvoie aussi les pièces réparées.
///
/// # Errors
/// Véhicule ou pièce inconnus : le message liste les pièces.
pub fn repair_command(
    world: &mut World,
    id: EntityId,
    part: Option<&str>,
) -> Result<(Command, Vec<String>), String> {
    let (entity, vehicle, mut state, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let built = vehicle.params.built();
    let mut done = Vec::new();
    let mut roles = None;
    if let Some(name) = part {
        let mut asked = roles_named(name);
        match built.map(|b| b.repair(&mut state, Some(name))) {
            Some(Ok(own)) => {
                done = own;
                // « roue avant » est une pièce du plan, pas les quatre roues.
                if asked.len() > 1 {
                    asked.clear();
                }
                // Pneu neuf d'une roue arrachée : elle retrouve aussi sa place.
                let car = &state.car;
                let refit = (0..4).filter(|w| car.is_lost(*w) && !car.is_burst(*w));
                asked.extend(refit.map(|w| Role::WHEELS[w]));
            }
            own if asked.is_empty() => {
                let own = own.and_then(Result::err).map(|e| format!("{e} ; "));
                let names = Role::ALL.map(Role::name).join(", ");
                return Err(format!(
                    "{}pièce « {name} » inconnue ; pièces de carrosserie : {names}",
                    own.unwrap_or_default()
                ));
            }
            _ => {}
        }
        if done.is_empty() {
            for role in &asked {
                match role {
                    Role::Body => state.car.damage = [0.0; 4],
                    Role::Engine => state.car.damage[0] = 0.0,
                    _ => {}
                }
                if let Some(wheel) = role.wheel().filter(|w| state.car.is_burst(*w)) {
                    // Pneu crevé : la roue est changée en entier.
                    state.car.lose_wheel(wheel);
                }
            }
        }
        done.extend(asked.iter().map(|r| r.name().to_owned()));
        roles = Some(asked);
    } else {
        if let Some(b) = built {
            done = b.repair(&mut state, None)?;
        } else {
            state.car = crate::CarState {
                wet: state.car.wet,
                snow: state.car.snow,
                ..crate::CarState::default()
            };
        }
        if let Some(d) = world.get::<VehicleDamage>(entity) {
            let hurt = Parts(d.broken.0 | d.loose.0 | d.gone.0);
            done.extend(hurt.iter().map(|r| r.name().to_owned()));
            if !d.dents.is_empty() {
                done.push(Role::Body.name().to_owned());
            }
            if d.engine != EngineTrouble::None {
                done.push(Role::Engine.name().to_owned());
            }
        }
    }
    let mut commands = mend_commands(world, id, entity, &mut state, roles.as_deref())?;
    commands.push(set(id, "VehicleState", &state)?);
    let label = match part {
        Some(name) => format!("pièce « {name} » du véhicule {id} réparée"),
        None => format!("véhicule {id} réparé"),
    };
    Ok((Command::Batch { label, commands }, done))
}
