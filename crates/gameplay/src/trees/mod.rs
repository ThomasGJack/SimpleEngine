//! Arbres vivants (phase 178) : fonctions `trees.*` (Luau) et outils `trees_*` (MCP).
//!
//! La forme vient de `se_tree`. Ici, le serveur décide de ce qui lui arrive : entaille du côté
//! frappé, chute autour de la charnière de bois qui reste, bûches, souche, repousse, neige qui
//! tombe. Le modèle affiché porte la recette et le morceau : tous les joueurs voient le même arbre.

mod life;
mod services;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use glam::{Quat, Vec3};
use se_command::EntityId;
use se_ecs::component::Component;
use se_ecs::resource::Resource;
use se_ecs::{Model3d, Name, ParticleEmitter, Transform3d};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Joint3d, JointKind, Joints3d, RigidBody3d, ShapePart3d,
};
use se_tree::{Growth, Piece, Recipe, Shape};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(crate) use life::TreeBlows;
pub use life::trees_system;
pub(crate) use services::services;

use crate::tx::{GameComponent, Tx, staged};
use crate::{GameResult, GameplayError};

/// Points d'un coup de hache ordinaire, ceux d'un coup au corps à corps.
pub const BLOW: f32 = 25.0;
/// Longueur d'une bûche (m), si rien n'est demandé.
pub const LOG: f32 = 2.0;
/// Part du tronc entaillée quand le bois restant cède.
const HINGE: f32 = 0.66;
/// Étapes de la repousse : part de l'âge de l'arbre coupé.
const REGROWTH: [f32; 4] = [0.12, 0.3, 0.6, 1.0];
/// Rayon (m) sous lequel le tronc ne fait plus de bûche.
const THIN: f32 = 0.05;
/// Rayon (m) sous lequel une branche ne retient pas l'arbre qui tombe.
const CRUSHED: f32 = 0.035;
/// Arbres gardés en mémoire une fois poussés.
const KEPT: usize = 48;

impl GameComponent for RigidBody3d {
    const NAME: &'static str = "RigidBody3d";
}
impl GameComponent for Joints3d {
    const NAME: &'static str = "Joints3d";
}
impl GameComponent for ParticleEmitter {
    const NAME: &'static str = "ParticleEmitter";
}

/// Où en est un arbre.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeStage {
    /// Debout.
    #[default]
    Standing,
    /// Il tombe.
    Falling,
    /// Couché, à débiter.
    Lying,
    /// Souche.
    Stump,
    /// Bûche.
    Log,
}

impl TreeStage {
    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Standing => "debout",
            Self::Falling => "en train de tomber",
            Self::Lying => "couché",
            Self::Stump => "souche",
            Self::Log => "bûche",
        }
    }
}

/// Un arbre qui se coupe, tombe, se débite et repousse. Posé tout seul au premier coup reçu par
/// un modèle d'arbre ; le modèle affiché en découle.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrownTree {
    /// L'arbre entier.
    pub recipe: Recipe,
    /// Ce qu'il en reste ici.
    #[serde(default)]
    pub piece: Piece,
    /// Où il en est.
    #[serde(default)]
    pub stage: TreeStage,
    /// Points de coupe déjà reçus.
    #[serde(default)]
    pub damage: f32,
    /// Tick du dernier changement d'état.
    #[serde(default)]
    pub since: u64,
    /// La souche repousse.
    #[serde(default = "yes")]
    pub regrows: bool,
    /// Âge que la repousse atteindra (années) ; absent : l'arbre n'a pas été coupé.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regrow_to: Option<f32>,
}

fn yes() -> bool {
    true
}

impl GameComponent for GrownTree {
    const NAME: &'static str = "GrownTree";
}

/// Neige en train de tomber d'un arbre : l'entité disparaît au tick `until`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FallingSnow {
    /// Dernier tick.
    pub until: u64,
}

impl GameComponent for FallingSnow {
    const NAME: &'static str = "FallingSnow";
}

type Slot = Arc<OnceLock<Option<Arc<Growth>>>>;

