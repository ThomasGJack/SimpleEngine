//! Les mains en action : chaque tick, avancer les gestes, tenir ce qui est pris, laisser glisser
//! ce qui est trop lourd.
//!
//! Tout le calcul d'une prise se fait pendant que la main s'approche. Une fois l'objet en main,
//! il suit l'os ([`BoneSocket`]) et seul son poids est encore suivi.

use std::collections::VecDeque;

use glam::{Affine3A, DVec3, EulerRot, Quat, Vec3};
use se_anim::fingers::{Bead, posture_of};
use se_anim::{AnimAssets, HandPlace, hand_place, hands_rest};
use se_command::MatterLibrary;
use se_core::{Engine, FixedStep, Tick};
use se_ecs::entity::Entity;
use se_ecs::prelude::{Added, IntoScheduleConfigs, Or, Query, Res, Resource};
use se_ecs::world::World;
use se_ecs::{
    BoneSocket, EntityId, Grasp, Grip, HandGrip, HandTarget, LiquidTank, LocalTransform, Model3d,
    Name, Parent, Reach, RealMaterial, Transform3d, WetFilm, find_entity,
};
use se_physics::{
    BodyKind, Burden, CharacterController, Collider3d, ExternalForce3d, FitKind, Physics3d,
    Physics3dConfig, QueryFilter3d, RayQuery3d, RigidBody3d, fit_shape,
};

use crate::choice::Need;
use crate::force::{self, Squeeze};
use crate::live::{
    Act, Gentle, HANDS, HandEvent, Hands, Hold, Order, Quiet, Side, Step, What, Work,
};
use crate::pick::{Pick, Picks};
use crate::rank;
use crate::study::{BuiltinShapes, Studies, hand_shape, own_shape, study};

/// Recul de la main avant d'aller au contact (m).
const BACK: f32 = 0.07;
/// Temps d'une prise qui se ferme, d'une main qui s'ouvre (s).
const CLOSE: f32 = 0.2;
/// Trajet de l'objet jusqu'à sa place exacte dans la main (s).
const SETTLE: f32 = 0.15;
/// La main est au contact quand sa paume est à cette distance de son but (m).
const TOUCHING: f32 = 0.008;
/// … et bien orientée (radians) : un verre pris de travers se renverserait.
const STRAIGHT: f32 = 0.035;
/// Un récipient pivote d'autant entre les doigts pour rester droit (radians).
const PIVOT: f32 = 0.35;
/// En marchant, son aplomb est revu tous les tant de ticks.
const REVIEW: u64 = 8;
/// Un récipient plein ne tourne pas plus vite (radians par seconde), et le bras absorbe jusqu'à
/// cette avance du corps (m).
const GENTLE_TURN: f32 = 1.2;
const ABSORBED: f32 = 0.16;
/// Au-delà, le geste est abandonné (s).
const PATIENCE: f32 = 2.5;
/// Effort d'un lancer (J) et masse du bras qui part avec l'objet (kg) : une balle de 150 g part
/// à 23 m/s, un parpaing de 20 kg à 4 m/s.
const THROW_ENERGY: f32 = 180.0;
const THROW_ARM: f32 = 0.5;
/// Angle d'une poignée de main avant de reprendre l'objet qui tourne (degrés).
const TWIST: f32 = 80.0;
/// Épaisseur d'une paume posée à plat : du creux de la main à la surface (m).
pub(crate) const PALM: f32 = 0.02;
/// Angle au-delà duquel le personnage se tourne vers ce qu'il prend ou donne (degrés), et
/// vitesse à laquelle il le fait (degrés par seconde).
const FACING: f32 = 25.0;
const TURNING: f32 = 200.0;
/// Événements gardés.
const KEPT_EVENTS: usize = 256;

/// Derniers événements des mains.
#[derive(Resource, Debug, Clone, Default)]
pub struct HandEvents {
    /// Du plus ancien au plus récent.
    pub list: VecDeque<HandEvent>,
    /// Nombre d'événements depuis le début.
    pub count: u64,
}

impl HandEvents {
    /// Événements arrivés après les `seen` premiers.
    pub fn since(&self, seen: u64) -> impl Iterator<Item = &HandEvent> {
        let fresh = self.count.saturating_sub(seen);
        let skip = self
            .list
            .len()
            .saturating_sub(usize::try_from(fresh).unwrap_or(usize::MAX));
        self.list.iter().skip(skip)
    }
}

/// Installe les mains sur la machine qui décide. `shapes` : formes fournies avec le moteur.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install_hands(engine: &mut Engine, shapes: BuiltinShapes) -> Result<(), se_ecs::EcsError> {
    register_hands(&mut engine.registry)?;
    engine.world.insert_resource(shapes);
    engine.world.init_resource::<HandEvents>();
    engine.world.init_resource::<Studies>();
    engine.world.init_resource::<Picks>();
    let mut hooks = engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default);
    hooks.channel("mains", Picks::read, Picks::write);
    hooks.reset("mains", |world, _| {
        world.insert_resource(HandEvents::default());
        world.insert_resource(Studies::default());
        world.insert_resource(Picks::default());
    });
    engine.add_fixed_systems(hands_step.before(se_physics::physics3d_step));
    engine.add_fixed_systems(read_ahead.before(hands_step));
    Ok(())
}

/// Personnage apparu à ce tick.
type Newcomer = Or<(Added<Hands>, Added<CharacterController>)>;

/// Lit à l'avance les os et les mains d'un personnage qui apparaît : les mesurer prend une
/// vingtaine de millisecondes, qui tombaient au milieu de sa première saisie.
fn read_ahead(newcomers: Query<&Model3d, Newcomer>, assets: Option<Res<AnimAssets>>) {
    let Some(assets) = assets else { return };
    for model in &newcomers {
        assets.read_ahead(&model.model);
    }
}

/// Enregistre le composant [`Hands`]. Sans effet s'il l'est déjà.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn register_hands(registry: &mut se_ecs::ComponentRegistry) -> Result<(), se_ecs::EcsError> {
    if registry.contains(HANDS) {
        return Ok(());
    }
    registry.register::<Hands>(HANDS)?;
    registry.link_entities(HANDS, |value, map| {
        for path in ["/right/item", "/left/item", "/haul/item", "/haul/with"] {
            se_ecs::link_id_or_zero(value.pointer_mut(path), map);
        }
        for list in ["orders", "work"] {
            let list = value.get_mut(list).and_then(|v| v.as_array_mut());
            for entry in list.into_iter().flatten() {
                for path in ["/act/item", "/act/to", "/act/with", "/plan/item"] {
                    se_ecs::link_id_or_zero(entry.pointer_mut(path), map);
                }
            }
        }
    });
    Ok(())
}

/// Fait avancer les mains d'un tick (système exclusif).
pub fn hands_step(world: &mut World) {
    let Some(dt) = world.get_resource::<FixedStep>().map(|s| s.0) else {
        return;
    };
    let mut query = world.query::<(Entity, &EntityId, &Hands)>();
    let mut all: Vec<(EntityId, Entity)> = query
        .iter(world)
        .filter(|(.., h)| !h.at_rest() || h.posed != [false; 2])
        .filter(|(e, id, h)| !sleeps(world, *e, **id, h))
        .map(|(e, id, _)| (*id, e))
        .collect();
    if all.is_empty() {
        Picks::end_tick(world);
        return;
    }
    all.sort_unstable();
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    for (id, entity) in all {
        let Some(mut hands) = world
            .get_mut::<Hands>(entity)
            .map(|mut h| std::mem::take(&mut *h))
        else {
            continue;
        };
        let mut actor = Actor {
            world,
            entity,
            id: id.0,
            dt,
            tick,
            far: [0.0; 2],
        };
        actor.step(&mut hands);
        if let Some(mut own) = world.get_mut::<Hands>(entity) {
            // Un objet tendu par un autre a pu ajouter un ordre pendant ce temps : il est gardé.
            let added = std::mem::take(&mut own.orders);
            hands.orders.extend(added);
            *own = hands;
        }
    }
    Picks::end_tick(world);
}

