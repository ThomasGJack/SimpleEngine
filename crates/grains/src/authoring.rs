//! Créer, creuser et mesurer les sols meubles. Les mêmes demandes servent au MCP et à l'éditeur.

use std::f32::consts::PI;

use glam::{DVec3, IVec2, Vec2};
use se_command::{Command, EntityId, IdAllocator, entity_by_id};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{LooseGround, Mound, SoilKind, Transform3d};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::felt::describe_felt;
use crate::field::{GroundBed, columns};
use crate::soil::Soil;

/// Colonnes d'un sol, au plus : un carré de 120 m à 10 cm.
const MOST_COLUMNS: f32 = 1_500_000.0;
/// Finesses proposées (m).
const CELLS: [f32; 6] = [0.05, 0.1, 0.2, 0.4, 0.8, 1.6];
/// Distance en hauteur à laquelle un sol est encore « sous » un point (m).
const UNDER: f64 = 20.0;

/// Commande prête à exécuter.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Lot annulable en une fois.
    pub command: Command,
    /// Sol créé ou modifié.
    pub id: EntityId,
    /// Phrase pour l'historique.
    pub summary: String,
}

/// Sol à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GroundRequest {
    /// Sol existant.
    pub id: Option<EntityId>,
    /// Nom affiché.
    pub name: Option<String>,
    /// Centre (m).
    pub position: Option<[f64; 3]>,
    /// Taille X, Z (m).
    pub size: Option<[f32; 2]>,
    /// `sand`, `snow` ou `mud`, ou leur nom français.
    pub soil: Option<String>,
    /// Épaisseur (m).
    pub depth: Option<f32>,
    /// Finesse (m).
    pub cell: Option<f32>,
    /// Bosses et creux du départ.
    pub mounds: Option<Vec<Mound>>,
    /// Revenir au sol de départ.
    pub reset: bool,
}

/// Ce qu'on fait à un sol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shaping {
    /// Dune posée à cet endroit.
    Dune,
    /// Trou creusé à la pelle, la matière en tas à côté.
    Hole,
    /// Matière versée en tas.
    Heap,
}

/// Dune, trou ou tas.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeRequest {
    /// Forme.
    pub shape: Shaping,
    /// Endroit (m). Sans sol meuble à cet endroit, un petit sol est créé.
    pub position: [f64; 3],
    /// Matière du sol créé ; sable sinon.
    #[serde(default)]
    pub soil: Option<String>,
    /// Demi-largeurs X, Z (m).
    #[serde(default)]
    pub radius: Option<[f32; 2]>,
    /// Hauteur d'une dune, profondeur d'un trou (m).
    #[serde(default)]
    pub height: Option<f32>,
    /// Litres versés en tas.
    #[serde(default)]
    pub liters: Option<f32>,
    /// Rotation d'une dune (degrés).
    #[serde(default)]
    pub yaw: f32,
    /// Trou : `false` emporte la matière au lieu de la laisser à côté.
    #[serde(default = "yes")]
    pub leave: bool,
}

fn yes() -> bool {
    true
}

pub(crate) fn soil_of(name: &str) -> Result<SoilKind, String> {
    match name.trim().to_lowercase().as_str() {
        "sable" => Ok(SoilKind::Sand),
        "neige" => Ok(SoilKind::Snow),
        "boue" => Ok(SoilKind::Mud),
        other => SoilKind::parse(other),
    }
}

/// Finesse la plus petite qui garde un calcul léger.
fn fitting_cell(size: [f32; 2]) -> f32 {
    let area = size[0] * size[1];
    CELLS
        .into_iter()
        .find(|c| area / (c * c) <= MOST_COLUMNS * 0.25)
        .unwrap_or(CELLS[5])
}

fn usual_depth(soil: SoilKind) -> f32 {
    match soil {
        SoilKind::Sand => 0.4,
        SoilKind::Snow => 0.3,
        SoilKind::Mud => 0.15,
    }
}

