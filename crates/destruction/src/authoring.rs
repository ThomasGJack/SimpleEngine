//! Créer, réparer, frapper et mesurer : les mêmes demandes servent au MCP, à Luau et à
//! l'éditeur, et chaque création donne une seule commande annulable.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{DVec3, Vec3};
use se_command::{Command, EntityId, IdAllocator, MatterLibrary, entity_by_id};
use se_ecs::{ComponentRegistry, RealMaterial, Transform3d};
use se_matter::{Library, Property, plan_object};
use se_physics::{ColliderShape3d, Physics3dConfig};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::components::{
    Anchors, Breakable, DestructionSettings, Fissures, Grain, Rubble, RubbleShards, SoftBody,
    SoftShape, StructurePart,
};
use crate::lab::TestBench;
use crate::soft::{DEFAULT_SOFT_MATTER, SoftMatter, Softs};
use crate::soft_mesh::CELLS;
use crate::step::{Ruins, resistance_of};
use crate::strength::{Brittle, Impact};

/// Objet cassable tout prêt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectKind {
    /// Mur de briques maçonné, posé sur sa fondation.
    #[default]
    Wall,
    /// Vitre tenue par ses quatre bords.
    Pane,
    /// Plancher ou dalle tenu par ses bords.
    Floor,
    /// Caisse de bois creuse et mobile.
    Crate,
    /// Vase de porcelaine creux et mobile.
    Vase,
    /// Bloc de pierre plein et mobile.
    Block,
}

struct Preset {
    name: &'static str,
    size: Vec3,
    material: &'static str,
    round: bool,
    movable: bool,
    breakable: Breakable,
}

impl ObjectKind {
    fn preset(self) -> Preset {
        let base = Preset {
            name: "Mur cassable",
            size: Vec3::new(4.0, 2.5, 0.2),
            material: "brick",
            round: false,
            movable: false,
            breakable: Breakable::default(),
        };
        let with = |anchors, shell, joint| Breakable {
            anchors,
            shell,
            joint,
            ..Breakable::default()
        };
        match self {
            Self::Wall => Preset {
                breakable: with(Anchors::Bottom, None, Some(0.4)),
                ..base
            },
            Self::Pane => Preset {
                name: "Vitre",
                size: Vec3::new(1.5, 1.5, 0.006),
                material: "glass",
                breakable: with(Anchors::Edges, None, None),
                ..base
            },
            Self::Floor => Preset {
                name: "Plancher cassable",
                size: Vec3::new(4.0, 0.15, 4.0),
                material: "concrete",
                breakable: with(Anchors::Edges, None, None),
                ..base
            },
            Self::Crate => Preset {
                name: "Caisse",
                size: Vec3::splat(0.8),
                material: "pine",
                movable: true,
                breakable: with(Anchors::None, Some(0.02), None),
                ..base
            },
            Self::Vase => Preset {
                name: "Vase",
                size: Vec3::new(0.24, 0.5, 0.24),
                material: "porcelain",
                round: true,
                movable: true,
                breakable: with(Anchors::None, Some(0.006), None),
            },
            Self::Block => Preset {
                name: "Bloc de pierre",
                size: Vec3::splat(0.6),
                material: "limestone",
                movable: true,
                breakable: with(Anchors::None, None, None),
                ..base
            },
        }
    }
}

/// Objet cassable à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ObjectRequest {
    /// Objet existant à rendre cassable, à régler ou à réparer.
    pub id: Option<EntityId>,
    /// Objet tout prêt, à la création.
    pub kind: Option<ObjectKind>,
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// Milieu du dessous (m), à la création.
    pub position: Option<[f64; 3]>,
    /// Largeur, hauteur, épaisseur (m), à la création.
    pub size: Option<[f32; 3]>,
    /// Rotation autour de la verticale (degrés), à la création.
    pub yaw: Option<f32>,
    /// Matière réelle, en français ou en anglais.
    pub material: Option<String>,
    /// Finition.
    pub finish: Option<String>,
    /// Nombre de morceaux ; 0 : calculé d'après le choc.
    pub pieces: Option<u16>,
    /// Épaisseur des parois (m) ; 0 : plein.
    pub shell: Option<f32>,
    /// Par où l'objet tient.
    pub anchors: Option<Anchors>,
    /// Part de la résistance réelle.
    pub strength: Option<f32>,
    /// Résistance des joints (MPa) ; 0 : sans joint.
    pub joint: Option<f32>,
    /// Sens des fibres du bois.
    pub grain: Option<Grain>,
    /// Graine de la découpe.
    pub seed: Option<u32>,
    /// Corps qui tombe et se pousse, à la création.
    pub movable: Option<bool>,
    /// Remet l'objet entier.
    pub repair: bool,
}