/// L'objet est-il mouillé ?
fn wet(world: &World, item: Entity) -> bool {
    world.get::<RealMaterial>(item).is_some_and(|m| m.wet) || world.get::<WetFilm>(item).is_some()
}

/// `true` si ce que tiennent ces mains dort : rien n'a changé, rien n'est à faire.
fn sleeps(world: &World, entity: Entity, id: EntityId, hands: &Hands) -> bool {
    if !hands.orders.is_empty() || hands.work.iter().any(Option::is_some) {
        return false;
    }
    let mut holds = [&hands.right, &hands.left].into_iter().flatten().peekable();
    holds.peek().is_some()
        && holds.all(|hold| {
            hold.quiet.is_some_and(|q| {
                world
                    .get::<Transform3d>(q.item)
                    .is_some_and(|t| t.position() == q.at && t.rotation == q.turn)
                    && world.get::<Parent>(q.item).is_some_and(|p| p.id == id)
                    && wet(world, q.item) == q.wet
                    && hands.strength == q.strength
            })
        })
        && hands_rest(world, entity)
}

/// Pose d'une main pour ce tick.
#[derive(Default)]
pub(crate) struct Pose {
    pub(crate) reach: Option<HandTarget>,
    pub(crate) grasp: Option<HandGrip>,
}

pub(crate) struct Actor<'w> {
    pub(crate) world: &'w mut World,
    pub(crate) entity: Entity,
    pub(crate) id: u64,
    pub(crate) dt: f32,
    tick: u64,
    /// Ce qui reste à parcourir à une main qui va doucement (m).
    far: [f32; 2],
}

pub(crate) type Done<T> = Result<T, String>;

/// Forme d'un objet qui n'en avait pas, prise sur son modèle.
fn collider(world: &World, item: Entity) -> Option<Collider3d> {
    let triangles = own_shape(world, item).ok()?;
    let faces: Vec<[u32; 3]> = (0..triangles.len() as u32)
        .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
        .collect();
    let points = triangles.as_flattened();
    let (shape, offset) = fit_shape(FitKind::Auto, points, &faces, true, 32, 16).ok()?;
    let mut collider = Collider3d::new(shape);
    collider.offset = offset;
    Some(collider)
}