fn check(ground: &LooseGround) -> Result<(), String> {
    let within = |name: &str, v: f32, low: f32, high: f32| {
        (v.is_finite() && (low..=high).contains(&v))
            .then_some(())
            .ok_or_else(|| format!("« {name} » : {v}, attendu de {low} à {high}"))
    };
    for side in ground.size {
        within("size", side, 0.2, 2000.0)?;
    }
    within("depth", ground.depth, 0.0, 20.0)?;
    within("cell", ground.cell, 0.02, 2.0)?;
    for m in &ground.mounds {
        within("mounds.height", m.height, -20.0, 50.0)?;
        within("mounds.yaw", m.yaw, -3600.0, 3600.0)?;
        for v in m.at.iter().chain(&m.radius) {
            within("mounds", *v, -2000.0, 2000.0)?;
        }
    }
    let count = ground.size[0] * ground.size[1] / (ground.cell * ground.cell);
    if count > MOST_COLUMNS {
        return Err(format!(
            "{count:.0} colonnes, {MOST_COLUMNS:.0} au plus : agrandissez « cell » ({}) ou \
             réduisez « size »",
            fitting_cell(ground.size)
        ));
    }
    Ok(())
}

fn json_of(value: &impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn set(id: EntityId, name: &str, value: Value) -> Command {
    Command::SetComponent {
        id,
        name: name.to_owned(),
        value,
    }
}

fn place(position: [f64; 3]) -> Result<Transform3d, String> {
    if !position.iter().all(|v| v.is_finite()) {
        return Err("« position » : trois nombres attendus".to_owned());
    }
    Ok(Transform3d::at(position.into()))
}

fn create(
    world: &mut World,
    name: &str,
    at: [f64; 3],
    ground: &LooseGround,
) -> Result<(EntityId, Command), String> {
    let id = world
        .get_resource_or_insert_with(IdAllocator::default)
        .allocate();
    let components = [
        ("Name".to_owned(), json!(name)),
        ("Transform3d".to_owned(), json_of(&place(at)?)?),
        ("LooseGround".to_owned(), json_of(ground)?),
    ];
    Ok((
        id,
        Command::CreateEntity {
            id: Some(id),
            components: components.into_iter().collect(),
            scene_order: None,
        },
    ))
}

/// Prépare la création ou la modification d'un sol meuble.
///
/// # Errors
/// Matière inconnue, taille hors limites, entité introuvable ou qui n'est pas un sol meuble.
pub fn ground_command(world: &mut World, request: GroundRequest) -> Result<Plan, String> {
    let known = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            let ground = world.get::<LooseGround>(entity).cloned();
            Some((
                id,
                entity,
                ground.ok_or_else(|| {
                    format!("l'entité {} n'est pas un sol meuble (`loose_ground`)", id.0)
                })?,
            ))
        }
        None => None,
    };
    let fresh = known.is_none();
    let mut ground = known.as_ref().map_or_else(
        || LooseGround::new(SoilKind::Sand, [20.0, 20.0]),
        |k| k.2.clone(),
    );
    if let Some(soil) = &request.soil {
        ground.soil = soil_of(soil)?;
    }
    if let Some(size) = request.size {
        ground.size = size;
    }
    match request.depth {
        Some(depth) => ground.depth = depth,
        None if fresh => ground.depth = usual_depth(ground.soil),
        None => {}
    }
    match request.cell {
        Some(cell) => ground.cell = cell,
        None if fresh => ground.cell = fitting_cell(ground.size),
        None => {}
    }
    if let Some(mounds) = request.mounds {
        ground.mounds = mounds;
    }
    check(&ground)?;
    let what = match ground.soil {
        SoilKind::Sand => "sable",
        SoilKind::Snow => "neige",
        SoilKind::Mud => "boue",
    };
    let size = format!("{} × {} m", ground.size[0], ground.size[1]);
    let Some((id, entity, _)) = known else {
        let name = request.name.as_deref().unwrap_or(match ground.soil {
            SoilKind::Sand => "Sable",
            SoilKind::Snow => "Neige",
            SoilKind::Mud => "Boue",
        });
        let (id, command) = create(world, name, request.position.unwrap_or_default(), &ground)?;
        return Ok(Plan {
            command,
            id,
            summary: format!("sol de {what}, {size}"),
        });
    };
    let mut commands = vec![set(id, "LooseGround", json_of(&ground)?)];
    if let Some(position) = request.position {
        let mut t = world
            .get::<Transform3d>(entity)
            .copied()
            .unwrap_or_default();
        t.set_position(place(position)?.position());
        commands.push(set(id, "Transform3d", json_of(&t)?));
    }
    if let Some(name) = &request.name {
        commands.push(set(id, "Name", json!(name)));
    }
    if request.reset && world.get::<GroundBed>(entity).is_some() {
        commands.push(Command::RemoveComponent {
            id,
            name: "GroundBed".to_owned(),
        });
    }
    let summary = format!("sol de {what} réglé, {size}");
    Ok(Plan {
        command: Command::Batch {
            label: summary.clone(),
            commands,
        },
        id,
        summary,
    })
}

