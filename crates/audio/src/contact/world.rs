//! Des contacts de la physique aux sons à jouer. Tourne aussi sur un serveur sans carte son :
//! il ne calcule que les niveaux, pour les PNJ et pour prévenir les joueurs proches.

use std::collections::{BTreeMap, VecDeque};

use glam::Vec3;
use se_command::{EntityId, MatterLibrary};
use se_core::{Engine, Tick};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::World;
use se_ecs::{EcsError, RealMaterial, Transform3d, root_of};
use se_matter::Library;
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, CollisionLayer, ContactKnocks, Physics3d, QueryFilter3d,
    RigidBody3d, Stance,
};
use serde::{Deserialize, Serialize};

use super::steps::{BODY_SHARE, heel_speed};
use super::{
    Outline, RubKind, SoundBody, Substance, Support, blast_level, scrape, shatter, step, strike,
};

/// Niveau sous lequel un choc n'est pas retenu (dB à 1 m).
const FAINTEST: f32 = 25.0;
/// Chocs et pas retenus par tick : les plus forts.
const PER_TICK: usize = 16;
/// Frottements suivis à la fois.
const MAX_RUBS: usize = 8;
/// Ticks pendant lesquels le même couple d'objets ne refait pas un bruit plus faible : un
/// objet qui se pose touche plusieurs fois.
const QUIET_TICKS: u64 = 2;
/// Sons gardés pour l'éditeur et le MCP, et en attente d'être joués.
const RECENT: usize = 64;
const WAITING: usize = 64;
/// Matière du relief et de tout sol sans composant.
const GROUND: &str = "earth";

/// Réglage du bruit des contacts d'un objet. Facultatif : sans lui, l'objet sonne d'après son
/// `RealMaterial`, sa forme et son poids.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ContactSound {
    /// Volume (1 = calculé, 0 = muet).
    pub volume: f32,
    /// Matière pour le son seul, à la place de `RealMaterial` (`steel`, `glass`…).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// Épaisseur des parois d'un objet creux (m). Défaut : déduite du poids.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wall: Option<f32>,
    /// Part de la hauteur remplie d'eau (0 à 1) : un verre plein sonne plus grave.
    #[serde(skip_serializing_if = "is_empty")]
    pub fill: f32,
    /// Poids d'un personnage (kg), pour le bruit de ses pas. Défaut : 75 kg.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<f32>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_empty(fill: &f32) -> bool {
    *fill == 0.0
}

impl Default for ContactSound {
    fn default() -> Self {
        Self {
            volume: 1.0,
            material: None,
            wall: None,
            fill: 0.0,
            weight: None,
        }
    }
}

/// Objet qui sonne, tel qu'on l'enregistre et l'envoie par le réseau.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BodySpec {
    /// Matériau de la bibliothèque.
    pub material: String,
    /// Forme.
    pub outline: Outline,
    /// Masse (kg) ; absente pour le décor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass: Option<f32>,
    /// Épaisseur de paroi imposée (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<f32>,
    /// Ce qui le tient au moment du choc.
    #[serde(default, skip_serializing_if = "Support::is_free")]
    pub support: Support,
    /// Part de la hauteur remplie d'eau (0 à 1).
    #[serde(default, skip_serializing_if = "is_empty")]
    pub fill: f32,
}

impl BodySpec {
    /// Objet prêt à sonner ; `None` si la matière est inconnue, liquide ou gazeuse.
    #[must_use]
    pub fn body(&self, library: &Library) -> Option<SoundBody> {
        let substance = Substance::of(library.material(&self.material).ok()?)?;
        Some(
            SoundBody::new(substance, self.outline, self.mass, self.wall)
                .supported(self.support)
                .filled(self.fill),
        )
    }
}

/// Genre d'un son du monde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorldSoundKind {
    /// Deux objets se cognent.
    Impact,
    /// Un pied se pose.
    Step,
    /// Un objet casse : `bodies` porte un de ses éclats, puis l'objet entier.
    Break,
    /// Une explosion : `burst` porte son énergie, `bodies` n'est que de l'air.
    Blast,
}

