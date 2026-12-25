//! Constructions des joueurs (phase 29) rendues porteuses : fondations en béton, murs en
//! brique, sols, toits et escaliers en bois.
//!
//! Une pièce est reconnue à son composant « BuildPiece », lu par son nom : `se_building` dépend
//! de ce crate, pas l'inverse.

use bevy_ecs::prelude::*;
use se_command::{Command, EntityId};
use se_ecs::ComponentRegistry;
use se_matter::{Library, plan_object};
use serde_json::{Map, Value};

use super::build::{StructurePlan, StructureRequest, adjust, check, takes_rebar};
use crate::authoring::{Draft, Plan, json_of};
use crate::components::{Anchors, Breakable, Rubble, StructurePart};
use crate::step::Fallen;

/// Composants d'une pièce porteuse que la base de données garde en plus de la pièce : sa
/// matière, puis ce qu'il en reste une fois brisée ou tombée.
pub const SAVED: [&str; 14] = [
    "StructurePart",
    "Breakable",
    "RealMaterial",
    "Collider3d",
    "AudioOccluder",
    "Material3d",
    "Model3d",
    "Transform3d",
    "RigidBody3d",
    "Rubble",
    "RubbleShards",
    "StructureWear",
    "Fissures",
    "Fallen",
];

/// Clous et tenons entre pièces de bois (MPa).
const NAILED: f32 = 1.0;
/// Mortier entre des briques (MPa).
const MORTAR: f32 = 0.4;

/// Matière d'une pièce ; `None` pour une porte, qui s'ouvre et ne porte donc rien.
#[must_use]
pub fn matter_of(piece: &str) -> Option<&'static str> {
    match piece {
        "foundation" => Some("concrete"),
        "wall" => Some("brick"),
        "door" => None,
        _ => Some("wood"),
    }
}

/// Une pièce brisée ou tombée : elle n'est plus à sa place dans la construction.
#[must_use]
pub fn ruined(world: &World, entity: Entity) -> bool {
    world.get::<Rubble>(entity).is_some() || world.get::<Fallen>(entity).is_some()
}

/// Ajoute à `present` (composants d'une pièce, `Transform3d` et `Collider3d` compris) ce qui
/// la rend porteuse.
///
/// # Errors
/// Matière inconnue ou qui ne peut rien porter.
pub fn bear(
    library: &Library,
    present: &mut Map<String, Value>,
    material: &str,
    seed: u64,
    request: &StructureRequest,
) -> Result<(), String> {
    let finish = request.finish.as_deref();
    let plan = plan_object(library, present, material, finish, false).map_err(|e| e.to_string())?;
    for (name, value) in plan.components {
        present.insert(name.to_owned(), value);
    }
    let found = library.material(material).map_err(|e| e.to_string())?;
    let mut part = StructurePart {
        rebar: if takes_rebar(library, material) {
            0.004
        } else {
            0.0
        },
        ..StructurePart::default()
    };
    let mut breakable = Breakable {
        anchors: Anchors::Bottom,
        joint: if found.id.contains("brick") {
            Some(MORTAR)
        } else {
            (found.family == "wood").then_some(NAILED)
        },
        seed: u32::try_from(seed).unwrap_or(1),
        ..Breakable::default()
    };
    adjust(&mut part, &mut breakable, request)?;
    check(library, material, &part, &breakable, size_of(present)?)?;
    present.insert("StructurePart".to_owned(), json_of(&part)?);
    present.insert("Breakable".to_owned(), json_of(&breakable)?);
    Ok(())
}

/// Rend porteuses toutes les constructions des joueurs.
pub(super) fn bear_all(
    world: &mut World,
    registry: &ComponentRegistry,
    library: &Library,
    request: &StructureRequest,
) -> Result<StructurePlan, String> {
    let mut query = world.query::<(Entity, &EntityId)>();
    let mut pieces: Vec<(EntityId, String)> = query
        .iter(world)
        .filter(|(e, _)| registry.has(world, *e, "BuildPiece") && !ruined(world, *e))
        .filter_map(|(e, id)| {
            let piece = registry.get(world, e, "BuildPiece").ok()??;
            Some((*id, piece["kind"].as_str()?.to_owned()))
        })
        .collect();
    if pieces.is_empty() {
        return Err(
            "aucune construction de joueur debout dans cette scène : en poser avec build_place, \
             ou créer un « building »"
                .to_owned(),
        );
    }
    pieces.sort_unstable();
    let mut commands = Vec::new();
    let mut parts = Vec::new();
    for (id, kind) in pieces {
        let Some(own) = matter_of(&kind) else {
            continue;
        };
        let material = request.material.as_deref().unwrap_or(own);
        let mut draft = Draft::open(world, registry, Some(id))?;
        bear(library, &mut draft.after, material, id.0, request)?;
        draft.after.retain(|name, _| registry.contains(name));
        let plan = draft.finish(format!("{kind} {id} ({material})"));
        commands.push(plan.command);
        parts.push((id, plan.summary));
    }
    let summary = format!("{} pièce(s) de construction porteuses", parts.len());
    Ok(StructurePlan {
        plan: Plan {
            command: Command::Batch {
                label: summary.clone(),
                commands,
            },
            id: parts.first().map_or(EntityId(0), |p| p.0),
            summary,
        },
        parts,
    })
}

/// Taille (m) de la boîte d'une pièce, d'après son échelle.
fn size_of(present: &Map<String, Value>) -> Result<glam::Vec3, String> {
    let scale = present
        .get("Transform3d")
        .and_then(|t| serde_json::from_value(t["scale"].clone()).ok());
    scale.ok_or_else(|| "pièce sans « Transform3d » : la scène n'est pas prête".to_owned())
}
