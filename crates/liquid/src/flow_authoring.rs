//! Créer, régler et mesurer l'eau qui coule : étendues, sources, pompes, vannes, seaux versés.
//! Les mêmes demandes servent au MCP, à Luau et à l'éditeur.

use std::f32::consts::PI;

use glam::Vec3;
use se_command::{Command, EntityId, entity_by_id};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{
    FlowEdge, FlowPool, FlowSwell, LiquidFlow, LiquidGate, LiquidSource, LiquidTank, Transform3d,
};
use se_matter::Property;
use se_terrain::{TERRAIN_WEAR, TerrainWear};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::authoring::{
    Plan, allocate, create, finite, json_of, library, liquid_id, move_and_rename, positive, set,
};
use crate::flow::soil_name;
use crate::{Basins, FlowField, LiquidDrops};

/// Nom de la plaque d'une vanne, enfant de son entité.
pub(crate) const PLATE_NAME: &str = "Plaque de vanne";
/// Épaisseur de cette plaque (m).
const PLATE: f32 = 0.12;
/// Cases proposées (m), de la plus fine à la plus grosse.
const CELLS: [f32; 8] = [0.1, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0];
/// Cases par côté visées par le choix automatique.
const AIM: f32 = 512.0;
/// Cadence d'affichage à laquelle on ramène le coût.
const IMAGES_PER_SECOND: f32 = 60.0;
/// Côté de l'étendue créée quand on verse sur un sol sec (m).
const SPILL: f32 = 24.0;

/// Sol courant, avec sa rugosité de Manning (Chow, *Open-Channel Hydraulics*, 1959).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowGround {
    /// Verre, plastique, métal lisse.
    Smooth,
    /// Béton, asphalte.
    Concrete,
    /// Terre, gravier fin.
    Earth,
    /// Herbe haute, broussailles.
    Grass,
    /// Lit de galets.
    Stones,
}

impl FlowGround {
    fn roughness(self) -> f32 {
        match self {
            Self::Smooth => 0.010,
            Self::Concrete => 0.015,
            Self::Earth => 0.030,
            Self::Stones => 0.040,
            Self::Grass => 0.050,
        }
    }
}

/// Bords d'une étendue : le même partout, ou un par côté (−X, +X, −Z, +Z).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EdgesRequest {
    /// Le même partout.
    All(FlowEdge),
    /// Un par côté.
    Each([FlowEdge; 4]),
}

impl<'de> Deserialize<'de> for EdgesRequest {
    // À la main : `untagged` ne relit pas les nombres de `serde_json` en précision arbitraire.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let read = if value.is_array() {
            serde_json::from_value(value).map(Self::Each)
        } else {
            serde_json::from_value(value).map(Self::All)
        };
        read.map_err(|e| {
            serde::de::Error::custom(format!(
                "« edges » : \"open\", \"wall\", {{\"level\": 0}}, {{\"swell\": {{\"level\": 0, \"height\": 1, \"period\": 8}}}}, ou un de ceux-ci par côté ({e})"
            ))
        })
    }
}

/// Étendue où un liquide coule, à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FlowRequest {
    /// Étendue existante.
    pub id: Option<EntityId>,
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// Centre ; sa hauteur sert de sol là où il n'y en a pas.
    pub position: Option<[f64; 3]>,
    /// Taille X, Z (m).
    pub size: Option<[f32; 2]>,
    /// Côté d'une case de calcul (m).
    pub cell: Option<f32>,
    /// Nom du liquide.
    pub liquid: Option<String>,
    /// Liquide présent au départ.
    pub pools: Option<Vec<FlowPool>>,
    /// Bords.
    pub edges: Option<EdgesRequest>,
    /// Sol.
    pub ground: Option<FlowGround>,
    /// Contrainte sous laquelle rien ne coule (Pa).
    pub yield_stress: Option<f32>,
    /// Pluie (mm/h).
    pub rain: Option<f32>,
    /// Absorption et évaporation (mm/h).
    pub absorption: Option<f32>,
    /// Vitesse à laquelle le courant use le terrain (0 : jamais, 1 : comme dans la réalité).
    pub erosion: Option<f32>,
    /// Sol creusé ; vide : celui de la couche peinte.
    pub soil: Option<String>,
    /// Revenir à l'eau et au terrain de départ.
    pub reset: bool,
}