/// Ce qui fait le bruit d'une casse, en plus des objets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Burst {
    /// Éclats libérés.
    pub pieces: u32,
    /// Énergie élastique rendue par la rupture (J).
    pub energy: f32,
}

/// Morceaux d'un objet en plusieurs morceaux, dans l'ordre de leurs numéros : chacun sonne
/// d'après sa propre taille. Tenu à jour par la destruction, jamais enregistré.
#[derive(Component, Debug, Clone, Default)]
pub struct SoundParts(pub Vec<BodySpec>);

/// Casse signalée par la destruction.
#[derive(Debug, Clone)]
pub struct Broken {
    /// Objet qui a cassé.
    pub entity: Entity,
    /// Endroit (m).
    pub position: Vec3,
    /// Éclat de taille moyenne.
    pub shard: BodySpec,
    /// Objet entier.
    pub whole: BodySpec,
    /// Éclats libérés et énergie rendue.
    pub burst: Burst,
}

/// Explosion signalée par les gaz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Explosion {
    /// Endroit (m).
    pub position: Vec3,
    /// Énergie de l'onde de choc (J).
    pub energy: f32,
    /// Ce qui a explosé.
    pub source: Option<EntityId>,
}

impl Explosion {
    /// Son de cette explosion.
    #[must_use]
    pub fn sound(&self, seed: u32) -> WorldSound {
        WorldSound {
            kind: WorldSoundKind::Blast,
            position: self.position,
            bodies: air(),
            speed: 0.0,
            volume: 1.0,
            level: blast_level(self.energy),
            seed,
            source: self.source,
            burst: Some(Burst {
                pieces: 0,
                energy: self.energy,
            }),
            facing: None,
        }
    }
}

/// Objets d'un son que l'air fait seul.
fn air() -> [BodySpec; 2] {
    let air = BodySpec {
        material: "air".to_owned(),
        outline: Outline::Ball(1.0),
        mass: None,
        wall: None,
        support: Support::Free,
        fill: 0.0,
    };
    [air.clone(), air]
}

impl WorldRub {
    /// Souffle de hauteur `hz`, de niveau `level` (dB à 1 m), en `position`. `key` reste le
    /// même tant que le gaz sort de cette ouverture.
    #[must_use]
    pub fn jet(key: u64, position: Vec3, hz: f32, level: f32) -> Self {
        Self {
            key,
            position,
            bodies: air(),
            rolling: false,
            jet: true,
            speed: hz,
            force: 0.0,
            volume: 1.0,
            level,
        }
    }
}

/// Un son à jouer une fois.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldSound {
    /// Genre.
    pub kind: WorldSoundKind,
    /// Endroit (m).
    pub position: Vec3,
    /// Les deux objets.
    pub bodies: [BodySpec; 2],
    /// Vitesse du choc (m/s).
    pub speed: f32,
    /// Volume réglé par [`ContactSound`].
    pub volume: f32,
    /// Niveau à 1 m (dB), volume compris.
    pub level: f32,
    /// Tirage du point touché.
    pub seed: u32,
    /// Objet qui fait ce bruit : celui qui bouge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<EntityId>,
    /// Éclats et énergie d'une casse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burst: Option<Burst>,
    /// Direction de la face d'un objet plat : de côté, on l'entend moins que de face. Absente
    /// pour un objet épais, et chez un joueur en ligne (moyenne des directions).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facing: Option<Vec3>,
}

