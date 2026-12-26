//! Réseau : le serveur simule tous les véhicules, le conducteur prédit le sien.
//!
//! - Serveur : [`VehicleControlHook`] (branché par [`install_net_server`]) reçoit chaque
//!   entrée d'un vrai joueur. Au volant, elle fait avancer **son** véhicule d'un pas
//!   ([`crate::physics::step`]) au lieu de faire marcher l'avatar ; `USE` (front montant)
//!   fait monter dans le véhicule libre le plus proche ou descendre. L'état complet du
//!   véhicule (67 octets, plus ses remorques, son bras ou ses wagons) part dans l'instantané du conducteur.
//! - Client : [`VehicleClient`] relit cet état, rejoue les entrées pas encore confirmées
//!   avec la même fonction (prédiction : réponse immédiate aux commandes), mesure l'écart
//!   et le résorbe en douceur à l'affichage ; les autres véhicules sont interpolés par
//!   `se_net` et reçoivent ici un tangage / roulis visuel déduit de leur trajectoire.

use std::collections::HashMap;

use glam::{DVec3, Quat, Vec3};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Sitting, Transform3d};
use se_net::{ControlHook, ControlState, FLAG_AVATAR, MoveInput, NetClient, NetId, NetServer};

use crate::collide::{Car, bump};
use crate::components::{DriverLink, InputEdge, ScriptedMotion, Seated, Vehicle, VehicleControls};
use crate::controls::BUTTON_USE;
use crate::damage::VehicleDamage;
use crate::ground::{Ground, GroundResource};
use crate::hull::VehicleHull;
use crate::land::{LandState, Rigging, ShownLand, refresh};
use crate::occupants::{CameFrom, seat_bodies, seat_in, steer_from_turn};
use crate::params::{VehicleKind, VehicleParams};
use crate::physics::{GRAVITY, step_hull, wrap_angle};
use crate::seats::{enter_vehicle, entity_of, exit_vehicle, nearest_free_vehicle, seat_transform};
use crate::state::{FLAG_GROUNDED, VehicleState};
use crate::systems::apply_step;

/// Crochet serveur : conduite par les entrées des joueurs, montée / descente.
#[derive(Debug, Default, Clone, Copy)]
pub struct VehicleControlHook;

impl ControlHook for VehicleControlHook {
    fn apply_input(
        &mut self,
        world: &mut World,
        avatar: Entity,
        input: MoveInput,
        dt: f32,
    ) -> bool {
        let previous = world.get::<InputEdge>(avatar).map_or(0, |e| e.0);
        world.entity_mut(avatar).insert(InputEdge(input.buttons));
        let use_pressed = input.pressed(BUTTON_USE) && previous & BUTTON_USE == 0;
        if let Some(seated) = world.get::<Seated>(avatar).copied() {
            let Some(vehicle) = entity_of(world, seated.vehicle) else {
                world.entity_mut(avatar).remove::<Seated>();
                return false;
            };
            if use_pressed {
                // Trop rapide : la demande est ignorée (le joueur réessaiera à l'arrêt).
                let _ = exit_vehicle(world, avatar, false);
                return true;
            }
            // Sur un trajet imposé, le conducteur n'est qu'un passager.
            if seated.seat == 0
                && world.get::<ScriptedMotion>(vehicle).is_none()
                && takes_step(world, vehicle)
            {
                apply_step(world, vehicle, input, dt);
                if let (Some(v), Some(s)) = (
                    world.get::<Vehicle>(vehicle).cloned(),
                    world.get::<VehicleState>(vehicle).copied(),
                ) {
                    let pose = seat_transform(&v, &s, 0);
                    if let Some(mut t) = world.get_mut::<Transform3d>(avatar) {
                        t.set_position(pose.position());
                        t.rotation = pose.rotation;
                    }
                }
            }
            return true;
        }
        if use_pressed {
            let at = world
                .get::<Transform3d>(avatar)
                .map_or(Vec3::ZERO, |t| t.translation);
            if let Some(vehicle) = nearest_free_vehicle(world, at) {
                return enter_vehicle(world, avatar, vehicle, None).is_ok();
            }
        }
        false
    }

    fn control_state(&mut self, world: &World, avatar: Entity) -> Option<ControlState> {
        let seated = world.get::<Seated>(avatar)?;
        if seated.seat != 0 {
            return None;
        }
        // Recherche linéaire en lecture seule (quelques joueurs au volant par tick).
        let entity = world
            .iter_entities()
            .find(|e| e.get::<se_command::EntityId>() == Some(&seated.vehicle))?
            .id();
        if world.get::<ScriptedMotion>(entity).is_some() {
            return None;
        }
        let net_id = world.get::<NetId>(entity)?.0;
        let state = world.get::<VehicleState>(entity)?;
        Some(ControlState {
            net_id,
            data: state.encode(),
        })
    }
}

