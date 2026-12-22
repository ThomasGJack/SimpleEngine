//! Créer, régler et réparer un véhicule de la scène : les mêmes commandes annulables pour
//! l'éditeur, les scripts Luau et les outils MCP.
//!
//! Le modèle 3D n'a pas besoin de fichier : son chemin `@atelier/…` désigne la forme des
//! pièces, que le serveur et chaque client dessinent eux-mêmes depuis le plan reçu.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use bevy_ecs::prelude::*;
use glam::{Quat, Vec2, Vec3};
use se_command::{Command, EntityId, IdAllocator};
use se_ecs::{Model3d, Name, SerializedComponents, Transform3d};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{Design, PartKind};
use crate::components::{Seats, Vehicle};
use crate::land::drive::set_on_rail;
use crate::land::rail::{Rail, RailTrack, Rails};
use crate::land::train::{CarOnRail, MAX_CARS, RailState, Train};
use crate::land::{lay, refresh_rails};
use crate::machine::Built;
use crate::params::{VehicleKind, VehicleParams};
use crate::seats::vehicle_of;
use crate::state::{MAX_PARTS, VehicleState};

/// Début du chemin d'un modèle dessiné depuis les pièces.
pub const MODEL_PREFIX: &str = "@atelier/";

/// Formes gardées en mémoire ; au-delà, la plus petite clé laisse sa place.
const MAX_SHAPES: usize = 4096;

/// Formes connues de ce programme, par chemin de modèle.
static SHAPES: Mutex<BTreeMap<String, Design>> = Mutex::new(BTreeMap::new());

/// Chemin du modèle dessiné depuis `design` : deux véhicules de même forme le partagent, et
/// un réglage qui ne change pas la forme ne le change pas.
#[must_use]
pub fn model_path(design: &Design) -> String {
    // FNV-1a sur les bits exacts : même chemin au serveur et chez chaque client.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut eat = |bytes: &[u8]| {
        for b in bytes {
            hash = (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    eat(design.family.name().as_bytes());
    eat(design.color.as_bytes());
    for part in super::land::drawn(design) {
        eat(part.kind.name().as_bytes());
        eat(&[u8::from(part.mirror)]);
        for v in part.position.iter().chain(&part.rotation).chain(&part.size) {
            eat(&v.to_bits().to_le_bytes());
        }
    }
    let path = format!("{MODEL_PREFIX}{hash:016x}");
    let mut shapes = SHAPES.lock().unwrap_or_else(PoisonError::into_inner);
    if !shapes.contains_key(&path) {
        if shapes.len() >= MAX_SHAPES {
            shapes.pop_first();
        }
        shapes.insert(path.clone(), design.clone());
    }
    path
}

/// Modèle `.glb` de `path` (`@atelier/…`), s'il a été vu dans ce programme.
#[must_use]
pub fn model_glb(path: &str) -> Option<Vec<u8>> {
    if let Some(piece) = path.strip_prefix(crate::land::view::RAIL_PREFIX) {
        return crate::land::view::rail_glb(path, piece);
    }
    if path == crate::land::units::HEAP_MODEL {
        return Some(super::shape::heap_glb(path));
    }
    let shapes = SHAPES.lock().unwrap_or_else(PoisonError::into_inner);
    shapes.get(path).map(|design| super::glb(path, design))
}

/// Ce qu'on veut construire : une phrase, un exemple, ou une famille et des pièces.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wish {
    /// « une berline de 1 500 kg à traction ».
    pub text: Option<String>,
    /// Nom d'un exemple de l'atelier.
    pub example: Option<String>,
    /// Famille, quand on part de rien.
    pub family: Option<String>,
    /// Pièces changées, ajoutées, ou retirées (`null`).
    pub parts: Option<Value>,
    /// Aide à la conduite (0 à 1).
    pub assist: Option<f32>,
    /// Vitesse d'usure (1 réelle, 0 jamais).
    pub wear: Option<f32>,
    /// Remorques ou wagons : noms (« caravane ») ou objets (`example`, `count`, `parts`).
    pub trailers: Option<Value>,
    /// Aéronef : instruments de bord à l'écran.
    pub instruments: Option<bool>,
    /// Couleur de la carrosserie : « rouge » ou `#rrggbb`.
    pub color: Option<String>,
}

impl Wish {
    /// Places dites par la phrase ou celles de l'exemple ; 0 : celles de la famille.
    #[must_use]
    pub fn seats(&self) -> u8 {
        match (&self.text, &self.example) {
            (Some(text), _) => super::describe(text).ok().and_then(|d| d.seats),
            (None, Some(name)) => super::describe::usual_seats(name),
            _ => None,
        }
        .unwrap_or(0)
    }

    /// Plan demandé, et ce qui a été compris.
    ///
    /// # Errors
    /// Rien de demandé, exemple, famille ou pièce inconnus : le message liste les choix.
    pub fn design(&self) -> Result<(Design, Vec<String>), String> {
        let (design, understood) = if let Some(text) = &self.text {
            let d = super::describe(text)?;
            (d.design, d.understood)
        } else if let Some(name) = &self.example {
            (super::example(name)?, vec![format!("exemple : {name}")])
        } else if let Some(family) = &self.family {
            let family = VehicleKind::parse(family)?;
            (Design::new(family, Vec::new()), Vec::new())
        } else {
            return Err(
                "dire quoi construire : `text` (une phrase), `example`, ou `family` et `parts`"
                    .into(),
            );
        };
        let mut patch = Map::new();
        if let Some(parts) = &self.parts {
            patch.insert("parts".into(), parts.clone());
        }
        if let Some(trailers) = &self.trailers {
            patch.insert("trailers".into(), trailers.clone());
        }
        for (key, v) in [("assist", self.assist), ("wear", self.wear)] {
            if let Some(v) = v {
                patch.insert(key.into(), v.into());
            }
        }
        if let Some(on) = self.instruments {
            patch.insert("instruments".into(), on.into());
        }
        if let Some(color) = &self.color {
            patch.insert("color".into(), color.as_str().into());
        }
        Ok((design.merged(&patch)?, understood))
    }
}

/// Où poser le véhicule.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    /// Nom de l'entité.
    pub name: String,
    /// Position au sol (x, z).
    pub at: Vec2,
    /// Altitude voulue, pour ce qui vole.
    pub altitude: Option<f32>,
    /// Cap (rad).
    pub yaw: f32,
}