/// Un frottement en cours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldRub {
    /// Numéro du couple d'objets : le même tant que dure le frottement.
    pub key: u64,
    /// Endroit (m).
    pub position: Vec3,
    /// Les deux objets.
    pub bodies: [BodySpec; 2],
    /// Roulement ou glissement.
    pub rolling: bool,
    /// Souffle d'un gaz qui s'échappe : `bodies` n'est que de l'air.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub jet: bool,
    /// Vitesse au contact (m/s) ; hauteur du souffle (Hz) pour un jet.
    pub speed: f32,
    /// Appui (N).
    pub force: f32,
    /// Volume réglé par [`ContactSound`].
    pub volume: f32,
    /// Niveau à 1 m (dB), volume compris.
    pub level: f32,
}

/// Sons du monde : calculés à chaque tick, lus par le son, les PNJ, le réseau et le MCP.
#[derive(Resource, Debug, Clone, Default)]
pub struct WorldSounds {
    waiting: Vec<WorldSound>,
    tick: Vec<WorldSound>,
    rubs: Vec<WorldRub>,
    recent: VecDeque<WorldSound>,
    last: BTreeMap<Touching, (u64, f32)>,
    broken: Vec<Broken>,
    explosions: Vec<Explosion>,
    jets: Vec<WorldRub>,
}

/// Deux objets qui se touchent, et le morceau de chacun.
type Touching = ([Entity; 2], [u64; 2]);

impl WorldSounds {
    /// Ajoute un son à jouer.
    pub fn push(&mut self, sound: WorldSound) {
        if self.recent.len() == RECENT {
            self.recent.pop_front();
        }
        self.recent.push_back(sound.clone());
        self.tick.push(sound.clone());
        self.waiting.push(sound);
        let extra = self.waiting.len().saturating_sub(WAITING);
        self.waiting.drain(..extra);
    }

    /// Signale une casse : son bruit part au prochain relevé des contacts.
    pub fn break_apart(&mut self, broken: Broken) {
        self.broken.push(broken);
    }

    /// Signale une explosion : son bruit part au prochain relevé des contacts.
    pub fn explode(&mut self, explosion: Explosion) {
        self.explosions.push(explosion);
    }

    /// Signale un souffle ([`WorldRub::jet`]), à redire à chaque tick tant qu'il dure.
    pub fn blow(&mut self, jet: WorldRub) {
        self.jets.push(jet);
    }

    /// Remplace les frottements en cours.
    pub fn set_rubs(&mut self, rubs: Vec<WorldRub>) {
        self.rubs = rubs;
    }

    /// Prend les sons à jouer.
    pub fn take(&mut self) -> Vec<WorldSound> {
        std::mem::take(&mut self.waiting)
    }

    /// `true` s'il y a un son à jouer ou un frottement en cours.
    #[must_use]
    pub fn is_audible(&self) -> bool {
        !self.waiting.is_empty() || !self.rubs.is_empty()
    }

    /// Sons du dernier tick.
    #[must_use]
    pub fn this_tick(&self) -> &[WorldSound] {
        &self.tick
    }

    /// Frottements en cours.
    #[must_use]
    pub fn rubs(&self) -> &[WorldRub] {
        &self.rubs
    }

    /// Derniers sons, du plus ancien au plus récent.
    pub fn recent(&self) -> impl DoubleEndedIterator<Item = &WorldSound> {
        self.recent.iter()
    }
}

/// Fait sonner les contacts de la physique 3D : composant [`ContactSound`] et système à pas
/// fixe. Sans effet la seconde fois.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install_world_sounds(engine: &mut Engine) -> Result<(), EcsError> {
    crate::register_audio_components(&mut engine.registry)?;
    if engine.world.contains_resource::<WorldSounds>() {
        return Ok(());
    }
    // Lue ici : le premier choc d'une partie ne doit pas attendre la bibliothèque.
    let _ = Library::builtin();
    engine.world.init_resource::<WorldSounds>();
    engine.world.init_resource::<ContactKnocks>();
    engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .reset("world sounds", |world, _| {
            world.insert_resource(WorldSounds::default());
            world.insert_resource(ContactKnocks::default());
        });
    engine.add_fixed_systems(collect_world_sounds.after(se_physics::physics3d_step));
    Ok(())
}

