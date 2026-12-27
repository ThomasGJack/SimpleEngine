//! Les créatures d'une partie : du composant au corps physique, et retour.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use glam::{DVec3, EulerRot, Vec3};
use se_brain::Network;
use se_core::{Engine, FixedStep, Tick};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::{Mut, World};
use se_ecs::{
    ComponentRegistry, CreaturePose, EcsError, EntityId, Transform3d, find_entity, link_id,
};
use se_physics::Physics3d;
use serde::{Deserialize, Serialize};

use crate::gait::{Brains, Command, Mind, Stance, brain_spec, check_brain, newborn};
use crate::lessons::Lessons;
use crate::pilot::Shared;
use crate::plan::CreaturePlan;
use crate::rig::{Felt, Rig};

/// Une créature qui marche par la physique. Sa place (`Transform3d`) est le centre de son tronc.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureBody {
    /// Son corps.
    pub plan: CreaturePlan,
    /// Cerveau de marche (`.sebrain`) ; absent : ce que savent déjà les corps de sa famille.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walk: Option<String>,
    /// Cerveau de relevé (`.sebrain`) ; absent : idem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rise: Option<String>,
}

/// Ce qu'on demande à une créature. Sans ce composant, elle reste debout sur place.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CreatureWalk {
    /// Vitesse (m/s). Avec un but, 0 vaut son allure de voyage.
    pub speed: f32,
    /// Vitesse vers la droite (m/s), sans but.
    #[serde(skip_serializing_if = "is_zero")]
    pub aside: f32,
    /// Virage (rad/s), positif vers la gauche, sans but.
    #[serde(skip_serializing_if = "is_zero")]
    pub turn: f32,
    /// Où aller (m).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<Vec3>,
    /// Entité à suivre ; passe avant `goal`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow: Option<EntityId>,
    /// Distance (m) à laquelle elle s'arrête du but ; 0 : une longueur de corps.
    #[serde(skip_serializing_if = "is_zero")]
    pub stop: f32,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "forme demandée par serde"
)]
fn is_zero(x: &f32) -> bool {
    *x == 0.0
}

/// État d'une créature, tenu par le serveur.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CreatureLife {
    /// Debout, tombée ou en train de se relever.
    pub stance: Stance,
    /// Chutes depuis le début.
    pub falls: u32,
    /// Vitesse au sol (m/s).
    pub speed: f32,
    /// Chemin parcouru (m).
    pub walked: f32,
    /// Arrivée à son but.
    pub arrived: bool,
}

/// Créature connue du calcul.
struct Known {
    creature: CreatureBody,
    plan: Arc<CreaturePlan>,
    shared: Shared,
    /// Ce que le calcul a écrit : un autre placement est un déplacement voulu.
    wrote: Transform3d,
    joints: String,
}

type Loaded = Result<Arc<Network>, String>;

/// Créatures de la scène (ressource). Tout se reconstruit à partir de l'ECS.
#[derive(Resource, Default)]
pub struct Creatures {
    root: PathBuf,
    known: BTreeMap<Entity, Known>,
    problems: BTreeMap<Entity, String>,
    /// Cerveaux lus, avec la date de leur fichier : un autre peut prendre le même nom.
    brains: HashMap<String, (Option<SystemTime>, Loaded)>,
    /// Durée du dernier tick passée dans les cerveaux (ms), sur un seul fil.
    pub brain_ms: f32,
}

impl Creatures {
    /// Créatures qui ne peuvent pas vivre, avec le remède.
    pub fn problems(&self) -> impl Iterator<Item = (Entity, &str)> {
        self.problems.iter().map(|(e, t)| (*e, t.as_str()))
    }

    /// Nombre de créatures.
    #[must_use]
    pub fn len(&self) -> usize {
        self.known.len()
    }

