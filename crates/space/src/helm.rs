//! Le poste de pilotage : un seul pilote à la fois, dont les touches deviennent des ordres.
//!
//! Le serveur écrit les touches reçues dans [`HelmKeys`] ; tout le reste se décide ici, à chaque
//! tick, avant le vol. Le pilote qui part (il quitte les commandes, descend ou perd sa connexion)
//! ne laisse jamais un ordre derrière lui : l'ordinateur de bord prend la suite.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{DVec2, DVec3};
use se_ecs::{EntityId, Transform3d, find_entity};
use serde::{Deserialize, Serialize};

use crate::authoring::landing_site;
use crate::cabin::{bay, bay_around};
use crate::components::{SpaceFlight, SpaceTrack, Spaceship};
use crate::pilot::{Goal, Pilot};
use crate::ship::{Controls, Hold, Piloting, ShipPlan, in_orbit};
use crate::system::system_of;

/// Ticks sans nouvelle de la connexion du pilote avant de relâcher ses touches (0,5 s).
pub const PATIENCE: u32 = 10;
/// En dessous (m), une navette se redresse et ralentit sa descente toute seule.
const LOW: f64 = 60.0;
/// Descente permise à une navette, par mètre de hauteur (1/s).
const SINK: f64 = 0.3;
/// Distance (m) à la coque où l'on peut monter à bord.
const BOARDING: f64 = 3.0;
/// Distance (m) à la porte où l'on peut descendre.
const DOORWAY: f64 = 1.0;
/// Altitude (m) de l'orbite que demande la touche du pilote.
pub const ORBIT: f64 = 400_000.0;

/// Pilote d'un vaisseau, sur l'entité du vaisseau.
#[derive(Component, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Helm {
    /// Qui pilote.
    pub pilot: EntityId,
    /// Son nom, pour les autres joueurs.
    #[serde(default)]
    pub name: String,
}

/// Touches du pilote, sur l'entité du vaisseau. Jamais envoyées aux clients.
#[derive(Component, Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HelmKeys {
    /// Pencher : −1 à gauche, 1 à droite.
    pub roll: i8,
    /// Nez : 1 le baisse, −1 le lève.
    pub pitch: i8,
    /// Tourner sur soi : −1 à gauche, 1 à droite.
    pub yaw: i8,
    /// Avancer.
    pub push: bool,
    /// Reculer.
    pub back: bool,
    /// Appui à traiter : larguer un étage, ou se détacher.
    pub drop: bool,
    /// Appui à traiter : aller en orbite.
    pub orbit: bool,
    /// Appui à traiter : rentrer se poser.
    pub land: bool,
    /// Ticks pendant lesquels les touches valent encore sans nouvelle du pilote.
    pub left: u32,
    /// Le pilote tenait une commande au dernier tick.
    pub busy: bool,
}

/// Noms des touches (outil MCP `space_fly`, `keys`).
pub const KEYS: [&str; 11] = [
    "push",
    "back",
    "nose_down",
    "nose_up",
    "left",
    "right",
    "yaw_left",
    "yaw_right",
    "drop",
    "orbit",
    "land",
];

impl HelmKeys {
    /// Touches tenues d'après leurs noms, jusqu'au prochain ordre.
    ///
    /// # Errors
    /// Nom inconnu ; le message liste les noms.
    pub fn named(names: &[String]) -> Result<Self, String> {
        let mut keys = Self {
            left: u32::MAX,
            ..Self::default()
        };
        for name in names {
            match name.as_str() {
                "push" => keys.push = true,
                "back" => keys.back = true,
                "nose_down" => keys.pitch += 1,
                "nose_up" => keys.pitch -= 1,
                "left" => keys.roll -= 1,
                "right" => keys.roll += 1,
                "yaw_left" => keys.yaw -= 1,
                "yaw_right" => keys.yaw += 1,
                "drop" => keys.drop = true,
                "orbit" => keys.orbit = true,
                "land" => keys.land = true,
                other => {
                    return Err(format!(
                        "touche « {other} » inconnue ; touches : {}",
                        KEYS.join(", ")
                    ));
                }
            }
        }
        Ok(keys)
    }

