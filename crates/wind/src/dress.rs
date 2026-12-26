//! Habiller un personnage (phase 189) : les mêmes demandes servent au MCP, à Luau et à l'éditeur,
//! et chacune donne une seule commande annulable.

use se_command::{Command, EntityId, entity_by_id, id_of};
use se_ecs::world::World;
use se_ecs::{Clothes, ClothesReport, Covers, FABRICS, GARMENTS, Garment, garment_named};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Plan;
use crate::authoring::{json_of, set};

/// Pièce à mettre, par son seul nom ou avec ses réglages. Ce qui manque garde la valeur portée,
/// ou l'habituelle.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum PieceRequest {
    /// Nom d'un vêtement.
    Name(String),
    /// Vêtement réglé.
    Tuned(Tuning),
}

/// Réglages d'une pièce.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Tuning {
    /// Vêtement du catalogue.
    pub garment: String,
    /// Étoffe.
    pub fabric: Option<String>,
    /// Couleur RGB (linéaire).
    pub color: Option<[f32; 3]>,
    /// Ampleur : 0 près du corps, 1 normale, 2 très ample.
    pub ease: Option<f32>,
    /// Longueur, en part de l'habituelle.
    pub length: Option<f32>,
    /// Masse (kg/m²).
    pub density: Option<f32>,
    /// Raideur à l'étirement, en part de celle de l'étoffe.
    pub stretch: Option<f32>,
    /// Raideur au pliage, en part de celle de l'étoffe.
    pub bend: Option<f32>,
}

/// Tenue à mettre.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DressRequest {
    /// Personnage.
    pub id: EntityId,
    /// Pièces à mettre ou à régler.
    pub pieces: Vec<PieceRequest>,
    /// Retire d'abord tout ce qui est porté.
    #[serde(default)]
    pub replace: bool,
}

/// Pièces à ôter.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UndressRequest {
    /// Personnage.
    pub id: EntityId,
    /// Vêtements à ôter ; absents : tous.
    #[serde(default)]
    pub garments: Option<Vec<String>>,
}

/// Deux pièces qui prennent la même place, l'une à la place de l'autre.
fn same_place(a: &Garment, b: &Garment) -> bool {
    let (Ok(a), Ok(b)) = (a.info(), b.info()) else {
        return false;
    };
    let overlap = a.covers == b.covers
        || matches!(
            (a.covers, b.covers),
            (Covers::Whole, Covers::Top) | (Covers::Top, Covers::Whole)
        );
    a.layer == b.layer && overlap
}

fn names(pieces: &[Garment]) -> String {
    let labels: Vec<String> = (pieces.iter())
        .map(|p| match (p.info(), &p.fabric) {
            (Ok(info), Some(fabric)) => format!("{} ({fabric})", info.label.to_lowercase()),
            (Ok(info), None) => info.label.to_lowercase(),
            (Err(_), _) => p.garment.clone(),
        })
        .collect();
    labels.join(", ")
}

/// Habille `request.id`. Une pièce qui prend la place d'une autre la remplace.
///
/// # Errors
/// Entité absente ou sans corps, vêtement, étoffe ou réglage inconnus.
pub fn dress_command(world: &mut World, request: DressRequest) -> Result<Plan, String> {
    let entity = entity_by_id(world, request.id).map_err(|e| e.to_string())?;
    let mut clothes = world.get::<Clothes>(entity).cloned().unwrap_or_default();
    if request.pieces.is_empty() {
        return Err(format!(
            "« pieces » est vide ; vêtements : {}",
            GARMENTS.map(|g| g.name).join(", ")
        ));
    }
    if request.replace {
        clothes.pieces.clear();
    }
    let mut replaced = Vec::new();
    for piece in request.pieces {
        let tuning = match piece {
            PieceRequest::Name(garment) => Tuning {
                garment,
                ..Tuning::default()
            },
            PieceRequest::Tuned(tuning) => tuning,
        };
        garment_named(&tuning.garment)?;
        let known = (clothes.pieces.iter()).position(|p| p.garment == tuning.garment);
        let k = known.unwrap_or_else(|| {
            clothes.pieces.push(Garment::new(&tuning.garment));
            clothes.pieces.len() - 1
        });
        let worn = &mut clothes.pieces[k];
        if tuning.fabric.is_some() {
            // Une autre étoffe vient avec sa propre masse.
            worn.density = None;
        }
        worn.fabric = tuning.fabric.or(worn.fabric.take());
        worn.color = tuning.color.or(worn.color);
        worn.ease = tuning.ease.unwrap_or(worn.ease);
        worn.length = tuning.length.unwrap_or(worn.length);
        worn.density = tuning.density.or(worn.density);
        worn.stretch = tuning.stretch.unwrap_or(worn.stretch);
        worn.bend = tuning.bend.unwrap_or(worn.bend);
        let new = worn.clone();
        clothes.pieces.retain(|p| {
            let gone = p.garment != new.garment && same_place(p, &new);
            if gone {
                replaced.push(p.clone());
            }
            !gone
        });
    }
    clothes.validate()?;
    let mut summary = format!("porte : {}", names(&clothes.pieces));
    if !replaced.is_empty() {
        summary += &format!(" ; ôté : {}", names(&replaced));
    }
    Ok(Plan {
        command: set(request.id, "Clothes", json_of(&clothes)?),
        id: request.id,
        summary,
    })
}

