//! Instruments de bord d'un aéronef (phase 169) : mêmes valeurs à l'écran, dans les scripts
//! (`vehicle.instruments`) et par le MCP (`vehicle_status`).

use bevy_ecs::entity::Entity;
use bevy_ecs::query::Without;
use bevy_ecs::world::World;
use glam::Vec3;
use se_ecs::{EntityId, LabelAnchor, UiLabel};
use se_net::{Bot, Player};
use serde::Serialize;

use crate::components::{Seats, Vehicle, VehicleAi, VehicleControls};
use crate::flight::Air;
use crate::ground::Ground;
use crate::machine::{Built, Core, Element};
use crate::params::VehicleParams;
use crate::state::{FLAG_ENGINE_OFF, FLAG_GROUNDED, FLAG_STALL, VehicleState};

/// Marge de vitesse au-dessus du décrochage sous laquelle l'alarme sonne, comme sur un avion
/// léger.
const STALL_MARGIN: f32 = 1.07;
/// Givre à partir duquel l'alerte s'allume.
const ICE_ALERT: f32 = 0.1;

/// Ce que montrent les instruments, en unités de pilote.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Instruments {
    /// Vitesse par rapport à l'air (km/h) : c'est elle qui porte les ailes.
    pub airspeed_kmh: f32,
    /// Vitesse au sol (km/h).
    pub ground_speed_kmh: f32,
    /// Altitude (m).
    pub altitude_m: f32,
    /// Hauteur au-dessus du sol ou de l'eau (m).
    pub height_m: f32,
    /// Vitesse verticale (m/s).
    pub climb_ms: f32,
    /// Cap (degrés), 0 vers −Z, 90 vers +X.
    pub heading_deg: f32,
    /// Assiette (degrés), positive nez en haut.
    pub pitch_deg: f32,
    /// Inclinaison (degrés), positive à droite.
    pub bank_deg: f32,
    /// Manette des gaz ou collectif (%).
    pub throttle_percent: f32,
    /// Moteur en marche ; `None` sans moteur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine_on: Option<bool>,
    /// Régime du rotor (%).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotor_percent: Option<f32>,
    /// Volets sortis (%).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flaps_percent: Option<f32>,
    /// Train sorti (%), s'il rentre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gear_percent: Option<f32>,
    /// Parachute ouvert (%).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canopy_percent: Option<f32>,
    /// Vitesse de décrochage dans cette configuration et à cette altitude, volets et givre compris (km/h).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stall_kmh: Option<f32>,
    /// Givre (%).
    pub ice_percent: f32,
    /// Carburant ou batterie qui reste (%).
    pub energy_percent: f32,
    /// Alertes, la plus grave d'abord.
    pub alerts: Vec<&'static str>,
}

impl Instruments {
    /// Lecture pour un véhicule qui vole ; `None` pour les autres.
    #[must_use]
    pub fn read(built: &Built, state: &VehicleState, ground: &dyn Ground) -> Option<Self> {
        let Core::Machine(m) = &built.core else {
            return None;
        };
        if !built.flies() {
            return None;
        }
        let p = state.position;
        let flight = &state.machine.flight;
        let grounded = state.flags & FLAG_GROUNDED != 0;
        let has = |f: &dyn Fn(&Element) -> bool| m.elements.iter().any(|(_, _, e)| f(e));
        let floor = ground
            .height_from(p.x, p.z, p.y)
            .max(ground.water_level(p.x, p.z).unwrap_or(f32::MIN));
        let height = (p.y - floor - built.rest()).max(0.0);
        let airspeed = (state.velocity - ground.wind(p)).length();
        let engine = has(&|e| {
            matches!(e, Element::Propeller(_) | Element::Thruster(_))
                || matches!(e, Element::Rotor(r) if r.power > 0.0)
        });
        let engine_on = state.flags & FLAG_ENGINE_OFF == 0 && state.machine.used < 1.0;
        // Dans l'air mince, il faut aller plus vite pour la même portance.
        let thin = Air::standard(p.y).density_ratio().max(0.05).sqrt();
        let stall = m
            .stall_speed_with(flight.flaps, flight.ice)
            .map(|v| v / thin);
        let retracts = has(&|e| matches!(e, Element::Wheel(w) if w.retracts));
        // En virage, la portance porte aussi la force centrifuge.
        let turning = state.roll.cos().abs().max(0.25).sqrt();
        let near_stall = !grounded && stall.is_some_and(|v| airspeed * turning < STALL_MARGIN * v);

        let mut alerts = Vec::new();
        if state.flags & FLAG_STALL != 0 {
            alerts.push("DÉCROCHAGE");
        } else if near_stall {
            alerts.push("VITESSE FAIBLE");
        }
        if engine && !engine_on {
            alerts.push("MOTEUR COUPÉ");
        }
        if retracts && !grounded && height < 60.0 && state.velocity.y < -0.5 && flight.gear < 0.9 {
            alerts.push("TRAIN RENTRÉ");
        }
        if flight.ice > ICE_ALERT {
            alerts.push("GIVRE");
        }
        let percent = |v: f32| v * 100.0;
        Some(Self {
            airspeed_kmh: airspeed * 3.6,
            ground_speed_kmh: state.ground_speed() * 3.6,
            altitude_m: p.y,
            height_m: height,
            climb_ms: state.velocity.y,
            heading_deg: (-state.yaw.to_degrees()).rem_euclid(360.0),
            pitch_deg: state.pitch.to_degrees(),
            bank_deg: -state.roll.to_degrees(),
            throttle_percent: percent(state.throttle),
            engine_on: engine.then_some(engine_on),
            rotor_percent: has(&|e| matches!(e, Element::Rotor(r) if r.spin != 0.0))
                .then(|| percent(flight.rotor)),
            flaps_percent: m
                .lifting()
                .any(|w| w.lift_max(1.0) > w.lift_max(0.0))
                .then(|| percent(flight.flaps)),
            gear_percent: retracts.then(|| percent(flight.gear)),
            canopy_percent: has(&|e| matches!(e, Element::Canopy(_)))
                .then(|| percent(flight.canopy)),
            stall_kmh: stall.map(|v| v * 3.6),
            ice_percent: percent(flight.ice),
            energy_percent: percent((1.0 - state.machine.used).clamp(0.0, 1.0)),
            alerts,
        })
    }