/// Bibliothèque du projet, sinon celle du moteur.
pub(crate) fn library(world: &World) -> Option<&Library> {
    world
        .get_resource::<MatterLibrary>()
        .map(|l| &l.0)
        .or_else(|| Library::builtin().ok())
}

fn outline(shape: &ColliderShape3d, scale: Vec3) -> Outline {
    let scale = scale.abs();
    let round = scale.x.max(scale.z);
    match shape {
        ColliderShape3d::Sphere { radius } => Outline::Ball(radius * scale.max_element()),
        ColliderShape3d::Capsule {
            half_height,
            radius,
        } => Outline::Tube(
            radius * round,
            2.0 * (half_height * scale.y + radius * round),
        ),
        ColliderShape3d::Cylinder {
            half_height,
            radius,
        } => Outline::Tube(radius * round, 2.0 * half_height * scale.y),
        other => {
            let (low, high) = other.bounds();
            Outline::Box((high - low) * scale)
        }
    }
}

/// Objet qui sonne pour cette entité, et son volume. `None` : muet.
#[must_use]
pub fn sounding_body(world: &World, entity: Entity) -> Option<(BodySpec, f32)> {
    sounding_part(world, entity, 0)
}

/// Comme [`sounding_body`], pour le morceau `part` d'un objet brisé ([`SoundParts`]).
#[must_use]
pub fn sounding_part(world: &World, entity: Entity, part: u64) -> Option<(BodySpec, f32)> {
    let e = world.get_entity(entity).ok();
    let choice = e.and_then(|e| e.get::<ContactSound>());
    let volume = choice.map_or(1.0, |c| c.volume.clamp(0.0, 4.0));
    if volume <= 0.0 {
        return None;
    }
    // Un objet réparé retrouve sa forme de collision : ses morceaux ne comptent plus.
    let piece = e
        .filter(|e| !e.contains::<Collider3d>())
        .and_then(|e| e.get::<SoundParts>())
        .and_then(|p| p.0.get(usize::try_from(part).ok()?));
    if let Some(piece) = piece {
        let mut piece = piece.clone();
        if let Some(named) = choice.and_then(|c| c.material.clone()) {
            piece.material = named;
        }
        return Some((piece, volume));
    }
    let real = e
        .and_then(|e| e.get::<RealMaterial>())
        .map(|r| r.material.clone());
    let named = choice.and_then(|c| c.material.clone()).or(real);
    let wall = choice.and_then(|c| c.wall);
    let Some(collider) = e.and_then(|e| e.get::<Collider3d>()) else {
        return Some((
            BodySpec {
                material: named.unwrap_or_else(|| GROUND.to_owned()),
                outline: Outline::Box(Vec3::new(20.0, 1.0, 20.0)),
                mass: None,
                wall: None,
                support: Support::Free,
                fill: 0.0,
            },
            volume,
        ));
    };
    let e = e?;
    let scale = e.get::<Transform3d>().map_or(Vec3::ONE, |t| t.scale);
    let outline = outline(&collider.shape, scale);
    let moves = e
        .get::<RigidBody3d>()
        .is_some_and(|b| b.kind == BodyKind::Dynamic);
    // Sans matière choisie, la densité est un réglage de jeu, pas une mesure : on prend le
    // poids d'un objet ordinaire de cette taille.
    let known = named.is_some();
    let material = named.unwrap_or_else(|| {
        match collider.layer {
            CollisionLayer::Ragdoll => "muscle",
            CollisionLayer::Vehicle => "steel",
            CollisionLayer::Terrain => GROUND,
            _ if moves => "plywood",
            _ => "concrete",
        }
        .to_owned()
    });
    let mass = moves.then(|| {
        let density = if known { collider.density } else { 550.0 };
        density.max(1e-3) * outline.volume()
    });
    Some((
        BodySpec {
            material,
            outline,
            mass,
            wall,
            support: Support::Free,
            fill: choice.map_or(0.0, |c| c.fill.clamp(0.0, 1.0)),
        },
        volume,
    ))
}