/// Sol meuble sous `at`, le plus proche en hauteur, avec son relief du moment.
fn under(world: &mut World, at: DVec3) -> Option<(EntityId, GroundBed)> {
    let mut found = world.query::<(&EntityId, &LooseGround, &Transform3d, Option<&GroundBed>)>();
    found
        .iter(world)
        .filter_map(|(id, ground, t, bed)| {
            let half = Vec2::from(ground.size) * 0.5;
            let d = at - t.position();
            let inside = d.x.abs() <= half.x.into() && d.z.abs() <= half.y.into();
            if !inside {
                return None;
            }
            let bed = bed.cloned();
            let bed = bed.unwrap_or_else(|| GroundBed::new(ground, t.position()));
            let away = (bed.height(at)? - at.y).abs();
            (away < UNDER).then_some((away, *id, bed))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.0.cmp(&b.1.0)))
        .map(|(_, id, bed)| (id, bed))
}

/// Prépare une dune, un trou ou un tas.
///
/// # Errors
/// Taille hors limites, trou là où il n'y a pas de matière.
pub fn shape_command(world: &mut World, request: &ShapeRequest) -> Result<Plan, String> {
    let at = place(request.position)?.position();
    let small = |usual: [f32; 2]| request.radius.unwrap_or(usual);
    let radius = match request.shape {
        Shaping::Dune => small([5.0, 3.5]),
        Shaping::Hole => small([0.4, 0.4]),
        Shaping::Heap => small([0.3, 0.3]),
    };
    if !radius.iter().all(|r| (0.05..=500.0).contains(r)) {
        return Err(format!("« radius » : {radius:?}, attendu de 0,05 à 500 m"));
    }
    let around = radius[0].min(radius[1]);
    let height = request.height.unwrap_or(match request.shape {
        // Une dune plus raide que son talus s'éboulerait aussitôt.
        Shaping::Dune => 0.35 * around,
        _ => around,
    });
    if !(0.01..=50.0).contains(&height) {
        return Err(format!("« height » : {height}, attendu de 0,01 à 50 m"));
    }
    let liters = request
        .liters
        .unwrap_or(PI / 3.0 * around * around * height * 1000.0);
    if !(0.0..=1e8).contains(&liters) {
        return Err(format!("« liters » : {liters}, attendu de 0 à 100 000 000"));
    }
    let Some((id, mut ground)) = under(world, at) else {
        return on_bare_ground(world, request, radius, height, liters);
    };
    let middle = ground.local(at);
    let bed = &mut ground.bed;
    let summary = match request.shape {
        Shaping::Dune => {
            let mound = Mound {
                at: [0.0, 0.0],
                radius,
                height,
                yaw: request.yaw,
            };
            let volume = bed.raise(middle, &mound);
            format!("dune de {height} m, {volume:.1} m³")
        }
        Shaping::Heap => {
            let poured = bed.pour(middle, around, liters * 1e-3);
            format!("{:.0} L versés", poured * 1000.0)
        }
        Shaping::Hole => {
            let Some(top) = bed.height(middle) else {
                return Err("le trou déborde du sol meuble".to_owned());
            };
            let taken = bed.dig(middle, around, top - height, f32::MAX.min(1e4));
            if taken <= 0.0 {
                return Err("rien à creuser ici : le sol meuble est à nu".to_owned());
            }
            if request.leave {
                // La pelle jette à côté, au-delà du bord qui s'éboulera.
                let aside = middle + Vec2::X * (2.0 * around + height + 0.2);
                let left = taken - bed.pour(aside, 0.6 * around + 0.2, taken);
                if left > 0.0 {
                    bed.pour(middle - Vec2::X * (2.0 * around + height), around, left);
                }
            }
            format!("trou de {:.0} L", taken * 1000.0)
        }
    };
    Ok(Plan {
        command: set(id, "GroundBed", json_of(&ground)?),
        id,
        summary,
    })
}