/// `true` si la commande reçue fait avancer le véhicule. Une seconde commande dans le même tick
/// vient d'un conducteur qui rattrape son retard : elle ne compte pas si le véhicule a déjà
/// avancé sans lui.
fn takes_step(world: &mut World, vehicle: Entity) -> bool {
    let mut link = world
        .get::<DriverLink>(vehicle)
        .copied()
        .unwrap_or_default();
    let late = link.stepped && link.owed > 0;
    if late {
        link.owed -= 1;
    } else {
        link.stepped = true;
    }
    world.entity_mut(vehicle).insert(link);
    !late
}

/// Branche la conduite des véhicules sur le serveur réseau.
pub fn install_net_server(net: &mut NetServer) {
    net.set_control_hook(Box::new(VehicleControlHook));
}

/// Statistiques de prédiction du véhicule local.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VehiclePredictionStats {
    /// États serveur relus (réconciliations).
    pub reconciliations: u64,
    /// Réconciliations avec un écart > 1 mm.
    pub corrections: u64,
    /// Plus grand écart corrigé (m).
    pub max_correction: f32,
    /// Pas de physique rejoués au total.
    pub replayed_steps: u64,
}

/// Vitesse de résorption d'un écart de prédiction (par seconde, exponentielle).
const CORRECTION_RATE: f32 = 10.0;

/// Prédiction du véhicule conduit par ce client et habillage des véhicules distants.
#[derive(Debug, Default)]
pub struct VehicleClient {
    vehicle: Option<u32>,
    params: Option<(serde_json::Value, VehicleParams)>,
    /// Enveloppe reçue du serveur, avec le texte d'où elle vient.
    hull: Option<(Option<serde_json::Value>, VehicleHull)>,
    /// Tick serveur du dernier état relu.
    base_tick: u32,
    /// (numéro de la dernière entrée appliquée, état prédit).
    predicted: Option<(u32, VehicleState)>,
    previous: Option<VehicleState>,
    /// Véhicules voisins, avancés avec la prédiction : le conducteur les heurte sans attendre
    /// le serveur.
    around: Neighbours,
    correction: Vec3,
    yaw_correction: f32,
    stats: VehiclePredictionStats,
    visuals: HashMap<u32, Visual>,
    /// Avance (s) donnée aux autres véhicules.
    ahead: f32,
    /// Tick du serveur montré à l'image précédente.
    shown_tick: Option<f64>,
}

/// Un voisin que le conducteur peut toucher.
#[derive(Debug)]
struct Neighbour {
    net_id: u32,
    car: Car,
    /// À l'arrêt et sans conducteur : poussé, il freine de lui-même.
    parked: bool,
    /// Entrée pendant laquelle il a été heurté pour la dernière fois.
    struck: Option<u32>,
}

/// État prédit d'un voisin après une entrée, gardé jusqu'à la réponse du serveur.
#[derive(Debug)]
struct Foreseen {
    seq: u32,
    net_id: u32,
    state: VehicleState,
    struck: u32,
}

/// Réglages et forme d'un voisin, avec le JSON d'où ils viennent.
#[derive(Debug)]
struct Known {
    vehicle: serde_json::Value,
    shape: Option<serde_json::Value>,
    params: VehicleParams,
    hull: VehicleHull,
    /// Ses dégâts répliqués, tels que reçus.
    damage: Option<serde_json::Value>,
    /// Part de l'avant et de l'arrière déjà écrasée : d'après le dernier choc prédit, puis
    /// d'après les dégâts du serveur dès qu'ils arrivent.
    lost: [f32; 2],
}

/// Véhicules assez proches pour être touchés pendant la prédiction.
#[derive(Debug, Default)]
struct Neighbours {
    near: Vec<Neighbour>,
    /// Réglages et formes déjà lus.
    known: HashMap<u32, Known>,
    /// Voisins qui viennent d'être heurtés.
    foreseen: Vec<Foreseen>,
}

/// Changement de vitesse (m/s) qui compte comme un choc, pas comme une poussée.
const STRIKE: f32 = 1.0;
/// Entrées après un choc pendant lesquelles deux instantanés de suite ne donnent pas encore la
/// vitesse : l'un d'eux précède le choc, ou tombe au milieu.
const UNSETTLED: u32 = 2;
/// Écart (m) entre un voisin prédit et le même au serveur, au-delà duquel le choc prédit n'a
/// pas eu lieu comme prévu.
const FORESEEN: f32 = 0.5;

/// Au-delà (m), les plus longs véhicules ne se touchent pas : inutile de lire leurs réglages.
const NEAR: f32 = 60.0;
/// Vitesse (m/s) en dessous de laquelle un véhicule sans conducteur est garé.
const PARKED_SPEED: f32 = 1.0;