/// Volume en décibels.
fn volume_db(volume: f32) -> f32 {
    20.0 * volume.max(1e-4).log10()
}

/// Calcule le son d'un choc : `None` s'il est trop faible pour compter.
#[must_use]
pub fn hear_knock(
    library: &Library,
    kind: WorldSoundKind,
    bodies: [(BodySpec, f32); 2],
    position: Vec3,
    speed: f32,
    seed: u32,
) -> Option<WorldSound> {
    let [(a, va), (b, vb)] = bodies;
    let volume = va * vb;
    let (one, two) = (a.body(library)?, b.body(library)?);
    let level = match kind {
        WorldSoundKind::Step => step(&one, &two, speed, seed).level,
        _ => strike(&one, &two, speed, seed).level,
    } + volume_db(volume);
    (level >= FAINTEST).then_some(WorldSound {
        kind,
        position,
        bodies: [a, b],
        speed,
        volume,
        level,
        seed,
        source: None,
        burst: None,
        facing: None,
    })
}

/// Calcule le bruit d'une casse : `None` s'il est trop faible pour compter.
fn hear_break(world: &World, library: &Library, broken: Broken, seed: u32) -> Option<WorldSound> {
    let choice = world.get::<ContactSound>(broken.entity);
    let volume = choice.map_or(1.0, |c| c.volume.clamp(0.0, 4.0));
    let mut bodies = [broken.shard, broken.whole];
    if let Some(named) = choice.and_then(|c| c.material.as_ref()) {
        for body in &mut bodies {
            body.material.clone_from(named);
        }
    }
    let level = shatter(&bodies[0].body(library)?, broken.burst, seed).level + volume_db(volume);
    (volume > 0.0 && level >= FAINTEST).then_some(WorldSound {
        kind: WorldSoundKind::Break,
        position: broken.position,
        bodies,
        speed: 0.0,
        volume,
        level,
        seed,
        source: world.get::<EntityId>(broken.entity).copied(),
        burst: Some(broken.burst),
        facing: None,
    })
}