/// Forme d'un corps mou.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoftKind {
    /// Bloc.
    #[default]
    Box,
    /// Boule.
    Ball,
    /// Capsule verticale.
    Capsule,
    /// Cylindre debout.
    Cylinder,
}

/// Corps mou à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SoftRequest {
    /// Objet existant à rendre mou ou à régler.
    pub id: Option<EntityId>,
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// Forme.
    pub shape: Option<SoftKind>,
    /// Largeur, hauteur, profondeur (m).
    pub size: Option<[f32; 3]>,
    /// Centre (m).
    pub position: Option<[f64; 3]>,
    /// Matière réelle.
    pub material: Option<String>,
    /// Module d'Young imposé (MPa) ; 0 : celui de la matière.
    pub young: Option<f32>,
    /// Coefficient de Poisson imposé.
    pub poisson: Option<f32>,
    /// Densité imposée (kg/m³) ; 0 : celle de la matière.
    pub density: Option<f32>,
    /// Frottement.
    pub friction: Option<f32>,
    /// Part de l'énergie perdue à chaque oscillation.
    pub damping: Option<f32>,
    /// Part de la rigidité réelle.
    pub strength: Option<f32>,
    /// Cellules le long du plus grand côté.
    pub cells: Option<u8>,
    /// Dessous fixé.
    pub pinned: Option<bool>,
}

/// Coup donné à un objet cassable.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HitRequest {
    /// Objet frappé.
    pub id: Option<EntityId>,
    /// Point (monde, m) ; absent : le milieu de l'objet.
    pub point: Option<[f32; 3]>,
    /// Direction du coup ; absente : à travers le côté le plus mince.
    pub direction: Option<[f32; 3]>,
    /// Vitesse (m/s).
    pub speed: Option<f32>,
    /// Masse de ce qui frappe (kg).
    pub mass: Option<f32>,
    /// Rayon de ce qui frappe (m).
    pub radius: Option<f32>,
    /// Matière de ce qui frappe.
    pub material: Option<String>,
    /// Entité responsable, transmise à `on_break`.
    pub by: Option<EntityId>,
}

/// Limites de la destruction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SettingsRequest {
    /// Morceaux détachés gardés en même temps.
    pub max_debris: Option<u32>,
    /// Morceaux d'un objet au plus.
    pub max_pieces: Option<u16>,
    /// Débit par joueur (Ko/s).
    pub network_kb: Option<f32>,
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

pub(crate) type Components = Map<String, Value>;

/// Matières connues du monde.
///
/// # Errors
/// Données du moteur invalides.
pub fn library(world: &World) -> Result<Library, String> {
    MatterLibrary::of(world).map_err(|e| e.to_string())
}

