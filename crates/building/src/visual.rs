//! Affichage des objets du monde modifiable : chaque objet reçoit un [`Transform3d`] et un
//! [`Model3d`] (cube unité `models/building/cube.glb` mis à l'échelle et teinté), recalculés
//! à partir de ses composants. Les arbres et les souches sont ceux de `se_tree`. Le rendu 3D, la réplication et la capture MCP les voient
//! comme n'importe quelle entité 3D ; ils ne sont pas persistés (dérivés des données).

use glam::Vec3;
use se_destruction::StructurePart;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Model3d, Transform3d};
use se_nav::{NavObstacle, ObstacleShape};
use se_physics::{Collider3d, ColliderShape3d, CollisionLayer};
use se_tree::{Piece, Recipe, Shape};

use crate::catalog;
use crate::components::{
    BuildPiece, Door, Furniture, GroundEdit, PieceKind, Plant, PlantStage, Property, Tree,
    TreeState,
};
use crate::grid::{Axis, CELL_SIZE, Edge, FOUNDATION_HEIGHT, LEVEL_HEIGHT, Side, surface_height};

/// Modèle utilisé par tous les objets (cube de 1 m centré sur l'origine).
pub const CUBE_MODEL: &str = "models/building/cube.glb";

/// Pose et teinte d'affichage d'un objet, ou `None` s'il n'est pas visible (clé, registre).
#[must_use]
pub fn visual_of(world: &World, entity: Entity) -> Option<(Transform3d, [f32; 4])> {
    let e = world.get_entity(entity).ok()?;
    if let Some(p) = e.get::<BuildPiece>() {
        let open = e.get::<Door>().is_some_and(|d| d.open);
        return Some(piece_visual(p, open));
    }
    if let Some(f) = e.get::<Furniture>() {
        let spec = catalog::furniture(&f.kind);
        let (w, d, h) = spec.map_or((1.0, 1.0, 1.0), |s| (s.width, s.depth, s.height));
        let color = spec.map_or([0.7, 0.7, 0.7, 1.0], |s| s.color);
        return Some((
            pose(
                Vec3::new(f.position[0], f.position[1] + h * 0.5, f.position[2]),
                Vec3::new(0.0, f.rotation, 0.0),
                Vec3::new(w, h, d),
            ),
            color,
        ));
    }
    if let Some(p) = e.get::<Plant>() {
        let (s, h, color) = match p.stage {
            PlantStage::Seed => (0.15, 0.08, [0.45, 0.32, 0.18, 1.0]),
            PlantStage::Sprout => (0.3, 0.35, [0.35, 0.75, 0.3, 1.0]),
            PlantStage::Mature => (0.45, 0.6, [0.95, 0.55, 0.15, 1.0]),
        };
        return Some((
            pose(Vec3::new(p.x, h * 0.5, p.z), Vec3::ZERO, Vec3::new(s, h, s)),
            color,
        ));
    }
    if let Some(t) = e.get::<Tree>() {
        return Some((
            pose(Vec3::new(t.x, 0.0, t.z), Vec3::ZERO, Vec3::ONE),
            [1.0; 4],
        ));
    }
    if let Some(g) = e.get::<GroundEdit>() {
        let color = if g.depth > 0.0 {
            [0.25, 0.17, 0.1, 1.0]
        } else {
            [0.6, 0.5, 0.35, 1.0]
        };
        return Some((
            pose(
                Vec3::new(g.x, 0.02, g.z),
                Vec3::new(0.0, 45.0, 0.0),
                Vec3::new(g.radius * 1.5, 0.04, g.radius * 1.5),
            ),
            color,
        ));
    }
    if let Some(p) = e.get::<Property>() {
        let x0 = p.min[0] as f32 * CELL_SIZE;
        let z0 = p.min[1] as f32 * CELL_SIZE;
        let x1 = (p.max[0] + 1) as f32 * CELL_SIZE;
        let z1 = (p.max[1] + 1) as f32 * CELL_SIZE;
        let color = if p.owner.is_some() {
            [0.55, 0.7, 0.4, 1.0]
        } else {
            [0.6, 0.6, 0.55, 1.0]
        };
        return Some((
            pose(
                Vec3::new((x0 + x1) * 0.5, 0.005, (z0 + z1) * 0.5),
                Vec3::ZERO,
                Vec3::new(x1 - x0 - 0.3, 0.01, z1 - z0 - 0.3),
            ),
            color,
        ));
    }
    None
}