    /// Noms des touches tenues.
    #[must_use]
    pub fn names(&self) -> Vec<&'static str> {
        let held = [
            self.push,
            self.back,
            self.pitch > 0,
            self.pitch < 0,
            self.roll < 0,
            self.roll > 0,
            self.yaw < 0,
            self.yaw > 0,
            self.drop,
            self.orbit,
            self.land,
        ];
        (KEYS.into_iter().zip(held))
            .filter_map(|(name, held)| held.then_some(name))
            .collect()
    }

    fn turn(&self) -> DVec3 {
        let axis = |v: i8| f64::from(v.clamp(-1, 1));
        DVec3::new(-axis(self.pitch), -axis(self.yaw), -axis(self.roll))
    }

    fn is_busy(&self) -> bool {
        self.push || self.back || self.turn() != DVec3::ZERO
    }
}

/// Ce que fait la touche « monter / descendre » là où se trouve un joueur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// Monter à bord, aux commandes si personne ne pilote.
    Board(Entity),
    /// Prendre les commandes.
    Take(Entity),
    /// Quitter les commandes ; il reste à bord.
    Release(Entity),
    /// Descendre du vaisseau posé.
    Leave(Entity),
}

/// Baie d'un vaisseau et s'il est posé, au serveur comme chez un client.
fn situation(flight: Option<&SpaceFlight>, track: Option<&SpaceTrack>) -> (Option<u32>, bool) {
    match (flight, track) {
        (Some(f), _) => (
            f.bay,
            f.state.landed && f.docked.is_none() && f.state.destroyed.is_none(),
        ),
        (None, Some(t)) => (t.cabin.map(|c| c.0), t.landed),
        (None, None) => (None, false),
    }
}

/// Un vaisseau sans moteur ne se pilote pas.
fn flies(plan: &ShipPlan) -> bool {
    plan.thrusters > 0.0 || plan.stages.iter().any(|s| s.thrust > 0.0)
}

/// Effet de la touche « monter / descendre » pour un joueur debout à `at` ; `piloting` : le
/// vaisseau qu'il pilote. Le serveur l'exécute, le client l'affiche.
#[must_use]
pub fn use_key(world: &mut World, piloting: Option<Entity>, at: DVec3) -> Option<Use> {
    let center = bay_around(at);
    let mut ships = world.query::<(
        Entity,
        &Spaceship,
        &Transform3d,
        Option<&SpaceFlight>,
        Option<&SpaceTrack>,
        Option<&Helm>,
    )>();
    let mut best: Option<(f64, Entity)> = None;
    for (entity, ship, t, flight, track, helm) in ships.iter(world) {
        let Some(cabin) = ship.cabin.filter(|c| c.open) else {
            continue;
        };
        let (number, landed) = situation(flight, track);
        let Some(number) = number else { continue };
        if let Some(center) = center {
            if bay(number) != center {
                continue;
            }
            if piloting == Some(entity) {
                return Some(Use::Release(entity));
            }
            let from_door = at - center - cabin.door.as_dvec3();
            if landed && DVec2::new(from_door.x, from_door.z).length() <= DOORWAY {
                return Some(Use::Leave(entity));
            }
            return (helm.is_none() && flies(&ship.plan)).then_some(Use::Take(entity));
        }
        if !landed {
            continue;
        }
        let length = match (flight, track) {
            (Some(f), _) => ship.plan.length(&f.state),
            (None, Some(t)) => t.nose * 2.0,
            (None, None) => continue,
        };
        // Un vaisseau posé est debout : ses pieds sont sous son nez.
        let from_feet = at - t.position() + DVec3::Y * length;
        let gap = DVec2::new(from_feet.x, from_feet.z).length() - ship.plan.width / 2.0;
        if gap <= BOARDING && (-2.0..=3.0).contains(&from_feet.y) && best.is_none_or(|b| gap < b.0)
        {
            best = Some((gap, entity));
        }
    }
    best.map(|(_, entity)| Use::Board(entity))
}