pub(crate) fn json_of(value: &impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

pub(crate) fn within(name: &str, value: f32, lo: f32, hi: f32) -> Result<f32, String> {
    if value.is_finite() && (lo..=hi).contains(&value) {
        Ok(value)
    } else {
        Err(format!(
            "« {name} » : nombre de {lo} à {hi} attendu, reçu {value}"
        ))
    }
}

pub(crate) fn sizes(size: [f32; 3]) -> Result<Vec3, String> {
    for v in size {
        within("size", v, 0.001, 200.0)?;
    }
    Ok(Vec3::from_array(size))
}

/// Position demandée, exacte même loin du centre du monde (phase 113).
pub(crate) fn place_of(p: [f64; 3]) -> Result<DVec3, String> {
    let p = DVec3::from(p);
    if p.is_finite() {
        Ok(p)
    } else {
        Err("« position » contient un nombre infini ou invalide".to_owned())
    }
}

pub(crate) fn point(name: &str, value: [f32; 3]) -> Result<Vec3, String> {
    let p = Vec3::from_array(value);
    if p.is_finite() {
        Ok(p)
    } else {
        Err(format!("« {name} » contient un nombre infini ou invalide"))
    }
}

fn round_shape(size: Vec3) -> ColliderShape3d {
    let radius = 0.5 * size.x.min(size.z);
    if size.y <= 2.0 * radius * 1.001 {
        ColliderShape3d::Sphere {
            radius: radius.min(0.5 * size.y),
        }
    } else {
        ColliderShape3d::Capsule {
            half_height: 0.5 * size.y - radius,
            radius,
        }
    }
}

/// Composants d'une entité avant et après : seules les différences deviennent des commandes.
pub(crate) struct Draft {
    pub(crate) id: EntityId,
    pub(crate) entity: Option<Entity>,
    pub(crate) before: Components,
    pub(crate) after: Components,
}

impl Draft {
    pub(crate) fn open(
        world: &mut World,
        registry: &ComponentRegistry,
        id: Option<EntityId>,
    ) -> Result<Self, String> {
        let Some(id) = id else {
            let id = world
                .get_resource_or_insert_with(IdAllocator::default)
                .allocate();
            return Ok(Self {
                id,
                entity: None,
                before: Map::new(),
                after: Map::new(),
            });
        };
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        let before: Components = registry
            .serialize_entity(world, entity)
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect();
        Ok(Self {
            id,
            entity: Some(entity),
            after: before.clone(),
            before,
        })
    }

    pub(crate) fn set(&mut self, name: &str, value: Value) {
        self.after.insert(name.to_owned(), value);
    }

    pub(crate) fn drop(&mut self, names: &[&str]) {
        for name in names {
            self.after.remove(*name);
        }
    }

    /// Matière réelle : poids, frottement, son et aspect.
    pub(crate) fn matter(
        &mut self,
        registry: &ComponentRegistry,
        library: &Library,
        material: &str,
        finish: Option<&str>,
    ) -> Result<(), String> {
        let plan = plan_object(library, &self.after, material, finish, false)
            .map_err(|e| e.to_string())?;
        for (name, value) in plan.components {
            if registry.contains(name) {
                self.set(name, value);
            }
        }
        Ok(())
    }

    pub(crate) fn finish(self, summary: String) -> Plan {
        let id = self.id;
        let command = if self.entity.is_none() {
            Command::CreateEntity {
                id: Some(id),
                components: self.after.into_iter().collect(),
                scene_order: None,
            }
        } else {
            let removed = self
                .before
                .keys()
                .filter(|name| !self.after.contains_key(*name))
                .map(|name| Command::RemoveComponent {
                    id,
                    name: name.clone(),
                });
            let set = self
                .after
                .iter()
                .filter(|(name, value)| self.before.get(*name) != Some(value))
                .map(|(name, value)| Command::SetComponent {
                    id,
                    name: name.clone(),
                    value: value.clone(),
                });
            Command::Batch {
                label: summary.clone(),
                commands: removed.chain(set).collect(),
            }
        };
        Plan {
            command,
            id,
            summary,
        }
    }
}

/// Prépare un objet cassable : création, réglage d'un objet existant ou réparation.
///
/// # Errors
/// Ce qui manque ou ce qui est impossible, avec le remède.
pub fn object_command(
    world: &mut World,
    registry: &ComponentRegistry,
    request: ObjectRequest,
) -> Result<Plan, String> {
    let library = library(world)?;
    let mut draft = Draft::open(world, registry, request.id)?;
    let mut breakable;
    if let Some(entity) = draft.entity {
        let id = draft.id;
        if world.get::<crate::lab::TestBench>(entity).is_some() {
            return Err(format!(
                "l'entité {id} est une machine d'essai : test_bench la règle et la relance"
            ));
        }
        if let Some(rubble) = world.get::<Rubble>(entity).cloned() {
            if world.get::<StructurePart>(entity).is_some() && request.repair {
                return Err(format!(
                    "l'entité {id} est un élément porteur : structure_object avec « repair: true » \
                     la remet en place"
                ));
            }
            if request.repair {
                let scale = world
                    .get::<Transform3d>(entity)
                    .map_or(Vec3::ONE, |t| t.scale);
                breakable = mend(&mut draft, &rubble, scale)?;
            } else if let Some(strength) = request.strength {
                let strength = within("strength", strength, 0.0, 100.0)?;
                draft.set("Rubble", json_of(&Rubble { strength, ..rubble })?);
                return Ok(draft.finish(format!("objet brisé {id} : résistance {strength}")));
            } else {
                return Err(format!(
                    "l'entité {id} est déjà brisée : « repair: true » la remet entière, \
                     « strength » affaiblit ce qui tient encore"
                ));
            }
        } else if world.get::<SoftBody>(entity).is_some() {
            return Err(format!(
                "l'entité {id} est un corps mou : il se déforme au lieu de casser (soft_body)"
            ));
        } else {
            if !draft.after.contains_key("Collider3d") {
                return Err(format!(
                    "l'entité {id} n'a pas de « Collider3d » : l'ajouter, ou créer l'objet avec \
                     destruction_object sans « id »"
                ));
            }
            breakable = world
                .get::<Breakable>(entity)
                .cloned()
                .unwrap_or_else(|| Breakable {
                    anchors: if draft.after.contains_key("RigidBody3d") {
                        Anchors::None
                    } else {
                        Anchors::Bottom
                    },
                    ..Breakable::default()
                });
        }
    } else {
        let preset = request.kind.unwrap_or_default().preset();
        let size = request.size.map_or(Ok(preset.size), sizes)?;
        let at = request.position.map_or(Ok(DVec3::ZERO), place_of)?
            + (Vec3::Y * size.y * 0.5).as_dvec3();
        let yaw = within("yaw", request.yaw.unwrap_or(0.0), -3600.0, 3600.0)?;
        let mut place = Transform3d::at(at);
        place.rotation.y = yaw;
        // Une boîte est le cube du moteur mis à l'échelle ; une forme ronde se dessine
        // d'après sa découpe.
        let shape = if preset.round {
            round_shape(size)
        } else {
            place.scale = size;
            draft.set("Model3d", json!({ "model": "@cube" }));
            ColliderShape3d::Box {
                half_extents: Vec3::splat(0.5),
            }
        };
        let name = request.name.as_deref().unwrap_or(preset.name);
        draft.set("Name", json!(name));
        draft.set("Transform3d", json_of(&place)?);
        draft.set("Collider3d", json!({ "shape": shape }));
        draft.set("Material3d", json!({}));
        if request.movable.unwrap_or(preset.movable) {
            draft.set("RigidBody3d", json!({ "kind": "dynamic" }));
        }
        let material = request.material.as_deref().unwrap_or(preset.material);
        draft.matter(registry, &library, material, request.finish.as_deref())?;
        breakable = preset.breakable;
        let same = |name: &str| library.material(name).map(|m| m.id.clone()).ok();
        if same(material) != same(preset.material) {
            // Les joints sont ceux de la maçonnerie : une autre matière est d'un seul tenant.
            breakable.joint = None;
        }
        if request.movable == Some(true) {
            breakable.anchors = Anchors::None;
        }
        breakable.seed = u32::try_from(draft.id.0).unwrap_or(1);
    }
    if draft.entity.is_some() {
        if let Some(material) = &request.material {
            draft.matter(registry, &library, material, request.finish.as_deref())?;
        }
        if let Some(name) = &request.name {
            draft.set("Name", json!(name));
        }
        let misplaced = [
            ("size", request.size.is_some()),
            ("position", request.position.is_some()),
            ("yaw", request.yaw.is_some()),
            ("kind", request.kind.is_some()),
            ("movable", request.movable.is_some()),
        ];
        if let Some((name, _)) = misplaced.iter().find(|(_, given)| *given) {
            return Err(format!(
                "« {name} » ne sert qu'à la création : pour un objet existant, régler \
                 « Transform3d » ou « RigidBody3d » avec set_component"
            ));
        }
    }
    tune(&mut breakable, &request)?;
    if request.repair {
        draft.drop(&["Fissures"]);
    }
    let material = draft
        .after
        .get("RealMaterial")
        .and_then(|m| m.get("material")?.as_str())
        .unwrap_or("concrete")
        .to_owned();
    // Une matière qui plie au lieu de casser est refusée ici, avec le remède.
    let matter = Brittle::of(&library, &material)?;
    if let Some(shell) = breakable.shell {
        weigh_hollow(&mut draft, shell, matter.density as f32)?;
    }
    draft.set("Breakable", json_of(&breakable)?);
    let id = draft.id;
    let what = if request.repair {
        "réparé"
    } else {
        "cassable"
    };
    Ok(draft.finish(format!("objet {id} {what} ({material})")))
}

fn tune(b: &mut Breakable, request: &ObjectRequest) -> Result<(), String> {
    if let Some(pieces) = request.pieces {
        b.pieces = match pieces {
            0 => None,
            1 => return Err("« pieces » : au moins 2 morceaux, ou 0 pour laisser choisir".into()),
            n => Some(n.min(1000)),
        };
    }
    if let Some(shell) = request.shell {
        let shell = within("shell", shell, 0.0, 10.0)?;
        b.shell = (shell > 0.0).then_some(shell);
    }
    if let Some(joint) = request.joint {
        let joint = within("joint", joint, 0.0, 1000.0)?;
        b.joint = (joint > 0.0).then_some(joint);
    }
    if let Some(strength) = request.strength {
        b.strength = within("strength", strength, 0.0, 100.0)?;
    }
    b.anchors = request.anchors.unwrap_or(b.anchors);
    b.grain = request.grain.or(b.grain);
    b.seed = request.seed.unwrap_or(b.seed);
    Ok(())
}

/// Un objet creux ne pèse que ses parois : la physique le croit plein, sa masse volumique
/// moyenne en tient compte.
fn weigh_hollow(draft: &mut Draft, shell: f32, solid: f32) -> Result<(), String> {
    let Some(collider) = draft.after.get("Collider3d") else {
        return Ok(());
    };
    let mut collider: se_physics::Collider3d =
        serde_json::from_value(collider.clone()).map_err(|e| e.to_string())?;
    let scale = match draft.after.get("Transform3d") {
        Some(t) => {
            serde_json::from_value::<Transform3d>(t.clone())
                .map_err(|e| e.to_string())?
                .scale
        }
        None => Vec3::ONE,
    };
    let size: Vec3 = 2.0 * crate::half_extents(&collider.shape.scaled(scale));
    let inside = ((size - 2.0 * shell) / size.max(Vec3::splat(1e-6))).clamp(Vec3::ZERO, Vec3::ONE);
    collider.density = solid * (1.0 - inside.element_product());
    draft.set("Collider3d", json_of(&collider)?);
    Ok(())
}

/// Remet entier un objet brisé.
pub(crate) fn mend(draft: &mut Draft, rubble: &Rubble, scale: Vec3) -> Result<Breakable, String> {
    let undo = |v: Vec3| v / scale.abs().max(Vec3::splat(1e-6));
    let shape = rubble.shape.scaled(undo(Vec3::ONE));
    draft.drop(&["Rubble", "RubbleShards"]);
    draft.set(
        "Collider3d",
        json!({
            "shape": shape,
            "offset": undo(rubble.offset),
            "density": rubble.density,
            "friction": rubble.friction,
        }),
    );
    if let Some(model) = &rubble.model {
        draft.set("Model3d", json!({ "model": model, "tint": rubble.tint }));
    }
    if rubble.movable {
        draft.set("RigidBody3d", json!({ "kind": "dynamic" }));
    }
    Ok(Breakable {
        pieces: Some(rubble.pieces),
        shell: rubble.shell,
        anchors: rubble.anchors,
        strength: rubble.strength.max(1.0),
        joint: rubble.joint,
        grain: rubble.grain,
        seed: rubble.seed,
    })
}

/// Prépare un corps mou : création, ou transformation d'un objet existant.
///
/// # Errors
/// Matière trop rigide, taille invalide, entité introuvable, avec le remède.
pub fn soft_command(
    world: &mut World,
    registry: &ComponentRegistry,
    request: SoftRequest,
) -> Result<Plan, String> {
    let library = library(world)?;
    let mut draft = Draft::open(world, registry, request.id)?;
    let old = draft.entity.and_then(|e| world.get::<SoftBody>(e).cloned());
    let collider = draft.entity.and_then(|e| {
        world
            .get::<se_physics::Collider3d>(e)
            .map(|c| c.shape.clone())
    });
    let shape = match (&old, collider, request.shape, request.size) {
        (Some(body), _, None, None) => body.shape.clone(),
        (None, Some(shape), None, None) => shape,
        (_, _, kind, size) => {
            let size = sizes(size.unwrap_or([0.5; 3]))?;
            // Une taille seule garde la forme de l'objet.
            let current = old.as_ref().map(|body| match body.shape {
                ColliderShape3d::Sphere { .. } => SoftKind::Ball,
                ColliderShape3d::Capsule { .. } => SoftKind::Capsule,
                ColliderShape3d::Cylinder { .. } => SoftKind::Cylinder,
                _ => SoftKind::Box,
            });
            match kind.or(current).unwrap_or_default() {
                SoftKind::Box => ColliderShape3d::Box {
                    half_extents: size * 0.5,
                },
                SoftKind::Ball => ColliderShape3d::Sphere {
                    radius: 0.5 * size.min_element(),
                },
                SoftKind::Capsule => round_shape(size),
                SoftKind::Cylinder => ColliderShape3d::Cylinder {
                    half_height: 0.5 * size.y,
                    radius: 0.5 * size.x.min(size.z),
                },
            }
        }
    };
    crate::SoftMesh::accepts(&shape)?;
    let created = old.is_none();
    let mut body = SoftBody {
        shape: shape.clone(),
        ..old.unwrap_or_else(|| SoftBody::new(shape))
    };
    if let Some(young) = request.young {
        let young = within("young", young, 0.0, 1000.0)?;
        body.young = (young > 0.0).then_some(young);
    }
    if let Some(density) = request.density {
        let density = within("density", density, 0.0, 30_000.0)?;
        body.density = (density > 0.0).then_some(density);
    }
    if let Some(poisson) = request.poisson {
        body.poisson = Some(within("poisson", poisson, 0.0, 0.49)?);
    }
    if let Some(friction) = request.friction {
        body.friction = within("friction", friction, 0.0, 5.0)?;
    }
    if let Some(damping) = request.damping {
        body.damping = within("damping", damping, 0.0, 0.99)?;
    }
    if let Some(strength) = request.strength {
        body.strength = within("strength", strength, 0.01, 1.0)?;
    }
    if let Some(cells) = request.cells {
        let (lo, hi) = (f32::from(CELLS.0), f32::from(CELLS.1));
        within("cells", f32::from(cells), lo, hi)?;
        body.cells = cells;
    }
    body.pinned = request.pinned.unwrap_or(body.pinned);

    if draft.entity.is_none() {
        let at = request.position.map_or(Ok(DVec3::Y), place_of)?;
        draft.set("Name", json!("Corps mou"));
        draft.set("Transform3d", json_of(&Transform3d::at(at))?);
        draft.set("Material3d", json!({}));
    } else if let (Some(position), Some(entity)) = (request.position, draft.entity) {
        let mut place = world
            .get::<Transform3d>(entity)
            .copied()
            .unwrap_or_default();
        place.set_position(place_of(position)?);
        draft.set("Transform3d", json_of(&place)?);
        draft.drop(&["SoftShape"]);
    }
    if let Some(name) = &request.name {
        draft.set("Name", json!(name));
    }
    if created {
        draft.drop(&[
            "Breakable",
            "Collider3d",
            "RigidBody3d",
            "Model3d",
            "Rubble",
            "RubbleShards",
        ]);
    }
    let known = draft
        .after
        .get("RealMaterial")
        .and_then(|m| m.get("material")?.as_str())
        .map(str::to_owned);
    if request.material.is_some() || known.is_none() {
        let material = request.material.as_deref().unwrap_or(DEFAULT_SOFT_MATTER);
        draft.matter(registry, &library, material, None)?;
    }
    let material = draft
        .after
        .get("RealMaterial")
        .and_then(|m| m.get("material")?.as_str())
        .unwrap_or(DEFAULT_SOFT_MATTER)
        .to_owned();
    if created && request.friction.is_none() {
        let m = library.material(&material).map_err(|e| e.to_string())?;
        body.friction = library.physics(m, false).friction.value as f32;
    }
    let matter = SoftMatter::of(&library, &material, &body)?;
    if body.shape.validate().is_ok() && draft.before.get("SoftBody") != Some(&json_of(&body)?) {
        // Nouvelle forme ou nouvelle finesse : il repart au repos.
        draft.drop(&["SoftShape"]);
    }
    draft.set("SoftBody", json_of(&body)?);
    let id = draft.id;
    let summary = format!(
        "corps mou {id} : {material}, {} MPa, {:.0} kg/m³",
        matter.young / 1e6,
        matter.density
    );
    Ok(draft.finish(summary))
}

/// Règle les limites de la destruction dans la scène.
///
/// # Errors
/// Valeur hors limites.
pub fn settings_command(world: &mut World, request: SettingsRequest) -> Result<Plan, String> {
    let mut query = world.query::<(&EntityId, &DestructionSettings)>();
    let known = query.iter(world).next().map(|(id, s)| (*id, *s));
    let mut settings = known.map_or_else(DestructionSettings::default, |(_, s)| s);
    if let Some(max) = request.max_debris {
        settings.max_debris = max.min(20_000);
    }
    if let Some(max) = request.max_pieces {
        settings.max_pieces = within(
            "max_pieces",
            f32::from(max),
            2.0,
            f32::from(crate::pattern::MAX_PIECES),
        )? as u16;
    }
    if let Some(kb) = request.network_kb {
        settings.network_kb = within("network_kb", kb, 0.5, 1000.0)?;
    }
    let value = json_of(&settings)?;
    let (id, command) = match known {
        Some((id, _)) => (
            id,
            Command::SetComponent {
                id,
                name: "DestructionSettings".to_owned(),
                value,
            },
        ),
        None => {
            let id = world
                .get_resource_or_insert_with(IdAllocator::default)
                .allocate();
            let components = [
                ("Name".to_owned(), json!("Réglages de destruction")),
                ("DestructionSettings".to_owned(), value),
            ];
            (
                id,
                Command::CreateEntity {
                    id: Some(id),
                    components: components.into_iter().collect(),
                    scene_order: None,
                },
            )
        }
    };
    Ok(Plan {
        command,
        id,
        summary: format!(
            "destruction : {} débris au plus, {} morceaux par objet, {} Ko/s par joueur",
            settings.max_debris, settings.max_pieces, settings.network_kb
        ),
    })
}

/// Coup prêt à être donné, avec ce qu'il va faire.
fn impact_of(world: &World, entity: Entity, request: &HitRequest) -> Result<Impact, String> {
    let place = world
        .get::<Transform3d>(entity)
        .copied()
        .ok_or("l'objet n'a pas de « Transform3d »")?;
    let (shape, offset) = if let Some(r) = world.get::<Rubble>(entity) {
        (r.shape.clone(), r.offset)
    } else if let Some(c) = world.get::<se_physics::Collider3d>(entity) {
        (c.shape.scaled(place.scale), c.offset * place.scale)
    } else {
        return Err("l'objet n'a pas de « Collider3d »".to_owned());
    };
    let center = place.translation + place.quat() * offset;
    let half = crate::pattern::half_extents(&shape);
    let thin = if half.z <= half.x && half.z <= half.y {
        Vec3::NEG_Z
    } else if half.x <= half.y {
        Vec3::NEG_X
    } else {
        Vec3::NEG_Y
    };
    let direction = match request.direction {
        Some(d) => point("direction", d)?
            .try_normalize()
            .ok_or("« direction » est nulle")?,
        None => place.quat() * thin,
    };
    let library = library(world)?;
    let material = request.material.as_deref().unwrap_or("steel");
    let striker = library.material(material).map_err(|e| e.to_string())?;
    let mass = within("mass", request.mass.unwrap_or(5.0), 1e-4, 1e6)?;
    let density = striker.value(Property::Density).unwrap_or(7850.0) as f32;
    // Boule de cette masse dans cette matière.
    let ball = (mass / density * 3.0 / (4.0 * std::f32::consts::PI)).cbrt();
    Ok(Impact {
        point: request.point.map_or(Ok(center), |p| point("point", p))?,
        direction,
        speed: within("speed", request.speed.unwrap_or(15.0), 0.0, 5000.0)?,
        mass,
        radius: within("radius", request.radius.unwrap_or(ball), 1e-3, 100.0)?,
        young: striker
            .value(Property::YoungModulus)
            .map_or(crate::strength::DEFAULT_YOUNG, |v| v as f32 * 1e9),
    })
}

/// Frappe un objet cassable au prochain tick. Renvoie la force du choc, celle qu'il faut pour
/// casser l'objet, et s'il va céder.
///
/// # Errors
/// Objet introuvable ou incassable, avec le remède.
pub fn hit(world: &mut World, request: &HitRequest) -> Result<Value, String> {
    let id = request
        .id
        .ok_or("« id » manquant : l'objet cassable à frapper")?;
    let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
    let by = match request.by {
        Some(by) => Some(entity_by_id(world, by).map_err(|e| e.to_string())?),
        None => None,
    };
    let impact = impact_of(world, entity, request)?;
    if crate::structure::bends_here(world, entity) {
        return strike_metal(world, (id, entity), by, impact);
    }
    let resistance = resistance_of(world, entity)?;
    let height = world.get::<Transform3d>(entity).map_or(0.0, |t| {
        (t.quat().inverse() * (impact.point - t.translation)).y
    });
    let failure = resistance.hit(&impact, height);
    let (force, contact) = resistance.impact_force(&impact);
    let needed = resistance.breaking_force(contact, f64::from(height));
    let speed = resistance.breaking_speed(&impact, height);
    let held = crate::structure::withstands(world, entity, &impact);
    world
        .get_resource_mut::<Ruins>()
        .ok_or("la destruction n'est pas installée dans cette scène")?
        .strike(entity, by, impact);
    Ok(json!({
        "id": id,
        "breaks": failure.is_some() && !held,
        "force_newtons": force,
        "breaking_force_newtons": needed,
        "breaking_speed": speed,
        "energy_joules": 0.5 * impact.mass * impact.speed * impact.speed,
        "next": "avancer d'un tick (step) pour voir le résultat, puis destruction_state",
    }))
}

/// Coup sur un élément porteur en métal : il plie, ou se déchire.
fn strike_metal(
    world: &mut World,
    (id, entity): (EntityId, Entity),
    by: Option<Entity>,
    impact: Impact,
) -> Result<Value, String> {
    let blow = crate::structure::blow(world, entity, &impact)
        .ok_or("cet élément n'est lié à rien : avancer d'un tick (step), puis recommencer")?;
    world
        .get_resource_mut::<Ruins>()
        .ok_or("la destruction n'est pas installée dans cette scène")?
        .strike(entity, by, impact);
    Ok(json!({
        "id": id,
        "breaks": blow.turn >= blow.tears_at,
        "bends": blow.turn > 0.0,
        "bend_degrees": blow.turn.to_degrees(),
        "tears_at_degrees": blow.tears_at.to_degrees(),
        "energy_joules": blow.energy,
        "energy_before_bending_joules": blow.elastic,
        "next": "avancer d'un tick (step) pour voir le résultat, puis structure_state",
    }))
}

/// Ce qui est cassable, brisé ou mou en ce moment, avec les résistances, les cassures
/// récentes et les problèmes.
pub fn describe_state(world: &mut World, only: Option<EntityId>) -> Value {
    let keep = |id: Option<EntityId>| only.is_none() || id == only;
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(9.81, |c| -c.gravity.y);
    let mut query = world.query::<(Entity, Option<&EntityId>)>();
    let mut all: Vec<(Option<EntityId>, Entity)> = query
        .iter(world)
        .map(|(e, id)| (id.copied(), e))
        .filter(|(id, e)| {
            keep(*id)
                && (world.get::<Breakable>(*e).is_some()
                    || world.get::<Rubble>(*e).is_some()
                    || world.get::<SoftBody>(*e).is_some()
                    || world.get::<TestBench>(*e).is_some())
        })
        .collect();
    all.sort_unstable();
    let (mut whole, mut broken, mut soft) = (Vec::new(), Vec::new(), Vec::new());
    let mut benches = Vec::new();
    for (id, e) in all {
        if let Some(bench) = world.get::<TestBench>(e) {
            let report = library(world).and_then(|l| crate::lab::run(&l, &bench.test));
            benches.push(describe_bench(id, bench, report));
            continue;
        }
        let material = world.get::<RealMaterial>(e).map(|m| m.material.clone());
        if let Some(body) = world.get::<SoftBody>(e) {
            soft.push(describe_soft(world, e, id, body, material));
            continue;
        }
        let strength = match resistance_of(world, e) {
            _ if crate::structure::bends_here(world, e) => {
                json!({ "bends": true, "next": "structure_state mesure ce qu'il porte" })
            }
            Ok(r) => {
                let impact = impact_of(world, e, &HitRequest::default());
                json!({
                    "breaking_speed_of_5_kg": impact.ok().and_then(|i| r.breaking_speed(&i, 0.0)),
                    "load_at_center_kg": r.breaking_force(0.05, 0.0) / f64::from(gravity.max(0.1)),
                    "assumptions": r.matter().assumptions,
                })
            }
            Err(text) => json!({ "problem": text }),
        };
        if let Some(b) = world.get::<Breakable>(e) {
            whole.push(json!({
                "id": id, "material": material, "strength": b.strength,
                "anchors": b.anchors, "resistance": strength,
                "wear": world.get::<Fissures>(e).map(|f| f.wear),
                "cracks": world.get::<Fissures>(e).map(|f| &f.cracks),
            }));
        } else if let Some(r) = world.get::<Rubble>(e) {
            let shards = world.get::<RubbleShards>(e).cloned().unwrap_or_default();
            let total = world
                .get_resource::<Ruins>()
                .and_then(|r| r.pattern(e))
                .map_or(usize::from(r.pieces), |p| p.shards.len());
            let moving = shards.loose.iter().filter(|s| !s.resting).count();
            broken.push(json!({
                "id": id, "material": material, "pieces": total,
                "held": total.saturating_sub(shards.loose.len() + shards.gone.len()),
                "loose": shards.loose.len(), "moving": moving, "removed": shards.gone.len(),
                "resistance": strength,
            }));
        }
    }
    let ruins = world.get_resource::<Ruins>();
    let breaks: Vec<&crate::step::BreakReport> = ruins
        .into_iter()
        .flat_map(Ruins::history)
        .filter(|b| keep(b.id))
        .collect();
    let problems: Vec<Value> = ruins
        .into_iter()
        .flat_map(Ruins::problems)
        .chain(
            world
                .get_resource::<Softs>()
                .into_iter()
                .flat_map(Softs::problems),
        )
        .filter(|(id, _)| keep(*id))
        .map(|(id, text)| json!({ "id": id, "problem": text }))
        .collect();
    json!({
        "breakable": whole,
        "broken": broken,
        "soft": soft,
        "benches": benches,
        "breaks": breaks,
        "problems": problems,
        "totals": ruins.map(Ruins::stats),
    })
}

/// Machine d'essai : où elle en est, et son résultat.
fn describe_bench(
    id: Option<EntityId>,
    bench: &TestBench,
    report: Result<crate::lab::Report, String>,
) -> Value {
    let report = match report {
        Ok(report) => report,
        Err(problem) => return json!({ "id": id, "test": bench.test, "problem": problem }),
    };
    let [travel, force, cracked] = crate::lab::point_at(&report, bench.progress);
    json!({
        "id": id, "material": report.material, "trial": report.trial,
        "progress": bench.progress, "running": bench.running,
        "travel_mm": travel, "force_newtons": force, "cracked": cracked,
        "strength_mpa": report.stress, "expected": report.expected, "verdict": report.verdict,
    })
}

fn describe_soft(
    world: &World,
    entity: Entity,
    id: Option<EntityId>,
    body: &SoftBody,
    material: Option<String>,
) -> Value {
    let name = material.as_deref().unwrap_or(DEFAULT_SOFT_MATTER);
    let matter = library(world).and_then(|l| SoftMatter::of(&l, name, body));
    let shape = world.get::<SoftShape>(entity).cloned().unwrap_or_default();
    let mesh = world.get_resource::<Softs>().and_then(|s| s.mesh(entity));
    let (lo, hi) = shape
        .points
        .iter()
        .fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    let speed = shape
        .velocities
        .iter()
        .map(|v| v.length())
        .fold(0.0, f32::max);
    json!({
        "id": id,
        "material": name,
        "matter": matter.ok(),
        "points": shape.points.len(),
        "size": (!shape.points.is_empty()).then(|| (hi - lo).to_array()),
        "volume_percent": mesh.filter(|m| m.points.len() == shape.points.len()).map(|m| {
            100.0 * m.volume(&shape.points) / m.volume(&m.points).max(1e-12)
        }),
        "fastest_point": speed,
        "resting": shape.resting,
    })
}