impl Neighbours {
    /// Relit les voisins d'après le dernier instantané, où l'entrée `ack` est appliquée, pour
    /// `horizon` secondes de prédiction.
    fn gather(
        &mut self,
        client: &NetClient,
        hull: &VehicleHull,
        base: &VehicleState,
        own: Option<u32>,
        ack: u32,
        horizon: f32,
    ) {
        self.near.clear();
        let mut foreseen = std::mem::take(&mut self.foreseen);
        foreseen.retain(|f| f.seq == ack);
        let at = base.exact();
        let reach = hull.reach() + 1.0;
        for (net_id, remote) in client.entities() {
            if Some(*net_id) == own {
                continue;
            }
            let Some(value) = remote.components.get("Vehicle") else {
                continue;
            };
            let Some(motion) = client.motion_of(*net_id) else {
                continue;
            };
            let gap = (motion.pose.position() - at).as_vec3().length();
            let closing = (motion.velocity - base.velocity).length() * horizon;
            if gap > NEAR + closing {
                self.known.remove(net_id);
                continue;
            }
            let shape = remote.components.get("VehicleHull");
            let same = |k: &Known| k.vehicle == *value && k.shape.as_ref() == shape;
            if !self.known.get(net_id).is_some_and(same) {
                let Ok(vehicle) = serde_json::from_value::<Vehicle>(value.clone()) else {
                    continue;
                };
                let hull = shape
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_else(|| VehicleHull::of_params(&vehicle.params));
                let known = Known {
                    vehicle: value.clone(),
                    shape: shape.cloned(),
                    params: vehicle.params,
                    hull,
                    damage: None,
                    lost: [0.0; 2],
                };
                self.known.insert(*net_id, known);
            }
            let Some(known) = self.known.get_mut(net_id) else {
                continue;
            };
            let foreseen = foreseen.iter().find(|f| f.net_id == *net_id);
            if let Some(f) = foreseen.filter(|f| f.seq == f.struck) {
                known.lost = [f.state.car.damage[0], f.state.car.damage[1]];
            }
            let damage = remote.components.get("VehicleDamage");
            if known.damage.as_ref() != damage {
                known.damage = damage.cloned();
                known.lost = damage
                    .and_then(|v| serde_json::from_value::<VehicleDamage>(v.clone()).ok())
                    .map_or([0.0; 2], |d| d.lost);
            }
            let yaw = motion.pose.rotation.y.to_radians();
            let mut state = VehicleState::at(Vec3::ZERO, yaw);
            state.set_exact(motion.pose.position());
            state.pitch = motion.pose.rotation.x.to_radians();
            state.roll = motion.pose.rotation.z.to_radians();
            state.velocity = motion.velocity;
            state.yaw_rate = motion.yaw_rate;
            state.speed = motion.velocity.dot(Vec3::new(-yaw.sin(), 0.0, -yaw.cos()));
            state.flags = FLAG_GROUNDED;
            [state.car.damage[0], state.car.damage[1]] = known.lost;
            let car = Car::new(
                Entity::PLACEHOLDER,
                known.params.clone(),
                known.hull.clone(),
                state,
                false,
            );
            if gap > reach + car.radius() + closing {
                continue;
            }
            let parked = motion.velocity.length() < PARKED_SPEED && !has_driver(client, *net_id);
            let mut near = Neighbour {
                net_id: *net_id,
                car,
                parked,
                struck: None,
            };
            if let Some(f) = foreseen
                && (f.state.exact() - near.car.state.exact()).length() < f64::from(FORESEEN)
            {
                let at = near.car.state.exact();
                near.car.state = f.state;
                near.car.state.set_exact(at);
                near.struck = Some(f.struck);
            }
            self.near.push(near);
        }
        self.known
            .retain(|id, _| client.entities().contains_key(id));
    }

    /// Un pas de plus pour les voisins, puis leurs chocs avec `state`, qui vient d'avancer avec
    /// l'entrée `seq`.
    fn advance(
        &mut self,
        seq: u32,
        (params, hull): (&VehicleParams, &VehicleHull),
        state: &mut VehicleState,
        ground: &dyn Ground,
        dt: f32,
    ) {
        if self.near.is_empty() {
            return;
        }
        for n in &mut self.near {
            let s = &mut n.car.state;
            if !n.parked {
                s.set_exact(s.exact() + (s.velocity * dt).as_dvec3());
                s.yaw = wrap_angle(s.yaw + s.yaw_rate * dt);
            } else if s.velocity.length() > 0.02 || s.yaw_rate.abs() > 0.02 {
                *s = step_hull(
                    &n.car.params,
                    &n.car.hull,
                    s,
                    MoveInput::default(),
                    ground,
                    dt,
                );
            }
        }
        let before: Vec<Vec3> = self.near.iter().map(|n| n.car.state.velocity).collect();
        let mut own = Car::new(
            Entity::PLACEHOLDER,
            params.clone(),
            hull.clone(),
            *state,
            false,
        );
        bump(&mut own, self.near.iter_mut().map(|n| &mut n.car), dt);
        *state = own.state;
        for (n, before) in self.near.iter_mut().zip(before) {
            let state = n.car.state;
            if state.velocity.distance(before) > STRIKE {
                n.struck = Some(seq);
            }
            if let Some(struck) = n.struck.filter(|s| seq.wrapping_sub(*s) < UNSETTLED) {
                self.foreseen.push(Foreseen {
                    seq,
                    net_id: n.net_id,
                    state,
                    struck,
                });
            }
        }
    }
}