    /// Texte du tableau de bord, une valeur par ligne.
    #[must_use]
    pub fn text(&self) -> String {
        let mut lines = vec![
            format!("Vitesse {:.0} km/h", self.airspeed_kmh),
            format!(
                "Altitude {:.0} m, sol à {:.0} m",
                self.altitude_m, self.height_m
            ),
            // « -0.0 » clignoterait à l'arrêt.
            format!(
                "Montée {:+.1} m/s",
                (self.climb_ms * 10.0).round() / 10.0 + 0.0
            ),
            format!("Cap {:03.0}°", self.heading_deg.round() % 360.0),
        ];
        if self.engine_on.is_some() {
            lines.push(format!("Gaz {:.0} %", self.throttle_percent));
        }
        for (name, value) in [
            ("Rotor", self.rotor_percent),
            ("Volets", self.flaps_percent),
            ("Parachute", self.canopy_percent),
        ] {
            if let Some(v) = value {
                lines.push(format!("{name} {v:.0} %"));
            }
        }
        if let Some(gear) = self.gear_percent {
            lines.push(
                match gear {
                    g if g > 99.0 => "Train sorti",
                    g if g < 1.0 => "Train rentré",
                    _ => "Train en mouvement",
                }
                .to_owned(),
            );
        }
        lines.join("\n")
    }

    /// Tableau de bord à l'écran : valeurs, horizon artificiel et alertes.
    #[must_use]
    pub fn labels(&self) -> Vec<UiLabel> {
        const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 0.95];
        const HORIZON: [f32; 4] = [1.0, 0.78, 0.2, 1.0];
        const RED: [f32; 4] = [1.0, 0.35, 0.3, 1.0];
        let label =
            |text: String, role: &str, position: [f32; 2], size: f32, color: [f32; 4]| UiLabel {
                position,
                size,
                color,
                role: role.to_owned(),
                ..UiLabel::new(text)
            };
        let mut out = vec![label(
            self.text(),
            "instruments",
            [24.0, 440.0],
            20.0,
            WHITE,
        )];
        // La maquette reste fixe au centre, la ligne d'horizon s'incline et monte ou descend.
        let mark = |x: f32, y: f32, text: &str, color| UiLabel {
            anchor: LabelAnchor::Center,
            background: false,
            ..label(text.to_owned(), "horizon", [x, y], 16.0, color)
        };
        // Penché à droite, le pilote voit l'horizon tourner à gauche.
        let (sin, cos) = (-self.bank_deg.to_radians()).sin_cos();
        let up = (self.pitch_deg * 4.0).clamp(-140.0, 140.0);
        for i in -6i8..=6 {
            let along = f32::from(i) * 16.0;
            let at = Vec3::new(along * cos - up * sin, along * sin + up * cos, 0.0);
            out.push(mark(at.x.round(), at.y.round(), "•", HORIZON));
        }
        for (x, text) in [(-40.0, "—"), (0.0, "•"), (40.0, "—")] {
            out.push(mark(x, 0.0, text, WHITE));
        }
        if !self.alerts.is_empty() {
            out.push(UiLabel {
                anchor: LabelAnchor::Center,
                ..label(self.alerts.join("  "), "alerte", [0.0, -220.0], 28.0, RED)
            });
        }
        out
    }
}