/// Source, tuyau percé ou pompe, à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SourceRequest {
    /// Source existante.
    pub id: Option<EntityId>,
    /// Nom affiché.
    pub name: Option<String>,
    /// Place (m).
    pub position: Option<[f64; 3]>,
    /// Litres par seconde ; négatif : elle pompe.
    pub liters_per_second: Option<f32>,
    /// Rayon (m).
    pub radius: Option<f32>,
    /// En marche.
    pub open: Option<bool>,
    /// Pompe : cuve ou entité où elle rejette.
    pub into: Option<EntityId>,
    /// Jet : vitesse de sortie (m/s).
    pub jet: Option<[f32; 3]>,
    /// Cuve percée d'où sort le jet.
    pub from: Option<EntityId>,
    /// Liquide d'un jet.
    pub liquid: Option<String>,
    /// Température d'un jet (°C).
    pub celsius: Option<f32>,
}

/// Vanne, à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GateRequest {
    /// Vanne existante.
    pub id: Option<EntityId>,
    /// Nom affiché.
    pub name: Option<String>,
    /// Milieu du bas de la plaque (m).
    pub position: Option<[f64; 3]>,
    /// Rotation autour de la verticale (degrés) ; 0 : la plaque suit l'axe X.
    pub yaw: Option<f32>,
    /// Largeur (m).
    pub width: Option<f32>,
    /// Hauteur (m).
    pub height: Option<f32>,
    /// Ouverture, de 0 à 1.
    pub opening: Option<f32>,
}

/// Seau versé ou bu d'un coup.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpillRequest {
    /// Où (m).
    pub position: [f32; 3],
    /// Litres ; négatif : retirés.
    pub liters: f64,
    /// Rayon (m).
    #[serde(default = "SpillRequest::default_radius")]
    pub radius: f32,
    /// Liquide, si le sol est encore sec (défaut : eau).
    #[serde(default)]
    pub liquid: Option<String>,
    /// Vitesse à laquelle le seau est lancé (m/s).
    #[serde(default)]
    pub velocity: Option<[f32; 3]>,
}

impl SpillRequest {
    fn default_radius() -> f32 {
        0.5
    }
}

fn positive_or_zero(name: &str, value: f32) -> Result<f32, String> {
    if value.is_finite() && value >= 0.0 {
        Ok(value)
    } else {
        Err(format!(
            "« {name} » : nombre positif ou nul attendu, reçu {value}"
        ))
    }
}

fn known<T: se_ecs::component::Component + Clone>(
    world: &mut World,
    id: EntityId,
    component: &str,
    what: &str,
) -> Result<T, String> {
    let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
    world.get::<T>(entity).cloned().ok_or_else(|| {
        format!("l'entité {id} n'a pas de composant « {component} » : ce n'est pas {what}")
    })
}

fn batch(id: EntityId, commands: Vec<Command>, summary: String) -> Plan {
    Plan {
        command: Command::Batch {
            label: summary.clone(),
            commands,
        },
        id,
        summary,
    }
}

/// Case conseillée pour une étendue de ce côté.
fn cell_for(size: [f32; 2]) -> f32 {
    let wanted = size[0].max(size[1]) / AIM;
    CELLS
        .into_iter()
        .find(|c| *c >= wanted)
        .unwrap_or(CELLS[CELLS.len() - 1])
}