/// `who` est-il vraiment à bord de `ship` ?
fn is_aboard(world: &mut World, who: EntityId, ship: Entity) -> bool {
    let center = find_entity(world, who)
        .and_then(|e| world.get::<Transform3d>(e))
        .and_then(|t| bay_around(t.position()));
    let own = (world.get::<SpaceFlight>(ship))
        .and_then(|f| f.bay)
        .map(bay);
    center.is_some() && center == own
}

/// Vérifie que `who` peut prendre les commandes de `ship`.
///
/// # Errors
/// Vaisseau sans moteur ou détruit, ou quelqu'un d'autre pilote.
pub fn check_free(world: &mut World, who: EntityId, ship: Entity) -> Result<(), String> {
    let vessel = (world.get::<Spaceship>(ship)).ok_or("cette entité n'est pas un vaisseau")?;
    if !flies(&vessel.plan) {
        return Err("ce vaisseau n'a pas de moteur : rien à piloter".into());
    }
    if let Some(why) = world
        .get::<SpaceFlight>(ship)
        .and_then(|f| f.state.destroyed.clone())
    {
        return Err(format!("vaisseau détruit : {why}"));
    }
    let Some(helm) = world.get::<Helm>(ship).cloned() else {
        return Ok(());
    };
    if helm.pilot != who && is_aboard(world, helm.pilot, ship) {
        return Err(format!(
            "{} (entité {}) pilote déjà ce vaisseau : un seul pilote à la fois",
            helm.name, helm.pilot.0
        ));
    }
    Ok(())
}

/// Donne les commandes de `ship` à `who`, qui doit être à bord.
///
/// # Errors
/// Voir [`check_free`], ou `who` n'est pas à bord.
pub fn take(world: &mut World, who: EntityId, name: &str, ship: Entity) -> Result<(), String> {
    if !is_aboard(world, who, ship) {
        return Err(format!(
            "l'entité {} n'est pas à bord de ce vaisseau",
            who.0
        ));
    }
    check_free(world, who, ship)?;
    let helm = Helm {
        pilot: who,
        name: name.to_owned(),
    };
    world.entity_mut(ship).insert((helm, HelmKeys::default()));
    Ok(())
}

/// Libère les commandes de `ship`, que l'ordinateur de bord reprend.
pub fn release(world: &mut World, ship: Entity) {
    if let Some(flight) = let_go(world, ship)
        && world.get::<SpaceFlight>(ship) != Some(&flight)
    {
        world.entity_mut(ship).insert(flight);
    }
    if let Ok(mut ship) = world.get_entity_mut(ship) {
        ship.remove::<(Helm, HelmKeys)>();
    }
}

/// État de vol d'un vaisseau que son pilote abandonne : commandes à zéro. Une navette reste en
/// l'air, une orbite se garde toute seule ; ailleurs l'ordinateur de bord va se poser. Un but
/// déjà en cours continue.
pub(crate) fn let_go(world: &mut World, ship: Entity) -> Option<SpaceFlight> {
    let mut flight = world.get::<SpaceFlight>(ship)?.clone();
    if !flight.pilot.is_idle() {
        return Some(flight);
    }
    flight.controls = neutral();
    let easy = world
        .get::<Spaceship>(ship)
        .is_some_and(|s| s.plan.piloting == Piloting::Arcade);
    let state = &flight.state;
    let calm = easy || state.landed || state.destroyed.is_some() || flight.docked.is_some();
    if calm {
        return Some(flight);
    }
    let floating = system_of(world)
        .and_then(|(_, system, _)| system.sky().ok())
        .is_some_and(|sky| {
            sky.find(&state.body)
                .is_some_and(|i| in_orbit(&sky.bodies()[i], &state.motion))
        });
    if !floating {
        order(world, &mut flight, Goal::Land);
    }
    Some(flight)
}

fn neutral() -> Controls {
    Controls {
        hold: Hold::Steady,
        ..Controls::default()
    }
}

fn order(world: &mut World, flight: &mut SpaceFlight, goal: Goal) {
    // Sans lieu connu, l'ordinateur de bord se pose où il peut.
    let site = landing_site(world, flight, None).ok().flatten();
    flight.pilot = Pilot {
        site,
        ..Pilot::new(goal)
    };
    flight.controls = neutral();
}

