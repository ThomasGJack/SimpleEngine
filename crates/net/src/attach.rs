//! Objets attachés à un parent et objets trop loin pour les instantanés : mêmes règles
//! d'affichage pour le client PC et le navigateur.

use se_ecs::{LocalTransform, PARENT, SerializedComponents};

use crate::interpolation::{InterpolationBuffer, NetPose};

/// Durée du passage vers un nouveau placement local (ticks) : le serveur compare les
/// composants tous les 4 ticks, le mouvement d'une roue reste continu entre deux envois.
const FOLLOW_TICKS: f64 = 4.0;

/// Silence (ticks) des instantanés au-delà duquel la pose exacte prend le relais.
const FAR_SILENCE: f64 = 15.0;

/// Un instantané parti avant la pose peut arriver après elle, de peu (ticks).
const FAR_LATE: f64 = 4.0;

/// Entité attachée : passage progressif d'un placement local au suivant.
#[derive(Debug, Clone, Copy)]
pub struct Follow {
    from: LocalTransform,
    to: LocalTransform,
    since: f64,
    /// Dernière position affichée dans le monde : point de départ si l'entité est détachée.
    pub shown: Option<NetPose>,
}

impl Follow {
    /// Attachée en `local`, sans mouvement.
    #[must_use]
    pub fn new(local: LocalTransform, tick: f64) -> Self {
        Self {
            from: local,
            to: local,
            since: tick,
            shown: None,
        }
    }

    /// Placement reçu du serveur : le mouvement part de celui affiché au tick `tick`.
    pub fn aim(&mut self, local: LocalTransform, tick: f64) {
        if self.to != local {
            self.from = self.at(tick);
            self.to = local;
            self.since = tick;
        }
    }

    /// Placement local affiché au tick `tick`.
    #[must_use]
    pub fn at(&self, tick: f64) -> LocalTransform {
        let alpha = ((tick - self.since) / FOLLOW_TICKS).clamp(0.0, 1.0);
        self.from.lerp(&self.to, alpha as f32)
    }
}

/// Parent (identifiant réseau) et placement local reçus du serveur.
#[must_use]
pub fn parent_link(components: &SerializedComponents) -> Option<(u32, LocalTransform)> {
    let id = se_ecs::parent_id(components)?;
    let local = components.get(PARENT)?.get("local")?.clone();
    Some((u32::try_from(id).ok()?, serde_json::from_value(local).ok()?))
}

/// Trop loin pour les instantanés (objectif sur la carte), l'entité avance avec les poses
/// exactes de ses composants, reçues environ une fois par seconde. `since` : tick où cette pose
/// est arrivée ; `latest` : dernier tick reçu ; `shown` : tick affiché. `false` : trop tôt pour
/// savoir si les instantanés se sont tus, à redemander au prochain.
pub fn follow_far_pose(
    buffer: &mut InterpolationBuffer,
    pose: NetPose,
    since: f64,
    latest: f64,
    shown: Option<f64>,
) -> bool {
    let last = buffer.latest_tick();
    if last.is_some_and(|last| last > since + FAR_LATE) {
        return true;
    }
    if last.is_some_and(|last| latest - last <= FAR_SILENCE) {
        return false;
    }
    buffer.push_pose_after(latest, pose, None, shown);
    true
}