impl Actor<'_> {
    fn step(&mut self, hands: &mut Hands) {
        self.start(hands);
        let mut poses = [Pose::default(), Pose::default()];
        for side in Side::BOTH {
            self.check(hands, side);
            let pose = if let Some(mut work) = hands.work[side.index()].take() {
                work.time += self.dt;
                match self.advance(hands, side, &mut work) {
                    Ok((pose, true)) => {
                        hands.work[side.index()] = Some(work);
                        pose
                    }
                    Ok((pose, false)) => pose,
                    Err(reason) => {
                        let item = work
                            .plan
                            .as_ref()
                            .map(|p| p.item)
                            .or_else(|| item_of(&work.act))
                            .or_else(|| hands.held(side).map(|h| h.item));
                        // Les deux mains poussent ensemble : une seule le dit.
                        if side == Side::Right || !matches!(work.act, Act::Push { .. }) {
                            self.tell(side, What::Failed, item.unwrap_or(0), reason);
                        }
                        self.carry(hands, side)
                    }
                }
            } else {
                self.carry(hands, side)
            };
            self.keep(hands, side);
            poses[side.index()] = pose;
        }
        if let Some(both) = self.haul(hands) {
            poses = both;
        } else {
            self.bear_held(hands);
        }
        self.show(hands, poses);
    }

    /// Fait peser sur le corps ce que tiennent les doigts.
    fn bear_held(&mut self, hands: &Hands) {
        let mut all = Burden::default();
        for hold in [&hands.right, &hands.left].into_iter().flatten() {
            all = all.with(Burden {
                mass: hold.mass,
                volume: hold.mass,
                ahead: if hold.mass > 6.0 { 0.0 } else { 0.3 },
                ..Burden::default()
            });
        }
        // Une tasse ne change rien à la marche.
        let light = all.mass < 0.5;
        self.bear(if light { Burden::default() } else { all });
    }

    /// Un objet détruit ou emporté par autre chose n'est plus tenu.
    fn check(&mut self, hands: &mut Hands, side: Side) {
        let Some(item) = hands.held(side).map(|h| h.item) else {
            return;
        };
        let ours = find_entity(self.world, EntityId(item))
            .and_then(|e| self.world.get::<Parent>(e))
            .is_some_and(|p| p.id.0 == self.id);
        if !ours {
            *hands.slot(side) = None;
        }
    }

    /// Distribue les ordres aux mains libres.
    fn start(&mut self, hands: &mut Hands) {
        loop {
            match self.order_haul(hands) {
                Some(true) => continue,
                Some(false) => return,
                None => {}
            }
            let Some(order) = hands.orders.first() else {
                return;
            };
            let busy = |s: Side| hands.work[s.index()].is_some();
            let receives = matches!(order.act, Act::Receive { .. });
            let both = matches!(order.act, Act::Push { .. } | Act::Pass);
            // Sans main précisée, les gestes se suivent ; une main nommée part tout de suite.
            let waits = match order.hand {
                Some(side) if !both => busy(side),
                None if receives => busy(Side::Right) && busy(Side::Left),
                _ => busy(Side::Right) || busy(Side::Left),
            };
            if waits {
                return;
            }
            let side = match self.choose(hands, order) {
                Ok(side) => side,
                Err(reason) => {
                    let order = hands.orders.remove(0);
                    let side = order.hand.unwrap_or(Side::Right);
                    let item = item_of(&order.act).unwrap_or(0);
                    self.tell(side, What::Failed, item, reason);
                    continue;
                }
            };
            if busy(side) {
                return;
            }
            let order = hands.orders.remove(0);
            let first = match order.act {
                Act::Take { .. } | Act::Turn { .. } | Act::Receive { .. } => Step::Think,
                Act::Drop => Step::Open,
                Act::Push { .. } => Step::Approach,
                _ => Step::Carry,
            };
            if matches!(order.act, Act::Push { .. }) {
                hands.work[side.other().index()] = Some(Work::new(order.act.clone(), first));
            }
            hands.work[side.index()] = Some(Work::new(order.act, first));
        }
    }

    /// Main qui exécute un ordre.
    fn choose(&mut self, hands: &Hands, order: &Order) -> Done<Side> {
        let holding = |side: Side| hands.held(side).map(|h| h.item);
        match order.act {
            Act::Take { item, .. } | Act::Receive { item } | Act::Turn { item, .. } => {
                let entity = self.find(item)?;
                if hands.side_of(item).is_some() && !matches!(order.act, Act::Receive { .. }) {
                    return Err("objet déjà en main".to_owned());
                }
                if let Some(side) = order.hand {
                    return match holding(side) {
                        Some(other) => {
                            Err(format!("{} : tient déjà l'objet {other}", side.label()))
                        }
                        None => Ok(side),
                    };
                }
                let x = self.own(self.place(entity)?.position()).x;
                let near = if x < 0.0 { Side::Left } else { Side::Right };
                [near, near.other()]
                    .into_iter()
                    .find(|s| holding(*s).is_none())
                    .ok_or_else(|| {
                        "les deux mains sont prises : lâcher ou poser un objet d'abord".to_owned()
                    })
            }
            Act::Push { .. } => {
                if holding(Side::Right).is_some() || holding(Side::Left).is_some() {
                    return Err("pousser demande les deux mains libres".to_owned());
                }
                Ok(Side::Right)
            }
            _ => {
                let side = order
                    .hand
                    .or_else(|| Side::BOTH.into_iter().find(|s| holding(*s).is_some()))
                    .filter(|s| holding(*s).is_some())
                    .ok_or("aucun objet en main : le prendre d'abord")?;
                if order.act == Act::Pass && holding(side.other()).is_some() {
                    return Err(format!("{} : déjà prise", side.other().label()));
                }
                Ok(side)
            }
        }
    }

    // --- Mesures -------------------------------------------------------------------------

    pub(crate) fn find(&mut self, id: u64) -> Done<Entity> {
        find_entity(self.world, EntityId(id)).ok_or_else(|| format!("entité {id} introuvable"))
    }

    pub(crate) fn place(&self, entity: Entity) -> Done<Transform3d> {
        self.world
            .get::<Transform3d>(entity)
            .copied()
            .ok_or_else(|| "objet sans Transform3d".to_owned())
    }

    pub(crate) fn body(&self) -> Transform3d {
        self.world
            .get::<Transform3d>(self.entity)
            .copied()
            .unwrap_or(Transform3d::IDENTITY)
    }

    /// Point du monde dans le repère du personnage (m).
    pub(crate) fn own(&self, at: DVec3) -> Vec3 {
        let t = self.body();
        t.quat().inverse() * (at - t.position()).as_vec3()
    }

    pub(crate) fn world_of(&self, own: Vec3) -> DVec3 {
        let t = self.body();
        t.position() + (t.quat() * own).as_dvec3()
    }

    pub(crate) fn hand(&self, side: Side) -> Done<HandPlace> {
        hand_place(self.world, self.entity, side == Side::Right)
            .ok_or_else(|| format!("personnage sans {} : modèle humain attendu", side.label()))
    }

    /// But d'une main, donné dans le repère du personnage (m).
    fn target(&self, palm: Vec3, turn: Quat) -> HandTarget {
        HandTarget {
            target: Some(self.id),
            point: palm / self.body().scale,
            normal: None,
            turn: Some(turn),
        }
    }

    /// But d'une main posée sur un objet, `back` mètres avant le contact.
    fn on_item(&self, hold: &Hold, item: Entity, back: f32) -> Done<HandTarget> {
        let scale = self.place(item)?.scale;
        let toward = approach(hold);
        Ok(HandTarget {
            target: Some(hold.item),
            point: (hold.at - toward * back) / safe(scale),
            normal: None,
            turn: Some(hold.turn),
        })
    }

    /// Se tourne vers `at` s'il est trop de côté, sauf un personnage que la physique ou un
    /// joueur conduit. `true` : bien placé.
    pub(crate) fn face(&mut self, hands: &Hands, at: DVec3) -> bool {
        if hands.steady {
            return true;
        }
        let to = self.own(at).with_y(0.0);
        let angle = (-to.x).atan2(-to.z).to_degrees();
        if to.length() < 0.2 || angle.abs() < FACING {
            return true;
        }
        if self
            .world
            .get::<se_physics::CharacterController>(self.entity)
            .is_some()
        {
            return true;
        }
        if let Some(mut t) = self.world.get_mut::<Transform3d>(self.entity) {
            t.rotation.y += angle.clamp(-TURNING * self.dt, TURNING * self.dt);
        }
        false
    }

    fn arrived(&self, side: Side, within: f32) -> bool {
        self.hand(side)
            .is_ok_and(|h| h.weight > 0.96 && h.off + self.far[side.index()] < within)
    }

    pub(crate) fn mass(&self, item: Entity) -> f32 {
        let weighed = self
            .world
            .get_resource::<Physics3d>()
            .and_then(|p| p.mass_of(item));
        (weighed.unwrap_or(0.3) + self.liquid(item)).max(0.001)
    }

    /// Masse du liquide contenu (kg).
    fn liquid(&self, item: Entity) -> f32 {
        self.world.get::<LiquidTank>(item).map_or(0.0, |tank| {
            let library = self.library();
            let mass = tank.layers.iter().map(|l| {
                let density = library
                    .and_then(|lib| lib.fluid(&l.liquid).ok())
                    .map_or(1000.0, |f| f.density);
                l.volume * density
            });
            mass.sum::<f64>() as f32
        })
    }

    fn library(&self) -> Option<&se_matter::Library> {
        self.world
            .get_resource::<MatterLibrary>()
            .map(|m| &m.0)
            .or_else(|| se_matter::Library::builtin().ok())
    }

    fn density(&self, item: Entity) -> f32 {
        self.world
            .get::<RealMaterial>(item)
            .and_then(|m| {
                let library = self.library()?;
                let material = library.material(&m.material).ok()?;
                Some(library.physics(material, false).density.value as f32)
            })
            .unwrap_or(500.0)
    }

    /// Frottement de la peau sur cet objet, sec ou mouillé.
    fn friction(&self, item: Entity) -> f32 {
        let real = self.world.get::<RealMaterial>(item);
        let wet = wet(self.world, item);
        let family = real
            .and_then(|m| self.library()?.material(&m.material).ok())
            .map(|m| m.family.as_str());
        force::skin_friction(family, wet)
    }

    fn gravity(&self) -> Vec3 {
        self.world
            .get_resource::<Physics3dConfig>()
            .map_or(Vec3::new(0.0, -9.81, 0.0), |c| c.gravity)
    }

    fn need(&self, item: Entity, grip: Option<Grip>, mass: f32) -> Need {
        let name = self.world.get::<Name>(item).map_or("", |n| n.0.as_str());
        let mut need = Need::new(name, mass);
        if need.wanted.is_none()
            && let Some(model) = self.world.get::<se_ecs::Model3d>(item)
        {
            // Un modèle importé : son fichier porte souvent le nom de l'objet.
            let file = model.model.rsplit('/').next().unwrap_or_default();
            need = Need::new(file.trim_end_matches(".glb"), mass);
        }
        need.wanted = grip.or(need.wanted);
        need
    }

    // --- Choix ---------------------------------------------------------------------------

    /// Personnage et main qui tiennent `item`.
    fn holder(&self, hands: &Hands, item: Entity, id: u64) -> Option<(Entity, Hold)> {
        let parent = se_ecs::parent_of(self.world, item)?;
        let hold = if parent == self.entity {
            hands.held(hands.side_of(id)?)?.clone()
        } else {
            let other = self.world.get::<Hands>(parent)?;
            other.held(other.side_of(id)?)?.clone()
        };
        Some((parent, hold))
    }

    /// Relève tout ce qu'il faut pour choisir une prise ; le choix se fait dans un fil à part.
    fn pick(
        &mut self,
        hands: &Hands,
        side: Side,
        (id, item): (u64, Entity),
        grip: Option<Grip>,
    ) -> Done<Pick> {
        let mass = self.mass(item);
        let given = self.holder(hands, item, id);
        // Celui qui reçoit prend ce qui reste libre : l'usage ne compte plus.
        let mut need = self.need(item, grip, mass);
        if given.is_some() && grip.is_none() {
            need.wanted = None;
        }
        let weighed = self
            .world
            .get_resource::<Physics3d>()
            .and_then(|p| p.mass_of(item))
            .is_some();
        let place = self.place(item)?;
        let body = self.body();
        let hand = self.hand(side)?;
        let scale = body.scale.x.abs().max(1e-3);
        let turn = body.quat().inverse() * place.quat();
        let avoid: Vec<Bead> = given.as_ref().map_or_else(Vec::new, |(giver, hold)| {
            let other = self
                .world
                .get::<Hands>(*giver)
                .and_then(|h| h.side_of(id))
                .or_else(|| hands.side_of(id))
                .unwrap_or(side.other());
            let shape = hand_shape(self.world, *giver, other);
            rank::beads(&shape, &posture_of(&hold.closed.fingers))
                .into_iter()
                .map(|b| Bead {
                    at: (hold.at + hold.turn * b.at) / scale,
                    radius: b.radius,
                })
                .collect()
        });
        Ok(Pick {
            item: id,
            side,
            grip,
            wanted: need.wanted,
            shape: hand_shape(self.world, self.entity, side),
            shoulder: hand.shoulder,
            seat: Affine3A::from_rotation_translation(turn, self.own(place.position())),
            scale,
            resting: given.is_none(),
            avoid,
            standing: (place.quat() * Vec3::Y).y > 0.94,
            liquid: self.liquid(item),
            full: self.world.get::<LiquidTank>(item).is_some(),
            down: place.quat().inverse() * self.gravity().normalize_or(Vec3::NEG_Y),
            gravity: self.gravity().length(),
            mass,
            density: (!weighed).then(|| self.density(item)),
            friction: self.friction(item),
            strength: hands.strength,
            study: study(self.world, self.entity, side, item, need)?,
        })
    }

    // --- Objet en main -------------------------------------------------------------------

    /// Place de l'objet dans la main, en tenant compte de ce qui a glissé.
    fn seat(&self, hold: &Hold, item: Entity) -> Done<Transform3d> {
        let scale = self.body().scale;
        let back = hold.turn.inverse();
        let at = back * -hold.at + hold.drift * hold.squeeze.slid;
        Ok(Transform3d {
            translation: at / safe(scale),
            rotation: euler(back),
            scale: self.place(item)?.scale / safe(scale),
            ..Transform3d::IDENTITY
        })
    }

    /// L'objet quitte la main qui le tenait pour celle-ci, sans sauter : il finit son trajet en
    /// [`SETTLE`] secondes.
    fn seize(&mut self, hands: &mut Hands, side: Side, mut hold: Hold) -> Done<()> {
        let item = self.find(hold.item)?;
        let given = self.holder(hands, item, hold.item);
        let hand = self.hand(side)?;
        let body = self.body();
        let frame = Transform3d {
            translation: hand.palm / safe(body.scale),
            rotation: euler(hand.turn),
            ..Transform3d::IDENTITY
        };
        let seat = self.place(item)?;
        let now = LocalTransform::D3(body)
            .compose(&LocalTransform::D3(frame))
            .and_then(|h| h.relative(&LocalTransform::D3(seat)))
            .ok_or("objet en 2D")?;
        if let Some((giver, _)) = &given {
            if *giver == self.entity {
                if let Some(side) = hands.side_of(hold.item) {
                    *hands.slot(side) = None;
                }
            } else if let Some(mut other) = self.world.get_mut::<Hands>(*giver)
                && let Some(side) = other.side_of(hold.item)
            {
                *other.slot(side) = None;
            }
        }
        hold.settle = SETTLE;
        let load = hold.mass * self.gravity().length();
        let along = (body.quat() * hand.turn).inverse() * self.gravity().normalize_or(Vec3::NEG_Y);
        let support = force::support(&hold.touches, self.friction(item), along);
        let most = force::strength(hold.grip) * hands.strength;
        hold.squeeze = Squeeze::ready(load, support, most);
        hold.last = None;
        let mut socket = BoneSocket::new(side.bone());
        socket.frame = frame;
        self.world.entity_mut(item).insert(socket);
        se_ecs::attach(self.world, item, self.entity, Some(now)).map_err(|e| e.to_string())?;
        let what = if given.is_some() {
            What::Given
        } else {
            What::Taken
        };
        self.tell(side, what, hold.item, label(hold.grip));
        *hands.slot(side) = Some(Box::new(hold));
        Ok(())
    }

    /// Place d'un récipient dans une main de travers : le poignet n'a pas pu suivre, les doigts
    /// rattrapent en laissant l'objet pivoter entre eux.
    fn leveled(&self, hold: &Hold, side: Side, seat: Transform3d) -> Transform3d {
        let Ok(hand) = self.hand(side) else {
            return seat;
        };
        let own = self.body().quat() * hand.turn;
        let up = own * seat.quat() * Vec3::Y;
        let (axis, angle) = Quat::from_rotation_arc(up, Vec3::Y).to_axis_angle();
        let fix = own.inverse() * Quat::from_axis_angle(axis, angle.min(PIVOT)) * own;
        let count = hold.touches.len().max(1) as f32;
        let pivot = hold.touches.iter().map(|t| t.at).sum::<Vec3>() / count;
        let scale = self.body().scale;
        let at = fix * (seat.translation * scale - pivot) + pivot;
        Transform3d {
            translation: at / safe(scale),
            rotation: euler(fix * seat.quat()),
            ..seat
        }
    }

    /// L'objet quitte la main, à la vitesse `velocity` (celle de la main par défaut).
    fn release(
        &mut self,
        hands: &mut Hands,
        side: Side,
        velocity: Option<Vec3>,
        falls: bool,
    ) -> Option<Hold> {
        let hold = *hands.slot(side).take()?;
        let Some(item) = find_entity(self.world, EntityId(hold.item)) else {
            return Some(hold);
        };
        let moving = velocity.or(hold.last.map(|l| l.1)).unwrap_or_default();
        if falls {
            self.set_free(item, moving);
        } else {
            se_ecs::detach(self.world, item);
            self.world.entity_mut(item).remove::<BoneSocket>();
            self.launch(item, moving);
        }
        Some(hold)
    }

    /// Détache un objet, qui devient un corps s'il n'en était pas un.
    pub(crate) fn set_free(&mut self, item: Entity, velocity: Vec3) {
        se_ecs::detach(self.world, item);
        self.world.entity_mut(item).remove::<BoneSocket>();
        if self.world.get::<RigidBody3d>(item).is_none() {
            // Rien ne le faisait tomber : il devient un corps, à la forme de son modèle.
            if self.world.get::<Collider3d>(item).is_none()
                && let Some(collider) = collider(self.world, item)
            {
                self.world.entity_mut(item).insert(collider);
            }
            self.world
                .entity_mut(item)
                .insert(RigidBody3d::new(BodyKind::Dynamic));
        }
        self.launch(item, velocity);
    }

    fn launch(&mut self, item: Entity, velocity: Vec3) {
        if let Some(mut body) = self.world.get_mut::<RigidBody3d>(item) {
            body.velocity = velocity;
            body.angular_velocity = Vec3::ZERO;
        }
    }

    /// Main au repos : elle porte ce qu'elle tient, ou revient à l'animation.
    fn carry(&mut self, hands: &mut Hands, side: Side) -> Pose {
        let Some(carry) = self.carried(hands, side) else {
            return Pose::default();
        };
        self.hold_at(hands, side, carry.0, carry.1)
    }

    /// Place d'une main qui porte son objet, choisie une fois.
    fn carried(&mut self, hands: &mut Hands, side: Side) -> Option<(Vec3, Quat)> {
        let hold = hands.slot(side).as_mut()?;
        if hold.carry.is_none() {
            let hand = self.hand(side).ok()?;
            let out = if side == Side::Right { 1.0 } else { -1.0 };
            let up = hold.level.then(|| hold.turn.inverse() * Vec3::Y);
            // Une valise ou un objet lourd pend au bout du bras.
            let hangs = hold.grip == Grip::Hook || hold.mass > 6.0;
            let (palm, along) = if hangs {
                let drop = Vec3::new(0.10 * out * hand.scale, -0.95 * hand.reach, -0.04);
                (hand.shoulder + drop, Vec3::NEG_Y)
            } else {
                let s = hand.scale;
                let front = Vec3::new(-0.02 * out, -0.27, -0.36) * s;
                (
                    hand.shoulder + front,
                    Vec3::new(-0.15 * out, 0.05, -1.0).normalize(),
                )
            };
            hold.carry = Some((palm, rank::carried(up, along)));
        }
        hold.carry
    }

    /// Main qui porte son objet en `palm` ; un récipient plein y va sans secousse.
    fn hold_at(&mut self, hands: &mut Hands, side: Side, palm: Vec3, turn: Quat) -> Pose {
        let limit = hands.held(side).and_then(|h| self.gentle(h.item));
        let Some(limit) = limit else {
            return self.hold_now(hands, side, palm, turn);
        };
        let body = self.body();
        let Some(hold) = hands.slot(side).as_mut() else {
            return Pose::default();
        };
        let seat = hold.turn.inverse() * -hold.at;
        let goal = self.world_of(palm + turn * seat);
        let item = hold.item;
        let grasp = hold.turn;
        let fresh = || {
            let place = find_entity(self.world, EntityId(item)).and_then(|e| self.place(e).ok())?;
            Some(Gentle {
                at: place.position(),
                speed: Vec3::ZERO,
                turn: (body.quat().inverse() * place.quat() * grasp).normalize(),
                goal,
            })
        };
        let kept = hold.gentle.filter(|g| g.goal.distance(goal) < 1.0);
        let Some(mut g) = kept.or_else(fresh) else {
            return self.hold_now(hands, side, palm, turn);
        };
        let along = (goal - g.goal).as_vec3() / self.dt;
        let left = (goal - g.at).as_vec3() + along * self.dt;
        // Le bras n'est pas infini : plus il a pris de retard, plus il tire.
        let lag = (left.length() / ABSORBED).min(2.0);
        let limit = if along.length() > 0.05 {
            limit * (1.0 + 2.0 * lag * lag * lag)
        } else {
            limit
        };
        // La vitesse qui permet encore de s'arrêter à temps, avec de la marge.
        let wanted = along + left.normalize_or_zero() * (limit * left.length()).sqrt().min(1.2);
        g.speed += (wanted - g.speed).clamp_length_max(limit * self.dt);
        g.at += (g.speed * self.dt).as_dvec3();
        let off = (goal - g.at).as_vec3();
        if off.length() < 0.002 && (g.speed - along).length() < 2.0 * limit * self.dt {
            (g.at, g.speed) = (goal, along);
        }
        // Le bras ne s'allonge pas : au-delà, le récipient suit le corps.
        let off = (goal - g.at).as_vec3();
        if hold.settle <= 0.0 && off.length() > 2.0 * ABSORBED && along.length() > 0.2 {
            g.at = goal - (off.normalize() * 2.0 * ABSORBED).as_dvec3();
        }
        let between = g.turn.angle_between(turn);
        let part = (GENTLE_TURN * self.dt / between.max(1e-4)).min(1.0);
        g.turn = g.turn.slerp(turn, part);
        g.goal = goal;
        self.far[side.index()] = g.at.distance(goal) as f32 + 0.1 * g.turn.angle_between(turn);
        let palm = self.own(g.at) - g.turn * seat;
        hold.gentle = Some(g);
        self.hold_now(hands, side, palm, g.turn)
    }

    /// Accélération qu'un récipient plein supporte sans déborder (m/s²), `None` s'il est vide.
    fn gentle(&mut self, item: u64) -> Option<f32> {
        let item = find_entity(self.world, EntityId(item))?;
        let tank = self.world.get::<LiquidTank>(item)?;
        let volume = tank.volume();
        if volume <= 0.0 {
            return None;
        }
        let depth = (volume / tank.base_area().max(1e-9)) as f32;
        let half = 0.5 * Vec3::new(tank.size[0], 0.0, tank.size[2]).length();
        // La surface dépasse son équilibre d'autant en se balançant : la moitié de la garde.
        let slope = 0.5 * (tank.size[1] - depth).max(0.0) / half.max(1e-3);
        Some((slope * self.gravity().length()).clamp(0.25, 4.0))
    }

    fn hold_now(&self, hands: &Hands, side: Side, palm: Vec3, turn: Quat) -> Pose {
        Pose {
            reach: Some(self.target(palm, turn)),
            grasp: hands.held(side).map(|h| h.closed),
        }
    }

    /// Suit le poids et l'élan de l'objet tenu ; ce que la main ne retient pas glisse et tombe.
    fn keep(&mut self, hands: &mut Hands, side: Side) {
        let strength = hands.strength;
        let Some(hold) = hands.slot(side).as_mut() else {
            return;
        };
        let Some(item) = find_entity(self.world, EntityId(hold.item)) else {
            return;
        };
        let Ok(place) = self.place(item) else {
            return;
        };
        let at = place.position();
        let (before, speed) = hold.last.unwrap_or((at, Vec3::ZERO));
        let velocity = (at - before).as_vec3() / self.dt;
        let fresh = hold.last.is_none() || hold.settle > 0.0;
        // Lissé sur trois ticks : la main amortit.
        let push = if fresh {
            Vec3::ZERO
        } else {
            (velocity - speed) / (3.0 * self.dt)
        };
        let smooth = speed + (velocity - speed) / 3.0;
        hold.last = Some((at, if fresh { velocity } else { smooth }));
        if self.world.get::<LiquidTank>(item).is_some() {
            hold.mass = self.mass(item);
        }
        let load = (self.gravity() - push) * hold.mass;
        let along = (place.quat() * hold.turn).inverse() * load.normalize_or(Vec3::NEG_Y);
        let support = force::support(&hold.touches, self.friction(item), along);
        let most = force::strength(hold.grip) * strength;
        let (slid, force) = (hold.squeeze.slid, hold.squeeze.force);
        hold.quiet = None;
        hold.squeeze
            .step(load.length(), support, hold.mass, most, self.dt);
        if hold.squeeze.slid > slid {
            hold.drift = along;
        }
        if hold.squeeze.slid > hold.length {
            let detail = format!(
                "{:.1} N à retenir, {:.1} N retenus au plus",
                hold.squeeze.load,
                most * support
            );
            let id = hold.item;
            // Il part à la vitesse à laquelle il glissait.
            let fall = place.quat() * hold.turn * along * hold.squeeze.speed;
            let velocity = smooth + fall;
            self.release(hands, side, Some(velocity), true);
            hands.work[side.index()] = Some(Work::new(Act::Drop, Step::Retreat));
            self.tell(side, What::Slipped, id, detail);
            return;
        }
        let settling = hold.settle > 0.0;
        // La main n'a pas bougé par rapport au corps : l'objet non plus.
        let review =
            hold.level && velocity.length() > 0.05 && (self.tick + self.id).is_multiple_of(REVIEW);
        let asleep = !settling
            && !review
            && hold.squeeze.slid <= slid
            && hands_rest(self.world, self.entity);
        if asleep {
            let steady = velocity.length() < 1e-4
                && speed.length() < 1e-3
                && (hold.squeeze.force - force).abs() < 0.002 * force
                && self.world.get::<LiquidTank>(item).is_none();
            hold.quiet = steady.then(|| Quiet {
                item,
                at,
                turn: place.rotation,
                wet: wet(self.world, item),
                strength,
            });
            return;
        }
        let askew = hold.level && self.hand(side).is_ok_and(|h| h.askew > 0.25 * STRAIGHT);
        let Some(hold) = hands.slot(side).as_mut() else {
            return;
        };
        let upright = std::mem::replace(&mut hold.upright, askew);
        if settling || askew || upright || hold.squeeze.slid > slid {
            let part = (self.dt / hold.settle.max(self.dt)).min(1.0);
            hold.settle = (hold.settle - self.dt).max(0.0);
            let hold = hold.clone();
            let Ok(mut seat) = self.seat(&hold, item) else {
                return;
            };
            if askew {
                seat = self.leveled(&hold, side, seat);
            }
            if let Some(mut parent) = self.world.get_mut::<Parent>(item) {
                let goal = LocalTransform::D3(seat);
                parent.local = Some(match parent.local {
                    Some(now) if settling => now.lerp(&goal, part),
                    _ => goal,
                });
            }
        }
    }

    // --- Gestes --------------------------------------------------------------------------

    /// Avance un geste. `true` : il n'est pas fini.
    fn advance(&mut self, hands: &mut Hands, side: Side, work: &mut Work) -> Done<(Pose, bool)> {
        match work.act.clone() {
            // Porté de tout le corps : `haul` s'en charge.
            Act::Lift { .. } => Ok((Pose::default(), false)),
            Act::Take { item, grip } => self.take(hands, side, work, item, grip),
            Act::Receive { item } => self.take(hands, side, work, item, None),
            Act::Turn {
                item,
                degrees,
                axis,
                seconds,
            } => self.turn(hands, side, work, item, (degrees, axis, seconds)),
            Act::Push {
                item,
                force,
                seconds,
            } => self.push(side, work, item, force, seconds),
            Act::Pass => self.give(hands, side, work, self.id),
            Act::Give { to } => self.give(hands, side, work, to),
            Act::Put { at, yaw } => self.put(hands, side, work, at, yaw),
            Act::Throw { at, velocity } => self.throw(hands, side, work, at, velocity),
            Act::Drop => {
                if hands.held(side).is_some() {
                    let item = hands.held(side).map_or(0, |h| h.item);
                    work.plan = self.release(hands, side, None, true).map(Box::new);
                    self.tell(side, What::Dropped, item, String::new());
                }
                self.leave(side, work)
            }
        }
    }

    /// Choisit une prise, s'approche, touche, ferme les doigts. `Some` : pas encore fermée.
    fn grab(
        &mut self,
        hands: &Hands,
        side: Side,
        work: &mut Work,
        id: u64,
        grip: Option<Grip>,
    ) -> Done<Option<Pose>> {
        let item = self.find(id)?;
        if work.step == Step::Think {
            let hand = self.hand(side)?;
            let at = self.own(self.place(item)?.position());
            let flat = (at - hand.shoulder).with_y(0.0).length();
            if flat > hand.reach + 0.45 {
                return Err(format!(
                    "hors de portée : objet à {flat:.2} m de l'épaule, bras de {:.2} m ; s'approcher d'abord",
                    hand.reach
                ));
            }
            if !self.face(hands, self.place(item)?.position()) {
                work.time = 0.0;
                return Ok(Some(Pose::default()));
            }
            if !work.picking {
                if !Picks::room(self.world, self.tick, self.dt) {
                    // Trop de monde réfléchit déjà : au tick suivant.
                    work.time = 0.0;
                    return Ok(Some(Pose::default()));
                }
                let pick = self.pick(hands, side, (id, item), grip)?;
                Picks::start(self.world, (self.id, side), self.tick, pick);
                work.picking = true;
            }
            match Picks::take(self.world, (self.id, side), self.tick, self.dt) {
                Ok(None) => {}
                Ok(Some(plan)) => {
                    work.plan = Some(Box::new(plan?));
                    (work.step, work.time) = (Step::Approach, 0.0);
                }
                // Oublié par une remise à zéro : on recommence.
                Err(()) => work.picking = false,
            }
            return Ok(Some(Pose::default()));
        }
        let hold = work.plan.as_deref().ok_or("prise perdue")?;
        let (back, grasp) = match work.step {
            Step::Approach => (BACK * self.body().scale.x, hold.open),
            Step::Contact => (0.0, hold.open),
            _ => (0.0, hold.closed),
        };
        let pose = Pose {
            reach: Some(self.on_item(hold, item, back)?),
            grasp: Some(grasp),
        };
        match work.step {
            Step::Approach if self.arrived(side, 0.03) => {
                (work.step, work.time) = (Step::Contact, 0.0);
            }
            Step::Contact
                if (self.arrived(side, TOUCHING) && self.hand(side)?.askew < STRAIGHT)
                    || (work.time > 0.8 && self.arrived(side, 0.03)) =>
            {
                (work.step, work.time) = (Step::Close, 0.0);
            }
            Step::Approach | Step::Contact if work.time > PATIENCE => {
                let hand = self.hand(side)?;
                return Err(format!(
                    "hors de portée : la main reste à {:.0} cm de l'objet",
                    hand.off * 100.0
                ));
            }
            Step::Close if work.time >= CLOSE => return Ok(None),
            _ => {}
        }
        Ok(Some(pose))
    }

    fn take(
        &mut self,
        hands: &mut Hands,
        side: Side,
        work: &mut Work,
        id: u64,
        grip: Option<Grip>,
    ) -> Done<(Pose, bool)> {
        let item = self.find(id)?;
        if !matches!(work.act, Act::Receive { .. })
            && let Some((holder, _)) = self.holder(hands, item, id)
        {
            let who = self.world.get::<EntityId>(holder).map_or(0, |i| i.0);
            return Err(format!(
                "objet tenu par le personnage {who} : lui demander de le donner"
            ));
        }
        if let Some(pose) = self.grab(hands, side, work, id, grip)? {
            return Ok((pose, true));
        }
        let hold = *work.plan.take().ok_or("prise perdue")?;
        self.seize(hands, side, hold)?;
        Ok((self.carry(hands, side), false))
    }

    /// La main s'ouvre puis s'écarte de l'objet qu'elle vient de quitter.
    fn leave(&mut self, side: Side, work: &mut Work) -> Done<(Pose, bool)> {
        let Some(hold) = work.plan.as_deref() else {
            return Ok((Pose::default(), false));
        };
        let Ok(item) = self.find(hold.item) else {
            return Ok((Pose::default(), false));
        };
        if work.from.is_none() {
            // Là où était la main, dans le monde : elle ne suit pas un objet qui tombe.
            let hand = self.hand(side)?;
            work.from = Some((self.world_of(hand.palm), self.body().quat() * hand.turn));
        }
        let _ = item;
        let (at, turn) = work.from.unwrap_or_default();
        let back = match work.step {
            Step::Retreat => BACK * 1.3 * (work.time / CLOSE).min(1.0),
            _ => 0.0,
        };
        let away = turn * (hold.turn.inverse() * -approach(hold)) * back;
        let pose = Pose {
            reach: Some(self.target(
                self.own(at + away.as_dvec3()),
                self.body().quat().inverse() * turn,
            )),
            grasp: Some(hold.open),
        };
        if work.step == Step::Open && work.time >= CLOSE {
            (work.step, work.time) = (Step::Retreat, 0.0);
        }
        Ok((pose, work.step == Step::Open || work.time < CLOSE + 0.1))
    }

    fn give(
        &mut self,
        hands: &mut Hands,
        side: Side,
        work: &mut Work,
        to: u64,
    ) -> Done<(Pose, bool)> {
        if matches!(work.step, Step::Open | Step::Retreat) {
            return self.leave(side, work);
        }
        let Some(hold) = hands.held(side).cloned() else {
            if work.step == Step::Offer {
                // L'autre main l'a pris : celle-ci s'ouvre.
                (work.step, work.time) = (Step::Open, 0.0);
                return self.leave(side, work);
            }
            return Err("l'objet n'est plus en main".to_owned());
        };
        let receiver = self.find(to)?;
        let hand = self.hand(side)?;
        let carry = self.carried(hands, side).ok_or("objet sans place")?;
        let s = hand.scale;
        let meet = if receiver == self.entity {
            Vec3::new(0.0, hand.shoulder.y - 0.24 * s, -0.36 * s)
        } else {
            let place = self.place(receiver)?;
            if matches!(work.step, Step::Carry) && !self.face(hands, place.position()) {
                work.time = 0.0;
            }
            if hand_place(self.world, receiver, true).is_none() {
                return Err(format!("le personnage {to} n'a pas de mains"));
            }
            let other = self.own(place.position());
            let gap = other.with_y(0.0).length();
            if gap > 1.35 * s {
                return Err(format!(
                    "personnage {to} trop loin pour lui donner l'objet : {gap:.2} m, s'approcher à moins de {:.2} m",
                    1.35 * s
                ));
            }
            (0.5 * other.with_y(0.0)).with_y(hand.shoulder.y - 0.22 * s + 0.5 * other.y)
        };
        // L'objet arrive au point de rencontre, la main un peu en deçà.
        let toward = carry.1 * (hold.turn.inverse() * -hold.at);
        let reach = toward.clamp_length_max(0.10 * s);
        let from = meet - reach.with_y(0.0) - hand.shoulder;
        let palm = hand.shoulder + from.clamp_length_max(0.96 * hand.reach);
        let pose = self.hold_at(hands, side, palm, carry.1);
        match work.step {
            Step::Carry
                if self.arrived(side, 0.02)
                    || (work.time > 1.2 && self.far[side.index()] < 0.02) =>
            {
                let order = Order {
                    hand: (receiver == self.entity).then(|| side.other()),
                    act: Act::Receive { item: hold.item },
                };
                if receiver == self.entity {
                    hands.orders.insert(0, order);
                } else {
                    if self.world.get::<Hands>(receiver).is_none() {
                        self.world.entity_mut(receiver).insert(Hands::default());
                    }
                    if let Some(mut other) = self.world.get_mut::<Hands>(receiver) {
                        other.orders.insert(0, order);
                    }
                }
                work.plan = Some(Box::new(hold));
                (work.step, work.time) = (Step::Offer, 0.0);
            }
            Step::Offer if work.time > 8.0 => {
                return Err(format!("le personnage {to} n'a pas pris l'objet"));
            }
            _ => {}
        }
        Ok((pose, true))
    }

    fn put(
        &mut self,
        hands: &mut Hands,
        side: Side,
        work: &mut Work,
        at: Vec3,
        yaw: Option<f32>,
    ) -> Done<(Pose, bool)> {
        if matches!(work.step, Step::Open | Step::Retreat) {
            return self.leave(side, work);
        }
        let hold = hands
            .held(side)
            .cloned()
            .ok_or("l'objet n'est plus en main")?;
        let hand = self.hand(side)?;
        let goal = self.own(at.as_dvec3());
        let flat = (goal - hand.shoulder).with_y(0.0).length();
        if flat > hand.reach + 0.4 {
            return Err(format!(
                "endroit hors de portée : à {flat:.2} m de l'épaule, bras de {:.2} m",
                hand.reach
            ));
        }
        let body = self.body().quat();
        let along = rank::forearm(hand.shoulder, goal, side, hand.scale);
        let facing = |turn: Quat| turn * hold.turn;
        let turn = yaw.map_or_else(
            || {
                (0..72)
                    .map(|i| Quat::from_rotation_y((i as f32 * 5.0).to_radians()))
                    .min_by(|a, b| {
                        rank::effort(facing(*a), along).total_cmp(&rank::effort(facing(*b), along))
                    })
                    .unwrap_or_default()
            },
            |yaw| body.inverse() * Quat::from_rotation_y(yaw.to_radians()),
        );
        let above = if work.step == Step::Carry { 0.08 } else { 0.0 };
        let slid = hold.drift * hold.squeeze.slid;
        let palm = goal + Vec3::Y * above + turn * (hold.at - hold.turn * slid);
        let pose = self.hold_at(hands, side, palm, facing(turn));
        match work.step {
            Step::Carry if self.arrived(side, 0.02) => {
                (work.step, work.time) = (Step::Move, 0.0);
            }
            Step::Move if self.arrived(side, 0.004) || work.time > 1.0 => {
                let id = hold.item;
                work.plan = self
                    .release(hands, side, Some(Vec3::ZERO), false)
                    .map(Box::new);
                self.tell(side, What::Put, id, String::new());
                (work.step, work.time) = (Step::Open, 0.0);
            }
            Step::Carry if work.time > PATIENCE && self.far[side.index()] < 0.02 => {
                return Err(format!(
                    "la main reste à {:.0} cm de l'endroit",
                    hand.off * 100.0
                ));
            }
            _ => {}
        }
        Ok((pose, true))
    }

    fn throw(
        &mut self,
        hands: &mut Hands,
        side: Side,
        work: &mut Work,
        at: Option<Vec3>,
        velocity: Option<Vec3>,
    ) -> Done<(Pose, bool)> {
        if matches!(work.step, Step::Open | Step::Retreat) {
            return self.leave(side, work);
        }
        let hold = hands
            .held(side)
            .cloned()
            .ok_or("l'objet n'est plus en main")?;
        let hand = self.hand(side)?;
        let carry = self.carried(hands, side).ok_or("objet sans place")?;
        let body = self.body().quat();
        let most = (2.0 * THROW_ENERGY * hands.strength / (hold.mass + THROW_ARM)).sqrt();
        let from = self.world_of(hand.shoulder + Vec3::new(0.0, 0.05, -0.8 * hand.reach));
        let start = match (velocity, at) {
            (Some(v), _) => v.clamp_length_max(most),
            (None, Some(at)) => aim((at.as_dvec3() - from).as_vec3(), self.gravity(), most)?,
            (None, None) => body * (Vec3::new(0.0, 0.35, -1.0).normalize() * 0.5 * most),
        };
        let out = if side == Side::Right { 1.0 } else { -1.0 };
        let dir = (body.inverse() * start).normalize_or(Vec3::NEG_Z);
        let palm = if work.step == Step::Carry {
            hand.shoulder + Vec3::new(0.16 * out, 0.02, 0.10) * hand.scale
        } else {
            hand.shoulder + dir * 0.92 * hand.reach
        };
        let pose = self.hold_now(hands, side, palm, carry.1);
        match work.step {
            Step::Carry if work.time > 0.45 => (work.step, work.time) = (Step::Move, 0.0),
            Step::Move if work.time > 0.14 => {
                let id = hold.item;
                work.plan = self.release(hands, side, Some(start), true).map(Box::new);
                let speed = start.length();
                self.tell(side, What::Thrown, id, format!("{speed:.1} m/s"));
                (work.step, work.time) = (Step::Open, 0.0);
            }
            _ => {}
        }
        Ok((pose, true))
    }

    fn turn(
        &mut self,
        hands: &mut Hands,
        side: Side,
        work: &mut Work,
        id: u64,
        (degrees, axis, seconds): (f32, Vec3, f32),
    ) -> Done<(Pose, bool)> {
        let item = self.find(id)?;
        if matches!(work.step, Step::Open | Step::Retreat) {
            let (pose, more) = self.leave(side, work)?;
            if !more && degrees.abs() > 0.5 {
                // Il reste à tourner : la main reprend l'objet.
                let act = work.act.clone();
                *work = Work::new(act, Step::Think);
                return Ok((pose, true));
            }
            if !more {
                self.tell(side, What::Turned, id, String::new());
            }
            return Ok((pose, more));
        }
        if self
            .world
            .get::<RigidBody3d>(item)
            .is_some_and(|b| b.kind == BodyKind::Dynamic)
            && se_ecs::parent_of(self.world, item).is_none()
        {
            return Err(
                "objet libre : le rendre fixe (`fixed` ou `kinematic`) pour le tourner sur place"
                    .to_owned(),
            );
        }
        if work.step != Step::Move {
            if let Some(pose) = self.grab(hands, side, work, id, None)? {
                return Ok((pose, true));
            }
            (work.step, work.time) = (Step::Move, 0.0);
            let local = self.turning(item)?;
            work.from = Some((DVec3::ZERO, local));
        }
        let part = degrees.clamp(-TWIST, TWIST);
        let time = (seconds * part.abs() / degrees.abs().max(1e-3)).max(0.1);
        let x = (work.time / time).min(1.0);
        let ease = x * x * (3.0 - 2.0 * x);
        let axis = axis.try_normalize().ok_or("axe nul")?;
        let start = work.from.map_or(Quat::IDENTITY, |f| f.1);
        let turn = start * Quat::from_axis_angle(axis, (part * ease).to_radians());
        self.set_turning(item, turn);
        let hold = work.plan.as_deref().ok_or("prise perdue")?;
        let pose = Pose {
            reach: Some(self.on_item(hold, item, 0.0)?),
            grasp: Some(hold.closed),
        };
        if x >= 1.0 {
            if let Act::Turn { degrees, .. } = &mut work.act {
                *degrees -= part;
            }
            work.from = None;
            (work.step, work.time) = (Step::Open, 0.0);
        }
        Ok((pose, true))
    }

    /// Orientation d'un objet, dans le repère de son parent s'il en a un.
    fn turning(&self, item: Entity) -> Done<Quat> {
        if let Some(LocalTransform::D3(t)) = self.world.get::<Parent>(item).and_then(|p| p.local) {
            return Ok(t.quat());
        }
        Ok(self.place(item)?.quat())
    }

    fn set_turning(&mut self, item: Entity, turn: Quat) {
        if let Some(mut parent) = self.world.get_mut::<Parent>(item)
            && let Some(LocalTransform::D3(t)) = &mut parent.local
        {
            t.rotation = euler(turn);
        } else if let Some(mut t) = self.world.get_mut::<Transform3d>(item) {
            t.rotation = euler(turn);
        }
    }

    fn push(
        &mut self,
        side: Side,
        work: &mut Work,
        id: u64,
        force: f32,
        seconds: f32,
    ) -> Done<(Pose, bool)> {
        let item = self.find(id)?;
        let hand = self.hand(side)?;
        let place = self.place(item)?;
        let body = self.body();
        let ahead = body.quat() * Vec3::NEG_Z;
        if work.from.is_none() {
            // Où la main se pose : droit devant l'épaule, à hauteur de poitrine ou plus bas.
            let bounds = place.position().y;
            let chest = self.world_of(hand.shoulder.with_z(0.0));
            let from = |down: f32| chest - DVec3::Y * f64::from(down * hand.scale);
            let filter = QueryFilter3d::default().excluding(self.entity);
            let hit = [0.15, 0.3, 0.45, 0.6, 0.8].into_iter().find_map(|down| {
                let from = from(down);
                let origin = se_ecs::local_origin(from);
                let ray = RayQuery3d {
                    origin: (from - origin).as_vec3(),
                    dir: ahead,
                    max_distance: 1.6 * hand.scale,
                };
                let filter = filter.measured_from(origin);
                self.world
                    .get_resource::<Physics3d>()?
                    .cast_ray(&ray, &filter)
                    .filter(|h| h.entity == item)
                    .map(|h| (origin + h.point.as_dvec3(), h.normal))
            });
            let Some((point, normal)) = hit else {
                return Err(format!(
                    "objet {id} pas devant les mains (centre à {bounds:.2} m de haut) : se placer face à lui, à moins d'un pas"
                ));
            };
            let back = place.quat().inverse();
            let offset = (point - place.position()).as_vec3() + normal * PALM * hand.scale;
            let local = (back * offset) / safe(place.scale);
            // Paume contre l'objet, doigts vers le haut.
            let out = if side == Side::Right { normal } else { -normal };
            let fingers = Vec3::Y.reject_from_normalized(normal);
            let z = -fingers.normalize_or(ahead);
            let flat = Quat::from_mat3(&glam::Mat3::from_cols(out, z.cross(out), z));
            work.from = Some((local.as_dvec3(), back * flat));
        }
        let (point, turn) = work.from.unwrap_or_default();
        let pose = Pose {
            reach: Some(HandTarget {
                target: Some(id),
                point: point.as_vec3(),
                normal: None,
                turn: Some(turn),
            }),
            grasp: None,
        };
        match work.step {
            Step::Approach if self.arrived(side, 0.05) => {
                (work.step, work.time) = (Step::Move, 0.0);
            }
            Step::Approach if work.time > PATIENCE => {
                return Err("les mains n'atteignent pas l'objet : s'approcher".to_owned());
            }
            Step::Move => {
                if !self
                    .world
                    .get::<RigidBody3d>(item)
                    .is_some_and(|b| b.kind == BodyKind::Dynamic)
                {
                    return Err(format!(
                        "objet {id} immobile : lui donner un RigidBody3d dynamique pour le pousser"
                    ));
                }
                let flat = ahead.with_y(0.0).normalize_or(ahead);
                // Les mains ne poussent que ce qu'elles touchent.
                let touching = hand.off < 0.12;
                if touching {
                    if self.world.get::<ExternalForce3d>(item).is_none() {
                        self.world
                            .entity_mut(item)
                            .insert(ExternalForce3d::default());
                    }
                    if let Some(mut f) = self.world.get_mut::<ExternalForce3d>(item) {
                        f.add(flat * force * 0.5, Vec3::ZERO);
                    }
                }
                if work.time >= seconds || !touching {
                    if side == Side::Right {
                        self.tell(side, What::Pushed, id, format!("{force:.0} N"));
                    }
                    return Ok((pose, false));
                }
            }
            _ => {}
        }
        Ok((pose, true))
    }

    // --- Sorties -------------------------------------------------------------------------

    /// Écrit la pose des mains, sans toucher à une main que ce composant ne commande pas.
    fn show(&mut self, hands: &mut Hands, poses: [Pose; 2]) {
        let mut reach = self
            .world
            .get::<Reach>(self.entity)
            .copied()
            .unwrap_or_default();
        let mut grasp = self
            .world
            .get::<Grasp>(self.entity)
            .copied()
            .unwrap_or_default();
        let (old_reach, old_grasp) = (reach, grasp);
        for (side, pose) in Side::BOTH.into_iter().zip(poses) {
            let i = side.index();
            let wanted = pose.reach.is_some() || pose.grasp.is_some();
            if wanted || hands.posed[i] {
                let (r, g) = match side {
                    Side::Right => (&mut reach.right, &mut grasp.right),
                    Side::Left => (&mut reach.left, &mut grasp.left),
                };
                (*r, *g) = (pose.reach, pose.grasp);
                reach.auto = false;
            }
            hands.posed[i] = wanted;
        }
        let mut entity = self.world.entity_mut(self.entity);
        if reach != old_reach {
            if reach == Reach::default() {
                entity.remove::<Reach>();
            } else {
                entity.insert(reach);
            }
        }
        if grasp != old_grasp {
            if grasp == Grasp::default() {
                entity.remove::<Grasp>();
            } else {
                entity.insert(grasp);
            }
        }
    }

    pub(crate) fn tell(&mut self, hand: Side, what: What, item: u64, detail: String) {
        let event = HandEvent {
            tick: self.tick,
            who: self.id,
            hand,
            what,
            item,
            detail,
        };
        let mut events = self.world.get_resource_or_insert_with(HandEvents::default);
        if events.list.len() >= KEPT_EVENTS {
            events.list.pop_front();
        }
        events.list.push_back(event);
        events.count += 1;
    }
}