/// Arbres déjà poussés côté serveur (tronc et grosses branches, pour les chocs), et dossier des
/// fichiers `.setree`.
#[derive(Resource, Default)]
pub struct TreeStore {
    /// Dossier des assets.
    pub assets: PathBuf,
    grown: HashMap<String, Slot>,
    order: VecDeque<String>,
}

impl TreeStore {
    /// Arbres dont les fichiers `.setree` sont sous `assets`.
    #[must_use]
    pub fn new(assets: PathBuf) -> Self {
        Self {
            assets,
            ..Self::default()
        }
    }

    fn slot(&mut self, recipe: &Recipe) -> Slot {
        let key = Shape::from(recipe.clone()).model();
        if let Some(slot) = self.grown.get(&key) {
            return Arc::clone(slot);
        }
        if self.order.len() >= KEPT
            && let Some(old) = self.order.pop_front()
        {
            self.grown.remove(&old);
        }
        let slot = Slot::default();
        self.order.push_back(key.clone());
        self.grown.insert(key, Arc::clone(&slot));
        slot
    }

    /// Fait pousser l'arbre à côté du jeu : il sera prêt quand il tombera.
    fn prepare(&mut self, recipe: &Recipe) {
        let slot = self.slot(recipe);
        if slot.get().is_none() {
            let recipe = recipe.clone();
            // Sans fil disponible, il poussera au moment de tomber.
            let _ = std::thread::Builder::new()
                .name("arbre".to_owned())
                .spawn(move || {
                    slot.get_or_init(|| recipe.grow().ok().map(Arc::new));
                });
        }
    }

    /// L'arbre poussé ; attend la fin de la pousse, pour que le résultat ne dépende jamais de la
    /// vitesse de la machine.
    fn grown(&mut self, recipe: &Recipe) -> GameResult<Arc<Growth>> {
        let slot = self.slot(recipe);
        slot.get_or_init(|| recipe.grow().ok().map(Arc::new))
            .clone()
            .ok_or_else(|| GameplayError::refused("arbre impossible à faire pousser"))
    }
}

/// Un coup porté à un arbre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blow {
    /// Hauteur du coup au-dessus du pied (m) ; pour un arbre couché, sans effet.
    pub height: f32,
    /// Du tronc vers celui qui frappe (monde).
    pub side: Vec3,
    /// Points de coupe ([`BLOW`] pour un coup de hache).
    pub damage: f32,
    /// Qui frappe.
    pub by: Option<EntityId>,
}

/// Ce qu'un coup a fait.
#[derive(Debug, Clone, PartialEq)]
pub struct Struck {
    /// Ce qui s'est passé, en clair.
    pub summary: String,
    /// Part déjà coupée, de 0 à 1.
    pub cut: f32,
    /// Partie qui tombe, ou bûche détachée.
    pub piece: Option<EntityId>,
    /// Bois rendu (unités de la liste des espèces).
    pub wood: u32,
}

fn wrong(error: &se_tree::TreeError) -> GameplayError {
    GameplayError::refused(error.to_string())
}

/// Arbre porté par l'entité `id` : son composant, ou celui que son modèle décrit.
///
/// # Errors
/// Entité absente, ou qui n'est pas un arbre.
pub fn tree_of(tx: &mut Tx<'_>, id: EntityId) -> GameResult<GrownTree> {
    if let Some(tree) = tx.get::<GrownTree>(id)? {
        return Ok(tree);
    }
    let model = tx.get::<Model3d>(id)?.map(|m| m.model).unwrap_or_default();
    tree_named(tx, &model)?.ok_or_else(|| {
        GameplayError::refused(format!(
            "l'entité {} n'est pas un arbre (modèle « {model} ») ; en poser un avec trees.grow, ou lui donner un modèle « @pousse:un vieux chêne » ou un fichier .setree",
            id.0
        ))
    })
}

