//! Ce qui arrive aux arbres tick après tick : chute, repos au sol, neige soufflée, repousse,
//! coups des personnages.

use glam::{Quat, Vec2, Vec3};
use se_command::EntityId;
use se_core::Tick;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{Model3d, Transform3d};
use se_physics::{Collider3d, ColliderShape3d, Joints3d, RigidBody3d};
use se_tree::Piece;
use serde_json::json;

use super::{
    Blow, FallingSnow, GrownTree, REGROWTH, TreeStage, cylinder, is_tree_model, place_of, shake,
    show, strike,
};
use crate::tx::Tx;
use crate::{GameResult, GameplayRegistry};

/// Inclinaison (degrés) à laquelle la charnière de bois finit de rompre.
const TORN: f32 = 60.0;
/// Inclinaison (degrés) jusqu'à laquelle l'arbre est poussé, et vitesse de la poussée (rad/s).
const WEDGED: f32 = 12.0;
const PUSH: f32 = 0.08;
/// Vent (m/s) qui fait tomber la neige des branches.
const SNOW_GALE: f32 = 12.0;
/// Les arbres debout sont regardés une fois par seconde.
const SLOW: u64 = 20;

/// Coups d'animation déjà lus.
#[derive(Resource, Debug, Default)]
pub(crate) struct TreeBlows {
    /// Dernier événement lu.
    pub cursor: u64,
}

/// Système à pas fixe : fait vivre les arbres (autorité du serveur).
pub fn trees_system(world: &mut World) {
    let Some(registry) = world
        .get_resource::<GameplayRegistry>()
        .map(|r| r.0.clone())
    else {
        return;
    };
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    let mut due: Vec<EntityId> = Vec::new();
    {
        let mut trees = world.query::<(&EntityId, &GrownTree)>();
        due.extend(trees.iter(world).filter_map(|(id, tree)| {
            let busy = match tree.stage {
                TreeStage::Falling => true,
                TreeStage::Log => false,
                // Couché, il n'attend plus rien.
                TreeStage::Lying => false,
                TreeStage::Stump => true,
                TreeStage::Standing => tree.recipe.snow > 0.0 || tree.regrow_to.is_some(),
            };
            let turn = tree.stage == TreeStage::Falling || (tick + id.0).is_multiple_of(SLOW);
            (busy && turn).then_some(*id)
        }));
        let mut snow = world.query::<(&EntityId, &FallingSnow)>();
        due.extend(
            snow.iter(world)
                .filter(|(_, s)| tick > s.until)
                .map(|(id, _)| *id),
        );
    }
    due.sort_unstable();
    for id in due {
        run(world, &registry, |tx| advance(tx, id));
    }
    for (id, blow) in blows(world) {
        run(world, &registry, |tx| strike(tx, id, blow).map(|_| ()));
    }
}

