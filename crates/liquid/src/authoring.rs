//! Créer, régler et lire des liquides : les mêmes demandes servent au MCP, à Luau et à
//! l'éditeur, et chacune donne une seule commande annulable.

use bevy_ecs::world::World;
use se_command::{Command, EntityId, IdAllocator, MatterLibrary, entity_by_id};
use se_ecs::{LiquidLayer, LiquidOutlet, LiquidTank, Name, Transform3d, Water};
use se_matter::{Library, Property};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::LiquidReport;

/// Épaisseur des parois solides d'une cuve (m), à l'extérieur de la taille demandée.
const WALL: f32 = 0.02;
/// Nom des parois, pour les retrouver quand la cuve change de taille.
const WALL_NAME: &str = "Paroi de cuve";

/// Volume demandé, en litres.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pour {
    /// Nom du liquide, en français ou en anglais.
    pub liquid: String,
    /// Litres.
    pub liters: f64,
}

/// Réglage du tube de sortie ; ce qui manque garde sa valeur.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutletRequest {
    /// Diamètre intérieur (m).
    pub diameter: Option<f32>,
    /// Longueur (m).
    pub length: Option<f32>,
    /// Hauteur au-dessus du fond (m).
    pub height: Option<f32>,
    /// Robinet ouvert.
    pub open: Option<bool>,
    /// Cuve qui reçoit le liquide.
    pub into: Option<EntityId>,
}

/// Cuve à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TankRequest {
    /// Cuve existante.
    pub id: Option<EntityId>,
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// Centre du fond (m).
    pub position: Option<[f64; 3]>,
    /// Taille intérieure : X, hauteur, Z (m).
    pub size: Option<[f32; 3]>,
    /// Remplace le contenu.
    pub contents: Option<Vec<Pour>>,
    /// Ajoute au contenu.
    pub add: Vec<Pour>,
    /// Tube de sortie.
    pub outlet: Option<OutletRequest>,
    /// Parois de verre visibles.
    pub glass: Option<bool>,
}

/// Étendue de liquide à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SurfaceRequest {
    /// Étendue existante.
    pub id: Option<EntityId>,
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// Centre de la surface (m) : la hauteur est le niveau.
    pub position: Option<[f64; 3]>,
    /// Taille X, Z (m).
    pub size: Option<[f32; 2]>,
    /// Profondeur (m).
    pub depth: Option<f32>,
    /// Nom du liquide.
    pub liquid: Option<String>,
    /// Hauteur des vagues (m).
    pub wave_height: Option<f32>,
    /// Courant X, Z (m/s).
    pub flow: Option<[f32; 2]>,
}

/// Commande prête à exécuter.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Lot annulable en une fois.
    pub command: Command,
    /// Entité créée ou modifiée.
    pub id: EntityId,
    /// Phrase pour l'historique.
    pub summary: String,
}

pub(crate) fn library(world: &World) -> Result<Library, String> {
    MatterLibrary::of(world).map_err(|e| e.to_string())
}

pub(crate) fn liquid_id(library: &Library, name: &str) -> Result<String, String> {
    let fluid = library.fluid(name).map_err(|e| e.to_string())?;
    let material = library.material(&fluid.id).map_err(|e| e.to_string())?;
    if material.is_gas() {
        return Err(format!(
            "« {} » est un gaz : une cuve et une étendue contiennent un liquide",
            material.name_fr
        ));
    }
    Ok(fluid.id)
}

pub(crate) fn positive(name: &str, values: &[f32]) -> Result<(), String> {
    if values.iter().all(|v| v.is_finite() && *v > 0.0) {
        Ok(())
    } else {
        Err(format!(
            "« {name} » : nombres positifs attendus (en mètres), reçu {values:?}"
        ))
    }
}

pub(crate) fn finite(name: &str, values: &[f32]) -> Result<(), String> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(format!("« {name} » contient un nombre infini ou invalide"))
    }
}

pub(crate) fn allocate(world: &mut World) -> EntityId {
    world
        .get_resource_or_insert_with(IdAllocator::default)
        .allocate()
}