fn item_of(act: &Act) -> Option<u64> {
    match act {
        Act::Take { item, .. }
        | Act::Push { item, .. }
        | Act::Turn { item, .. }
        | Act::Lift { item, .. }
        | Act::Receive { item } => Some(*item),
        _ => None,
    }
}

/// Direction où la main avance vers l'objet, dans le repère de l'objet : de la paume vers le
/// milieu des contacts.
fn approach(hold: &Hold) -> Vec3 {
    let count = hold.touches.len().max(1) as f32;
    let middle = hold.touches.iter().map(|t| t.at).sum::<Vec3>() / count;
    hold.turn * middle.normalize_or(Vec3::NEG_Z)
}

/// Vitesse de départ d'un lancer qui arrive à `to`, la plus douce possible.
fn aim(to: Vec3, gravity: Vec3, most: f32) -> Done<Vec3> {
    let g = gravity.length();
    let far = to.length();
    if g < 1e-3 || far < 1e-3 {
        return Ok(to.normalize_or(Vec3::NEG_Z) * most.min(8.0));
    }
    // Vitesse minimale pour atteindre un point : v² = g (d + h).
    let up = -gravity / g;
    let least = (g * (far + to.dot(up)).max(1e-3)).sqrt();
    if least > most {
        return Err(format!(
            "trop loin pour ce poids : il faudrait {least:.1} m/s, le bras donne {most:.1} m/s"
        ));
    }
    let speed = (least * 1.12).min(most);
    // Durée du vol le plus tendu à cette vitesse : |to − g t²/2| = v t.
    let a = 0.25 * g * g;
    let b = speed * speed - g * to.dot(up);
    let c = far * far;
    let root = (b * b - 4.0 * a * c).max(0.0).sqrt();
    let time = ((b - root) / (2.0 * a)).max(1e-6).sqrt();
    Ok(to / time - gravity * (0.5 * time))
}