fn to_value<T: Serialize>(v: &T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

/// Composants d'un véhicule posé, son état de départ, et la voie à créer d'abord pour un
/// train posé loin de toute voie.
///
/// # Errors
/// Composant non sérialisable.
pub fn components_at(
    world: &mut World,
    vehicle: &Vehicle,
    model: &str,
    place: &Place,
) -> Result<(SerializedComponents, VehicleState, Option<Command>), String> {
    let (on_rail, rails) = match vehicle.params.built().and_then(|b| b.land.train.as_ref()) {
        Some(train) => put_on_rails(world, train, place)?,
        None => (None, None),
    };
    let ground = crate::WorldGround::new(world, None);
    let mut state = crate::initial_state(
        &vehicle.params,
        &ground,
        place.at,
        place.altitude,
        place.yaw,
    );
    if let Some((rail, at, turn)) = on_rail {
        state.land.rail = rail;
        state.position = at;
        (state.yaw, state.pitch, state.roll) = turn.to_euler(glam::EulerRot::YXZ);
    }
    let mut c = SerializedComponents::new();
    c.insert("Name".into(), to_value(&Name(place.name.clone()))?);
    c.insert(
        "Transform3d".into(),
        to_value(&state.transform(&Transform3d::IDENTITY))?,
    );
    c.insert("Model3d".into(), to_value(&Model3d::new(model))?);
    c.insert("Vehicle".into(), to_value(vehicle)?);
    c.insert("VehicleState".into(), to_value(&state)?);
    c.insert(
        "Seats".into(),
        to_value(&Seats::empty(vehicle.seat_count()))?,
    );
    Ok((c, state, rails))
}

type OnRail = Option<(RailState, Vec3, Quat)>;

/// Pose un train sur la voie la plus proche ; sans voie à portée, en trace une en ovale.
fn put_on_rails(
    world: &mut World,
    train: &Train,
    place: &Place,
) -> Result<(OnRail, Option<Command>), String> {
    refresh_rails(world);
    let near = Vec3::new(place.at.x, 0.0, place.at.y);
    let mut rails = world.get_resource::<Rails>().cloned().unwrap_or_default();
    let mut create = None;
    if lay::snap(&rails, near, place.yaw).is_none() {
        let points = lay::oval(place.at, place.yaw, train.length());
        let track = lay::on_ground(world, &points, true, lay::STANDARD_GAUGE)?;
        rails = Rails(vec![Arc::new(Rail::new(&track))]);
        create = Some(rails_create(world, "Voie ferrée", &track)?.0);
    }
    let Some((at, yaw)) = lay::snap(&rails, near, place.yaw) else {
        return Ok((None, create));
    };
    let at = at + Vec3::Y * lay::rise(train);
    let turn = Quat::from_rotation_y(yaw);
    Ok((set_on_rail(train, &rails.0, at, turn), create))
}

fn rails_create(
    world: &mut World,
    name: &str,
    track: &RailTrack,
) -> Result<(Command, EntityId), String> {
    let mut c = SerializedComponents::new();
    c.insert("Name".into(), to_value(&Name(name.to_owned()))?);
    let start = Transform3d {
        translation: track.points[0],
        ..Transform3d::IDENTITY
    };
    c.insert("Transform3d".into(), to_value(&start)?);
    c.insert("RailTrack".into(), to_value(track)?);
    let id = world
        .get_resource_or_insert_with(IdAllocator::default)
        .allocate();
    let command = Command::CreateEntity {
        id: Some(id),
        components: c,
        scene_order: None,
    };
    Ok((command, id))
}

/// Voie voulue : points (x, z) posés sur le terrain, ou (x, y, z) où `y` est le dessus du
/// rail.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RailWish {
    /// Points de passage.
    pub points: Vec<Vec<f32>>,
    /// La voie boucle.
    pub closed: bool,
    /// Écartement (m) ; 0 = 1,435.
    pub gauge: f32,
    /// Nom de l'entité.
    pub name: String,
    /// Voie dont celle-ci est l'évitement : pas de `points`, le tracé se fait seul.
    pub siding_of: Option<EntityId>,
    /// Où commence l'évitement (x, z) ; au milieu de la voie par défaut.
    pub position: Option<[f32; 2]>,
    /// Longueur de l'évitement (m) ; 0 = 400.
    pub length: f32,
    /// Évitement à droite de la voie plutôt qu'à gauche.
    pub right: bool,
}

