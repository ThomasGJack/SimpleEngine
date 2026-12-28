//! Un choc rejoué à l'écran d'après la boîte noire : la tôle s'enfonce au rythme mesuré, une
//! centaine de millisecondes, et le nez reste contre l'obstacle. Au ralenti, tout ralentit
//! avec le jeu. Chaque joueur le calcule seul, d'après les mêmes nombres.

use se_ecs::entity::Entity;
use se_ecs::prelude::Resource;
use se_vehicle::damage::Dent;
use se_vehicle::{BlackBox, Shock};

/// Voiture que ce joueur conduit en ligne : montrée en avance sur les autres, de `ahead`
/// secondes, par la prédiction.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub(crate) struct OwnCar {
    pub(crate) entity: Entity,
    pub(crate) ahead: f64,
}

/// Pas de l'enfoncement montré (m) : la tôle n'est recalculée que s'il change.
const GRAIN: f32 = 0.02;
/// Une pièce ne pend, une vitre n'éclate qu'à cette part de l'écrasement.
const BREAKS: f64 = 0.35;

/// Où en est le dernier choc d'une voiture.
#[derive(Debug, Clone, Copy)]
pub(super) struct Replay<'a> {
    shock: &'a Shock,
    /// Secondes depuis le contact.
    after: f64,
}

impl<'a> Replay<'a> {
    /// Choc en cours à l'heure `instant` (s), le pas du jeu étant `dt`. `None` : tout est posé.
    pub(super) fn of(known: Option<&'a BlackBox>, instant: f64, dt: f32) -> Option<Self> {
        let shock = known?.shocks.last()?;
        let after = shock.since(instant, dt);
        // Une heure très en avance vient d'une autre partie (scène rechargée) : rien à rejouer.
        (after > -1.0 && after < shock.length() && !shock.crush_cm.is_empty())
            .then_some(Self { shock, after })
    }

    /// Les pièces touchées n'ont pas encore cédé.
    pub(super) fn holds(&self) -> bool {
        self.after < BREAKS * f64::from(self.shock.stop_ms) / 1000.0
    }

    /// Remet les enfoncements à ce qu'ils sont à cet instant du choc.
    pub(super) fn rewind(&self, dents: &mut Vec<Dent>) {
        let push = self.shock.push;
        let Some(place) = dents.iter().rposition(|d| d.push.dot(push) > 0.9) else {
            return;
        };
        let dent = &mut dents[place];
        let own = dent.depth.min(self.shock.depth_cm[1] / 100.0);
        let share = self.shock.crush_at(self.after) * 100.0 / self.shock.depth_cm[1].max(0.1);
        let now = dent.depth - own + own * share;
        dent.depth = (now / GRAIN).round() * GRAIN;
        if dent.depth <= 0.0 {
            dents.remove(place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn the_sheet_follows_the_shock_then_rests() {
        let shock = Shock {
            tick: 10.4,
            fixed: true,
            push: Vec3::Z,
            speed_kmh: 50.0,
            stop_ms: 70.0,
            depth_cm: [58.0, 39.0],
            crush_cm: (0..=64)
                .map(|i| 58.0 * (i as f32 / 35.0).min(1.0))
                .collect(),
            ..Shock::default()
        };
        let known = BlackBox {
            shocks: vec![shock],
        };
        let dent = Dent {
            at: Vec3::new(0.0, 0.3, -2.2),
            push: Vec3::Z,
            depth: 0.39,
            width: 0.8,
            height: 0.5,
        };
        let depth = |ms: f64| {
            let mut dents = vec![dent];
            let instant = 10.4 * 0.05 + ms / 1000.0;
            let replay = Replay::of(Some(&known), instant, 0.05);
            if let Some(r) = replay {
                r.rewind(&mut dents);
            }
            dents.first().map_or(0.0, |d| d.depth)
        };
        assert_eq!(depth(-40.0), 0.0);
        assert!((depth(35.0) - 0.29).abs() < 0.02, "{}", depth(35.0));
        assert!((depth(70.0) - 0.58).abs() < 0.02, "{}", depth(70.0));
        assert!((depth(126.0) - 0.39).abs() < 0.03, "{}", depth(126.0));
        assert_eq!(depth(500.0), 0.39);
        // Une partie rechargée ne rejoue pas un vieux choc.
        assert_eq!(depth(-5000.0), 0.39);
    }
}