/// Prépare une étendue où un liquide coule sur le sol de la scène.
///
/// # Errors
/// Liquide inconnu, taille ou case refusée, entité introuvable.
pub fn flow_command(world: &mut World, request: FlowRequest) -> Result<Plan, String> {
    let library = library(world)?;
    let mut flow = match request.id {
        Some(id) => known::<LiquidFlow>(world, id, "LiquidFlow", "une étendue qui coule")?,
        None => LiquidFlow::new([100.0, 100.0], cell_for([100.0, 100.0])),
    };
    if let Some(size) = request.size {
        positive("size", &size)?;
        flow.size = size;
        if request.cell.is_none() && request.id.is_none() {
            flow.cell = cell_for(size);
        }
    }
    if let Some(cell) = request.cell {
        positive("cell", &[cell])?;
        flow.cell = cell;
    }
    if let Some(liquid) = &request.liquid {
        flow.liquid = liquid_id(&library, liquid)?;
    }
    if let Some(pools) = request.pools {
        for pool in &pools {
            finite(
                "pools",
                &[
                    pool.level,
                    pool.min[0],
                    pool.min[1],
                    pool.max[0],
                    pool.max[1],
                ],
            )?;
        }
        flow.pools = pools;
    }
    flow.edges = match request.edges {
        Some(EdgesRequest::All(edge)) => [edge; 4],
        Some(EdgesRequest::Each(edges)) => edges,
        None => flow.edges,
    };
    for edge in flow.edges {
        match edge {
            FlowEdge::Level(level) => finite("edges.level", &[level])?,
            FlowEdge::Swell(FlowSwell {
                level,
                height,
                period,
            }) => {
                finite("edges.swell.level", &[level])?;
                positive_or_zero("edges.swell.height", height)?;
                if !(1.0..=30.0).contains(&period) {
                    return Err(format!(
                        "« edges.swell.period » vaut {period} s : de 1 s (mare) à 30 s (longue houle), 8 s pour une mer"
                    ));
                }
                // La mer est déjà là, inutile d'attendre qu'elle entre.
                if request.id.is_none() && flow.pools.is_empty() {
                    let at = request.position.unwrap_or_default();
                    let half = flow.size.map(|s| f64::from(s) / 2.0);
                    flow.pools.push(FlowPool {
                        level,
                        min: [(at[0] - half[0]) as f32, (at[2] - half[1]) as f32],
                        max: [(at[0] + half[0]) as f32, (at[2] + half[1]) as f32],
                    });
                }
            }
            FlowEdge::Open | FlowEdge::Wall => {}
        }
    }
    if let Some(ground) = request.ground {
        flow.roughness = ground.roughness();
    }
    if let Some(v) = request.yield_stress {
        flow.yield_stress = positive_or_zero("yield_stress", v)?;
    }
    if let Some(v) = request.rain {
        flow.rain = positive_or_zero("rain", v)?;
    }
    if let Some(v) = request.absorption {
        flow.absorption = positive_or_zero("absorption", v)?;
    }
    if let Some(v) = request.erosion {
        flow.erosion = positive_or_zero("erosion", v)?;
        if v > 1e4 {
            return Err(format!(
                "« erosion » vaut {v} : de 0 (jamais) à 10000 ; 1 comme dans la réalité, 60 pour voir une heure en une minute"
            ));
        }
    }
    if let Some(soil) = &request.soil {
        flow.soil = match soil.trim() {
            "" | "auto" => None,
            soil => Some(soil_name(soil)?.to_owned()),
        };
    }
    // Les limites de taille et de case, avec leur message.
    FlowField::new(&flow, Vec3::ZERO)?;
    let value = json_of(&flow)?;
    let mut commands = Vec::new();
    let id = if let Some(id) = request.id {
        commands.push(set(id, "LiquidFlow", value));
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        if request.reset && world.get::<FlowField>(entity).is_some() {
            commands.push(Command::RemoveComponent {
                id,
                name: "FlowField".to_owned(),
            });
        }
        if request.reset {
            let mut worn = world.query_filtered::<&EntityId, se_ecs::query::With<TerrainWear>>();
            commands.extend(worn.iter(world).map(|id| Command::RemoveComponent {
                id: *id,
                name: TERRAIN_WEAR.to_owned(),
            }));
        }
        let name = request.name.as_deref();
        move_and_rename(world, id, request.position, name, &mut commands)?;
        id
    } else {
        let id = allocate(world);
        let position = request.position.unwrap_or_default();
        finite("position", &position.map(|v| v as f32))?;
        commands.push(create(
            id,
            json!({
                "Name": request.name.as_deref().unwrap_or("Liquide qui coule"),
                "Transform3d": { "translation": position },
                "LiquidFlow": value,
            }),
        ));
        id
    };
    let summary = format!(
        "étendue qui coule {id} : {} sur {} × {} m, cases de {} m",
        flow.liquid, flow.size[0], flow.size[1], flow.cell
    );
    Ok(batch(id, commands, summary))
}