pub(crate) fn json_of(value: &impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

/// Prépare la création ou la modification d'une cuve, parois solides comprises.
///
/// # Errors
/// Liquide inconnu, taille invalide, contenu trop grand pour la cuve, entité introuvable.
pub fn tank_command(world: &mut World, request: TankRequest) -> Result<Plan, String> {
    let library = library(world)?;
    let (mut tank, old_size) = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            let tank = world.get::<LiquidTank>(entity).cloned().ok_or_else(|| {
                format!("l'entité {id} n'a pas de composant « LiquidTank » : ce n'est pas une cuve")
            })?;
            let size = tank.size;
            (tank, Some(size))
        }
        None => (
            LiquidTank {
                size: [1.0, 1.0, 1.0],
                layers: Vec::new(),
                outlet: None,
                levels: Vec::new(),
                glass: true,
            },
            None,
        ),
    };
    if let Some(size) = request.size {
        positive("size", &size)?;
        tank.size = size;
    }
    if let Some(glass) = request.glass {
        tank.glass = glass;
    }
    if let Some(contents) = &request.contents {
        tank.layers.clear();
        fill(&mut tank, &library, contents)?;
    }
    fill(&mut tank, &library, &request.add)?;
    let capacity = tank.base_area() * f64::from(tank.size[1]);
    if tank.volume() > capacity * (1.0 + 1e-9) {
        return Err(format!(
            "{:.1} L demandés, mais une cuve de {} × {} × {} m contient {:.1} L",
            tank.volume() * 1000.0,
            tank.size[0],
            tank.size[1],
            tank.size[2],
            capacity * 1000.0
        ));
    }
    sort_by_density(&mut tank, &library);
    tank.levels.clear();
    if let Some(outlet) = &request.outlet {
        tank.outlet = Some(outlet_of(world, tank.outlet, outlet, request.id)?);
    }

    let mut commands = Vec::new();
    let value = json_of(&tank)?;
    let id = if let Some(id) = request.id {
        commands.push(set(id, "LiquidTank", value));
        move_and_rename(
            world,
            id,
            request.position,
            request.name.as_deref(),
            &mut commands,
        )?;
        if old_size != Some(tank.size) {
            for wall in walls_of(world, id) {
                commands.push(Command::DeleteEntity { id: wall });
            }
        }
        id
    } else {
        let id = allocate(world);
        let position = request.position.unwrap_or_default();
        finite("position", &position.map(|v| v as f32))?;
        let name = request.name.as_deref().unwrap_or("Cuve");
        commands.push(create(
            id,
            json!({
                "Name": name,
                "Transform3d": { "translation": position },
                "LiquidTank": value,
            }),
        ));
        id
    };
    if old_size != Some(tank.size) {
        for wall in walls(&library, tank.size, id) {
            let child = allocate(world);
            commands.push(create(child, wall));
        }
    }
    let content: Vec<String> = tank
        .layers
        .iter()
        .map(|l| format!("{:.2} L de {}", l.volume * 1000.0, l.liquid))
        .collect();
    let summary = format!(
        "cuve {id} : {}",
        if content.is_empty() {
            "vide".to_owned()
        } else {
            content.join(", ")
        }
    );
    Ok(Plan {
        command: Command::Batch {
            label: summary.clone(),
            commands,
        },
        id,
        summary,
    })
}

fn fill(tank: &mut LiquidTank, library: &Library, pours: &[Pour]) -> Result<(), String> {
    for pour in pours {
        if !(pour.liters.is_finite() && pour.liters >= 0.0) {
            return Err(format!(
                "« liters » de « {} » : nombre positif attendu, reçu {}",
                pour.liquid, pour.liters
            ));
        }
        let liquid = liquid_id(library, &pour.liquid)?;
        let volume = pour.liters / 1000.0;
        match tank.layers.iter_mut().find(|l| l.liquid == liquid) {
            Some(layer) => layer.volume += volume,
            None if volume > 0.0 => tank.layers.push(LiquidLayer { liquid, volume }),
            None => {}
        }
    }
    Ok(())
}

fn sort_by_density(tank: &mut LiquidTank, library: &Library) {
    let density = |l: &LiquidLayer| library.fluid(&l.liquid).map_or(0.0, |f| f.density);
    tank.layers
        .sort_by(|a, b| density(b).total_cmp(&density(a)));
}

fn outlet_of(
    world: &mut World,
    old: Option<LiquidOutlet>,
    wanted: &OutletRequest,
    own: Option<EntityId>,
) -> Result<LiquidOutlet, String> {
    let mut outlet = old.unwrap_or(LiquidOutlet {
        diameter: 0.01,
        length: 0.1,
        height: 0.0,
        open: true,
        into: None,
    });
    if let Some(diameter) = wanted.diameter {
        positive("outlet.diameter", &[diameter])?;
        outlet.diameter = diameter;
    }
    if let Some(length) = wanted.length {
        positive("outlet.length", &[length])?;
        outlet.length = length;
    }
    if let Some(height) = wanted.height {
        if !(height.is_finite() && height >= 0.0) {
            return Err(format!(
                "« outlet.height » : hauteur au-dessus du fond attendue, reçu {height}"
            ));
        }
        outlet.height = height;
    }
    outlet.open = wanted.open.unwrap_or(outlet.open);
    if let Some(into) = wanted.into {
        let entity = entity_by_id(world, into).map_err(|e| e.to_string())?;
        if world.get::<LiquidTank>(entity).is_none() || own == Some(into) {
            return Err(format!(
                "« outlet.into » : l'entité {into} doit être une autre cuve (LiquidTank)"
            ));
        }
        outlet.into = Some(into);
    }
    Ok(outlet)
}