/// Aucun sol meuble ici : une dune ou un tas en crée un à sa taille.
fn on_bare_ground(
    world: &mut World,
    request: &ShapeRequest,
    radius: [f32; 2],
    height: f32,
    liters: f32,
) -> Result<Plan, String> {
    let soil = request
        .soil
        .as_deref()
        .map_or(Ok(SoilKind::Sand), soil_of)?;
    let (radius, height) = match request.shape {
        Shaping::Hole => {
            return Err(
                "aucun sol meuble ici : créez-en un avec `loose_ground` avant de le creuser"
                    .to_owned(),
            );
        }
        Shaping::Dune => (radius, height),
        Shaping::Heap => {
            // Cône au talus, un peu plus large que haut.
            let talus = Soil::of(soil).talus.max(0.2);
            let wide = (3.0 * liters * 1e-3 / (PI * talus)).cbrt().max(0.1);
            ([1.25 * wide; 2], 0.75 * talus * wide)
        }
    };
    let wide = 2.6 * radius[0].max(radius[1]) + 2.0;
    let mut ground = LooseGround::new(soil, [wide, wide]);
    ground.depth = 0.0;
    ground.cell = fitting_cell(ground.size);
    ground.mounds.push(Mound {
        at: [0.0, 0.0],
        radius,
        height,
        yaw: request.yaw,
    });
    check(&ground)?;
    let name = if request.shape == Shaping::Dune {
        "Dune"
    } else {
        "Tas"
    };
    let (id, command) = create(world, name, request.position, &ground)?;
    Ok(Plan {
        command,
        id,
        summary: format!("{} de {height:.2} m", name.to_lowercase()),
    })
}

/// Mesure les sols meubles : masse, volume, relief, et la surface à chacun des `points`.
pub fn describe(world: &mut World, only: Option<EntityId>, points: &[[f64; 3]]) -> Value {
    let mut found = world.query::<(Entity, &EntityId, &LooseGround, Option<&GroundBed>)>();
    let mut out = Vec::new();
    let mut read = vec![Value::Null; points.len()];
    for (_, id, spec, bed) in found.iter(world) {
        if only.is_some_and(|o| o != *id) {
            continue;
        }
        let Some(ground) = bed else {
            out.push(json!({ "id": id, "soil": spec.soil, "size": spec.size,
                "note": "pas encore calculé : avancez le jeu avec `step`" }));
            continue;
        };
        let relief = &ground.bed;
        let (mut high, mut low, mut covered) = (f32::MIN, f32::MAX, 0u32);
        let mut deepest = 0.0f32;
        for c in columns(relief.size()) {
            let (Some(s), Some(top)) = (relief.stack(c), relief.top(c)) else {
                continue;
            };
            deepest = deepest.max(f32::from(s.sunk) * 1e-4);
            if s.deep() > 0.003 {
                covered += 1;
                high = high.max(top);
                low = low.min(top);
            }
        }
        let area = relief.cell() * relief.cell();
        out.push(json!({
            "id": id,
            "soil": spec.soil,
            "size": spec.size,
            "cell": relief.cell(),
            "mass_kg": relief.mass(),
            "covered_m2": covered as f32 * area,
            "highest": if covered > 0 { json!(ground.corner.y + f64::from(high)) } else { Value::Null },
            "lowest": if covered > 0 { json!(ground.corner.y + f64::from(low)) } else { Value::Null },
            "deepest_print": deepest,
            "moving": relief.is_moving(),
        }));
        for (point, slot) in points.iter().zip(&mut read) {
            let p = DVec3::from(*point);
            let c: IVec2 = relief.column(ground.local(p));
            if let (Some(height), Some(s)) = (ground.height(p), relief.stack(c)) {
                *slot = json!({
                    "id": id,
                    "height": height,
                    "deep": s.deep(),
                    "pressed": f32::from(s.sunk) * 1e-4,
                    "slope_degrees": relief.slope(c).atan().to_degrees(),
                });
            }
        }
    }
    json!({ "grounds": out, "points": read, "felt": describe_felt(world, None) })
}
