//! Étude des objets, une fois par modèle, taille et main, dans un fil à part.
//!
//! Le résultat sert [`THINK`] secondes plus tard, ou dès qu'il est prêt si la machine est lente.

use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::{Arc, OnceLock};

use glam::{Quat, Vec3};
use se_anim::AnimAssets;
use se_anim::fingers::HandShape;
use se_ecs::entity::Entity;
use se_ecs::prelude::Resource;
use se_ecs::world::World;
use se_ecs::{Grip, Model3d, Transform3d};
use se_physics::Collider3d;

use crate::choice::Need;
use crate::live::Side;
use crate::mesh::Mesh;
use crate::plan::{Item, Plan, plans};

/// Temps laissé au choix d'une prise (s), proche du temps de réaction d'une personne.
pub const THINK: f32 = 0.4;

/// Triangles des formes fournies avec le moteur (« @cube »), donnés par le rendu.
#[derive(Resource, Clone, Copy)]
pub struct BuiltinShapes(pub fn(&str) -> Option<Vec<[Vec3; 3]>>);

/// Objet étudié pour une main.
#[derive(Debug)]
pub struct Study {
    /// Objet, à l'échelle de la main.
    pub item: Item,
    /// Prises trouvées, la meilleure d'abord.
    pub plans: Vec<Plan>,
}

impl Study {
    /// Une prise, et toutes celles que la rondeur de l'objet en tire.
    pub fn around<'a>(&'a self, plan: &'a Plan) -> impl Iterator<Item = Plan> + 'a {
        let turned = self.item.axes.iter().flat_map(move |(center, axis)| {
            (1..TURNS).map(move |i| {
                let turn = Quat::from_axis_angle(*axis, TAU * i as f32 / TURNS as f32);
                Plan {
                    at: *center + turn * (plan.at - *center),
                    turn: turn * plan.turn,
                    ..plan.clone()
                }
            })
        });
        std::iter::once(plan.clone()).chain(turned)
    }
}

/// Angles essayés autour d'un objet rond.
const TURNS: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    shape: String,
    scale: [i32; 3],
    wanted: Option<Grip>,
    mass: i32,
    hand: String,
    side: Side,
}

type Studied = Result<Arc<Study>, String>;

/// Une étude, faite par le premier fil qui en a besoin ; les autres l'attendent.
#[derive(Clone)]
pub(crate) struct Pending {
    done: Arc<OnceLock<Studied>>,
    job: Arc<dyn Fn() -> Studied + Send + Sync>,
}

impl Pending {
    pub(crate) fn wait(&self) -> Studied {
        self.done.get_or_init(|| (self.job)()).clone()
    }
}

/// Objets déjà étudiés.
#[derive(Resource, Default)]
pub struct Studies(HashMap<Key, Pending>);

impl Studies {
    /// Nombre d'études gardées.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Aucune étude.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Ce qu'il faut pour étudier un objet, relevé dans le monde.
enum Source {
    File(std::path::PathBuf),
    Shape(Vec<[Vec3; 3]>),
}

/// Forme de la main de `who`, ou la main de référence si le modèle n'a pas de doigts.
#[must_use]
pub fn hand_shape(world: &World, who: Entity, side: Side) -> Arc<HandShape> {
    let own = world.get::<Model3d>(who).and_then(|m| {
        let skeleton = world
            .get_resource::<AnimAssets>()?
            .skeleton(&m.model)
            .ok()?;
        let hand = skeleton.hands[side.index()].as_ref()?;
        Some(Arc::new(hand.shape.clone()))
    });
    own.unwrap_or_else(|| Arc::new(HandShape::standard(side == Side::Right).clone()))
}

fn source(world: &World, item: Entity) -> Result<(String, Source), String> {
    if let Some(model) = world.get::<Model3d>(item) {
        let name = model.model.clone();
        if name.starts_with('@') {
            let shape = world
                .get_resource::<BuiltinShapes>()
                .and_then(|b| b.0(&name));
            if let Some(shape) = shape {
                return Ok((name, Source::Shape(shape)));
            }
        } else if let Some(assets) = world.get_resource::<AnimAssets>() {
            let path = assets.root().join(&name);
            return Ok((name, Source::File(path)));
        }
    }
    let collider = world
        .get::<Collider3d>(item)
        .ok_or("objet sans modèle ni collision : rien à saisir")?;
    let (points, faces) = collider.shape.triangles(Vec3::ONE)?;
    let at = |i: u32| points[i as usize] + collider.offset;
    let shape: Vec<[Vec3; 3]> = faces.iter().map(|f| f.map(at)).collect();
    Ok((
        format!("collision {:?}", collider.shape),
        Source::Shape(shape),
    ))
}

fn mesh(source: &Source, scale: Vec3) -> Result<Mesh, String> {
    match source {
        Source::File(path) => {
            let bytes = std::fs::read(path)
                .map_err(|e| format!("modèle « {} » illisible : {e}", path.display()))?;
            Mesh::from_glb(&bytes, scale)
        }
        Source::Shape(shape) => Mesh::new(shape.iter().map(|t| t.map(|p| p * scale))),
    }
}

/// Triangles d'un objet, dans son repère, sans échelle.
pub(crate) fn own_shape(world: &World, item: Entity) -> Result<Vec<[Vec3; 3]>, String> {
    let (_, source) = source(world, item)?;
    Ok(mesh(&source, Vec3::ONE)?.triangles().to_vec())
}

fn work(source: &Source, scale: Vec3, need: Need, shape: &HandShape) -> Studied {
    let mesh = mesh(source, scale)?;
    let item = Item::new(mesh, need);
    let plans = plans(&item, shape);
    Ok(Arc::new(Study { item, plans }))
}

/// Étude de `item` pour une main de `who` : celle qui existe, ou une nouvelle, encore à faire.
///
/// # Errors
/// Objet sans forme.
pub(crate) fn study(
    world: &mut World,
    who: Entity,
    side: Side,
    item: Entity,
    need: Need,
) -> Result<Pending, String> {
    let (shape_name, source) = source(world, item)?;
    let size = |e: Entity| world.get::<Transform3d>(e).map_or(Vec3::ONE, |t| t.scale);
    let scale = size(item) / size(who).x.abs().max(1e-3);
    let key = Key {
        shape: shape_name,
        scale: (scale * 1e4).round().as_ivec3().to_array(),
        wanted: need.wanted,
        // Un quart de plus ou de moins ne change pas la prise.
        mass: (need.mass.max(1e-3).log2() * 2.0).round() as i32,
        hand: world
            .get::<Model3d>(who)
            .map_or_else(String::new, |m| m.model.clone()),
        side,
    };
    let hand = hand_shape(world, who, side);
    let mut studies = world.get_resource_or_insert_with(Studies::default);
    let pending = studies.0.entry(key).or_insert_with(|| Pending {
        done: Arc::default(),
        job: Arc::new(move || work(&source, scale, need.clone(), &hand)),
    });
    Ok(pending.clone())
}