fn pose(translation: Vec3, rotation: Vec3, scale: Vec3) -> Transform3d {
    Transform3d {
        translation,
        rotation,
        scale,
        ..Transform3d::IDENTITY
    }
}

/// Pose et teinte d'une pièce.
#[must_use]
pub fn piece_visual(p: &BuildPiece, open: bool) -> (Transform3d, [f32; 4]) {
    let cell = p.cell();
    let c = cell.floor_center();
    let level_base = surface_height(cell.y);
    match p.kind {
        PieceKind::Foundation => (
            pose(
                Vec3::new(c[0], FOUNDATION_HEIGHT * 0.5, c[2]),
                Vec3::ZERO,
                Vec3::new(CELL_SIZE, FOUNDATION_HEIGHT, CELL_SIZE),
            ),
            [0.6, 0.6, 0.62, 1.0],
        ),
        PieceKind::Floor => (
            pose(
                Vec3::new(c[0], level_base - 0.1, c[2]),
                Vec3::ZERO,
                Vec3::new(CELL_SIZE, 0.2, CELL_SIZE),
            ),
            [0.7, 0.55, 0.35, 1.0],
        ),
        PieceKind::Roof => (
            pose(
                Vec3::new(c[0], level_base - 0.05, c[2]),
                Vec3::ZERO,
                Vec3::new(CELL_SIZE + 0.2, 0.3, CELL_SIZE + 0.2),
            ),
            [0.65, 0.22, 0.18, 1.0],
        ),
        PieceKind::Stairs => (
            pose(
                Vec3::new(c[0], level_base + LEVEL_HEIGHT * 0.5, c[2]),
                Vec3::new(45.0, f32::from(p.rotation % 4) * -90.0, 0.0),
                Vec3::new(1.2, 0.2, 4.2),
            ),
            [0.55, 0.4, 0.25, 1.0],
        ),
        PieceKind::Wall | PieceKind::Door | PieceKind::Window => {
            let edge = Edge::of(cell, Side::from_rotation(p.rotation));
            let [[x0, z0], [x1, z1]] = edge.segment();
            let center = Vec3::new(
                (x0 + x1) * 0.5,
                level_base + LEVEL_HEIGHT * 0.5,
                (z0 + z1) * 0.5,
            );
            let (len, color) = match p.kind {
                PieceKind::Door if open => (0.4, [0.5, 0.32, 0.18, 1.0]),
                PieceKind::Door => (CELL_SIZE, [0.5, 0.32, 0.18, 1.0]),
                PieceKind::Window => (CELL_SIZE, [0.6, 0.8, 0.95, 1.0]),
                _ => (CELL_SIZE, [0.88, 0.84, 0.75, 1.0]),
            };
            let scale = match edge.axis {
                Axis::X => Vec3::new(len, LEVEL_HEIGHT, 0.2),
                Axis::Z => Vec3::new(0.2, LEVEL_HEIGHT, len),
            };
            (pose(center, Vec3::ZERO, scale), color)
        }
    }
}

/// Solide d'une pièce : le cube unité affiché, à l'échelle du [`Transform3d`].
pub(crate) fn piece_collider() -> Collider3d {
    Collider3d {
        friction: 0.8,
        ..Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::splat(0.5),
        })
        .in_layer(CollisionLayer::Building)
    }
}

/// Hauteur de coupe d'un arbre abattu (m).
const STUMP: f32 = 0.6;

/// Arbres différents d'une même espèce.
const FAMILY: usize = 8;

/// Modèle et tronc solide d'un arbre : le même arbre, et la même souche, sur toutes les machines.
fn tree_visual(t: &Tree) -> Option<(Model3d, Collider3d, f32)> {
    let place = (u64::from(t.x.to_bits()) << 32) | u64::from(t.z.to_bits());
    let recipe = Recipe::new(&t.species, 0).ok()?;
    let recipe = recipe.variant(se_tree::pick(place, FAMILY) as u32);
    let (height, trunk) = recipe.stature().ok()?;
    let crown = recipe.kind().ok()?.crown_base[1];
    let (piece, top) = match t.state {
        TreeState::Standing => (Piece::Whole, height * crown.max(0.3)),
        TreeState::Stump => (Piece::Stump { at: STUMP }, STUMP),
    };
    let radius = (trunk * 0.5).max(0.05);
    let collider = Collider3d {
        friction: 0.8,
        offset: Vec3::Y * top * 0.5,
        ..Collider3d::new(ColliderShape3d::Cylinder {
            half_height: top * 0.5,
            radius,
        })
        .in_layer(CollisionLayer::Building)
    };
    let model = Model3d::new(Shape { recipe, piece }.model());
    Some((model, collider, radius))
}