/// Un joueur est-il au volant du véhicule `net_id` ?
fn has_driver(client: &NetClient, net_id: u32) -> bool {
    client.entities().values().any(|e| {
        e.components.get("Seated").is_some_and(|s| {
            s["seat"].as_u64() == Some(0) && s["vehicle"].as_u64() == Some(u64::from(net_id))
        })
    })
}

#[derive(Debug, Clone, Copy)]
struct Visual {
    position: DVec3,
    yaw: f32,
    velocity: Vec3,
    yaw_rate: f32,
    pitch: f32,
    roll: f32,
    land: LandState,
    /// Déplacement et lacet avancés, tels qu'affichés.
    way: Vec3,
    turn: f32,
}

impl VehicleClient {
    /// Nouveau client sans véhicule.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Véhicule conduit (identifiant réseau), s'il y en a un.
    #[must_use]
    pub fn vehicle(&self) -> Option<u32> {
        self.vehicle
    }

    /// Statistiques de prédiction.
    #[must_use]
    pub fn stats(&self) -> VehiclePredictionStats {
        self.stats
    }

    /// État prédit (dernier pas client), s'il y en a un.
    #[must_use]
    pub fn predicted_state(&self) -> Option<VehicleState> {
        self.predicted.map(|(_, s)| s)
    }