/// Lit les contacts du tick et prépare leurs sons.
pub fn collect_world_sounds(world: &mut World) {
    let Some(mut contacts) = world.get_resource_mut::<ContactKnocks>() else {
        return;
    };
    let mut knocks = contacts.take();
    let mut rubs = contacts.rubs().to_vec();
    let mut broken = Vec::new();
    let mut explosions = Vec::new();
    let mut jets = Vec::new();
    if let Some(mut sounds) = world.get_resource_mut::<WorldSounds>() {
        sounds.tick.clear();
        broken = std::mem::take(&mut sounds.broken);
        explosions = std::mem::take(&mut sounds.explosions);
        jets = std::mem::take(&mut sounds.jets);
        if knocks.is_empty()
            && rubs.is_empty()
            && broken.is_empty()
            && explosions.is_empty()
            && jets.is_empty()
        {
            sounds.rubs.clear();
            return;
        }
    }
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    // Les pas ont leur propre son : un personnage ne cogne pas le sol en marchant.
    let walker = |e: Entity| {
        world
            .get::<Collider3d>(e)
            .is_some_and(|c| c.layer == CollisionLayer::Character)
            || world
                .get::<Collider3d>(root_of(world, e))
                .is_some_and(|c| c.layer == CollisionLayer::Character)
    };
    // Écartés avant le tri : une foule ne prend pas la place de la caisse qui tombe.
    knocks.retain(|k| !k.between.iter().any(|e| walker(*e)));
    rubs.retain(|r| !r.between.iter().any(|e| walker(*e)));
    // Les plus forts d'abord ; à égalité, l'ordre des entités : le même résultat partout.
    knocks.sort_by(|a, b| {
        (b.impulse * b.speed)
            .total_cmp(&(a.impulse * a.speed))
            .then((a.between, a.parts).cmp(&(b.between, b.parts)))
    });
    knocks.truncate(PER_TICK);
    rubs.sort_by(|a, b| {
        (b.force * (b.slip + 0.1 * b.roll))
            .total_cmp(&(a.force * (a.slip + 0.1 * a.roll)))
            .then(a.between.cmp(&b.between))
    });
    rubs.truncate(MAX_RUBS);
    let Some(library) = library(world) else {
        return;
    };
    let pair = |[a, b]: [Entity; 2], [i, j]: [u64; 2]| {
        Some([sounding_part(world, a, i)?, sounding_part(world, b, j)?])
    };
    let mover = |between: [Entity; 2]| {
        between
            .into_iter()
            .find(|e| {
                world
                    .get::<RigidBody3d>(*e)
                    .is_some_and(|b| b.kind == BodyKind::Dynamic)
            })
            .and_then(|e| world.get::<EntityId>(e).copied())
    };
    let last = world.get_resource::<WorldSounds>().map(|s| &s.last);
    let mut found = Vec::new();
    for k in &knocks {
        let Some(mut bodies) = pair(k.between, k.parts) else {
            continue;
        };
        for i in 0..2 {
            if bodies[i].0.mass.is_some() {
                bodies[i].0.support = support(world, k.between[i], k.before[i]);
            }
        }
        let seed = (tick as u32).wrapping_mul(31)
            ^ k.between[1].index().index()
            ^ (k.parts[1] as u32).wrapping_mul(17);
        let Some(mut sound) = hear_knock(
            library,
            WorldSoundKind::Impact,
            bodies,
            k.position,
            k.speed,
            seed,
        ) else {
            continue;
        };
        let repeat =
            last.and_then(|l| l.get(&(k.between, k.parts)))
                .is_some_and(|(when, level)| {
                    tick.saturating_sub(*when) <= QUIET_TICKS && sound.level < *level
                });
        if repeat {
            continue;
        }
        sound.source = mover(k.between);
        sound.facing = facing(world, k.between, &sound.bodies);
        found.push(((k.between, k.parts), sound));
    }
    let broken: Vec<WorldSound> = broken
        .into_iter()
        .take(PER_TICK)
        .filter_map(|b| {
            let seed = (tick as u32).wrapping_mul(13) ^ b.entity.index().index();
            hear_break(world, library, b, seed)
        })
        .collect();
    let mut rubbing = Vec::new();
    for r in &rubs {
        let Some([(a, va), (b, vb)]) = pair(r.between, r.parts) else {
            continue;
        };
        let rolling = r.roll > 2.0 * r.slip;
        let speed = if rolling { r.roll } else { r.slip };
        let (Some(one), Some(two)) = (a.body(library), b.body(library)) else {
            continue;
        };
        let kind = RubKind::of(rolling);
        let volume = va * vb;
        let level = scrape(&one, &two, kind, speed, r.force, 1).level + volume_db(volume);
        if level < FAINTEST {
            continue;
        }
        rubbing.push(WorldRub {
            key: r.between[0].to_bits() ^ r.between[1].to_bits().rotate_left(32),
            position: r.position,
            bodies: [a, b],
            rolling,
            jet: false,
            speed,
            force: r.force,
            volume,
            level,
        });
    }
    let mut sounds = world.get_resource_or_insert_with(WorldSounds::default);
    sounds
        .last
        .retain(|_, (when, _)| tick.saturating_sub(*when) <= QUIET_TICKS);
    for (i, explosion) in (0_u32..).zip(explosions.iter().take(PER_TICK)) {
        let sound = explosion.sound((tick as u32).wrapping_mul(13).wrapping_add(i));
        if sound.level >= FAINTEST {
            sounds.push(sound);
        }
    }
    for sound in broken {
        sounds.push(sound);
    }
    for (touching, sound) in found {
        sounds.last.insert(touching, (tick, sound.level));
        sounds.push(sound);
    }
    jets.retain(|j| j.level >= FAINTEST);
    jets.sort_by(|a, b| b.level.total_cmp(&a.level).then(a.key.cmp(&b.key)));
    jets.truncate(MAX_RUBS);
    rubbing.extend(jets);
    sounds.set_rubs(rubbing);
}