/// Ôte des pièces, ou toute la tenue simulée : les habits du catalogue reviennent.
///
/// # Errors
/// Entité absente, sans tenue, ou vêtement qu'elle ne porte pas.
pub fn undress_command(world: &mut World, request: UndressRequest) -> Result<Plan, String> {
    let id = request.id;
    let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
    let mut clothes = (world.get::<Clothes>(entity).cloned())
        .ok_or_else(|| format!("l'entité {} ne porte pas de vêtement simulé", id.0))?;
    let all = request.garments.is_none();
    for name in request.garments.into_iter().flatten() {
        let Some(k) = clothes.pieces.iter().position(|p| p.garment == name) else {
            let worn: Vec<&str> = clothes.pieces.iter().map(|p| p.garment.as_str()).collect();
            return Err(format!(
                "« {name} » n'est pas porté ; portés : {}",
                worn.join(", ")
            ));
        };
        clothes.pieces.remove(k);
    }
    let (command, summary) = if all || clothes.pieces.is_empty() {
        let command = Command::RemoveComponent {
            id,
            name: "Clothes".to_owned(),
        };
        (command, "plus de vêtement simulé".to_owned())
    } else {
        let summary = format!("porte : {}", names(&clothes.pieces));
        (set(id, "Clothes", json_of(&clothes)?), summary)
    };
    Ok(Plan {
        command,
        id,
        summary,
    })
}

/// Vêtements et étoffes connus, avec leurs grandeurs.
#[must_use]
pub fn describe_catalogue() -> Value {
    let garments = GARMENTS.map(|g| {
        json!({
            "garment": g.name,
            "label": g.label,
            "covers": match g.covers {
                Covers::Top => "haut",
                Covers::Bottom => "bas",
                Covers::Whole => "haut et bas",
                Covers::Back => "dos",
            },
            "layer": g.layer,
            "fabric": g.fabric,
        })
    });
    let fabrics = FABRICS.map(|f| {
        json!({
            "fabric": f.name,
            "label": f.label,
            "usage": f.usage,
            "density_kg_m2": f.fabric.density,
            "stretch_n_m": f.fabric.stretch,
            "shear_n_m": f.fabric.shear,
            "bend_n_m": f.fabric.bend,
            "thickness_mm": f.fabric.thickness * 1000.0,
            "friction": f.fabric.grip,
        })
    });
    json!({ "garments": garments, "fabrics": fabrics })
}

/// Tenue de `id` : pièces, étoffes réglées et ce que l'écran en calcule ; sans `id`, tous les
/// personnages habillés.
///
/// # Errors
/// Entité absente ou sans tenue simulée.
pub fn describe_clothes(world: &mut World, id: Option<EntityId>) -> Result<Value, String> {
    let Some(id) = id else {
        let mut query = world.query::<(se_ecs::entity::Entity, &Clothes)>();
        let worn: Vec<(se_ecs::entity::Entity, String)> = (query.iter(world))
            .map(|(e, c)| (e, names(&c.pieces)))
            .collect();
        let all: Vec<Value> = (worn.into_iter())
            .map(|(e, pieces)| {
                json!({
                    "id": id_of(world, e),
                    "porte": pieces,
                    "screen": seen(world, e),
                })
            })
            .collect();
        return Ok(json!({ "dressed": all }));
    };
    let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
    let clothes = (world.get::<Clothes>(entity).cloned())
        .ok_or_else(|| format!("l'entité {} ne porte pas de vêtement simulé", id.0))?;
    let pieces: Result<Vec<Value>, String> = (clothes.layered().into_iter())
        .map(|p| {
            let (info, cloth) = (p.info()?, p.cloth()?);
            Ok(json!({
                "garment": p.garment,
                "layer": info.layer,
                "fabric": p.fabric.as_deref().unwrap_or(info.fabric),
                "color": p.color.unwrap_or(info.color),
                "ease": p.ease,
                "length": p.length,
                "density_kg_m2": cloth.density,
                "stretch_n_m": cloth.stretch,
                "bend_n_m": cloth.bend,
            }))
        })
        .collect();
    Ok(json!({ "id": id, "pieces": pieces?, "screen": seen(world, entity) }))
}

fn seen(world: &World, entity: se_ecs::entity::Entity) -> Value {
    (world.get_resource::<ClothesReport>())
        .and_then(|r| r.0.get(&entity))
        .and_then(|s| serde_json::to_value(s).ok())
        .unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shirt_takes_the_place_of_another_and_keeps_its_settings() {
        let mut world = World::new();
        let registry = se_ecs::ComponentRegistry::with_base_components();
        let id = EntityId(7);
        Command::CreateEntity {
            id: Some(id),
            components: Default::default(),
            scene_order: None,
        }
        .apply_forward(&mut world, &registry)
        .unwrap();
        let mut wear = |pieces: Value| {
            let request = json!({ "id": 7, "pieces": pieces });
            let plan = dress_command(&mut world, serde_json::from_value(request).unwrap())?;
            plan.command.apply_forward(&mut world, &registry).unwrap();
            Ok::<_, String>(describe_clothes(&mut world, Some(id)).unwrap()["pieces"].clone())
        };
        wear(json!(["veste", { "garment": "tshirt", "ease": 1.6 }])).unwrap();
        let worn = wear(json!([{ "garment": "tshirt", "fabric": "soie" }])).unwrap();
        assert_eq!(worn[0]["garment"], "tshirt");
        assert!((worn[0]["ease"].as_f64().unwrap() - 1.6).abs() < 1e-6);
        assert_eq!(worn[1]["garment"], "veste");
        let worn = wear(json!(["chemise"])).unwrap();
        assert_eq!(worn.as_array().unwrap().len(), 2, "{worn}");
        assert_eq!(worn[0]["garment"], "chemise");
        assert!(wear(json!(["toge"])).unwrap_err().contains("tshirt"));
        let bare = UndressRequest { id, garments: None };
        let plan = undress_command(&mut world, bare.clone()).unwrap();
        plan.command.apply_forward(&mut world, &registry).unwrap();
        assert!(undress_command(&mut world, bare).is_err());
    }
}