    /// `true` s'il n'y en a aucune.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.known.is_empty()
    }

    /// Ce que sent `entity` de son corps.
    #[must_use]
    pub fn felt(&self, entity: Entity) -> Option<Felt> {
        Some(self.known.get(&entity)?.shared.lock().mind.felt.clone())
    }

    /// Relit les cerveaux au prochain tick (un entraînement vient d'en écrire un).
    pub fn forget_brains(&mut self) {
        self.brains.clear();
        for known in self.known.values_mut() {
            // Un autre corps que le sien : la créature reprend sa place avec son nouveau cerveau.
            known.creature.plan.version = 0;
        }
    }

    /// Bouscule `entity` : `kick` (m/s) s'ajoute à la vitesse de tout son corps.
    pub fn push(&self, physics: &mut Physics3d, entity: Entity, kick: Vec3) -> bool {
        let Some(known) = self.known.get(&entity) else {
            return false;
        };
        known.shared.lock().rig.push(physics.rapier_mut(), kick);
        true
    }

    fn brain(&mut self, path: &str) -> Loaded {
        let date = std::fs::metadata(se_core::asset_path(&self.root, path))
            .and_then(|m| m.modified())
            .ok();
        if let Some((known, brain)) = self.brains.get(path)
            && *known == date
        {
            return brain.clone();
        }
        let brain = load(&self.root, path);
        self.brains.insert(path.to_owned(), (date, brain.clone()));
        brain
    }

    /// Cerveaux de `creature` : les siens, ou ceux de sa famille.
    ///
    /// # Errors
    /// Fichier absent, illisible, ou d'une autre sorte de cerveau.
    pub fn brains(&mut self, creature: &CreatureBody) -> Result<Brains, String> {
        let innate = innate(&creature.plan);
        Ok(Brains {
            walk: match &creature.walk {
                Some(path) => self.brain(path)?,
                None => innate.walk,
            },
            rise: match &creature.rise {
                Some(path) => Some(self.brain(path)?),
                None => innate.rise,
            },
        })
    }
}

fn load(root: &Path, path: &str) -> Loaded {
    let brain = se_brain::load_brain(root, path).map_err(|e| e.to_string())?;
    check_brain(&brain.spec).map_err(|e| e.to_string())?;
    Ok(Arc::new(brain.net))
}

/// Ce qu'une autruche, un chien à trois pattes, un chien et une araignée ont appris en quelques
/// minutes (exemple `creature`). Ailleurs, l'instinct suffit pour commencer.
fn lessons_of(legs: usize) -> (Option<&'static [u8]>, Option<&'static [u8]>) {
    match legs {
        2 => (Some(include_bytes!("../brains/marche-2.bin")), None),
        3 => (
            Some(include_bytes!("../brains/marche-3.bin")),
            Some(include_bytes!("../brains/releve-3.bin")),
        ),
        4 => (None, Some(include_bytes!("../brains/releve-4.bin"))),
        7.. => (None, Some(include_bytes!("../brains/releve-8.bin"))),
        _ => (None, None),
    }
}

/// Une créature qui n'a rien appris : son instinct seul.
#[must_use]
pub fn untaught() -> Brains {
    let net = Arc::new(newborn(&brain_spec("inné"), 1));
    Brains {
        walk: Arc::clone(&net),
        rise: Some(net),
    }
}

/// Ce que sait déjà une créature de cette famille : la marche d'un corps proche, ou l'instinct seul.
#[must_use]
pub fn innate(plan: &CreaturePlan) -> Brains {
    let spec = brain_spec("inné");
    let base = untaught();
    let (walk, rise) = lessons_of(plan.legs.len());
    let learned = |bytes: Option<&[u8]>| {
        let net = Network::from_bytes(bytes?, &spec, "inné").ok()?;
        Some(Arc::new(net))
    };
    Brains {
        walk: learned(walk).unwrap_or(base.walk),
        rise: learned(rise).or(base.rise),
    }
}

/// Enregistre les composants des créatures.
///
/// # Errors
/// [`EcsError::DuplicateName`] si un autre composant porte l'un de ces noms.
pub fn register_creature_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if registry.contains("CreatureBody") {
        return Ok(());
    }
    registry.register::<CreatureBody>("CreatureBody")?;
    registry.register::<CreatureWalk>("CreatureWalk")?;
    registry.link_entities("CreatureWalk", |v, map| link_id(v.get_mut("follow"), map));
    registry.register::<CreatureLife>("CreatureLife")
}

/// Installe les créatures autour de la physique. `root` : racine des assets, où sont les cerveaux.
///
/// # Errors
/// Voir [`register_creature_components`].
pub fn install_creatures(engine: &mut Engine, root: impl Into<PathBuf>) -> Result<(), EcsError> {
    register_creature_components(&mut engine.registry)?;
    let root = root.into();
    if let Some(mut known) = engine.world.get_resource_mut::<Creatures>() {
        if known.root != root {
            known.root = root;
            known.brains.clear();
        }
        return Ok(());
    }
    engine.world.insert_resource(Creatures {
        root,
        ..Creatures::default()
    });
    engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .reset("creatures", |world, _| {
            if let Some(mut all) = world.get_resource_mut::<Creatures>() {
                let root = std::mem::take(&mut all.root);
                *all = Creatures {
                    root,
                    ..Creatures::default()
                };
            }
            // Une leçon parle d'une créature de la scène quittée.
            world.insert_resource(Lessons::default());
        });
    engine.world.insert_resource(Lessons::default());
    crate::script::install_script_api(&mut engine.world);
    engine.add_fixed_systems(creatures_before_physics.before(se_physics::physics3d_step));
    engine.add_fixed_systems(creatures_after_physics.after(se_physics::physics3d_step));
    Ok(())
}