/// Prépare une source ou une pompe.
///
/// # Errors
/// Débit ou rayon invalide, cible ou entité introuvable.
pub fn source_command(world: &mut World, request: SourceRequest) -> Result<Plan, String> {
    let mut source = match request.id {
        Some(id) => known::<LiquidSource>(world, id, "LiquidSource", "une source")?,
        None => LiquidSource::new(0.01),
    };
    if let Some(rate) = request.liters_per_second {
        finite("liters_per_second", &[rate])?;
        source.rate = rate / 1000.0;
    }
    if let Some(radius) = request.radius {
        source.radius = positive_or_zero("radius", radius)?;
    }
    source.open = request.open.unwrap_or(source.open);
    if let Some(into) = request.into {
        let entity = entity_by_id(world, into).map_err(|e| e.to_string())?;
        if world.get::<LiquidTank>(entity).is_none() && world.get::<Transform3d>(entity).is_none() {
            return Err(format!(
                "« into » : l'entité {into} n'est ni une cuve, ni un objet placé dans la scène"
            ));
        }
        source.into = Some(into);
    }
    if let Some(liquid) = &request.liquid {
        source.liquid = Some(liquid_id(&library(world)?, liquid)?);
    }
    if let Some(celsius) = request.celsius {
        if !(-273.0..=3000.0).contains(&celsius) {
            return Err(format!("« celsius » : {celsius} hors de −273 à 3 000 °C"));
        }
        source.celsius = Some(celsius);
    }
    let was_jet = source.jet.is_some();
    if let Some(jet) = request.jet {
        finite("jet", &jet)?;
        source.jet = Some(jet);
    }
    // « Verse du miel ici », sans plus : un filet qui tombe droit, pas une source de rivière.
    let pours = request.id.is_none() && request.liquid.is_some() && source.rate > 0.0;
    if pours && request.jet.is_none() && request.from.is_none() && request.into.is_none() {
        let rate = request.liters_per_second.map(|r| r / 1000.0);
        if let (Some(rate), None) = (rate, request.radius) {
            source.radius = (rate / (PI * GENTLE)).sqrt().max(THREAD);
        } else if request.radius.is_none() {
            source.radius = 0.01;
        }
        let hole = PI * source.radius * source.radius;
        let speed = rate.map_or(GENTLE, |rate| rate / hole.max(1e-8));
        source.jet = Some([0.0, -speed, 0.0]);
    }
    if request.id.is_none()
        && request.liters_per_second.is_none()
        && request.from.is_none()
        && let Some(jet) = source.jet
    {
        // Le débit d'un trou de cette taille à cette vitesse.
        let radius = request.radius.unwrap_or(0.01);
        source.rate = PI * radius * radius * Vec3::from(jet).length();
    }
    let mut position = request.position;
    if let Some(from) = request.from {
        let entity = entity_by_id(world, from).map_err(|e| e.to_string())?;
        let (Some(tank), Some(t)) = (
            world.get::<LiquidTank>(entity),
            world.get::<Transform3d>(entity),
        ) else {
            return Err(format!(
                "« from » : l'entité {from} n'est pas une cuve (LiquidTank), créez-la avec liquid_tank"
            ));
        };
        source.from = Some(from);
        let jet = source.jet.get_or_insert([1.0, 0.0, 0.0]);
        if request.id.is_none() && position.is_none() {
            // Au bas de la paroi que le jet traverse.
            let along = Vec3::new(jet[0], 0.0, jet[2]).normalize_or(Vec3::X);
            let half = Vec3::new(tank.size[0], 0.0, tank.size[2]) / 2.0 + 0.04;
            let out = (half.x / along.x.abs().max(1e-6)).min(half.z / along.z.abs().max(1e-6));
            let foot = Vec3::Y * 0.05 * tank.size[1] + along * out;
            position = Some((t.position() + foot.as_dvec3()).to_array());
        }
    }
    if source.jet.is_some() {
        if source.rate < 0.0 {
            return Err("un jet verse : « liters_per_second » doit être positif".to_owned());
        }
        if !was_jet && request.radius.is_none() && !pours {
            source.radius = 0.01;
        }
    }
    let value = json_of(&source)?;
    let mut commands = Vec::new();
    let id = if let Some(id) = request.id {
        commands.push(set(id, "LiquidSource", value));
        let name = request.name.as_deref();
        move_and_rename(world, id, position, name, &mut commands)?;
        id
    } else {
        let id = allocate(world);
        let position = position.unwrap_or_default();
        finite("position", &position.map(|v| v as f32))?;
        let default = match (source.rate < 0.0, source.from, source.jet) {
            (true, ..) => "Pompe",
            (_, Some(_), _) => "Fuite",
            (.., Some(_)) => "Jet",
            _ => "Source",
        };
        commands.push(create(
            id,
            json!({
                "Name": request.name.as_deref().unwrap_or(default),
                "Transform3d": { "translation": position },
                "LiquidSource": value,
            }),
        ));
        id
    };
    let liters = source.rate * 1000.0;
    let state = if source.open { "" } else { ", arrêtée" };
    let summary = if liters < 0.0 {
        format!("pompe {id} : {:.1} L/s{state}", -liters)
    } else {
        format!("source {id} : {liters:.1} L/s{state}")
    };
    Ok(batch(id, commands, summary))
}