/// Ce qui tient un objet touché, d'après ce qu'il faisait juste avant.
fn support(world: &World, entity: Entity, before: Stance) -> Support {
    let root = root_of(world, entity);
    let carried = root != entity
        && world
            .get::<Collider3d>(root)
            .is_some_and(|c| c.layer == CollisionLayer::Character);
    match before {
        _ if carried => Support::Held,
        Stance::Flying => Support::Dropped,
        Stance::Hanging => Support::Free,
        Stance::Touching => Support::Resting,
    }
}

/// Direction de la face de l'objet mobile, s'il est plat.
fn facing(world: &World, between: [Entity; 2], bodies: &[BodySpec; 2]) -> Option<Vec3> {
    let i = bodies.iter().position(|b| b.mass.is_some())?;
    let Outline::Box(size) = bodies[i].outline else {
        return None;
    };
    let thin = size.min_element();
    let axis = [Vec3::X, Vec3::Y, Vec3::Z]
        .into_iter()
        .find(|a| (size.dot(*a) - thin).abs() < 1e-6)?;
    let mut sides = size.to_array();
    sides.sort_by(f32::total_cmp);
    let place = world.get::<Transform3d>(between[i])?;
    (thin < sides[1] / 4.0).then(|| place.quat() * axis)
}

/// Pied qui se pose : ce qui touche le sol à chaque pas, une fois le talon arrêté. Un
/// cinquantième du corps, sous une semelle de `sole`.
pub(crate) fn foot(sole: String, weight: f32) -> BodySpec {
    BodySpec {
        material: sole,
        outline: Outline::Ball(0.03),
        mass: Some(weight / BODY_SHARE),
        wall: None,
        support: Support::Free,
        fill: 0.0,
    }
}

/// Semelle et poids (kg) d'un personnage qui n'en dit rien.
const SOLE: &str = "rubber_floor";
const WEIGHT: f32 = 75.0;

/// Pas d'un personnage en `position` (ses pieds), qui avance à `speed` m/s : le sol sous lui
/// donne le son. Renvoie le niveau (dB à 1 m), ou `None` sans sol à portée.
pub fn step_on(
    world: &mut World,
    walker: Entity,
    position: Vec3,
    speed: f32,
    seed: u32,
) -> Option<f32> {
    if !world.contains_resource::<WorldSounds>() {
        return None;
    }
    let ground = world.get_resource::<Physics3d>()?.ground_below(
        position + Vec3::Y * 0.4,
        2.5,
        &QueryFilter3d::solid_ground().excluding(walker),
    )?;
    let library = library(world)?;
    let choice = world.get::<ContactSound>(walker);
    let volume = choice.map_or(1.0, |c| c.volume.clamp(0.0, 4.0));
    // Chez un personnage, la matière choisie est celle de ses semelles.
    let sole = choice
        .and_then(|c| c.material.clone())
        .filter(|m| library.material(m).is_ok())
        .unwrap_or_else(|| SOLE.to_owned());
    let weight = choice
        .and_then(|c| c.weight)
        .filter(|w| w.is_finite())
        .map_or(WEIGHT, |w| w.clamp(1.0, 5000.0));
    let floor = sounding_body(world, ground.entity)?;
    let heel = heel_speed(speed);
    let mut sound = hear_knock(
        library,
        WorldSoundKind::Step,
        [(foot(sole, weight), volume), floor],
        ground.point,
        heel,
        seed,
    )?;
    sound.source = world.get::<EntityId>(walker).copied();
    let level = sound.level;
    world.resource_mut::<WorldSounds>().push(sound);
    Some(level)
}
