//! Installation dans le moteur et pas fixe de l'animation avancée.
//!
//! [`anim_step`] (système exclusif, un tick) :
//! 1. relit les graphes modifiés sur le disque ;
//! 2. côté autorité (serveur, jeu local) : place et avance les interactions à deux ;
//! 3. avance les graphes d'animation et les émotes (émote retirée à la fin du clip) ;
//! 4. met à jour l'IK des pieds (verrous, bassin), le ragdoll et le ragdoll actif (autorité
//!    seulement : il déplace le personnage quand il se relève) d'après la pose du tick.
//!
//! Entités traitées dans l'ordre des [`EntityId`] (puis des `Entity`) : déterministe.

use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Or, With};
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::Mat4;
use se_command::EntityId;
use se_core::{Engine, FixedStep, Tick};
use se_ecs::{ComponentRegistry, EcsError, Model3d, Transform3d};

use crate::active_ragdoll::{self, ActiveRagdoll, RagdollSims};
use crate::assets::AnimAssets;
use crate::emote::Emote;
use crate::eval::base_pose;
use crate::foot_ik::{self, FlatGround, FootIk, GroundProvider, GroundQuery, WorldGround};
use crate::graph::AnimGraph;
use crate::interaction::{Interaction, step_interactions, sync_interaction_clock};
use crate::ragdoll::{self, Ragdoll};

/// Réglages de l'animation (ressource ECS).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimSettings {
    /// `true` sur la machine qui décide (serveur, jeu local) : place les interactions.
    /// `false` sur un client réseau (les interactions arrivent par la réplication).
    pub authority: bool,
}

impl Default for AnimSettings {
    fn default() -> Self {
        Self { authority: true }
    }
}

/// Enregistre les composants de l'animation avancée (scènes, MCP, réplication) :
/// `AnimGraph`, `Emote`, `FootIk`, `Ragdoll`, `Interaction`, `ActiveRagdoll`, `CrowdGait`,
/// `Stroll` (phase 81).
///
/// # Errors
/// [`EcsError::DuplicateName`] si déjà enregistrés.
pub fn register_anim_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    registry.register::<AnimGraph>("AnimGraph")?;
    registry.register::<Emote>("Emote")?;
    registry.register::<FootIk>("FootIk")?;
    registry.register::<Ragdoll>("Ragdoll")?;
    registry.register::<Interaction>("Interaction")?;
    registry.register::<ActiveRagdoll>("ActiveRagdoll")?;
    registry.register::<crate::cohue::CrowdGait>("CrowdGait")?;
    registry.register::<crate::cohue::Stroll>("Stroll")
}

/// Installe l'animation avancée : composants, cache [`AnimAssets`] (dossier `assets_root`,
/// gardé s'il existe déjà), réglages et système [`anim_step`] à pas fixe.
///
/// # Errors
/// Voir [`register_anim_components`].
pub fn install_anim(
    engine: &mut Engine,
    assets_root: impl Into<std::path::PathBuf>,
    authority: bool,
) -> Result<(), EcsError> {
    if !engine.registry.contains("AnimGraph") {
        register_anim_components(&mut engine.registry)?;
    }
    if !engine.world.contains_resource::<AnimAssets>() {
        engine.world.insert_resource(AnimAssets::new(assets_root));
    }
    engine.world.insert_resource(AnimSettings { authority });
    engine.add_fixed_systems(anim_step);
    engine.add_fixed_systems(crate::cohue::cohue_step);
    Ok(())
}

type Animated = Or<(
    With<AnimGraph>,
    With<Emote>,
    With<FootIk>,
    With<Ragdoll>,
    With<Interaction>,
    With<ActiveRagdoll>,
)>;

/// Entités animées (avec `Model3d`), dans l'ordre des `EntityId`.
fn animated_entities(world: &mut World) -> Vec<Entity> {
    let mut query =
        world.query_filtered::<(Entity, Option<&EntityId>), (With<Model3d>, Animated)>();
    let mut out: Vec<(u64, Entity)> = query
        .iter(world)
        .map(|(e, id)| (id.map_or(u64::MAX, |i| i.0), e))
        .collect();
    out.sort();
    out.into_iter().map(|(_, e)| e).collect()
}

fn root_of(world: &World, entity: Entity) -> Mat4 {
    world
        .get::<Transform3d>(entity)
        .map_or(Mat4::IDENTITY, Transform3d::matrix)
}

/// Un tick d'animation (système exclusif). Sans [`AnimAssets`] : ne fait rien.
pub fn anim_step(world: &mut World) {
    let Some(dt) = world.get_resource::<FixedStep>().map(|s| s.0) else {
        return;
    };
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    let authority = world
        .get_resource::<AnimSettings>()
        .is_none_or(|s| s.authority);
    if authority && dt > 0.0 && world.contains_resource::<AnimAssets>() {
        step_interactions(world, tick, 1.0 / dt);
    }
    step_world(world, dt, authority);
}

/// Côté client réseau (monde miroir, sans pas fixe) : temps des interactions d'après le tick
/// serveur affiché (`server_tick`, le même pour tous les personnages à l'écran), puis graphes,
/// émotes, IK des pieds et ragdoll avancés de `dt` secondes. Rien n'est retiré (le serveur
/// décide) ; les champs locaux ne sont jamais répliqués.
pub fn advance_local(world: &mut World, dt: f32, server_tick: Option<f64>) {
    if let Some(tick) = server_tick {
        sync_interaction_clock(world, tick);
    }
    if dt > 0.0 {
        step_world(world, dt, false);
    }
}