/// Prépare une vanne : une plaque solide et visible, sous laquelle l'eau passe quand elle se
/// lève.
///
/// # Errors
/// Taille ou ouverture invalide, entité introuvable.
pub fn gate_command(world: &mut World, request: GateRequest) -> Result<Plan, String> {
    let mut gate = match request.id {
        Some(id) => known::<LiquidGate>(world, id, "LiquidGate", "une vanne")?,
        None => LiquidGate {
            width: 4.0,
            height: 3.0,
            opening: 0.0,
        },
    };
    let before = gate;
    if let Some(width) = request.width {
        positive("width", &[width])?;
        gate.width = width;
    }
    if let Some(height) = request.height {
        positive("height", &[height])?;
        gate.height = height;
    }
    if let Some(opening) = request.opening {
        if !(0.0..=1.0).contains(&opening) {
            return Err(format!(
                "« opening » : de 0 (fermée) à 1 (levée entièrement), reçu {opening}"
            ));
        }
        gate.opening = opening;
    }
    if let Some(yaw) = request.yaw {
        finite("yaw", &[yaw])?;
    }
    let value = json_of(&gate)?;
    let mut commands = Vec::new();
    let id = if let Some(id) = request.id {
        commands.push(set(id, "LiquidGate", value));
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        if request.position.is_some() || request.yaw.is_some() {
            let mut at = world
                .get::<Transform3d>(entity)
                .copied()
                .unwrap_or_default();
            if let Some(position) = request.position {
                finite("position", &position.map(|v| v as f32))?;
                at.set_position(position.into());
            }
            at.rotation.y = request.yaw.unwrap_or(at.rotation.y);
            commands.push(set(id, "Transform3d", json_of(&at)?));
        }
        if let Some(name) = &request.name {
            commands.push(set(id, "Name", json!(name)));
        }
        if (gate.width, gate.height) != (before.width, before.height) {
            for plate in plates_of(world, entity) {
                if let Some(plate) = world.get::<EntityId>(plate) {
                    commands.push(Command::DeleteEntity { id: *plate });
                }
            }
            let plate = allocate(world);
            commands.push(create(plate, plate_of(&gate, id)));
        }
        id
    } else {
        let id = allocate(world);
        let position = request.position.unwrap_or_default();
        finite("position", &position.map(|v| v as f32))?;
        commands.push(create(
            id,
            json!({
                "Name": request.name.as_deref().unwrap_or("Vanne"),
                "Transform3d": {
                    "translation": position,
                    "rotation": [0.0, request.yaw.unwrap_or(0.0), 0.0],
                },
                "LiquidGate": value,
            }),
        ));
        let plate = allocate(world);
        commands.push(create(plate, plate_of(&gate, id)));
        id
    };
    let summary = format!(
        "vanne {id} : {} × {} m, ouverte à {:.0} %",
        gate.width,
        gate.height,
        gate.opening * 100.0
    );
    Ok(batch(id, commands, summary))
}

fn plate_of(gate: &LiquidGate, id: EntityId) -> Value {
    let local = json!({
        "translation": [0.0, plate_height(gate), 0.0],
        "scale": [gate.width, gate.height, PLATE],
    });
    json!({
        "Name": PLATE_NAME,
        "Parent": { "id": id, "local": local },
        "Transform3d": local,
        "Model3d": { "model": "@cube", "tint": [0.32, 0.36, 0.4, 1.0] },
        "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
    })
}

/// Hauteur du milieu de la plaque au-dessus du bas de la vanne.
pub(crate) fn plate_height(gate: &LiquidGate) -> f32 {
    gate.height * (0.5 + gate.opening.clamp(0.0, 1.0))
}

pub(crate) fn plates_of(world: &World, gate: Entity) -> Vec<Entity> {
    se_ecs::children_of(world, gate)
        .into_iter()
        .filter(|c| {
            world
                .get::<se_ecs::Name>(*c)
                .is_some_and(|n| n.0 == PLATE_NAME)
        })
        .collect()
}