/// Nom d'une prise, tel qu'un outil l'attend.
#[must_use]
pub fn label(grip: Grip) -> String {
    serde_json::to_value(grip)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub(crate) fn unique(mut names: Vec<String>) -> Vec<String> {
    names.sort_unstable();
    names.dedup();
    names
}

pub(crate) fn safe(scale: Vec3) -> Vec3 {
    scale.map(|s| if s.abs() < 1e-6 { 1.0 } else { s })
}

pub(crate) fn euler(q: Quat) -> Vec3 {
    let (y, x, z) = q.normalize().to_euler(EulerRot::YXZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_throw_lands_where_it_is_aimed() {
        let g = Vec3::new(0.0, -9.81, 0.0);
        for to in [
            Vec3::new(3.0, -1.2, -6.0),
            Vec3::new(0.0, 2.0, -4.0),
            Vec3::new(1.0, -1.0, 0.0),
        ] {
            let v = aim(to, g, 25.0).unwrap();
            let near = (0..4000)
                .map(|i| i as f32 * 0.001)
                .map(|t| (v * t + g * (0.5 * t * t)).distance(to))
                .fold(f32::MAX, f32::min);
            assert!(near < 0.03, "{to} : {near}");
        }
        let error = aim(Vec3::new(0.0, 0.0, -200.0), g, 10.0).unwrap_err();
        assert!(error.contains("trop loin"), "{error}");
    }
}
