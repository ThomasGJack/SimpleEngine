//! Composants : le système d'astres, les vaisseaux, leurs pièces et leur intérieur.

use bevy_ecs::component::Component;
use glam::{DQuat, DVec3, Vec3};
use se_ecs::{ComponentRegistry, EcsError, EntityId};
use serde::{Deserialize, Serialize};

use crate::helm::{Helm, HelmKeys};
use crate::kepler::{Motion, propagate};
use crate::pilot::Pilot;
use crate::ship::{Controls, Reading, ShipPlan, ShipState};
use crate::sky::{Body, Sky, earth};

/// Astres du monde et lieu où se trouve son centre. Un seul par scène.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpaceSystem {
    /// Astres.
    pub bodies: Vec<Body>,
    /// Astre où se trouve le centre du monde.
    pub home: String,
    /// Latitude du centre du monde (degrés).
    pub latitude: f64,
    /// Longitude du centre du monde (degrés).
    pub longitude: f64,
    /// Vitesse du temps voulue (1 = normale). En solo seulement au-dessus de 1.
    pub warp: f64,
}

impl Default for SpaceSystem {
    fn default() -> Self {
        Self {
            bodies: vec![earth()],
            home: "Terre".to_owned(),
            latitude: 0.0,
            longitude: 0.0,
            warp: 1.0,
        }
    }
}

/// Temps accéléré : au plus.
pub const MAX_WARP: f64 = 100_000.0;

impl SpaceSystem {
    /// Vérifie le système et range ses astres.
    ///
    /// # Errors
    /// Astre impossible, `home` inconnu, latitude ou vitesse du temps hors limites.
    pub fn sky(&self) -> Result<Sky, String> {
        let sky = Sky::new(self.bodies.clone())?;
        if sky.find(&self.home).is_none() {
            let names: Vec<&str> = sky.bodies().iter().map(|b| b.name.as_str()).collect();
            return Err(format!(
                "astre d'attache « {} » inconnu ; astres : {}",
                self.home,
                names.join(", ")
            ));
        }
        if !(-90.0..=90.0).contains(&self.latitude) || !self.longitude.is_finite() {
            return Err(format!(
                "latitude {} : de −90 à 90 degrés attendu, longitude finie",
                self.latitude
            ));
        }
        if !(0.0..=MAX_WARP).contains(&self.warp) {
            return Err(format!(
                "vitesse du temps {} : de 0 (pause) à {MAX_WARP} attendu",
                self.warp
            ));
        }
        Ok(sky)
    }
}

/// Heure du système : `time` au tick `tick`, puis `rate` secondes par tick.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpaceClock {
    /// Secondes depuis le départ du système.
    pub time: f64,
    /// Tick du jeu à cette heure.
    pub tick: f64,
    /// Secondes par tick.
    pub rate: f64,
}

impl SpaceClock {
    /// Heure au tick `tick`, qui peut tomber entre deux.
    #[must_use]
    pub fn at(&self, tick: f64) -> f64 {
        self.time + (tick - self.tick) * self.rate
    }
}

/// Vaisseau ou station. L'origine de l'entité est son nez, qui est aussi son amarre ; Y va vers
/// le nez, le vaisseau descend donc vers −Y.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Spaceship {
    /// Étages, moteurs, coque.
    pub plan: ShipPlan,
    /// Intérieur où l'on marche pendant le vol.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cabin: Option<Cabin>,
}

/// Intérieur d'un vaisseau : ce sont les pièces attachées qui ont un `Collider3d`. On y marche
/// comme au sol, quels que soient la vitesse et le cap.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cabin {
    /// Où l'on arrive en montant à bord, dans les axes du vaisseau (m, pieds).
    pub door: Vec3,
    /// Pesanteur à bord (m/s²).
    pub gravity: f32,
    /// `true` : la pesanteur est celle qu'on ressent vraiment (poussée, freinage) ; en chute
    /// libre, des semelles aimantées gardent au sol.
    pub felt: bool,
    /// `true` : un joueur connecté monte à bord, prend les commandes et descend d'une touche.
    /// `false` : seuls les scripts et le MCP en décident.
    pub open: bool,
}

impl Default for Cabin {
    fn default() -> Self {
        Self {
            door: Vec3::new(0.0, -4.5, 0.0),
            gravity: 9.81,
            felt: false,
            open: true,
        }
    }
}