/// Une transaction par arbre : un refus n'empêche pas les autres de vivre.
fn run(
    world: &mut World,
    registry: &se_ecs::ComponentRegistry,
    act: impl FnOnce(&mut Tx<'_>) -> GameResult<()>,
) {
    let mut tx = Tx::new(world, "arbres");
    if act(&mut tx).is_ok() {
        let pending = tx.finish();
        if let Err(e) = pending.apply(world, registry) {
            eprintln!("arbres : {e}");
        }
    }
}

fn advance(tx: &mut Tx<'_>, id: EntityId) -> GameResult<()> {
    if tx.get::<FallingSnow>(id)?.is_some() {
        return tx.delete(id);
    }
    let Some(mut tree) = tx.get::<GrownTree>(id)? else {
        return Ok(());
    };
    match tree.stage {
        TreeStage::Falling => falling(tx, id, tree),
        TreeStage::Stump => {
            // Le tronc a fini de rouler dessus : la souche arrête de nouveau les pas.
            if let Piece::Stump { at } = tree.piece
                && tx.tick() > tree.since + 200
                && tx.get::<Collider3d>(id)?.is_none()
            {
                let (_, trunk) = tree.recipe.stature().unwrap_or((at, 0.3));
                let half = at * 0.5;
                tx.set(id, cylinder(half, trunk * 0.5, Vec3::Y * half, 900.0))?;
            }
            regrow(tx, id, tree)
        }
        TreeStage::Standing => {
            if tree.recipe.snow > 0.0 && gale(tx, id, &tree)? > SNOW_GALE {
                shake(tx, id, &mut tree)?;
                show(tx, id, &tree)?;
            }
            if tree.regrow_to.is_some() {
                regrow(tx, id, tree)?;
            }
            Ok(())
        }
        TreeStage::Lying | TreeStage::Log => Ok(()),
    }
}

/// Vent dans le houppier (m/s).
fn gale(tx: &mut Tx<'_>, id: EntityId, tree: &GrownTree) -> GameResult<f32> {
    let place = place_of(tx, id)?;
    let height = tree.recipe.stature().map_or(5.0, |(h, _)| h) * place.scale.y.abs();
    let at = place.translation + Vec3::Y * height * 0.7;
    Ok(tx
        .resource::<se_wind::WindField>()
        .map_or(0.0, |w| w.at(at).length()))
}

fn falling(tx: &mut Tx<'_>, id: EntityId, mut tree: GrownTree) -> GameResult<()> {
    let place = place_of(tx, id)?;
    let lean = (place.quat() * Vec3::Y)
        .dot(Vec3::Y)
        .clamp(-1.0, 1.0)
        .acos();
    let age = tx.tick().saturating_sub(tree.since);
    if let Some(hinge) = tx.get::<Joints3d>(id)? {
        if lean.to_degrees() > TORN {
            tx.remove::<Joints3d>(id)?;
        } else if let Some(mut body) = tx.get::<RigidBody3d>(id)?
            && let Some(joint) = hinge.links.first()
            && lean.to_degrees() < WEDGED
        {
            // Un houppier plus lourd d'un côté ferait tomber l'arbre à l'envers : comme le coin
            // du bûcheron, une poussée lente le tient du côté de l'entaille.
            let axis = place.quat() * joint.axis;
            let turn = body.angular_velocity.dot(axis);
            if turn < PUSH {
                body.angular_velocity += axis * (PUSH - turn);
                tx.set(id, body)?;
            }
        }
        return Ok(());
    }
    let still = tx
        .get::<RigidBody3d>(id)?
        .is_none_or(|b| b.velocity.length() < 0.08 && b.angular_velocity.length() < 0.04);
    if still && age > 20 {
        tree.stage = TreeStage::Lying;
        tree.since = tx.tick();
        tx.set(id, tree)?;
        tx.emit("tree_landed", json!({ "tree": id.0 }));
    }
    Ok(())
}

/// Fait repousser une souche, par étapes : jeune plant, jeune arbre, puis l'arbre d'avant.
fn regrow(tx: &mut Tx<'_>, id: EntityId, mut tree: GrownTree) -> GameResult<()> {
    let Ok(kind) = tree.recipe.kind() else {
        return Ok(());
    };
    // La première étape attend le temps de repousse, les suivantes un tiers chacune.
    let stump = tree.stage == TreeStage::Stump;
    let wait = if stump {
        kind.regrow_ticks
    } else {
        kind.regrow_ticks / 3
    };
    let Some(goal) = tree.regrow_to else {
        return Ok(());
    };
    // Un jeune arbre entaillé cicatrise en grandissant.
    if tx.tick() < tree.since + wait || !tree.regrows {
        return Ok(());
    }
    let age = |part: f32| (goal * part).max(1.0).min(kind.oldest);
    let step = if stump {
        0
    } else {
        (REGROWTH.iter())
            .position(|part| age(*part) > tree.recipe.age + 1e-3)
            .unwrap_or(REGROWTH.len() - 1)
    };
    tree.recipe.age = age(REGROWTH[step]);
    if step + 1 == REGROWTH.len() {
        tree.recipe.age = goal;
        tree.regrow_to = None;
    }
    tree.piece = Piece::Whole;
    tree.stage = TreeStage::Standing;
    tree.damage = 0.0;
    tree.since = tx.tick();
    let collider = tree.trunk_collider()?;
    tx.set(id, collider)?;
    show(tx, id, &tree)?;
    tx.emit(
        "tree_regrown",
        json!({ "tree": id.0, "age": tree.recipe.age, "grown": tree.regrow_to.is_none() }),
    );
    Ok(())
}

/// Coups portés à des arbres par les animations de combat (événement `hit`) : l'arbre le plus
/// proche dans la zone du coup.
fn blows(world: &mut World) -> Vec<(EntityId, Blow)> {
    let cursor = world.get_resource::<TreeBlows>().map_or(0, |b| b.cursor);
    let Some(events) = world.get_resource::<se_anim::AnimEvents>() else {
        return Vec::new();
    };
    let last = events.last_seq();
    if last == cursor {
        return Vec::new();
    }
    let hits: Vec<se_anim::AnimEvent> = (events.since(cursor))
        .filter(|e| e.event == "hit")
        .cloned()
        .collect();
    world.insert_resource(TreeBlows { cursor: last });
    let mut out = Vec::new();
    for hit in hits {
        let number = |name: &str, default: f32| {
            (hit.data.get(name).and_then(serde_json::Value::as_f64)).map_or(default, |v| v as f32)
        };
        let (reach, arc) = (number("reach", 1.8), number("arc", 90.0));
        let from = Vec3::from(hit.position);
        let ahead = Quat::from_rotation_y(hit.yaw.to_radians()) * Vec3::NEG_Z;
        if let Some((id, side)) = nearest(world, from, ahead, reach, arc) {
            let blow = Blow {
                height: 1.0,
                side,
                damage: number("damage", super::BLOW),
                by: Some(hit.entity),
            };
            out.push((id, blow));
        }
    }
    out
}

/// Arbre le plus proche devant `from` (`arc` degrés d'ouverture), à `reach` mètres de son écorce
/// au plus, et la direction du tronc vers `from`.
pub(super) fn nearest(
    world: &mut World,
    from: Vec3,
    ahead: Vec3,
    reach: f32,
    arc: f32,
) -> Option<(EntityId, Vec3)> {
    let mut trees = world.query::<(
        &EntityId,
        &Model3d,
        &Transform3d,
        Option<&GrownTree>,
        Option<&Collider3d>,
    )>();
    let ahead = Vec2::new(ahead.x, ahead.z).normalize_or(Vec2::NEG_Y);
    trees
        .iter(world)
        .filter(|(_, model, ..)| is_tree_model(&model.model))
        .filter_map(|(id, _, place, tree, collider)| {
            let radius = trunk_radius(collider) * place.scale.x.abs();
            // Un tronc couché se frappe sur toute sa longueur.
            let lying = tree.is_some_and(|t| matches!(t.stage, TreeStage::Lying | TreeStage::Log));
            let long = if lying { trunk_reach(tree) } else { 0.0 };
            let along = place.quat() * Vec3::Y * (long * place.scale.y.abs());
            let t = if long > 0.0 {
                ((from - place.translation).dot(along) / along.length_squared()).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let gap = from - (place.translation + along * t);
            let flat = Vec2::new(gap.x, gap.z);
            let away = (flat.length() - radius).max(0.0);
            let stump = tree.is_some_and(|t| t.stage == TreeStage::Stump);
            let angle = ahead.angle_to(-flat).abs().to_degrees();
            (away <= reach && gap.y.abs() < 2.0 && !stump && (away < 0.05 || angle <= arc * 0.5))
                .then_some((away, *id, Vec3::new(flat.x, 0.0, flat.y)))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, id, side)| (id, side))
}

fn trunk_radius(collider: Option<&Collider3d>) -> f32 {
    match collider.map(|c| &c.shape) {
        Some(ColliderShape3d::Cylinder { radius, .. }) => *radius,
        _ => 0.2,
    }
}

fn trunk_reach(tree: Option<&GrownTree>) -> f32 {
    let Some(tree) = tree else { return 0.0 };
    match tree.piece {
        Piece::Log { from, to } => to - from,
        Piece::Top { at } => (tree.recipe.stature().map_or(0.0, |(h, _)| h * 0.6) - at).max(0.5),
        _ => 0.0,
    }
}

/// Point du sol en `at`, à la hauteur où marche un personnage.
pub(super) fn level(world: &World, at: Vec2) -> Vec3 {
    let high = Vec3::new(at.x, 1000.0, at.y);
    let y = se_physics::ground_height_3d(world, high).unwrap_or(0.0);
    Vec3::new(at.x, y, at.y)
}