/// Recalcule l'affichage de `entity` (après une modification).
pub fn refresh_visual(world: &mut World, entity: Entity) {
    // Une pièce brisée ou tombée reste où elle est ; ses morceaux barrent le passage eux-mêmes.
    if se_destruction::structure::pieces::ruined(world, entity) {
        if let Ok(mut e) = world.get_entity_mut(entity) {
            e.remove::<NavObstacle>();
        }
        return;
    }
    let Some((transform, tint)) = visual_of(world, entity) else {
        return;
    };
    let Ok(mut e) = world.get_entity_mut(entity) else {
        return;
    };
    let tree = e.get::<Tree>().and_then(tree_visual);
    if e.get::<Transform3d>() != Some(&transform) {
        e.insert(transform);
    }
    let model = tree.as_ref().map_or_else(
        || Model3d {
            model: CUBE_MODEL.to_owned(),
            tint,
        },
        |(model, ..)| model.clone(),
    );
    if e.get::<Model3d>() != Some(&model) {
        e.insert(model);
    }
    // Solide dans le monde physique commun (phase 114) : bloque joueurs, véhicules, objets
    // et tirs, avec la boîte affichée.
    let solid = is_solid(world, entity);
    if let Ok(mut e) = world.get_entity_mut(entity) {
        let collider = tree
            .as_ref()
            .map_or_else(piece_collider, |(_, c, _)| c.clone());
        // La matière d'une pièce porteuse règle son poids et son frottement.
        let bearing = e.contains::<StructurePart>() && e.contains::<Collider3d>();
        if !solid {
            e.remove::<Collider3d>();
        } else if !bearing && e.get::<Collider3d>() != Some(&collider) {
            e.insert(collider);
        }
    }
    // Les PNJ (se_nav) contournent ce qui bloque le passage au sol.
    if blocks_ground(world, entity) {
        let obstacle = NavObstacle {
            shape: tree.as_ref().map_or(
                ObstacleShape::Box {
                    half_extents: [0.5, 0.5],
                },
                |(.., radius)| ObstacleShape::Circle { radius: *radius },
            ),
            height: 0.0,
        };
        if let Ok(mut e) = world.get_entity_mut(entity)
            && e.get::<NavObstacle>() != Some(&obstacle)
        {
            e.insert(obstacle);
        }
    } else if let Ok(mut e) = world.get_entity_mut(entity)
        && e.contains::<NavObstacle>()
    {
        e.remove::<NavObstacle>();
    }
}

/// Vrai si l'objet arrête ce qui le touche : pièces (sauf portes ouvertes), meubles, arbres
/// et souches. Les plantes, les parcelles et les marques au sol se traversent.
#[must_use]
pub fn is_solid(world: &World, entity: Entity) -> bool {
    let Ok(e) = world.get_entity(entity) else {
        return false;
    };
    if let Some(p) = e.get::<BuildPiece>() {
        return p.kind != PieceKind::Door || !e.get::<Door>().is_some_and(|d| d.open);
    }
    e.contains::<Furniture>() || e.contains::<Tree>()
}

/// Vrai si l'objet bloque le passage des PNJ au sol : murs, fenêtres et portes fermées
/// du rez-de-chaussée, meubles posés au sol, arbres debout. L'empreinte (cube unité de
/// [`NavObstacle`] demi-taille 0,5) suit l'échelle X/Z du [`Transform3d`].
#[must_use]
pub fn blocks_ground(world: &World, entity: Entity) -> bool {
    let Ok(e) = world.get_entity(entity) else {
        return false;
    };
    if let Some(p) = e.get::<BuildPiece>() {
        let ground_level = p.cell[1] == 0;
        return ground_level
            && match p.kind {
                PieceKind::Wall | PieceKind::Window => true,
                PieceKind::Door => !e.get::<Door>().is_some_and(|d| d.open),
                _ => false,
            };
    }
    if let Some(f) = e.get::<Furniture>() {
        return f.position[1] < LEVEL_HEIGHT * 0.5;
    }
    e.get::<Tree>()
        .is_some_and(|t| matches!(t.state, TreeState::Standing))
}