fn walls_of(world: &mut World, id: EntityId) -> Vec<EntityId> {
    let Ok(entity) = entity_by_id(world, id) else {
        return Vec::new();
    };
    se_ecs::children_of(world, entity)
        .into_iter()
        .filter(|c| world.get::<Name>(*c).is_some_and(|n| n.0 == WALL_NAME))
        .filter_map(|c| world.get::<EntityId>(c).copied())
        .collect()
}

/// Fond et quatre côtés solides : ce qui tombe dans la cuve y reste.
fn walls(library: &Library, size: [f32; 3], tank: EntityId) -> Vec<Value> {
    let friction = library.material("glass").map_or(0.4, |glass| {
        library.physics(glass, true).friction.value as f32
    });
    let [x, y, z] = size.map(|v| v / 2.0);
    let w = WALL / 2.0;
    [
        ([0.0, -w, 0.0], [x + WALL, w, z + WALL]),
        ([x + w, y, 0.0], [w, y, z + WALL]),
        ([-x - w, y, 0.0], [w, y, z + WALL]),
        ([0.0, y, z + w], [x, y, w]),
        ([0.0, y, -z - w], [x, y, w]),
    ]
    .into_iter()
    .map(|(at, half)| {
        json!({
            "Name": WALL_NAME,
            "Parent": { "id": tank, "local": { "translation": at } },
            "Transform3d": { "translation": at },
            "Collider3d": { "shape": { "box": { "half_extents": half } }, "friction": friction },
        })
    })
    .collect()
}

pub(crate) fn set(id: EntityId, name: &str, value: Value) -> Command {
    Command::SetComponent {
        id,
        name: name.to_owned(),
        value,
    }
}

pub(crate) fn create(id: EntityId, components: Value) -> Command {
    let components = match components {
        Value::Object(map) => map.into_iter().collect(),
        _ => Default::default(),
    };
    Command::CreateEntity {
        id: Some(id),
        components,
        scene_order: None,
    }
}

pub(crate) fn move_and_rename(
    world: &mut World,
    id: EntityId,
    position: Option<[f64; 3]>,
    name: Option<&str>,
    commands: &mut Vec<Command>,
) -> Result<(), String> {
    if let Some(position) = position {
        finite("position", &position.map(|v| v as f32))?;
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        let mut t = world
            .get::<Transform3d>(entity)
            .copied()
            .unwrap_or_default();
        t.set_position(position.into());
        commands.push(set(id, "Transform3d", json_of(&t)?));
    }
    if let Some(name) = name {
        commands.push(set(id, "Name", json!(name)));
    }
    Ok(())
}

/// Prépare la création ou la modification d'un lac, d'une mer, d'une flaque de n'importe quel
/// liquide.
///
/// # Errors
/// Liquide inconnu, taille invalide, entité introuvable.
pub fn surface_command(world: &mut World, request: SurfaceRequest) -> Result<Plan, String> {
    let library = library(world)?;
    let mut water = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            world.get::<Water>(entity).cloned().ok_or_else(|| {
                format!("l'entité {id} n'a pas de composant « Water » : ce n'est pas une étendue")
            })?
        }
        None => serde_json::from_value(json!({ "size": [20.0, 20.0], "wave_height": 0.0 }))
            .map_err(|e| e.to_string())?,
    };
    if let Some(size) = request.size {
        positive("size", &size)?;
        water.size = size;
    }
    if let Some(depth) = request.depth {
        positive("depth", &[depth])?;
        water.depth = depth;
    }
    if let Some(liquid) = &request.liquid {
        water.liquid = liquid_id(&library, liquid)?;
        // Une couleur posée à la main ne vaut que pour l'ancien liquide.
        water.color = None;
    }
    if let Some(height) = request.wave_height {
        if !(height.is_finite() && height >= 0.0) {
            return Err(format!(
                "« wave_height » : hauteur positive attendue, reçu {height}"
            ));
        }
        water.wave_height = height;
    }
    if let Some(flow) = request.flow {
        finite("flow", &flow)?;
        water.flow = flow;
        water.kind = if flow == [0.0, 0.0] {
            se_ecs::WaterKind::Ocean
        } else {
            se_ecs::WaterKind::River
        };
    }
    let value = json_of(&water)?;
    let mut commands = Vec::new();
    let id = if let Some(id) = request.id {
        commands.push(set(id, "Water", value));
        move_and_rename(
            world,
            id,
            request.position,
            request.name.as_deref(),
            &mut commands,
        )?;
        id
    } else {
        let id = allocate(world);
        let position = request.position.unwrap_or_default();
        finite("position", &position.map(|v| v as f32))?;
        commands.push(create(
            id,
            json!({
                "Name": request.name.as_deref().unwrap_or("Étendue de liquide"),
                "Transform3d": { "translation": position },
                "Water": value,
            }),
        ));
        id
    };
    let summary = format!(
        "étendue {id} : {} sur {} × {} m",
        water.liquid, water.size[0], water.size[1]
    );
    Ok(Plan {
        command: Command::Batch {
            label: summary.clone(),
            commands,
        },
        id,
        summary,
    })
}

