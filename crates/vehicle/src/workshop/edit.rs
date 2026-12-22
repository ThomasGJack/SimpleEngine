//! Créer, régler et réparer un véhicule de la scène : les mêmes commandes annulables pour
//! l'éditeur, les scripts Luau et les outils MCP.
//!
//! Le modèle 3D n'a pas besoin de fichier : son chemin `@atelier/…` désigne la forme des
//! pièces, que le serveur et chaque client dessinent eux-mêmes depuis le plan reçu.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use bevy_ecs::prelude::*;
use glam::Vec2;
use se_command::{Command, EntityId, IdAllocator};
use se_ecs::{Model3d, Name, SerializedComponents, Transform3d};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::Design;
use crate::components::{Seats, Vehicle};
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
    for part in &design.parts {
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

/// Composants d'un véhicule posé, et son état de départ.
///
/// # Errors
/// Composant non sérialisable.
pub fn components_at(
    world: &World,
    vehicle: &Vehicle,
    model: &str,
    place: &Place,
) -> Result<(SerializedComponents, VehicleState), String> {
    let ground = crate::WorldGround::new(world, None);
    let state = crate::initial_state(
        &vehicle.params,
        &ground,
        place.at,
        place.altitude,
        place.yaw,
    );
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
    Ok((c, state))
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
        params: VehicleParams::Built(Arc::new(design.assemble()?)),
        seats: 0,
    };
    let (components, _) = components_at(world, &vehicle, &model, place)?;
    let id = world
        .get_resource_or_insert_with(IdAllocator::default)
        .allocate();
    let command = Command::CreateEntity {
        id: Some(id),
        components,
        scene_order: None,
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