/// Aiguillage de la scène.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SwitchReport {
    /// Voie qui s'en détache : l'identifiant à donner pour le manœuvrer.
    pub branch: EntityId,
    /// Voie d'où elle part.
    pub main: EntityId,
    /// Place de l'aiguille (m).
    pub position: [f32; 3],
    /// Côté de la voie déviée pour un train qui arrive par la pointe.
    pub side: &'static str,
    /// Posé vers la voie déviée.
    pub open: bool,
}

/// Aiguillages de la scène, d'une voie à l'autre.
pub fn switches(world: &mut World) -> Vec<SwitchReport> {
    refresh_rails(world);
    let ids: Vec<(u32, EntityId)> = world
        .query::<(&RailTrack, &EntityId)>()
        .iter(world)
        .map(|(t, id)| (Rail::new(t).id, *id))
        .collect();
    let id_of = |rail: u32| ids.iter().find(|(r, _)| *r == rail).map(|(_, id)| *id);
    let rails = world.get_resource::<Rails>().cloned().unwrap_or_default();
    rails
        .0
        .iter()
        .flat_map(|rail| rail.joins.iter().map(move |j| (rail, j)))
        .filter(|(_, j)| j.side != 0.0)
        .filter_map(|(rail, j)| {
            Some(SwitchReport {
                branch: id_of(j.to)?,
                main: id_of(rail.id)?,
                position: rail.at(j.at).to_array(),
                side: if j.side > 0.0 { "gauche" } else { "droite" },
                open: j.switched,
            })
        })
        .collect()
}