/// Verse un volume d'un coup dans l'étendue sous ce point ; sur un sol sec, en crée une.
///
/// # Errors
/// Volume invalide, liquide inconnu ou différent de celui qui est là.
pub fn spill_command(world: &mut World, request: &SpillRequest) -> Result<Plan, String> {
    finite("position", &request.position)?;
    positive_or_zero("radius", request.radius)?;
    if !request.liters.is_finite() || request.liters == 0.0 {
        return Err("« liters » : un volume non nul est attendu".to_owned());
    }
    let library = library(world)?;
    let wanted = match &request.liquid {
        Some(name) => Some(liquid_id(&library, name)?),
        None => None,
    };
    let at = Vec3::from(request.position);
    let mut query = world.query::<(&EntityId, &LiquidFlow, &FlowField, Option<&LiquidDrops>)>();
    let mut other = None;
    let mut found: Option<(EntityId, String, FlowField)> = None;
    for (id, flow, field, drops) in query.iter(world) {
        if field.view().cell_at(at).is_none() {
            continue;
        }
        // Un autre liquide de la même étendue, mais pas à cet endroit : chacun garde la sienne.
        let holds = field.grid().volume() > 0.0 || drops.is_some_and(|d| !d.is_empty());
        // En pause, le sol n'est pas encore relevé : les gouttes déjà versées disent où elle est.
        let known = field.is_ready()
            || field.grid().volume() == 0.0
                && drops.is_some_and(|d| {
                    d.drops.iter().all(|p| {
                        let across = (p.at - at).with_y(0.0).length();
                        across > request.radius + p.volume.cbrt()
                    })
                });
        let elsewhere = known && holds && !wet_near(field, at, request.radius);
        let liquid = wanted
            .as_deref()
            .unwrap_or(if elsewhere { "water" } else { &flow.liquid });
        if liquid != flow.liquid {
            if !elsewhere {
                other = Some((*id, flow.liquid.clone()));
            }
        } else if found.as_ref().is_none_or(|f| *id < f.0) {
            found = Some((*id, flow.liquid.clone(), field.clone()));
        }
    }
    let volume = request.liters / 1000.0;
    if (0.0..=MOST_THROWN).contains(&volume)
        && let Some(plan) = throw(world, request, &found, wanted.as_deref())?
    {
        return Ok(plan);
    }
    if let Some((id, liquid, mut field)) = found {
        let moved = field.pour(at, request.radius, volume) * 1000.0;
        let summary = if moved < 0.0 {
            format!("{:.1} L de {liquid} retirés de l'étendue {id}", -moved)
        } else {
            format!("{moved:.1} L de {liquid} versés dans l'étendue {id}")
        };
        let commands = vec![set(id, "FlowField", json_of(&field)?)];
        return Ok(batch(id, commands, summary));
    }
    if let Some((id, liquid)) = other {
        return Err(format!(
            "l'étendue {id} contient « {liquid} » : deux liquides ne se mélangent pas dans une même étendue"
        ));
    }
    if volume < 0.0 {
        return Err("rien à retirer ici : aucune étendue qui coule sous ce point".to_owned());
    }
    let mut flow = LiquidFlow::new([SPILL; 2], 0.1);
    flow.liquid = wanted.unwrap_or(flow.liquid);
    let mut field = FlowField::new(&flow, at)?;
    field.pour(at, request.radius, volume);
    let id = allocate(world);
    let entity = json!({
        "Name": "Liquide versé",
        "Transform3d": { "translation": request.position },
        "LiquidFlow": json_of(&flow)?,
        "FlowField": json_of(&field)?,
    });
    let summary = format!(
        "{:.1} L de {} versés sur le sol (étendue {id})",
        request.liters, flow.liquid
    );
    Ok(batch(id, vec![create(id, entity)], summary))
}

/// `true` si l'étendue porte du liquide à cet endroit, ou au bord de ce rayon.
fn wet_near(field: &FlowField, at: Vec3, radius: f32) -> bool {
    let around = [Vec3::ZERO, Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z];
    around.iter().any(|way| {
        (field.view().cell_at(at + *way * radius))
            .is_some_and(|(x, z)| field.grid().depth(x, z) > 0.001)
    })
}

/// Vitesse d'un filet versé sans autre précision (m/s).
const GENTLE: f32 = 0.4;
/// Rayon du plus fin des filets choisis (m).
const THREAD: f32 = 0.003;
/// Sur un sol sec, un liquide aussi peu abondant (m³) ou aussi épais (Pa·s) garde sa vraie forme
/// au lieu de devenir une nappe de cases de 10 cm.
const CUPFUL: f64 = 0.005;
const THICK: f32 = 0.1;

/// Volume versé en gouttes au plus (m³) : au-delà, il arrive droit au sol.
const MOST_THROWN: f64 = 0.06;
/// Au-dessus de cette hauteur (m), un seau versé tombe en gouttes.
const HELD: f32 = 0.3;