/// Fichier `.glb` du cube unité blanc (positions, normales, UV ; un matériau mat).
/// `assets/models/building/cube.glb` en est une copie (vérifiée par un test).
#[must_use]
pub fn cube_glb() -> Vec<u8> {
    let faces: [(Vec3, Vec3); 6] = [
        (Vec3::X, Vec3::Y),
        (Vec3::NEG_X, Vec3::Y),
        (Vec3::Y, Vec3::NEG_Z),
        (Vec3::NEG_Y, Vec3::Z),
        (Vec3::Z, Vec3::Y),
        (Vec3::NEG_Z, Vec3::Y),
    ];
    let (mut pos, mut nor, mut uv, mut idx) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (normal, up) in faces {
        let right = up.cross(normal);
        let base = (pos.len() / 3) as u16;
        for (u, v) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let p = (normal + right * u + up * v) * 0.5;
            pos.extend(p.to_array());
            nor.extend(normal.to_array());
            uv.extend([(u + 1.0) * 0.5, (1.0 - v) * 0.5]);
        }
        idx.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let mut bin: Vec<u8> = Vec::new();
    for f in pos.iter().chain(&nor).chain(&uv) {
        bin.extend(f.to_le_bytes());
    }
    let idx_offset = bin.len();
    for i in &idx {
        bin.extend(i.to_le_bytes());
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let (np, nn, nu) = (pos.len() * 4, nor.len() * 4, uv.len() * 4);
    let json = serde_json::json!({
        "asset": { "version": "2.0", "generator": "SimpleEngine se_building" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0, "name": "cube" }],
        "meshes": [{ "name": "cube", "primitives": [{
            "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
            "indices": 3, "material": 0
        }]}],
        "materials": [{ "name": "blanc", "pbrMetallicRoughness": {
            "baseColorFactor": [1.0, 1.0, 1.0, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.9
        }}],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": np, "target": 34962 },
            { "buffer": 0, "byteOffset": np, "byteLength": nn, "target": 34962 },
            { "buffer": 0, "byteOffset": np + nn, "byteLength": nu, "target": 34962 },
            { "buffer": 0, "byteOffset": idx_offset, "byteLength": idx.len() * 2, "target": 34963 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 24, "type": "VEC3",
              "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5] },
            { "bufferView": 1, "componentType": 5126, "count": 24, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": 24, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5123, "count": 36, "type": "SCALAR" }
        ]
    });
    let mut json = json.to_string().into_bytes();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend(0x4654_6C67u32.to_le_bytes());
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(0x4E4F_534Au32.to_le_bytes());
    out.extend(json);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(0x004E_4942u32.to_le_bytes());
    out.extend(bin);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(kind: PieceKind, level: i32) -> BuildPiece {
        BuildPiece {
            kind,
            cell: [0, level, 0],
            rotation: 0,
            builder: "test".into(),
        }
    }

    #[test]
    fn walls_and_closed_doors_are_nav_obstacles() {
        let mut world = World::new();
        let wall = world.spawn(piece(PieceKind::Wall, 0)).id();
        let upper = world.spawn(piece(PieceKind::Wall, 1)).id();
        let floor = world.spawn(piece(PieceKind::Floor, 0)).id();
        let door = world
            .spawn((
                piece(PieceKind::Door, 0),
                Door {
                    open: false,
                    ..Default::default()
                },
            ))
            .id();
        for e in [wall, upper, floor, door] {
            refresh_visual(&mut world, e);
        }
        assert!(world.get::<NavObstacle>(wall).is_some());
        assert!(world.get::<NavObstacle>(upper).is_none());
        assert!(world.get::<NavObstacle>(floor).is_none());
        assert!(world.get::<NavObstacle>(door).is_some());
        // Ouvrir la porte libère le passage.
        world.get_mut::<Door>(door).expect("porte").open = true;
        refresh_visual(&mut world, door);
        assert!(world.get::<NavObstacle>(door).is_none());
        // L'empreinte suit l'échelle du mur (plus long que large).
        let t = world.get::<Transform3d>(wall).expect("pose");
        let fp = world
            .get::<NavObstacle>(wall)
            .expect("obstacle")
            .footprint(t);
        assert!(matches!(fp.shape, ObstacleShape::Box { .. }));
    }
}