fn with_creatures(world: &mut World, run: impl FnOnce(&mut World, &mut Physics3d, &mut Creatures)) {
    if !world.contains_resource::<Physics3d>() || !world.contains_resource::<Creatures>() {
        return;
    }
    world.resource_scope(|world, mut all: Mut<'_, Creatures>| {
        world.resource_scope(|world, mut physics: Mut<'_, Physics3d>| {
            run(world, &mut physics, &mut all);
        });
    });
}

/// Fait naître, bouger et disparaître les corps, puis transmet les ordres.
pub(crate) fn creatures_before_physics(world: &mut World) {
    let better = world
        .get_resource_mut::<Lessons>()
        .is_some_and(|mut l| l.news());
    if better && let Some(mut all) = world.get_resource_mut::<Creatures>() {
        all.forget_brains();
    }
    let mut query = world.query_filtered::<Entity, (With<CreatureBody>, With<Transform3d>)>();
    let present: Vec<Entity> = query.iter(world).collect();
    if present.is_empty()
        && world
            .get_resource::<Creatures>()
            .is_none_or(|c| c.is_empty() && c.problems.is_empty())
    {
        return;
    }
    with_creatures(world, |world, physics, all| {
        let gone: Vec<Entity> = all
            .known
            .keys()
            .filter(|e| present.binary_search(e).is_err() && !present.contains(e))
            .copied()
            .collect();
        for entity in gone {
            leave(physics, all, entity);
        }
        all.problems.retain(|e, _| present.contains(e));
        for entity in present {
            settle(world, physics, all, entity);
            if let Some(known) = all.known.get(&entity) {
                let command = order(world, entity, known);
                known.shared.lock().command = command;
            }
        }
    });
}

fn leave(physics: &mut Physics3d, all: &mut Creatures, entity: Entity) {
    if let Some(known) = all.known.remove(&entity) {
        physics.remove_driver(entity);
        known.shared.lock().rig.remove(physics.rapier_mut());
    }
}

/// Le corps de `entity` est celui de son composant, à la place de son `Transform3d`.
fn settle(world: &World, physics: &mut Physics3d, all: &mut Creatures, entity: Entity) {
    let (Some(creature), Some(place)) = (
        world.get::<CreatureBody>(entity),
        world.get::<Transform3d>(entity),
    ) else {
        return;
    };
    let same = all.known.get(&entity).map(|k| {
        let moved = k.wrote.position().distance(place.position()) > 1e-3
            || k.wrote.quat().angle_between(place.quat()) > 0.01;
        (k.creature == *creature, !moved)
    });
    if same == Some((true, true)) {
        return;
    }
    if same.is_none() && all.problems.contains_key(&entity) && !changed(world, entity) {
        return;
    }
    leave(physics, all, entity);
    all.problems.remove(&entity);
    let ready = creature
        .plan
        .validate()
        .map_err(|e| e.to_string())
        .and_then(|()| all.brains(creature));
    let brains = match ready {
        Ok(brains) => brains,
        Err(e) => {
            all.problems.insert(entity, e);
            return;
        }
    };
    let plan = Arc::new(creature.plan.clone());
    let rapier = physics.rapier_mut();
    let rig = Rig::insert(rapier, entity, &plan, place.position(), place.quat());
    let mut mind = Mind::new(&plan);
    // Une partie reprise retrouve la créature dans sa pose.
    if same.is_none() {
        if let Some(pose) = world.get::<CreaturePose>(entity) {
            rig.restore(rapier, &pose.turns());
        }
        if let Some(life) = world.get::<CreatureLife>(entity) {
            mind.stance = life.stance;
            mind.falls = life.falls;
        }
    }
    rig.feel(rapier, &mut mind.felt);
    let shared = Shared::new(rig, mind);
    physics.set_driver(entity, shared.pilot(&plan, brains));
    all.known.insert(
        entity,
        Known {
            creature: creature.clone(),
            plan,
            shared,
            wrote: *place,
            joints: String::new(),
        },
    );
}

fn changed(world: &World, entity: Entity) -> bool {
    use se_ecs::change_detection::DetectChanges;
    world
        .get_entity(entity)
        .ok()
        .and_then(|e| e.get_ref::<CreatureBody>().map(|r| r.is_changed()))
        .unwrap_or(false)
}