/// Seau tenu en l'air, au-dessus d'une cuve, ou lancé : il tombe en gouttes, portées par la cuve ou
/// l'étendue qui se trouve dessous. `None` : au ras du sol, il se verse d'un coup.
fn throw(
    world: &mut World,
    request: &SpillRequest,
    found: &Option<(EntityId, String, FlowField)>,
    wanted: Option<&str>,
) -> Result<Option<Plan>, String> {
    let mut at = Vec3::from(request.position);
    let velocity = Vec3::from(request.velocity.unwrap_or_default());
    finite("velocity", &velocity.to_array())?;
    let mut tanks = world.query::<(&EntityId, &LiquidTank, &Transform3d)>();
    let tank = tanks
        .iter(world)
        .filter(|(_, tank, t)| {
            let local = at - t.translation;
            local.x.abs() <= tank.size[0] / 2.0
                && local.z.abs() <= tank.size[2] / 2.0
                && local.y >= 0.0
        })
        .map(|(id, ..)| *id)
        .min();
    let ground = match found {
        Some((_, _, field)) if field.is_ready() => field
            .view()
            .cell_at(at)
            .map(|(x, z)| field.view().origin().y + field.grid().surface(x, z)),
        _ => world.get_resource::<se_physics::Physics3d>().and_then(|p| {
            let below = se_physics::QueryFilter3d::fixed();
            Some(p.ground_below(at, 200.0, &below)?.point.y)
        }),
    };
    let low = ground.is_none_or(|g| at.y - g < HELD);
    let volume = request.liters / 1000.0;
    if tank.is_none() && request.velocity.is_none() && low {
        let Some(ground) = ground.filter(|_| found.is_none()) else {
            return Ok(None);
        };
        let name = wanted.unwrap_or("water");
        let library = library(world)?;
        let material = library.material(name).map_err(|e| e.to_string())?;
        let thick = material
            .value(Property::Viscosity)
            .is_some_and(|v| v as f32 > THICK);
        if volume > CUPFUL && !thick {
            return Ok(None);
        }
        // La boule de liquide part posée sur le sol, pas à moitié dedans.
        let ball = (volume as f32 * 0.75 / PI).cbrt();
        at.y = at.y.max(ground + ball);
    }
    let liquid = wanted.map_or_else(
        || {
            let here = found.as_ref().filter(|_| tank.is_none());
            here.map_or_else(|| "water".to_owned(), |f| f.1.clone())
        },
        str::to_owned,
    );
    let holder = tank.or_else(|| found.as_ref().map(|f| f.0));
    let existing = holder
        .and_then(|id| entity_by_id(world, id).ok())
        .and_then(|e| world.get::<LiquidDrops>(e).cloned());
    if existing
        .as_ref()
        .is_some_and(|d| d.liquid != liquid && !d.is_empty())
    {
        return Ok(None);
    }
    let mut drops = existing
        .filter(|d| d.liquid == liquid)
        .unwrap_or_else(|| LiquidDrops::new(&liquid));
    drops.spill(at, volume, velocity);
    let summary = format!(
        "{:.1} L de {liquid} lâchés à {:.1} m de haut",
        request.liters, at.y
    );
    if let Some(id) = holder {
        let commands = vec![set(id, "LiquidDrops", json_of(&drops)?)];
        return Ok(Some(batch(id, commands, summary)));
    }
    // Le sol sec dessous devient une étendue, où l'eau s'étalera.
    let mut flow = LiquidFlow::new([SPILL; 2], 0.1);
    flow.liquid.clone_from(&liquid);
    let mut place = at;
    place.y = ground.unwrap_or(at.y);
    let id = allocate(world);
    let entity = json!({
        "Name": "Liquide versé",
        "Transform3d": { "translation": place.to_array() },
        "LiquidFlow": json_of(&flow)?,
        "LiquidDrops": json_of(&drops)?,
    });
    Ok(Some(batch(id, vec![create(id, entity)], summary)))
}

/// Liquide en gouttes : ce que chaque entité a lâché et qui n'est pas encore arrivé.
pub fn describe_drops(world: &mut World, only: Option<EntityId>) -> Value {
    let mut query = world.query::<(&EntityId, &LiquidDrops)>();
    let mut found: Vec<(EntityId, Value)> = query
        .iter(world)
        .filter(|(id, d)| !d.is_empty() && only.is_none_or(|o| o == **id))
        .map(|(id, d)| {
            let mut state = json!({
                "id": id.0,
                "liquid": d.liquid,
                "liters": d.volume() * 1000.0,
                "count": d.count(),
                "at_rest": d.is_asleep(),
            });
            if let Some((seconds, cells)) = d.flowing_cost() {
                state["full_flow"] = json!({ "cells": cells, "ms_per_tick": seconds * 1000.0 });
            }
            (*id, state)
        })
        .collect();
    found.sort_by_key(|(id, _)| *id);
    found.into_iter().map(|(_, state)| state).collect()
}