/// Arbre décrit par un nom de modèle ; `None` si ce n'en est pas un.
fn tree_named(tx: &Tx<'_>, model: &str) -> GameResult<Option<GrownTree>> {
    let shape = match Shape::from_model(model) {
        Some(shape) => shape.map_err(|e| wrong(&e))?,
        None if is_tree_file(model) => {
            let root = tx.resource::<TreeStore>().map(|s| s.assets.clone());
            let path = se_core::asset_path(&root.unwrap_or_default(), model);
            let text = std::fs::read_to_string(&path).map_err(|e| {
                GameplayError::refused(format!("arbre « {model} » illisible : {e}"))
            })?;
            Recipe::from_json(&text).map_err(|e| wrong(&e))?.into()
        }
        None => return Ok(None),
    };
    let stage = match shape.piece {
        Piece::Whole | Piece::Notched { .. } => TreeStage::Standing,
        Piece::Stump { .. } => TreeStage::Stump,
        Piece::Top { .. } => TreeStage::Lying,
        Piece::Log { .. } => TreeStage::Log,
    };
    Ok(Some(GrownTree {
        recipe: shape.recipe,
        piece: shape.piece,
        stage,
        damage: 0.0,
        since: tx.tick(),
        regrows: true,
        regrow_to: None,
    }))
}

fn is_tree_file(model: &str) -> bool {
    std::path::Path::new(model)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(se_tree::EXTENSION))
}

/// `true` si ce modèle est un arbre.
pub(crate) fn is_tree_model(model: &str) -> bool {
    model.starts_with(se_tree::MODEL_PREFIX) || is_tree_file(model)
}

impl GrownTree {
    /// Un arbre entier, debout.
    #[must_use]
    pub fn standing(recipe: Recipe, tick: u64) -> Self {
        Self {
            recipe,
            piece: Piece::Whole,
            stage: TreeStage::Standing,
            damage: 0.0,
            since: tick,
            regrows: true,
            regrow_to: None,
        }
    }

    /// Modèle à afficher.
    #[must_use]
    pub fn model(&self) -> String {
        Shape {
            recipe: self.recipe.clone(),
            piece: self.piece,
        }
        .model()
    }

    /// Points qu'il faut pour abattre l'arbre : un coup de hache ordinaire par tranche de 6 cm de
    /// tronc, un peu plus dans un bois dense.
    ///
    /// # Errors
    /// Espèce inconnue.
    pub fn toughness(&self) -> GameResult<f32> {
        let kind = self.recipe.kind().map_err(|e| wrong(&e))?;
        let (_, trunk) = self.recipe.stature().map_err(|e| wrong(&e))?;
        let blows = trunk * 100.0 / 6.0 * (kind.density / 900.0);
        Ok(blows.clamp(0.5, 24.0) * BLOW)
    }

    /// Unités de bois de l'arbre entier : celles de l'espèce pour un adulte, selon la section de
    /// son tronc.
    ///
    /// # Errors
    /// Espèce inconnue.
    pub fn wood(&self) -> GameResult<f32> {
        let kind = self.recipe.kind().map_err(|e| wrong(&e))?;
        let (_, trunk) = self.recipe.stature().map_err(|e| wrong(&e))?;
        let adult = kind.size_at(kind.ages[1]).trunk;
        let ratio = trunk * 100.0 / ((adult[0] + adult[1]) * 0.5).max(1.0);
        Ok(kind.wood as f32 * ratio * ratio)
    }

    /// Tronc solide de l'arbre debout, jusqu'aux premières branches.
    fn trunk_collider(&self) -> GameResult<Collider3d> {
        let kind = self.recipe.kind().map_err(|e| wrong(&e))?;
        let (height, trunk) = self.recipe.stature().map_err(|e| wrong(&e))?;
        let clear = (height * (kind.crown_base[0] + kind.crown_base[1]) * 0.5).max(height * 0.3);
        let half = (clear * 0.5).max(0.1);
        Ok(cylinder(
            half,
            (trunk * 0.5).max(0.02),
            Vec3::Y * half,
            kind.density,
        ))
    }
}

fn cylinder(half_height: f32, radius: f32, offset: Vec3, density: f32) -> Collider3d {
    let mut collider = Collider3d::new(ColliderShape3d::Cylinder {
        half_height,
        radius,
    });
    collider.density = density;
    collider.offset = offset;
    collider.friction = 0.7;
    collider
}