/// Où elle doit aller, et à quelle distance s'arrêter.
fn goal(world: &mut World, walk: &CreatureWalk, plan: &CreaturePlan) -> Option<(DVec3, f32)> {
    let to = match walk.follow {
        Some(id) => find_entity(world, id)
            .and_then(|e| world.get::<Transform3d>(e))
            .map(Transform3d::position),
        None => walk.goal.map(Vec3::as_dvec3),
    };
    let stop = if walk.stop > 0.0 {
        walk.stop
    } else {
        plan.body.z.max(plan.leg_length())
    };
    Some((to?, stop))
}

/// Traduit l'ordre du jeu en consigne pour le cerveau.
fn order(world: &mut World, entity: Entity, known: &Known) -> Command {
    let Some(walk) = &world.get::<CreatureWalk>(entity).copied() else {
        return Command::default();
    };
    let plan = &known.plan;
    let time = (plan.leg_length() / 9.81).sqrt();
    // Au-delà, aucun corps n'a appris à courir.
    let most = 1.4 * plan.cruise_speed();
    let least = -0.5 * plan.cruise_speed();
    let Some((to, stop)) = goal(world, walk, plan) else {
        if walk.goal.is_some() || walk.follow.is_some() {
            return Command::default();
        }
        return Command {
            speed: walk.speed.clamp(least, most),
            aside: walk.aside.clamp(least, -least),
            turn: walk.turn.clamp(-0.4 / time, 0.4 / time),
        };
    };
    let inner = known.shared.lock();
    let felt = &inner.mind.felt;
    let way = (to - felt.at).as_vec3().with_y(0.0);
    if way.length() <= stop {
        return Command::default();
    }
    let ahead = (felt.rotation * Vec3::NEG_Z)
        .with_y(0.0)
        .normalize_or(Vec3::NEG_Z);
    let way = way.normalize_or(ahead);
    // Angle vers le but, positif à gauche.
    let off = ahead.cross(way).y.atan2(ahead.dot(way));
    let pace = if walk.speed > 0.0 {
        walk.speed.min(most)
    } else {
        plan.cruise_speed()
    };
    Command {
        speed: pace * off.cos().max(0.15),
        aside: 0.0,
        turn: (off / time * 0.5).clamp(-0.3 / time, 0.3 / time),
    }
}

/// Rend au jeu la place et la pose de chaque créature.
pub(crate) fn creatures_after_physics(world: &mut World) {
    if world
        .get_resource::<Creatures>()
        .is_none_or(Creatures::is_empty)
    {
        return;
    }
    // Le tick en cours sera fini quand cette pose se verra.
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0) + 1;
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    with_creatures(world, |world, physics, all| {
        let mut thought = 0.0;
        for (&entity, known) in &mut all.known {
            let mut inner = known.shared.lock();
            thought += std::mem::take(&mut inner.thought);
            let Some((at, turn)) = inner.rig.poses(physics.rapier()).next() else {
                continue;
            };
            let joints = CreaturePose::pack(&inner.rig.joints(physics.rapier()));
            let mind = &inner.mind;
            let speed = mind.felt.velocity.with_y(0.0).length();
            let old = world
                .get::<CreatureLife>(entity)
                .copied()
                .unwrap_or_default();
            let arrived = world
                .get::<CreatureWalk>(entity)
                .copied()
                .is_some_and(|walk| {
                    goal(world, &walk, &known.plan).is_some_and(|(to, stop)| {
                        (to - at).as_vec3().with_y(0.0).length() <= stop * 1.05
                    })
                });
            let life = CreatureLife {
                stance: mind.stance,
                falls: mind.falls,
                speed: (speed * 100.0).round() / 100.0,
                walked: old.walked + if speed > 0.02 { speed * dt } else { 0.0 },
                arrived,
            };
            drop(inner);
            let Ok(mut target) = world.get_entity_mut(entity) else {
                continue;
            };
            // Immobile, elle n'écrit rien : rien ne part vers les joueurs.
            let still = known.wrote.position().distance(at) < 2e-4
                && known.wrote.quat().angle_between(turn) < 1e-3;
            if !still && let Some(mut place) = target.get_mut::<Transform3d>() {
                place.set_position(at);
                let (y, x, z) = turn.to_euler(EulerRot::YXZ);
                place.rotation = Vec3::new(x, y, z) * (180.0 / std::f32::consts::PI);
                known.wrote = *place;
            }
            if joints != known.joints && !(still && speed < 0.01 && !known.joints.is_empty()) {
                known.joints.clone_from(&joints);
                target.insert(CreaturePose { tick, joints });
            }
            if life != old || !target.contains::<CreatureLife>() {
                target.insert(life);
            }
        }
        all.brain_ms = (thought * 1000.0) as f32;
    });
}