/// Instruments de l'aéronef piloté sur cette machine : au clavier, par un script ou par le MCP.
/// Vide sans aéronef piloté, ou si son plan coupe l'affichage (`instruments: false`).
#[must_use]
pub fn local_labels(world: &mut World) -> Vec<UiLabel> {
    let mut query = world.query_filtered::<(
        Entity,
        &EntityId,
        &Vehicle,
        &VehicleState,
        Option<&Seats>,
        Option<&VehicleControls>,
    ), Without<VehicleAi>>();
    let mut players =
        world.query_filtered::<&EntityId, (bevy_ecs::query::With<Player>, Without<Bot>)>();
    let world = &*world;
    let piloted = query
        .iter(world)
        .filter(|(_, _, v, ..)| {
            v.params
                .built()
                .is_some_and(|b| b.flies() && b.design.instruments)
        })
        .filter_map(|(entity, id, vehicle, state, seats, controls)| {
            let driver = seats.and_then(Seats::driver);
            let by_player = driver.is_some_and(|d| players.iter(world).any(|p| *p == d));
            (by_player || controls.is_some()).then_some((!by_player, *id, entity, vehicle, state))
        })
        .min_by_key(|(other, id, ..)| (*other, *id));
    let Some((_, _, entity, vehicle, state)) = piloted else {
        return Vec::new();
    };
    labels_of(
        &vehicle.params,
        state,
        &crate::WorldGround::new(world, Some(entity)),
    )
}

/// Instruments à l'écran d'un véhicule précis : celui que le client conduit en ligne.
#[must_use]
pub fn labels_of(
    params: &VehicleParams,
    state: &VehicleState,
    ground: &dyn Ground,
) -> Vec<UiLabel> {
    params
        .built()
        .filter(|b| b.design.instruments)
        .and_then(|b| Instruments::read(b, state, ground))
        .map(|i| i.labels())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ground::SimpleGround;
    use crate::workshop::example;

    fn read(name: &str, change: impl Fn(&mut VehicleState)) -> Instruments {
        let built = std::sync::Arc::new(example(name).unwrap().assemble().unwrap());
        let params = VehicleParams::Built(built.clone());
        let ground = SimpleGround::flat();
        let mut s = crate::initial_state(&params, &ground, glam::Vec2::ZERO, Some(300.0), 0.0);
        change(&mut s);
        Instruments::read(&built, &s, &ground).unwrap()
    }

    #[test]
    fn the_panel_shows_what_the_aircraft_has() {
        let plane = read("avion-de-ligne", |_| {});
        assert!((plane.altitude_m - 300.0).abs() < 1.0);
        assert!(plane.alerts.is_empty(), "{:?}", plane.alerts);
        assert!(plane.gear_percent.is_some() && plane.flaps_percent.is_some());
        assert!(plane.airspeed_kmh > plane.stall_kmh.unwrap());
        let glider = read("planeur", |_| {});
        assert!(glider.engine_on.is_none());
        let helicopter = read("helicoptere", |_| {});
        assert!(helicopter.rotor_percent.is_some() && helicopter.stall_kmh.is_none());
        let car = example("berline").unwrap().assemble().unwrap();
        assert!(Instruments::read(&car, &VehicleState::default(), &SimpleGround::flat()).is_none());
    }

    #[test]
    fn alarms_ring_before_the_stall() {
        let slow = |s: &mut VehicleState| {
            s.velocity *= 0.68;
            s.flags |= FLAG_ENGINE_OFF;
            s.machine.flight.ice = 0.5;
        };
        let i = read("avion", slow);
        assert_eq!(i.alerts, ["VITESSE FAIBLE", "MOTEUR COUPÉ", "GIVRE"]);
        let stalled = read("avion", |s| s.flags |= FLAG_STALL);
        assert_eq!(stalled.alerts, ["DÉCROCHAGE"]);
    }

    #[test]
    fn the_horizon_leans_the_other_way() {
        // Roulis négatif : penché à droite. L'horizon descend alors à gauche… et monte à droite.
        let i = read("avion", |s| s.roll = -0.5);
        assert!(i.bank_deg > 0.0);
        let line: Vec<_> = i
            .labels()
            .into_iter()
            .filter(|l| l.role == "horizon" && l.color[2] < 0.5)
            .collect();
        assert!(line[12].position[1] < line[0].position[1]);
    }
}