/// Sol du monde, sinon plan à la hauteur du personnage (scène sans `Collider3d` sous lui).
struct OrFlat<'a> {
    world: WorldGround<'a>,
    flat: FlatGround,
}

impl GroundQuery for OrFlat<'_> {
    fn ground_height(&self, x: f32, z: f32, from_y: f32) -> Option<f32> {
        self.world
            .ground_height(x, z, from_y)
            .or_else(|| self.flat.ground_height(x, z, from_y))
    }
}

fn step_world(world: &mut World, dt: f32, authority: bool) {
    if let Some(assets) = world.get_resource::<AnimAssets>() {
        assets.refresh();
    } else {
        return;
    }
    let entities = animated_entities(world);

    // 1. Graphes et émotes.
    let mut graphs: Vec<(Entity, AnimGraph)> = Vec::new();
    let mut emotes: Vec<(Entity, Option<Emote>)> = Vec::new();
    if let Some(assets) = world.get_resource::<AnimAssets>() {
        for &e in &entities {
            let Some(model) = world.get::<Model3d>(e).map(|m| m.model.clone()) else {
                continue;
            };
            let clips = |name: &str| assets.clip(&model, name).ok();
            if let Some(graph) = world.get::<AnimGraph>(e)
                && let Ok(asset) = assets.graph(&graph.graph)
            {
                let mut next = graph.clone();
                next.advance(&asset, dt, &clips);
                if next != *graph {
                    graphs.push((e, next));
                }
            }
            if let Some(emote) = world.get::<Emote>(e) {
                let mut next = emote.clone();
                next.time += dt * next.speed;
                let done = clips(&next.clip).is_none_or(|c| next.time >= c.duration);
                // Client : l'émote reste jusqu'à ce que le serveur la retire (poids nul).
                emotes.push((e, (!done || !authority).then_some(next)));
            }
        }
    }
    for (e, g) in graphs {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            entity.insert(g);
        }
    }
    for (e, emote) in emotes {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            match emote {
                Some(x) => {
                    entity.insert(x);
                }
                None => {
                    entity.remove::<Emote>();
                }
            }
        }
    }

    // 2. IK des pieds et ragdoll, d'après la pose de ce tick.
    let provider = world.get_resource::<GroundProvider>().copied();
    let mut feet: Vec<(Entity, FootIk)> = Vec::new();
    let mut rags: Vec<(Entity, Ragdoll)> = Vec::new();
    let mut actives: Vec<(Entity, ActiveRagdoll, Option<glam::Vec3>)> = Vec::new();
    // Simulations physiques des ragdolls actifs (autorité) : sorties du monde le temps du pas.
    let mut sims = world.remove_resource::<RagdollSims>().unwrap_or_default();
    let mut kept = RagdollSims::default();
    if let Some(assets) = world.get_resource::<AnimAssets>() {
        for &e in &entities {
            let Ok(entity) = world.get_entity(e) else {
                continue;
            };
            let Some(model) = entity.get::<Model3d>() else {
                continue;
            };
            let Ok(skeleton) = assets.skeleton(&model.model) else {
                continue;
            };
            let root = root_of(world, e);
            let flat = FlatGround(root.w_axis.y);
            let world_ground = OrFlat {
                world: WorldGround { world, provider },
                flat,
            };
            let ground: &dyn GroundQuery = if provider.is_some() {
                &world_ground
            } else {
                &flat
            };
            if let Some(rag) = entity.get::<Ragdoll>() {
                let mut next = rag.clone();
                if next.active {
                    if next.points.len() != skeleton.nodes.len() {
                        // Départ depuis la pose animée du moment (sans le ragdoll).
                        let pose = base_pose(assets, &model.model, &skeleton, &entity, 0.0);
                        ragdoll::start(&mut next, &pose.globals(&skeleton, root), dt);
                    }
                    ragdoll::step(&mut next, &skeleton, ground, dt);
                } else {
                    next.points.clear();
                    next.previous.clear();
                }
                if next != *rag {
                    rags.push((e, next));
                }
                if rag.active {
                    continue;
                }
            }
            // Ragdoll actif : décidé par l'autorité seule, les clients affichent la réplique.
            if authority && let Some(rag) = entity.get::<ActiveRagdoll>() {
                let pose = base_pose(assets, &model.model, &skeleton, &entity, 0.0);
                let targets = pose.globals(&skeleton, root);
                let mut next = rag.clone();
                let mut sim = sims.0.remove(&e);
                let outcome =
                    active_ragdoll::step(&mut next, &mut sim, &skeleton, &targets, ground, dt);
                if let Some(sim) = sim {
                    kept.0.insert(e, sim);
                }
                if next != *rag || outcome.new_root.is_some() {
                    actives.push((e, next.clone(), outcome.new_root));
                }
                if next.drives_pose() {
                    continue;
                }
            }
            if let Some(fik) = entity.get::<FootIk>() {
                let base = base_pose(assets, &model.model, &skeleton, &entity, 0.0);
                let mut next = fik.clone();
                foot_ik::update(&mut next, &skeleton, &base, root, ground, dt);
                if next != *fik {
                    feet.push((e, next));
                }
            }
        }
    }
    // Les entités disparues ou revenues debout perdent leur simulation.
    drop(sims);
    world.insert_resource(kept);
    for (e, f) in feet {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            entity.insert(f);
        }
    }
    for (e, r) in rags {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            entity.insert(r);
        }
    }
    for (e, r, new_root) in actives {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            if let Some(root) = new_root
                && let Some(mut t) = entity.get_mut::<Transform3d>()
            {
                t.translation = root;
            }
            entity.insert(r);
        }
    }
}