/// Ce que font les liquides en ce moment : niveaux, débits, objets qui flottent ou coulent.
///
/// `only` limite la réponse à une cuve, une étendue ou un objet.
pub fn describe_state(world: &mut World, only: Option<EntityId>) -> Value {
    let keep = |id: Option<EntityId>| only.is_none() || id == only;
    let report = world
        .get_resource::<LiquidReport>()
        .cloned()
        .unwrap_or_default();
    let mut query = world.query::<(Option<&EntityId>, &LiquidTank)>();
    let mut tanks: Vec<(Option<EntityId>, Value)> = query
        .iter(world)
        .filter(|(id, _)| keep(id.copied()))
        .map(|(id, tank)| {
            let layers: Vec<Value> = tank
                .layers
                .iter()
                .zip(tank.tops())
                .map(|(l, top)| {
                    json!({ "liquid": l.liquid, "liters": l.volume * 1000.0, "top": top })
                })
                .collect();
            let flow = report.flows.iter().find(|f| f.id == id.copied());
            let value = json!({
                "id": id,
                "liters": tank.volume() * 1000.0,
                "capacity_liters": tank.base_area() * f64::from(tank.size[1]) * 1000.0,
                "layers_bottom_to_top": layers,
                "flow": flow.map(|f| json!({
                    "liquid": f.liquid,
                    "liters_per_minute": f.flow.volume_per_second * 60_000.0,
                    "speed": f.flow.speed,
                    "reynolds": f.flow.reynolds,
                    "regime": f.flow.regime,
                })),
            });
            (id.copied(), value)
        })
        .collect();
    tanks.sort_by_key(|t| t.0);
    let bodies: Vec<Value> = report
        .bodies
        .iter()
        .filter(|b| keep(b.id) || keep(b.inside))
        .map(|b| {
            json!({
                "id": b.id,
                "inside": b.inside,
                "submerged_percent": b.submerged * 100.0,
                "density": b.density,
                "buoyancy_newtons": b.buoyancy,
                "speed": b.speed,
            })
        })
        .collect();
    json!({
        "tanks": tanks.into_iter().map(|t| t.1).collect::<Vec<_>>(),
        "bodies": bodies,
        "problems": report.problems,
    })
}

/// Reflet selon l'angle et couleur selon l'épaisseur d'un liquide.
///
/// # Errors
/// Liquide inconnu.
pub fn describe_optics(
    world: &World,
    liquid: &str,
    angles: &[f64],
    thicknesses: &[f64],
) -> Result<Value, String> {
    let library = library(world)?;
    let id = liquid_id(&library, liquid)?;
    let optics = library.liquid_optics(&id).map_err(|e| e.to_string())?;
    let material = library.material(&id).map_err(|e| e.to_string())?;
    let mut reflectance = Map::new();
    for angle in angles {
        if !(0.0..=90.0).contains(angle) {
            return Err(format!(
                "angle {angle} hors de 0 à 90° (0 : regard à la verticale de la surface)"
            ));
        }
        reflectance.insert(
            format!("{angle}"),
            json!(optics.reflectance(angle.to_radians().cos())),
        );
    }
    let colors: Vec<Value> = thicknesses
        .iter()
        .map(|d| {
            json!({ "meters": d, "transmission": optics.transmission(*d), "glow": optics.glow(*d) })
        })
        .collect();
    Ok(json!({
        "liquid": id,
        "name": material.name_fr,
        "ior": optics.ior,
        "ior_origin": optics.ior_origin,
        "opaque_reflection": optics.opaque,
        "reflectance_by_angle": reflectance,
        "color_by_thickness": colors,
        "color_origin": optics.color_origin,
        "color_detail": optics.color_detail,
        "density": material.value(Property::Density),
        "viscosity": material.value(Property::Viscosity),
    }))
}