/// Pesanteur (m/s²) que remplacent des semelles aimantées en chute libre.
pub const MAGNETIC_SOLES: f32 = 1.5;

/// État de vol d'un vaisseau, avancé à chaque tick par le serveur.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpaceFlight {
    /// Position, vitesse, carburant, température.
    pub state: ShipState,
    /// Commandes du pilote.
    pub controls: Controls,
    /// Ordinateur de bord.
    pub pilot: Pilot,
    /// Amarré à un autre vaisseau, qui le porte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub docked: Option<Docked>,
    /// Heure de cet état (s).
    pub time: f64,
    /// Baie où marchent ses passagers ([`crate::cabin`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bay: Option<u32>,
    /// Instruments au dernier tick.
    #[serde(skip)]
    pub reading: Reading,
}

/// Place d'un vaisseau amarré, dans les axes de celui qui le porte.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Docked {
    /// Vaisseau qui le porte.
    pub to: EntityId,
    /// Son centre de masse, depuis celui du porteur.
    pub offset: DVec3,
    /// Son orientation.
    pub turn: DQuat,
}

/// Pièce d'un vaisseau, attachée à lui par `Parent` : elle part avec son étage.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpacePart {
    /// Étage (0 = le premier largué).
    pub stage: usize,
    /// Flamme : visible quand le moteur de l'étage pousse.
    pub flame: bool,
}

/// Trajectoire envoyée aux clients : ils calculent la position exacte à chaque image.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpaceTrack {
    /// Astre de référence.
    pub body: String,
    /// Heure (s).
    pub time: f64,
    /// Centre de masse.
    pub motion: Motion,
    /// Orientation.
    pub attitude: DQuat,
    /// Rotation (rad/s, axes du vaisseau).
    pub spin: DVec3,
    /// Accélération des moteurs et de l'air (m/s², axes fixes).
    pub push: DVec3,
    /// Posé : il suit le sol.
    pub landed: bool,
    /// Distance du centre de masse au nez (m).
    pub nose: f64,
    /// Moteur, 0 à 1.
    pub throttle: f64,
    /// Étages largués.
    pub dropped: usize,
    /// Baie et pesanteur à bord (m/s²) ; absentes sans intérieur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cabin: Option<(u32, f32)>,
}

impl SpaceTrack {
    /// Mouvement et orientation à l'heure `time`.
    #[must_use]
    pub fn at(&self, sky: &Sky, time: f64) -> Option<(usize, Motion, DQuat)> {
        let index = sky.find(&self.body)?;
        let body = &sky.bodies()[index];
        let dt = time - self.time;
        if self.landed {
            let turn = DQuat::from_rotation_y(body.spin() * dt);
            let position = turn * self.motion.position;
            let motion = Motion {
                position,
                velocity: body.surface_velocity(position),
            };
            return Some((index, motion, turn * self.attitude));
        }
        let mut motion = propagate(body.mu(), self.motion, dt);
        motion.position += self.push * (0.5 * dt * dt);
        motion.velocity += self.push * dt;
        let attitude = (self.attitude * DQuat::from_scaled_axis(self.spin * dt)).normalize();
        Some((index, motion, attitude))
    }
}

/// Copie d'une pièce de l'intérieur, à l'endroit calme où marchent les passagers. Créée et tenue
/// à jour par le moteur, jamais enregistrée.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CabinSolid;

/// Enregistre les composants enregistrés dans les scènes.
///
/// # Errors
/// Nom déjà pris.
pub fn register_space_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    registry.register::<SpaceSystem>("SpaceSystem")?;
    registry.register::<SpaceClock>("SpaceClock")?;
    registry.register::<Spaceship>("Spaceship")?;
    registry.register::<SpaceFlight>("SpaceFlight")?;
    registry.register::<SpacePart>("SpacePart")?;
    registry.register::<SpaceTrack>("SpaceTrack")?;
    registry.register::<Helm>("Helm")?;
    registry.register::<HelmKeys>("HelmKeys")?;
    Ok(())
}

/// Composants envoyés aux clients.
pub const REPLICATED: [&str; 6] = [
    "SpaceSystem",
    "SpaceClock",
    "Spaceship",
    "SpacePart",
    "SpaceTrack",
    "Helm",
];