    /// Sol du monde miroir autour du véhicule conduit, pour [`Self::update`] : le même que
    /// celui du serveur, exact même loin du centre.
    #[must_use]
    pub fn ground<'a>(&self, client: &NetClient, world: &'a World) -> crate::WorldGround<'a> {
        let control = client.control().map(|c| &c.state);
        let at = self
            .predicted_state()
            .or_else(|| control.and_then(|c| VehicleState::decode(&c.data)))
            .unwrap_or_default();
        let own = control.and_then(|c| client.mirror_entity(c.net_id));
        crate::WorldGround::around(world, own, at.exact())
    }

    /// Arrête la prédiction jusqu'au prochain [`Self::update`], qui repart de l'état du serveur :
    /// le véhicule est montré là où le serveur le dit. À appeler tant que le sol manque ici, sinon
    /// il y tomberait.
    pub fn pause(&mut self) {
        self.vehicle = None;
        self.predicted = None;
        self.previous = None;
        self.correction = Vec3::ZERO;
        self.yaw_correction = 0.0;
    }

    /// À appeler après chaque `NetClient::update` : relit l'état serveur s'il est nouveau
    /// (réconciliation) ou avance la prédiction des entrées envoyées depuis.
    pub fn update(&mut self, client: &NetClient, ground: &dyn Ground, dt: f32) {
        let decay = (-CORRECTION_RATE * dt).exp();
        self.correction *= decay;
        self.yaw_correction *= decay;
        let Some(control) = client.control() else {
            self.pause();
            return;
        };
        let net_id = control.state.net_id;
        if self.vehicle != Some(net_id) {
            self.vehicle = Some(net_id);
            self.predicted = None;
            self.previous = None;
            self.params = None;
            self.hull = None;
        }
        // Paramètres répliqués (composant « Vehicle ») : relus seulement s'ils changent.
        let Some(value) = client
            .entities()
            .get(&net_id)
            .and_then(|e| e.components.get("Vehicle"))
        else {
            return;
        };
        if self.params.as_ref().is_none_or(|(v, _)| v != value) {
            match serde_json::from_value::<Vehicle>(value.clone()) {
                Ok(v) => {
                    self.params = Some((value.clone(), v.params));
                    self.hull = None;
                }
                Err(_) => return,
            }
        }
        let Some((_, params)) = self.params.clone() else {
            return;
        };
        let text = client
            .entities()
            .get(&net_id)
            .and_then(|e| e.components.get("VehicleHull"));
        if self.hull.as_ref().is_none_or(|(v, _)| v.as_ref() != text) {
            let hull = text
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_else(|| VehicleHull::of_params(&params));
            self.hull = Some((text.cloned(), hull));
        }
        let Some((_, hull)) = self.hull.clone() else {
            return;
        };
        let step_dt = client.step_seconds();
        if control.tick != self.base_tick || self.predicted.is_none() {
            self.base_tick = control.tick;
            let Some(base) = VehicleState::decode(&control.state.data) else {
                return;
            };
            self.reconcile(
                client,
                (&params, &hull),
                base,
                control.ack_input,
                ground,
                step_dt,
            );
        }
        // Entrées envoyées depuis le dernier pas prédit : la réponse est immédiate.
        if let Some((mut seq, mut state)) = self.predicted {
            for (s, input) in client.pending_inputs() {
                if s > seq {
                    self.previous = Some(state);
                    state = step_hull(&params, &hull, &state, input, ground, step_dt);
                    self.around
                        .advance(s, (&params, &hull), &mut state, ground, step_dt);
                    seq = s;
                }
            }
            self.predicted = Some((seq, state));
        }
    }

    /// Repart de l'état serveur `base` (entrées ≤ `ack` appliquées), rejoue les entrées en
    /// attente et compare à l'ancienne prédiction **au même numéro d'entrée**.
    fn reconcile(
        &mut self,
        client: &NetClient,
        (params, hull): (&VehicleParams, &VehicleHull),
        base: VehicleState,
        ack: u32,
        ground: &dyn Ground,
        step_dt: f32,
    ) {
        let old = self.predicted;
        let ahead = client.pending_inputs().count() as f32 + 1.0;
        self.around
            .gather(client, hull, &base, self.vehicle, ack, ahead * step_dt);
        let mut state = base;
        let mut last = ack;
        let mut before_last = base;
        let mut delta: Option<(Vec3, f32)> = None;
        let compare = |now: &VehicleState, old: &VehicleState| {
            (
                (now.exact() - old.exact()).as_vec3(),
                wrap_angle(now.yaw - old.yaw),
            )
        };
        if let Some((old_seq, old_state)) = old
            && old_seq == ack
        {
            delta = Some(compare(&base, &old_state));
        }
        for (seq, input) in client.pending_inputs() {
            if seq <= ack {
                continue;
            }
            before_last = state;
            state = step_hull(params, hull, &state, input, ground, step_dt);
            self.around
                .advance(seq, (params, hull), &mut state, ground, step_dt);
            last = seq;
            self.stats.replayed_steps += 1;
            if let Some((old_seq, old_state)) = old
                && seq == old_seq
            {
                delta = Some(compare(&state, &old_state));
            }
        }
        self.stats.reconciliations += 1;
        if let Some((d, yaw)) = delta {
            let error = d.length();
            if error > 1e-3 {
                self.stats.corrections += 1;
                self.stats.max_correction = self.stats.max_correction.max(error);
            }
            // L'affichage ne saute pas : l'écart est résorbé en quelques images.
            self.correction -= d;
            self.yaw_correction -= yaw;
            if let Some(previous) = &mut self.previous {
                previous.set_exact(previous.exact() + d.as_dvec3());
                previous.yaw += yaw;
            }
        }
        match old {
            Some((old_seq, _)) if last > old_seq => self.previous = Some(before_last),
            None => self.previous = Some(state),
            Some(_) => {}
        }
        self.predicted = Some((last, state));
    }

    /// Pose affichée du véhicule local : prédiction interpolée dans le tick client, plus
    /// l'écart de correction en cours de résorption.
    #[must_use]
    pub fn display_transform(&self, client: &NetClient) -> Option<Transform3d> {
        let (_, current) = self.predicted?;
        let previous = self.previous.unwrap_or(current);
        let alpha = client.tick_alpha();
        let a = previous.transform(&Transform3d::IDENTITY);
        let b = current.transform(&Transform3d::IDENTITY);
        let mut shown = a.lerp(&b, alpha);
        shown.translate(self.correction);
        shown.rotation.y += self.yaw_correction.to_degrees();
        Some(shown)
    }

    /// Instruments de bord de l'aéronef conduit ici, sur l'état prédit : ils répondent sans
    /// attendre le serveur.
    #[must_use]
    pub fn instrument_labels(&self, ground: &dyn Ground) -> Vec<se_ecs::UiLabel> {
        match (&self.params, self.predicted) {
            (Some((_, params)), Some((_, state))) if self.vehicle.is_some() => {
                crate::instruments::labels_of(params, &state, ground)
            }
            _ => Vec::new(),
        }
    }

    /// À appeler après `NetClient::sync_world` : pose le véhicule local prédit (et son
    /// conducteur à sa place), et donne aux véhicules distants un tangage / roulis visuel.
    pub fn sync_world(&mut self, client: &NetClient, world: &mut World, dt: f32) {
        if let (Some(net_id), Some(shown)) = (self.vehicle, self.display_transform(client))
            && let Some(entity) = client.mirror_entity(net_id)
        {
            if let Some(mut t) = world.get_mut::<Transform3d>(entity) {
                t.set_position(shown.position());
                t.rotation = shown.rotation;
            }
            if let Some(avatar) = client.player().and_then(|p| client.mirror_entity(p))
                && let Some(vehicle) = world.get::<Vehicle>(entity)
            {
                let pose = seat_in(vehicle, &shown, 0);
                let mut e = world.entity_mut(avatar);
                if let Some(before) = e.get::<Transform3d>().copied() {
                    // Il vient de monter : son corps part de là où il était.
                    if !e.contains::<Sitting>() && !e.contains::<CameFrom>() {
                        e.insert(CameFrom(before));
                    }
                    e.insert(Transform3d {
                        scale: before.scale,
                        ..pose
                    });
                }
            }
        }
        let mut shown = ShownLand::default();
        if let (Some(net_id), Some((_, now))) = (self.vehicle, &self.predicted)
            && let Some(entity) = client.mirror_entity(net_id)
        {
            let before = self.previous.as_ref().unwrap_or(now);
            let land = before.land.between(&now.land, client.tick_alpha());
            shown.0.insert(entity, land);
        }
        self.remote_visuals(client, world, dt, &mut shown);
        world.insert_resource(shown);
        let driven = self
            .vehicle
            .zip(self.predicted)
            .and_then(|(id, (_, state))| Some((client.mirror_entity(id)?, state)));
        world.insert_resource(ShownDrive(driven));
        // Remorques, wagons et bras suivent la pose qui vient d'être écrite.
        refresh(world);
        // Souffle des rotors, que le vent de l'image emporte.
        let speeds: HashMap<se_ecs::entity::Entity, f32> = self
            .visuals
            .iter()
            .filter_map(|(id, v)| Some((client.mirror_entity(*id)?, v.velocity.length())))
            .chain(self.vehicle.and_then(|id| {
                let speed = self.predicted.map_or(0.0, |(_, s)| s.velocity.length());
                Some((client.mirror_entity(id)?, speed))
            }))
            .collect();
        crate::wash::update_washes(world, |e| speeds.get(&e).copied().unwrap_or(0.0));
        // Conducteurs et passagers de tous les véhicules, posés sur ce qui est affiché.
        let mut drives: HashMap<Entity, (f32, f32)> = HashMap::new();
        for (id, v) in &self.visuals {
            if let Some(entity) = client.mirror_entity(*id) {
                let speed = v.velocity.length();
                let (sin, cos) = v.yaw.sin_cos();
                let ahead = v.velocity.dot(Vec3::new(-sin, 0.0, -cos));
                let steer = world.get::<Vehicle>(entity).map_or(0.0, |vehicle| {
                    steer_from_turn(&vehicle.params, ahead, v.yaw_rate)
                });
                drives.insert(entity, (steer, speed));
            }
        }
        if let Some((entity, state)) = driven {
            drives.insert(entity, (state.steer, state.velocity.length()));
        }
        seat_bodies(world, dt, true, |_, entity, _| {
            drives.get(&entity).copied().unwrap_or_default()
        });
    }

    fn remote_visuals(
        &mut self,
        client: &NetClient,
        world: &mut World,
        dt: f32,
        shown: &mut ShownLand,
    ) {
        let dt = dt.max(1e-4);
        let elapsed = self.shown_time(client, dt);
        let mut seen = Vec::new();
        // Les entrées arrivent au serveur par à-coups : l'avance, elle, ne saute pas.
        self.ahead += (self.lead(client) - self.ahead) * (1.0 - (-2.0 * dt).exp());
        let ahead = if self.ahead > 1e-3 { self.ahead } else { 0.0 };
        // Déplacement de chaque véhicule avancé et milieu de sa rotation, pour ses occupants.
        let mut led: Vec<Lead> = Vec::new();
        for (net_id, remote) in client.entities() {
            if Some(*net_id) == self.vehicle {
                continue;
            }
            let Some(value) = remote.components.get("Vehicle") else {
                continue;
            };
            let Some(entity) = client.mirror_entity(*net_id) else {
                continue;
            };
            // Le miroir a déjà lu le composant : le relire du texte à chaque image referait
            // tout le bilan des pièces d'un véhicule de l'atelier.
            let Some(kind) = world.get::<Vehicle>(entity).map(Vehicle::kind).or_else(|| {
                serde_json::from_value::<Vehicle>(value.clone())
                    .ok()
                    .map(|v| v.kind())
            }) else {
                continue;
            };
            let Some(mut t) = world.get::<Transform3d>(entity).copied() else {
                continue;
            };
            seen.push(*net_id);
            let yaw = t.rotation.y.to_radians();
            let position = t.position();
            let entry = self.visuals.entry(*net_id).or_insert(Visual {
                position,
                yaw,
                velocity: Vec3::ZERO,
                yaw_rate: 0.0,
                pitch: 0.0,
                roll: 0.0,
                land: LandState::default(),
                way: Vec3::ZERO,
                turn: 0.0,
            });
            // Angles des remorques et du bras, assiette d'une moto cabrée ou tombée.
            let rigging: Rigging = remote
                .components
                .get("VehicleRigging")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            // Vitesse et lacet lissés d'après la pose interpolée (aucune donnée en plus sur
            // le réseau : les instantanés ne portent que le plan, la hauteur et le lacet).
            let smooth = 1.0 - (-8.0 * dt).exp();
            let (velocity, yaw_rate) = elapsed.map_or((entry.velocity, entry.yaw_rate), |time| {
                (
                    (position - entry.position).as_vec3() / time,
                    wrap_angle(yaw - entry.yaw) / time,
                )
            });
            // Un choc change la vitesse d'un coup : la suivre sans attendre, sinon le véhicule
            // avancé continuerait sur sa lancée.
            let shock =
                (velocity - entry.velocity).length() > SHOCK + 0.25 * entry.velocity.length();
            let follow = if shock {
                1.0 - (-20.0 * dt).exp()
            } else {
                smooth
            };
            entry.velocity += (velocity - entry.velocity) * follow;
            entry.yaw_rate += (yaw_rate - entry.yaw_rate) * follow;
            entry.position = position;
            entry.yaw = yaw;
            let horizontal = Vec3::new(entry.velocity.x, 0.0, entry.velocity.z).length();
            let (pitch, roll) = match kind {
                VehicleKind::Plane => (
                    entry.velocity.y.atan2(horizontal.max(1.0)),
                    (horizontal * entry.yaw_rate / GRAVITY)
                        .atan()
                        .clamp(-1.0, 1.0),
                ),
                VehicleKind::Moto => (
                    0.0,
                    (horizontal * entry.yaw_rate / GRAVITY)
                        .atan()
                        .clamp(-1.0, 1.0),
                ),
                VehicleKind::Submarine | VehicleKind::Aerostat | VehicleKind::Train => (0.0, 0.0),
                VehicleKind::Helicopter | VehicleKind::Spaceship => (
                    -(horizontal / 60.0).min(1.0) * 0.25,
                    (horizontal * entry.yaw_rate / GRAVITY)
                        .atan()
                        .clamp(-0.6, 0.6),
                ),
                VehicleKind::Boat => ((horizontal / 18.0).min(1.0) * 0.12, 0.0),
                VehicleKind::Car | VehicleKind::Horse => {
                    let (sin, cos) = yaw.sin_cos();
                    let fwd = Vec3::new(-sin, 0.0, -cos);
                    let right = Vec3::new(cos, 0.0, -sin);
                    let ground = crate::WorldGround::around(world, Some(entity), position);
                    let position = (position - ground.origin()).as_vec3();
                    let h = |p: Vec3| ground.height_from(p.x, p.z, position.y);
                    (
                        (h(position + fwd * 1.3) - h(position - fwd * 1.3)).atan2(2.6),
                        (h(position + right * 0.8) - h(position - right * 0.8)).atan2(1.6),
                    )
                }
            };
            let (pitch, roll) = rigging.attitude().unwrap_or((pitch, roll));
            entry.land = rigging.blend(&entry.land, smooth);
            shown.0.insert(entity, entry.land);
            entry.pitch += (pitch - entry.pitch) * smooth;
            entry.roll += (roll - entry.roll) * smooth;
            t.rotation.x = entry.pitch.to_degrees();
            t.rotation.z = entry.roll.to_degrees();
            if ahead > 0.0 && kind != VehicleKind::Train {
                let goal = entry.yaw_rate.clamp(-MAX_TURN, MAX_TURN) * ahead;
                let ease = 1.0 - (-12.0 * dt).exp();
                entry.turn += (goal - entry.turn) * ease;
                let turn = entry.turn;
                // La route tourne avec la voiture : la corde de l'arc, et non la tangente.
                let goal = Quat::from_rotation_y(turn * 0.5) * entry.velocity * ahead;
                entry.way += (goal - entry.way) * ease;
                let way = entry.way;
                let hull = world.get::<VehicleHull>(entity);
                let (low, high) = hull.map_or(MOUNT, VehicleHull::bounds);
                led.push(Lead {
                    pivot: position,
                    way,
                    turn,
                    yaw,
                    low,
                    high,
                });
                t.set_position(position + way.as_dvec3());
                t.rotation.y += turn.to_degrees();
            }
            if let Some(mut shown) = world.get_mut::<Transform3d>(entity) {
                *shown = t;
            }
        }
        self.visuals.retain(|id, _| seen.contains(id));
        if !led.is_empty() {
            lead_occupants(client, world, &led);
        }
    }

    /// Temps du serveur (s) passé à l'écran depuis l'image précédente ; `None` s'il n'a pas
    /// avancé. Les autres véhicules suivent cette horloge, qui ralentit quand la connexion
    /// faiblit : diviser leur déplacement par la durée de l'image `dt` leur prêterait une
    /// vitesse fausse, et l'avance qu'on en tire les ferait sauter.
    fn shown_time(&mut self, client: &NetClient, dt: f32) -> Option<f32> {
        let now = client.display_tick();
        let elapsed = match (self.shown_tick, now) {
            (Some(before), Some(now)) => (now - before) as f32 * client.step_seconds(),
            _ => dt,
        };
        self.shown_tick = now;
        (elapsed > 1e-4).then_some(elapsed)
    }

    /// Avance (s) à donner aux autres véhicules pendant que l'on conduit. Le nôtre est montré à
    /// l'instant où le serveur jugera nos entrées, les autres avec le retard du réseau : à
    /// 100 km/h, plusieurs mètres d'écart, et des chocs dans le vide.
    fn lead(&self, client: &NetClient) -> f32 {
        let (Some((seq, _)), Some(control), Some(shown)) =
            (self.predicted, client.control(), client.display_tick())
        else {
            return 0.0;
        };
        let waiting = seq.saturating_sub(control.ack_input);
        let mine = f64::from(control.tick) + f64::from(waiting) + f64::from(client.tick_alpha());
        // La pose prédite est affichée entre l'avant-dernier et le dernier tick.
        let ticks = (mine - 1.0 - shown) as f32;
        (ticks * client.step_seconds()).clamp(0.0, MAX_LEAD)
    }
}