/// Ce que coûte le calcul complet des liquides de la scène, tel que mesuré au
/// dernier tick : il tourne sur ses propres fils, à côté de l'image.
///
/// `tick` : durée d'un tick de logique (s), pour ramener le coût à une image.
pub fn describe_cost(world: &mut World, tick: f32) -> Value {
    let mut query = world.query::<(Option<&EntityId>, &LiquidDrops)>();
    let (mut pours, mut falls, mut resting, mut cells) = (0_u32, 0_u32, 0_u32, 0_usize);
    let (mut total, mut longest) = (0.0_f32, 0.0_f32);
    for (id, drops) in query.iter(world) {
        let Some((seconds, count)) = drops.flowing_cost() else {
            continue;
        };
        if drops.is_asleep() {
            resting += 1;
            continue;
        }
        // Une chute née d'une nappe n'a pas d'identifiant : c'est l'eau de la nappe.
        if id.is_some() {
            pours += 1;
        } else {
            falls += 1;
        }
        cells += count;
        total += seconds;
        longest = longest.max(seconds);
    }
    let images = (tick * IMAGES_PER_SECOND).max(1.0);
    json!({
        "pours": pours,
        "sheet_falls": falls,
        "at_rest": resting,
        "cells": cells,
        "ms_per_tick": total * 1000.0,
        "ms_per_image_at_60_fps": total * 1000.0 / images,
        "longest_ms": longest * 1000.0,
        "tick_ms": tick * 1000.0,
        "late": longest > tick,
    })
}

/// Mesure les étendues qui coulent, et l'eau en des points choisis.
pub fn describe_flows(world: &mut World, only: Option<EntityId>, points: &[[f32; 3]]) -> Value {
    let mut query = world.query::<(Option<&EntityId>, &LiquidFlow, &FlowField)>();
    let mut flows: Vec<(Option<EntityId>, Value)> = query
        .iter(world)
        .filter(|(id, ..)| only.is_none() || id.copied() == only)
        .map(|(id, flow, field)| {
            let grid = field.grid();
            let ([w, h], cell) = (grid.size(), grid.cell());
            let (mut wet, mut deepest, mut fastest) = (0_u32, 0.0_f32, 0.0_f32);
            for z in 0..h {
                for x in 0..w {
                    let depth = grid.depth(x, z);
                    if depth > 0.001 {
                        wet += 1;
                        deepest = deepest.max(depth);
                        let [u, v] = grid.velocity(x, z);
                        fastest = fastest.max(u.hypot(v));
                    }
                }
            }
            let ledger = grid.ledger();
            let value = json!({
                "id": id,
                "liquid": flow.liquid,
                "cubic_meters": grid.volume(),
                "wet_square_meters": f64::from(wet) * f64::from(cell) * f64::from(cell),
                "deepest_meters": deepest,
                "fastest_meters_per_second": fastest,
                "poured_cubic_meters": ledger.added,
                "removed_cubic_meters": ledger.removed,
                "left_by_edges_cubic_meters": ledger.left,
                "exchanged_with_sea_cubic_meters": ledger.exchanged,
                "lost_cubic_meters": grid.drift(),
            });
            let mut value = value;
            if flow.erosion > 0.0 {
                let silt = field.silt();
                value["erosion"] = json!({
                    "in_water_cubic_meters": silt.afloat,
                    "left_by_edges_cubic_meters": silt.gone,
                });
            }
            (id.copied(), value)
        })
        .collect();
    flows.sort_by_key(|f| f.0);
    let basins = world.get_resource::<Basins>();
    let points: Vec<Value> = points
        .iter()
        .map(|p| {
            let at = Vec3::from(*p);
            let found = basins.and_then(|b| b.surface_at(at));
            json!({
                "position": p,
                "wet": found.is_some_and(|s| s.surface > at.y),
                "surface": found.map(|s| s.surface),
                "depth": found.map(|s| s.depth()),
                "velocity": found.map(|s| s.velocity.to_array()),
            })
        })
        .collect();
    let mut worn = world.query::<(Option<&EntityId>, &TerrainWear)>();
    let grounds: Vec<Value> = worn
        .iter(world)
        .map(|(id, wear)| {
            let (deepest, highest) = wear.extremes();
            json!({
                "id": id,
                "dug_cubic_meters": wear.dug(),
                "deposited_cubic_meters": wear.balance() + wear.dug(),
                "deepest_meters": -deepest,
                "highest_meters": highest,
            })
        })
        .collect();
    let flows: Vec<Value> = flows.into_iter().map(|f| f.1).collect();
    json!({ "flows": flows, "worn_grounds": grounds, "points": points })
}