/// Commandes que donnent les touches tenues.
fn by_hand(plan: &ShipPlan, flight: &SpaceFlight, keys: &HelmKeys) -> Controls {
    let mut controls = Controls {
        throttle: f64::from(u8::from(keys.push)),
        slide: DVec3::NEG_Y * f64::from(u8::from(keys.back)),
        turn: keys.turn(),
        ..neutral()
    };
    if plan.piloting != Piloting::Arcade || flight.state.landed {
        return controls;
    }
    // Une navette aide son pilote près du sol : elle se redresse quand il ne la tourne pas, et
    // ne descend jamais trop vite pour se poser.
    let height = flight.reading.height;
    if height < LOW && controls.turn == DVec3::ZERO {
        controls.hold = Hold::Up;
    }
    let up = flight.state.motion.position.normalize_or(DVec3::Y);
    let upright = (flight.state.attitude * DVec3::Y).dot(up);
    let sink = -(controls.throttle + controls.slide.y) * upright * plan.cruise;
    let gentle = if upright > 0.94 {
        plan.landing_speed / 2.0
    } else {
        // Penchée, elle s'arrête au-dessus du sol plutôt que de le toucher de travers.
        0.0
    };
    let allowed = (SINK * height).max(gentle);
    if sink > allowed {
        controls.throttle *= allowed / sink;
        controls.slide *= allowed / sink;
    }
    controls
}

/// Applique les touches de chaque pilote, et reprend les vaisseaux dont le pilote est parti.
pub(crate) fn steer(world: &mut World) {
    let helms: Vec<(Entity, EntityId)> = world
        .query::<(Entity, &Helm)>()
        .iter(world)
        .map(|(e, h)| (e, h.pilot))
        .collect();
    for (ship, pilot) in helms {
        let lost = world
            .get::<SpaceFlight>(ship)
            .is_none_or(|f| f.state.destroyed.is_some());
        if lost || !is_aboard(world, pilot, ship) {
            release(world, ship);
            continue;
        }
        let before = world.get::<HelmKeys>(ship).cloned().unwrap_or_default();
        let after = press(world, ship, &before);
        if after != before {
            world.entity_mut(ship).insert(after);
        }
    }
}

fn press(world: &mut World, ship: Entity, before: &HelmKeys) -> HelmKeys {
    let mut keys = if before.left == 0 {
        // Connexion muette : comme si tout était lâché.
        HelmKeys {
            busy: before.busy,
            ..HelmKeys::default()
        }
    } else {
        before.clone()
    };
    if keys.left != u32::MAX {
        keys.left = keys.left.saturating_sub(1);
    }
    let (Some(mut flight), Some(plan)) = (
        world.get::<SpaceFlight>(ship).cloned(),
        world.get::<Spaceship>(ship).map(|s| s.plan.clone()),
    ) else {
        return keys;
    };
    let mut drop = std::mem::take(&mut keys.drop);
    if drop
        && let Some(id) = world.get::<EntityId>(ship).copied()
        && crate::system::undock(world, id).is_ok()
    {
        // Le même bouton se détache d'une station : aucun étage ne part.
        drop = false;
        if let Some(parted) = world.get::<SpaceFlight>(ship) {
            flight = parted.clone();
        }
    }
    let goal = match (keys.land, keys.orbit) {
        (true, _) => Some(Goal::Land),
        (false, true) => Some(Goal::Orbit { altitude: ORBIT }),
        (false, false) => None,
    };
    (keys.land, keys.orbit) = (false, false);
    let was_busy = keys.busy;
    keys.busy = keys.is_busy();
    if let Some(goal) = goal.filter(|_| flight.docked.is_none()) {
        order(world, &mut flight, goal);
    } else if keys.busy || drop {
        flight.pilot = Pilot::default();
        flight.controls = by_hand(&plan, &flight, &keys);
        flight.controls.separate = drop;
    } else if was_busy && flight.pilot.is_idle() {
        // Tout lâcher ne se dit qu'une fois : un script ou l'ordinateur de bord garde la main.
        flight.controls = by_hand(&plan, &flight, &keys);
    }
    if world.get::<SpaceFlight>(ship) != Some(&flight) {
        world.entity_mut(ship).insert(flight);
    }
    keys
}