/// Avance maximale (s) donnée aux autres véhicules : au-delà, on inventerait leur route.
const MAX_LEAD: f32 = 0.35;
/// Écart de vitesse (m/s) d'une image à l'autre qui ne peut venir que d'un choc.
const SHOCK: f32 = 4.0;
/// Lacet le plus vif (rad/s) prolongé.
const MAX_TURN: f32 = 2.5;

/// Place des occupants d'un engin sans forme propre (cheval, avion léger).
const MOUNT: (Vec3, Vec3) = (Vec3::new(-1.0, -1.0, -2.5), Vec3::new(1.0, 2.0, 2.5));

/// Avance donnée à un véhicule.
struct Lead {
    pivot: DVec3,
    way: Vec3,
    turn: f32,
    yaw: f32,
    /// Boîte de la caisse, dans le repère du véhicule.
    low: Vec3,
    high: Vec3,
}

/// Emmène les occupants des véhicules avancés. Le serveur n'envoie pas qui est assis où : un
/// personnage dont la place est dans la caisse, ou sur la selle, est du voyage.
fn lead_occupants(client: &NetClient, world: &mut World, led: &[Lead]) {
    /// Un cavalier dépasse de sa monture (m).
    const ABOVE: f32 = 1.5;
    for (net_id, remote) in client.entities() {
        if remote.flags & FLAG_AVATAR == 0 || client.player() == Some(*net_id) {
            continue;
        }
        let Some(mut t) = client
            .mirror_entity(*net_id)
            .and_then(|e| world.get_mut::<Transform3d>(e))
        else {
            continue;
        };
        let at = t.position();
        let aboard = led.iter().find(|lead| {
            let arm = Quat::from_rotation_y(-lead.yaw) * (at - lead.pivot).as_vec3();
            arm.cmpge(lead.low - 0.2).all()
                && arm.cmple(lead.high + Vec3::new(0.0, ABOVE, 0.0)).all()
        });
        if let Some(lead) = aboard {
            let arm = Quat::from_rotation_y(lead.turn) * (at - lead.pivot).as_vec3();
            t.set_position(lead.pivot + (arm + lead.way).as_dvec3());
            t.rotation.y += lead.turn.to_degrees();
        }
    }
}

/// Véhicule conduit par ce client et son état prédit : le braquage et la vitesse de ses roues.
#[derive(se_ecs::resource::Resource, Debug, Clone, Copy, Default)]
pub struct ShownDrive(pub Option<(se_ecs::entity::Entity, VehicleState)>);

/// Entrée locale d'un véhicule conduit sans réseau (jeu solo, éditeur) : écrit
/// `VehicleControls` sur le véhicule de `driver`.
pub fn set_local_controls(world: &mut World, driver: Entity, controls: VehicleControls) {
    let Some(seated) = world.get::<Seated>(driver).copied() else {
        return;
    };
    if seated.seat != 0 {
        return;
    }
    if let Some(vehicle) = entity_of(world, seated.vehicle) {
        world.entity_mut(vehicle).insert(controls);
    }
}

/// Sol de repli du monde, ou le sol plat par défaut (voir [`crate::WorldGround`]).
#[must_use]
pub fn world_ground(world: &World) -> GroundResource {
    GroundResource::of(world)
}