/// Bois d'un morceau tombé : un cylindre par tronçon de tronc et par grosse branche.
fn wood_collider(growth: &Growth, limbs: usize) -> Option<Collider3d> {
    let trunk = growth.bones(5, 0).len();
    let parts: Vec<ShapePart3d> = (growth.bones(5, limbs).iter().enumerate())
        // Une branche fine s'écrase sous le tronc : elle ne le porte pas.
        .filter(|(i, bone)| *i < trunk || bone.radius > CRUSHED)
        .filter_map(|(_, bone)| {
            let along = bone.to - bone.from;
            let length = along.length();
            let way = along.try_normalize()?;
            let (yaw, pitch, roll) =
                Quat::from_rotation_arc(Vec3::Y, way).to_euler(glam::EulerRot::YXZ);
            (length > 0.05).then(|| ShapePart3d {
                shape: ColliderShape3d::Cylinder {
                    half_height: length * 0.5,
                    radius: bone.radius.max(0.015),
                },
                offset: (bone.from + bone.to) * 0.5,
                rotation: Vec3::new(pitch, yaw, roll) * 180.0 / std::f32::consts::PI,
            })
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    let mut collider = Collider3d::new(ColliderShape3d::Compound {
        parts: parts.into(),
    });
    collider.density = growth.kind.density;
    collider.friction = 0.7;
    Some(collider)
}

fn place_of(tx: &mut Tx<'_>, id: EntityId) -> GameResult<Transform3d> {
    Ok(tx.get::<Transform3d>(id)?.unwrap_or_default())
}

/// Écrit l'arbre et le modèle qui en découle.
fn show(tx: &mut Tx<'_>, id: EntityId, tree: &GrownTree) -> GameResult<()> {
    let old = tx.get::<Model3d>(id)?;
    let name = tree.model();
    if old.as_ref().is_none_or(|m| m.model != name) {
        let mut model = old.unwrap_or_else(|| Model3d::new(""));
        model.model = name;
        tx.set(id, model)?;
    }
    tx.set(id, tree.clone())
}

fn grown(tx: &mut Tx<'_>, recipe: &Recipe) -> GameResult<Arc<Growth>> {
    tx.world_mut()
        .get_resource_or_insert_with(TreeStore::default)
        .grown(recipe)
}

fn piece_of(growth: &Growth, piece: Piece) -> GameResult<Growth> {
    growth.clone().piece(piece).map_err(|e| wrong(&e))
}

/// Frappe un arbre. Debout, il s'entaille du côté frappé et tombe de ce côté quand le bois
/// restant cède ; couché, il se débite ; une bûche se fend.
///
/// # Errors
/// L'entité n'est pas un arbre, ou il n'y a plus rien à couper.
pub fn strike(tx: &mut Tx<'_>, id: EntityId, blow: Blow) -> GameResult<Struck> {
    if !(blow.damage.is_finite() && blow.damage > 0.0) {
        return Err(GameplayError::arg("damage", "un nombre plus grand que 0"));
    }
    let mut tree = tree_of(tx, id)?;
    let tough = tree.toughness()?;
    match tree.stage {
        TreeStage::Standing => {
            tree.damage += blow.damage;
            let cut = (tree.damage / tough).min(1.0);
            shake(tx, id, &mut tree)?;
            notch(tx, id, &mut tree, blow, cut)?;
            if cut >= 1.0 {
                return fell(tx, id, tree, blow.by);
            }
            // Au premier coup, l'arbre commence à pousser côté serveur : prêt pour sa chute.
            tx.world_mut()
                .get_resource_or_insert_with(TreeStore::default)
                .prepare(&tree.recipe);
            show(tx, id, &tree)?;
            tx.emit(
                "tree_struck",
                json!({ "tree": id.0, "cut": cut, "by": blow.by.map(|b| b.0) }),
            );
            Ok(Struck {
                summary: format!("entaillé à {:.0} %", cut * 100.0),
                cut,
                piece: None,
                wood: 0,
            })
        }
        TreeStage::Lying => {
            tree.damage += blow.damage;
            let need = tough * 0.25;
            if tree.damage >= need {
                tree.damage = 0.0;
                return saw(tx, id, tree, LOG, blow.by);
            }
            let cut = tree.damage / need;
            tx.set(id, tree)?;
            Ok(Struck {
                summary: format!("tronc entamé à {:.0} %", cut * 100.0),
                cut,
                piece: None,
                wood: 0,
            })
        }
        TreeStage::Log => {
            let wood = log_wood(tx, &tree)?;
            tx.delete(id)?;
            tx.emit("tree_wood", json!({ "log": id.0, "wood": wood, "species": tree.recipe.species, "by": blow.by.map(|b| b.0) }));
            Ok(Struck {
                summary: format!("bûche fendue : {wood} bois"),
                cut: 1.0,
                piece: None,
                wood,
            })
        }
        TreeStage::Falling => Err(GameplayError::refused(
            "cet arbre est en train de tomber : attendre qu'il soit couché",
        )),
        TreeStage::Stump => {
            let left = regrow_left(tx, &tree)?;
            Err(GameplayError::refused(match left {
                Some(ticks) => format!(
                    "il ne reste que la souche ; elle repousse dans {ticks} ticks ({:.0} s à 20 Hz)",
                    ticks as f64 / 20.0
                ),
                None => "il ne reste que la souche".to_owned(),
            }))
        }
    }
}

/// Entaille visible : hauteur et côté fixés au premier coup, profondeur par crans.
fn notch(
    tx: &mut Tx<'_>,
    id: EntityId,
    tree: &mut GrownTree,
    blow: Blow,
    cut: f32,
) -> GameResult<()> {
    let place = place_of(tx, id)?;
    let (height, _) = tree.recipe.stature().map_err(|e| wrong(&e))?;
    let (at, side) = match tree.piece {
        Piece::Notched { at, side, .. } => (at, side),
        _ => {
            let scale = place.scale.y.abs().max(1e-3);
            let top = (height * 0.3).clamp(0.12, 1.5);
            let at = (blow.height / scale).clamp((height * 0.05).clamp(0.08, 0.5), top);
            // Le côté dans le repère de l'arbre : 0 vers -Z, 90 vers +X, par seizièmes de tour.
            let local = place.quat().inverse() * blow.side;
            let angle = if local.x.abs() + local.z.abs() < 1e-4 {
                0.0
            } else {
                local.x.atan2(-local.z).to_degrees()
            };
            let side = (angle / 22.5).round() * 22.5;
            ((at * 10.0).round().max(1.0) / 10.0, side.rem_euclid(360.0))
        }
    };
    let depth = ((cut * 6.0).ceil().clamp(1.0, 6.0) / 6.0 * HINGE * 100.0).round() / 100.0;
    tree.piece = Piece::Notched { at, side, depth };
    Ok(())
}

/// Le bois restant cède : une souche, et le reste de l'arbre qui bascule du côté de l'entaille.
fn fell(
    tx: &mut Tx<'_>,
    id: EntityId,
    mut tree: GrownTree,
    by: Option<EntityId>,
) -> GameResult<Struck> {
    let growth = grown(tx, &tree.recipe)?;
    let Piece::Notched { at, side, .. } = tree.piece else {
        return Err(GameplayError::refused("cet arbre n'est pas entaillé"));
    };
    let at = at.min(growth.trunk_length() * 0.6).max(0.06);
    let place = place_of(tx, id)?;
    let turn = place.quat();
    let (foot, radius, _) = growth.trunk_at(at);
    let top = piece_of(&growth, Piece::Top { at })?;
    let toward = {
        let a = side.to_radians();
        Vec3::new(a.sin(), 0.0, -a.cos())
    };
    let axis = Vec3::Y.cross(toward);
    // La charnière est le bois qui reste, derrière l'entaille : le poids fait basculer l'arbre.
    let mut hinge = Joint3d::new(JointKind::Hinge, None);
    hinge.anchor = toward * (radius * (1.0 - 2.0 * HINGE));
    hinge.axis = axis;
    let mut body = RigidBody3d::new(BodyKind::Dynamic);
    body.angular_velocity = turn * axis * 0.06;
    // L'air freine le houppier.
    body.angular_damping = 0.08;
    body.linear_damping = 0.02;
    let mut lying = place;
    lying.set_position(place.position() + (turn * (foot * place.scale)).as_dvec3());
    let now = tx.tick();
    let mut fallen = tree.clone();
    fallen.piece = Piece::Top { at };
    fallen.stage = TreeStage::Falling;
    fallen.damage = 0.0;
    fallen.since = now;
    let mut parts = vec![
        staged(Name(format!(
            "{} abattu",
            tree.recipe.kind().map_or("arbre", |k| k.label)
        ))),
        staged(lying),
        staged(Model3d::new(fallen.model())),
        staged(fallen),
        staged(body),
        staged(Joints3d::from(hinge)),
    ];
    if let Some(collider) = wood_collider(&top, 8) {
        parts.push(staged(collider));
    }
    let piece = tx.create(parts);
    let goal = tree.regrow_to.unwrap_or(tree.recipe.age);
    tree.regrow_to = Some(goal);
    tree.piece = Piece::Stump { at };
    tree.stage = TreeStage::Stump;
    tree.damage = 0.0;
    tree.since = now;
    show(tx, id, &tree)?;
    // Le pied du tronc roule sur la souche pendant la chute : elle redevient solide ensuite.
    if tx.get::<Collider3d>(id)?.is_some() {
        tx.remove::<Collider3d>(id)?;
    }
    tx.emit(
        "tree_felled",
        json!({ "tree": id.0, "fallen": piece.0, "species": tree.recipe.species, "by": by.map(|b| b.0) }),
    );
    Ok(Struck {
        summary: "abattu : il tombe du côté de l'entaille".to_owned(),
        cut: 1.0,
        piece: Some(piece),
        wood: 0,
    })
}

/// Détache une bûche de `length` mètres du gros bout d'un arbre couché. Quand le tronc devient
/// trop fin, les branches restantes sont évacuées.
fn saw(
    tx: &mut Tx<'_>,
    id: EntityId,
    mut tree: GrownTree,
    length: f32,
    by: Option<EntityId>,
) -> GameResult<Struck> {
    let Piece::Top { at } = tree.piece else {
        return Err(GameplayError::refused("ce morceau ne se débite pas"));
    };
    let growth = grown(tx, &tree.recipe)?;
    let total = growth.trunk_length();
    let mut to = at + length;
    // Pas de chute plus courte qu'une demi-bûche.
    if total - to < length * 0.5 {
        to = total;
    }
    while to > at + 0.4 && growth.trunk_at(to).1 < THIN {
        to -= 0.1;
    }
    let (start, thick, _) = growth.trunk_at(at);
    if thick < THIN || to - at < 0.3 {
        tx.delete(id)?;
        tx.emit(
            "tree_cleared",
            json!({ "tree": id.0, "by": by.map(|b| b.0) }),
        );
        return Ok(Struck {
            summary: "branches évacuées".to_owned(),
            cut: 1.0,
            piece: None,
            wood: 0,
        });
    }
    let to = (to * 10.0).round() / 10.0;
    let place = place_of(tx, id)?;
    let now = tx.tick();
    let mut log = tree.clone();
    log.piece = Piece::Log { from: at, to };
    log.stage = TreeStage::Log;
    log.since = now;
    let shape = piece_of(&growth, log.piece)?;
    let mut parts = vec![
        staged(Name("bûche".to_owned())),
        staged(place),
        staged(Model3d::new(log.model())),
        staged(log),
        staged(RigidBody3d::new(BodyKind::Dynamic)),
    ];
    if let Some(collider) = wood_collider(&shape, 0) {
        parts.push(staged(collider));
    }
    let piece = tx.create(parts);
    let (end, left, _) = growth.trunk_at(to);
    if total - to < 0.4 || left <= THIN {
        // Il ne reste que des branches fines.
        tx.delete(id)?;
    } else {
        tree.piece = Piece::Top { at: to };
        let mut next = place;
        next.set_position(
            place.position() + (place.quat() * ((end - start) * place.scale)).as_dvec3(),
        );
        if let Some(collider) = wood_collider(&piece_of(&growth, tree.piece)?, 8) {
            tx.set(id, collider)?;
        }
        tx.set(id, next)?;
        show(tx, id, &tree)?;
    }
    tx.emit(
        "tree_sawn",
        json!({ "tree": id.0, "log": piece.0, "length": to - at, "by": by.map(|b| b.0) }),
    );
    Ok(Struck {
        summary: format!("bûche de {:.1} m détachée", to - at),
        cut: 1.0,
        piece: Some(piece),
        wood: 0,
    })
}

/// Bois d'une bûche : sa part du tronc.
fn log_wood(tx: &mut Tx<'_>, tree: &GrownTree) -> GameResult<u32> {
    let Piece::Log { from, to } = tree.piece else {
        return Ok(0);
    };
    let growth = grown(tx, &tree.recipe)?;
    let volume = |a: f32, b: f32| -> f32 {
        let steps = 8;
        let long = (b - a) / steps as f32;
        (0..steps)
            .map(|i| growth.trunk_at(a + long * (i as f32 + 0.5)).1.powi(2) * long)
            .sum()
    };
    let part = volume(from, to) / volume(0.0, growth.trunk_length()).max(1e-6);
    Ok(((tree.wood()? * part).round() as u32).max(1))
}

/// Ticks avant la prochaine étape de la repousse ; `None` : elle ne repousse pas.
fn regrow_left(tx: &Tx<'_>, tree: &GrownTree) -> GameResult<Option<u64>> {
    if !tree.regrows {
        return Ok(None);
    }
    let kind = tree.recipe.kind().map_err(|e| wrong(&e))?;
    Ok(Some(
        (tree.since + kind.regrow_ticks).saturating_sub(tx.tick()),
    ))
}

/// Secoue l'arbre : sa neige tombe. Renvoie les centimètres tombés.
pub(crate) fn shake(tx: &mut Tx<'_>, id: EntityId, tree: &mut GrownTree) -> GameResult<f32> {
    let snow = std::mem::take(&mut tree.recipe.snow);
    if snow <= 0.0 {
        return Ok(0.0);
    }
    let place = place_of(tx, id)?;
    let kind = tree.recipe.kind().map_err(|e| wrong(&e))?;
    let (height, _) = tree.recipe.stature().map_err(|e| wrong(&e))?;
    let height = height * place.scale.y.abs();
    let wide = height * (kind.crown_radius[0] + kind.crown_radius[1]) * 0.5;
    let mut cloud = Transform3d::IDENTITY;
    let middle = place.quat() * (Vec3::Y * height * 0.6);
    cloud.set_position(place.position() + middle.as_dvec3());
    let grains = (snow * wide * wide * 25.0).clamp(80.0, 4000.0) as u32;
    let now = tx.tick();
    tx.create(vec![
        staged(Name("neige qui tombe".to_owned())),
        staged(cloud),
        staged(ParticleEmitter {
            max_particles: grains,
            rate: 0.0,
            burst: grains,
            lifetime: [1.5, 4.0],
            speed: [0.0, 0.6],
            direction: [0.0, -1.0, 0.0],
            spread: 80.0,
            // Des paquets de neige : l'air les freine vite.
            gravity: [0.0, -9.81, 0.0],
            drag: 2.2,
            turbulence: 1.5,
            shape: se_ecs::EmitterShape::Sphere,
            radius: wide,
            size: [0.10, 0.03],
            color_start: [0.92, 0.94, 0.98, 0.9],
            color_end: [0.92, 0.94, 0.98, 0.0],
            blend: se_ecs::ParticleBlend::Alpha,
            seed: id.0 as u32,
            collide: true,
            bounce: 0.0,
            lit: true,
            soft: 0.1,
            ..ParticleEmitter::default()
        }),
        staged(FallingSnow { until: now + 100 }),
    ]);
    tx.emit("tree_snow", json!({ "tree": id.0, "snow": snow }));
    Ok(snow)
}