/// Voie la plus proche de `at` (x, z), parmi celles qu'un aiguillage dessert si `branch`.
pub fn nearest_track(world: &mut World, at: Vec2, branch: bool) -> Option<EntityId> {
    let served: Vec<EntityId> = if branch {
        switches(world).iter().map(|s| s.branch).collect()
    } else {
        Vec::new()
    };
    let at = Vec3::new(at.x, 0.0, at.y);
    world
        .query::<(&RailTrack, &EntityId)>()
        .iter(world)
        .filter(|(_, id)| !branch || served.contains(id))
        .map(|(t, id)| {
            let rail = Rail::new(t);
            let on = rail.at(rail.nearest_flat(at).0).with_y(0.0);
            (on.distance(at), *id)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id)
}

/// Crée une voie, ou retrace la voie `id`. Renvoie aussi son identifiant et la voie.
///
/// # Errors
/// Points mal formés ou trop peu nombreux, entité inconnue.
pub fn rails_command(
    world: &mut World,
    id: Option<EntityId>,
    wish: &RailWish,
) -> Result<(Command, EntityId, Rail), String> {
    let mut gauge = if wish.gauge > 0.0 {
        wish.gauge
    } else {
        lay::STANDARD_GAUGE
    };
    let mut wish = wish.clone();
    if let Some(main) = wish.siding_of {
        if !wish.points.is_empty() || wish.closed {
            return Err(
                "« siding_of » trace seul l'évitement : retirer « points » et « closed »".into(),
            );
        }
        let entity = se_command::entity_by_id(world, main).map_err(|e| e.to_string())?;
        let track = world
            .get::<RailTrack>(entity)
            .ok_or_else(|| format!("l'entité {main} n'est pas une voie ferrée"))?;
        gauge = track.gauge;
        let length = if wish.length > 0.0 {
            wish.length
        } else {
            400.0
        };
        let line = lay::siding(
            &Rail::new(track),
            wish.position.map(Vec2::from),
            length,
            wish.right,
        )?;
        wish.points = line.iter().map(|p| vec![p.x, p.y]).collect();
        if wish.name.is_empty() {
            wish.name = "Voie d'évitement".into();
        }
    }
    let flat: Vec<Vec2> = wish
        .points
        .iter()
        .filter_map(|p| match p[..] {
            [x, z] => Some(Vec2::new(x, z)),
            _ => None,
        })
        .collect();
    refresh_rails(world);
    let mut track = if flat.len() == wish.points.len() {
        lay::on_ground(world, &flat, wish.closed, gauge)?
    } else {
        let points = wish
            .points
            .iter()
            .map(|p| match p[..] {
                [x, y, z] => Ok(Vec3::new(x, y, z)),
                _ => Err(format!(
                    "point {p:?} : tous les points sont [x, z] (posés sur le terrain), ou tous [x, y, z]"
                )),
            })
            .collect::<Result<Vec<_>, String>>()?;
        RailTrack::new(points, wish.closed, gauge)?
    };
    let rail = Rail::new(&track);
    if let Some(id) = id {
        let known = se_command::entity_by_id(world, id).map_err(|e| e.to_string())?;
        track.switched = world
            .get::<RailTrack>(known)
            .ok_or_else(|| format!("l'entité {id} n'est pas une voie ferrée"))?
            .switched;
        let command = Command::SetComponent {
            id,
            name: "RailTrack".into(),
            value: to_value(&track)?,
        };
        return Ok((command, id, rail));
    }
    let name = if wish.name.is_empty() {
        "Voie ferrée"
    } else {
        &wish.name
    };
    let (command, id) = rails_create(world, name, &track)?;
    Ok((command, id, rail))
}

/// Pose les aiguilles qui mènent à la voie `id` : vers elle (`open`), ou tout droit. Sans
/// valeur, elles basculent. Renvoie aussi leur nouvelle position.
///
/// # Errors
/// L'entité n'est pas une voie, ou aucun aiguillage n'y mène.
pub fn switch_command(
    world: &mut World,
    id: EntityId,
    open: Option<bool>,
) -> Result<(Command, bool), String> {
    let entity = se_command::entity_by_id(world, id).map_err(|e| e.to_string())?;
    let Some(track) = world.get::<RailTrack>(entity).cloned() else {
        return Err(format!("l'entité {id} n'est pas une voie ferrée"));
    };
    let forks = switches(world).iter().any(|s| s.branch == id);
    if !forks {
        return Err(format!(
            "aucun aiguillage ne mène à la voie {id} : une voie s'en détache quand son premier ou son dernier point est posé à moins de 6 m d'une autre voie"
        ));
    }
    let open = open.unwrap_or(track.switched == [false; 2]);
    let value = RailTrack {
        switched: [open; 2],
        ..track
    };
    let command = Command::SetComponent {
        id,
        name: "RailTrack".into(),
        value: to_value(&value)?,
    };
    Ok((command, open))
}

/// Attelle `trailers` au véhicule `id`, à la place de ceux qu'il a ; une liste vide dételle.
///
/// # Errors
/// Véhicule ou remorque inconnus, remorque impossible.
pub fn trailers_command(
    world: &mut World,
    id: EntityId,
    trailers: &Value,
) -> Result<(Command, Arc<Built>), String> {
    let (old, mut state) = built_of(world, id)?;
    let patch = Map::from_iter([("trailers".to_owned(), trailers.clone())]);
    let built = Arc::new(old.design.merged(&patch)?.assemble()?);
    let label = format!("remorques du véhicule {id}");
    let mut command = refit_command(world, id, built.clone(), label)?;
    // Attelées droit derrière ; un train garde sa place et sa vitesse.
    state.land.tows = Default::default();
    state.land.rail.cars = [CarOnRail::default(); MAX_CARS];
    if let Command::Batch { commands, .. } = &mut command {
        for c in commands {
            if let Command::SetComponent { name, value, .. } = c
                && name == "VehicleState"
            {
                let mut fresh: VehicleState =
                    serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                fresh.land = state.land;
                *value = to_value(&fresh)?;
            }
        }
    }
    Ok((command, built))
}

/// Place la tourelle et les segments du bras (degrés, par nom de pièce, 0 = comme sur le
/// plan) et charge le bout du bras de `payload` kg. Ce qui n'est pas dit ne change pas.
///
/// # Errors
/// Véhicule sans bras, pièce inconnue, angle hors des butées, charge négative.
pub fn arm_command(
    world: &mut World,
    id: EntityId,
    angles: &Map<String, Value>,
    payload: Option<f32>,
) -> Result<(Command, ArmReport), String> {
    let (built, mut state) = built_of(world, id)?;
    let Some(arm) = &built.land.arm else {
        return Err(format!(
            "le véhicule {id} n'a ni tourelle ni bras : ajouter des pièces « turret » ou « arm », ou partir de l'exemple « pelleteuse »"
        ));
    };
    let named = |kind: PartKind| -> Vec<&str> {
        let parts = built.design.parts.iter();
        parts
            .filter(|p| p.kind == kind)
            .map(|p| p.name.as_str())
            .collect()
    };
    let (turrets, links) = (named(PartKind::Turret), named(PartKind::Arm));
    for (name, value) in angles {
        let degrees = value
            .as_f64()
            .ok_or_else(|| format!("angle de « {name} » : nombre de degrés attendu"))?
            as f32;
        let angle = degrees.to_radians();
        if turrets.contains(&name.as_str()) {
            state.land.arm.slew = crate::physics::wrap_angle(angle);
        } else if let Some(i) = links.iter().position(|l| l == name) {
            let [low, high] = arm.links[i].range;
            if !(low - 1e-3..=high + 1e-3).contains(&angle) {
                return Err(format!(
                    "« {name} » : {degrees}°, {:.0} à {:.0} permis par ses vérins",
                    low.to_degrees(),
                    high.to_degrees()
                ));
            }
            state.land.arm.links[i] = angle;
        } else {
            return Err(format!(
                "« {name} » n'est pas une pièce du bras ; pièces : {}",
                turrets
                    .iter()
                    .chain(&links)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    if let Some(kg) = payload {
        if !(0.0..=1e6).contains(&kg) {
            return Err(format!("`payload` vaut {kg}, 0 à 1 000 000 kg attendu"));
        }
        state.land.arm.payload = kg;
    }
    let report = ArmReport {
        tip: arm.tip(&state.land.arm).unwrap_or_default().to_array(),
        payload: state.land.arm.payload,
        lift_limit: arm.lift_limit(&state.land.arm),
    };
    let command = Command::SetComponent {
        id,
        name: "VehicleState".into(),
        value: to_value(&state)?,
    };
    Ok((command, report))
}

/// Ce que peut un bras dans sa pose actuelle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ArmReport {
    /// Bout du bras (m, repère du véhicule).
    pub tip: [f32; 3],
    /// Charge portée (kg).
    pub payload: f32,
    /// Charge que les vérins lèvent encore dans cette pose (kg).
    pub lift_limit: f32,
}

/// Pose le véhicule `design` dans la scène, sans fichier : la commande et l'identifiant de
/// l'entité.
///
/// # Errors
/// Plan impossible à assembler : le message dit quelle pièce manque.
pub fn create_command(
    world: &mut World,
    design: Design,
    place: &Place,
) -> Result<(Command, EntityId), String> {
    let model = model_path(&design);
    let vehicle = Vehicle {
        type_name: String::new(),
        cabin: Default::default(),
        params: VehicleParams::Built(Arc::new(design.assemble()?)),
        seats: 0,
    };
    let (components, _, rails) = components_at(world, &vehicle, &model, place)?;
    let id = world
        .get_resource_or_insert_with(IdAllocator::default)
        .allocate();
    let command = Command::CreateEntity {
        id: Some(id),
        components,
        scene_order: None,
    };
    let command = match rails {
        None => command,
        Some(rails) => Command::Batch {
            label: "train et sa voie".into(),
            commands: vec![rails, command],
        },
    };
    Ok((command, id))
}

/// Véhicule `id` fait de pièces.
///
/// # Errors
/// Véhicule inconnu, ou ancien véhicule à traduire d'abord.
pub fn built_of(world: &mut World, id: EntityId) -> Result<(Arc<Built>, VehicleState), String> {
    let (_, vehicle, state, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    match vehicle.params {
        VehicleParams::Built(b) => Ok((b, state)),
        _ => Err(format!(
            "le véhicule {id} n'est pas fait de pièces : le traduire d'abord (vehicle_convert, vehicle.convert ou « Traduire en pièces »)"
        )),
    }
}

/// Donne au véhicule `id` le plan `built` : l'état d'une pièce suit son nom, une pièce
/// nouvelle est neuve, et le modèle est redessiné si la forme change.
///
/// # Errors
/// Véhicule inconnu.
pub fn refit_command(
    world: &mut World,
    id: EntityId,
    built: Arc<Built>,
    label: String,
) -> Result<Command, String> {
    let (entity, mut vehicle, mut state, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let mut health = [100u8; MAX_PARTS];
    let model = model_path(&built.design);
    let mut redraw = true;
    if let Some(old) = vehicle.params.built() {
        for (part, h) in built.fitted.iter().zip(&mut health) {
            if let Some(i) = old.fitted.iter().position(|p| p.name == part.name) {
                *h = state.machine.health[i];
            }
        }
        redraw = model_path(&old.design) != model;
    }
    // Un modèle fait par l'auteur du jeu reste le sien.
    redraw &= world.get::<Model3d>(entity).is_none_or(|shown| {
        shown.model.starts_with(MODEL_PREFIX) || shown.model.starts_with("models/vehicles/")
    });
    state.machine.health = health;
    vehicle.params = VehicleParams::Built(built);
    let set = |name: &str, value: Value| Command::SetComponent {
        id,
        name: name.into(),
        value,
    };
    let mut commands = vec![
        set("Vehicle", to_value(&vehicle)?),
        set("VehicleState", to_value(&state)?),
    ];
    if redraw {
        let mut shown = world
            .get::<Model3d>(entity)
            .cloned()
            .unwrap_or_else(|| Model3d::new(model.clone()));
        shown.model = model;
        commands.push(set("Model3d", to_value(&shown)?));
    }
    Ok(Command::Batch { label, commands })
}

/// Change (`patch` = objet), ajoute ou retire (`null`) la pièce `part` du véhicule `id`.
///
/// # Errors
/// Véhicule, pièce ou réglage inconnu, ou véhicule qui ne marcherait plus.
pub fn part_command(
    world: &mut World,
    id: EntityId,
    part: &str,
    patch: &Value,
) -> Result<(Command, Arc<Built>), String> {
    let mut design = built_of(world, id)?.0.design.clone();
    design.edit(part, patch)?;
    let built = Arc::new(design.assemble()?);
    let label = format!("pièce « {part} » du véhicule {id}");
    Ok((refit_command(world, id, built.clone(), label)?, built))
}

/// Répare la pièce `part`, ou tout le véhicule. Renvoie aussi les pièces réparées.
///
/// # Errors
/// Véhicule ou pièce inconnus.
pub fn repair_command(
    world: &mut World,
    id: EntityId,
    part: Option<&str>,
) -> Result<(Command, Vec<String>), String> {
    let (built, mut state) = built_of(world, id)?;
    let repaired = built.repair(&mut state, part)?;
    let command = Command::SetComponent {
        id,
        name: "VehicleState".into(),
        value: to_value(&state)?,
    };
    Ok((command, repaired))
}

/// Traduit l'ancien véhicule `id` en pièces, sur place.
///
/// # Errors
/// Véhicule inconnu, ou monture.
pub fn convert_command(world: &mut World, id: EntityId) -> Result<(Command, Arc<Built>), String> {
    let (_, vehicle, _, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let built = Arc::new(super::convert(&vehicle.params)?.assemble()?);
    let label = format!("véhicule {id} traduit en pièces");
    Ok((refit_command(world, id, built.clone(), label)?, built))
}
