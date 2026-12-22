//! Habitacle : où l'on s'assied, sous quelle hauteur de toit, où sont le volant et le plancher.
//!
//! Chaque sorte de véhicule a un habitacle qui se déduit de ses dimensions ; [`Cabin`] n'en
//! change que ce qui est écrit, pour coller à un modèle précis. Les mesures sont dans le repère
//! du véhicule, celui de son modèle : Y en haut, −Z devant.
//!
//! ```toml
//! [cabin]
//! roof = 0.92
//! wheel = [-0.4, 0.29, -0.335]
//! ```

use glam::Vec3;
use se_ecs::{HandWheel, SeatSpace, SeatStyle};
use serde::{Deserialize, Serialize};

use crate::components::{Vehicle, seat_offset};
use crate::error::VehicleError;
use crate::params::{VehicleKind, VehicleParams};
use crate::workshop::PartKind;

/// Réglages d'un habitacle : ce qui est absent se calcule.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cabin {
    /// Façon de tenir : `chair` (assis), `saddle` (à califourchon) ou `free` (l'animation du
    /// personnage reste seule).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<SeatStyle>,
    /// Dessus du coussin sous les hanches, une position par place, le conducteur d'abord.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cushions: Vec<[f32; 3]>,
    /// Hauteur du plancher, des repose-pieds ou des étriers (m).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub floor: Option<f32>,
    /// Hauteur du dessous du toit (m).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roof: Option<f32>,
    /// Inclinaison du dossier vers l'arrière (degrés).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recline: Option<f32>,
    /// Centre du volant ou du guidon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wheel: Option<[f32; 3]>,
    /// Rayon du volant, ou demi-largeur du guidon (m).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wheel_radius: Option<f32>,
    /// Inclinaison du volant (degrés) : 0 debout face au conducteur, 90 à plat.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wheel_tilt: Option<f32>,
    /// Perte de vitesse brutale (m/s) qui éjecte les occupants ; 0 : jamais.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eject_speed: Option<f32>,
}

impl Cabin {
    /// Vérifie les valeurs écrites.
    ///
    /// # Errors
    /// Valeur infinie ou hors limites : le message dit laquelle et ce qui est accepté.
    pub fn validate(&self) -> Result<(), VehicleError> {
        let check = |name: &str, value: Option<f32>, low: f32, high: f32| match value {
            Some(v) if !(low..=high).contains(&v) => Err(VehicleError::InvalidParam {
                name: format!("cabin.{name}"),
                value: v,
                expected: format!("entre {low} et {high}"),
            }),
            _ => Ok(()),
        };
        for at in self.cushions.iter().chain(&self.wheel) {
            for v in at {
                check("cushions / wheel", Some(*v), -200.0, 200.0)?;
            }
        }
        check("floor", self.floor, -200.0, 200.0)?;
        check("roof", self.roof, -200.0, 200.0)?;
        check("recline", self.recline, -60.0, 60.0)?;
        check("wheel_radius", self.wheel_radius, 0.02, 1.0)?;
        check("wheel_tilt", self.wheel_tilt, -20.0, 110.0)?;
        check("eject_speed", self.eject_speed, 0.0, 200.0)
    }

    /// `true` si rien n'est réglé.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Place d'un occupant dans le véhicule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeatPlace {
    /// Pieds du passager, dans le repère du véhicule : l'origine de sa place.
    pub offset: Vec3,
    /// La place, mesurée depuis `offset`.
    pub space: SeatSpace,
}

/// Mesures d'une place avant réglages, dans le repère du véhicule.
struct Layout {
    style: SeatStyle,
    cushion: Vec3,
    floor: f32,
    roof: Option<f32>,
    recline: f32,
    wheel: Option<HandWheel>,
    legroom: f32,
}

/// Seuil d'éjection quand rien n'est réglé (m/s perdus d'un coup).
fn default_eject(params: &VehicleParams) -> f32 {
    match params.kind() {
        VehicleKind::Car => 13.0,
        VehicleKind::Moto | VehicleKind::Horse => 5.0,
        VehicleKind::Boat => 11.0,
        // Cabines fermées, harnais.
        _ => 0.0,
    }
}

fn wheel(center: Vec3, radius: f32, tilt: f32) -> Option<HandWheel> {
    Some(HandWheel {
        center,
        radius,
        tilt: tilt.to_radians(),
    })
}

/// Habitacle d'une voiture : `low` est la hauteur du sol, `height` celle du toit au-dessus.
fn car(feet: Vec3, low: f32, height: f32, row: usize) -> Layout {
    // Plus la voiture est basse, plus on est assis près du plancher.
    let seat = (height - 0.97).clamp(0.26, 0.48);
    // À l'arrière, le toit descend déjà : on s'y tient plus droit et plus en avant.
    let back = row > 0;
    let cushion = Vec3::new(feet.x, low + seat, feet.z + if back { 0.0 } else { 0.17 });
    Layout {
        style: SeatStyle::Chair,
        cushion,
        floor: low + seat - 0.23,
        roof: Some(low + height - if back { 0.16 } else { 0.05 }),
        recline: if back { 10f32 } else { 20.0 }.to_radians(),
        wheel: wheel(
            Vec3::new(feet.x, low + height * 0.54, cushion.z - 0.45),
            0.175,
            21.0,
        ),
        legroom: if row == 0 { 1.0 } else { 0.68 },
    }
}

/// Cabine haute d'un camion : assis droit, volant presque à plat.
fn truck(feet: Vec3, height: f32, low: f32) -> Layout {
    let cushion = feet + Vec3::new(0.0, 0.48, 0.17);
    Layout {
        style: SeatStyle::Chair,
        cushion,
        floor: feet.y,
        roof: Some(low + height * 0.86 - 0.08),
        recline: 8f32.to_radians(),
        wheel: wheel(cushion + Vec3::new(0.0, 0.32, -0.5), 0.22, 50.0),
        legroom: 0.95,
    }
}

fn free(feet: Vec3) -> Layout {
    Layout {
        style: SeatStyle::Free,
        cushion: feet + Vec3::Y * 0.45,
        floor: feet.y,
        roof: None,
        recline: 0.0,
        wheel: None,
        legroom: 1.0,
    }
}

fn layout(params: &VehicleParams, seat: usize, feet: Vec3) -> Layout {
    let row = seat / 2;
    match params {
        VehicleParams::Car(p) => car(feet, -p.ride_height, 1.5, row),
        VehicleParams::RealCar(p) if p.is_truck() => truck(feet, p.height, -p.ride_height),
        VehicleParams::RealCar(p) => car(feet, -p.ride_height, p.height, row),
        VehicleParams::Moto(p) => Layout {
            style: SeatStyle::Saddle,
            cushion: Vec3::new(0.0, 0.41, 0.2 + seat as f32 * 0.38),
            floor: 0.32 - p.ride_height,
            roof: None,
            recline: -0.3,
            wheel: wheel(Vec3::new(0.0, 0.55, -0.42), 0.34, 90.0),
            legroom: 1.0,
        },
        VehicleParams::Horse(p) => Layout {
            style: SeatStyle::Saddle,
            cushion: Vec3::new(0.0, p.saddle_height + 0.2, 0.05 + seat as f32 * 0.45),
            floor: p.saddle_height - 0.58,
            roof: None,
            recline: 0.0,
            // Les rênes, devant le pommeau.
            wheel: wheel(Vec3::new(0.0, p.saddle_height + 0.48, -0.35), 0.1, 90.0),
            legroom: 1.0,
        },
        VehicleParams::Plane(_) => {
            let cushion = Vec3::new(0.0, -0.1, feet.z + 0.17);
            Layout {
                style: SeatStyle::Chair,
                cushion,
                floor: -0.42,
                roof: Some(0.8),
                recline: 14f32.to_radians(),
                wheel: wheel(cushion + Vec3::new(0.0, 0.3, -0.42), 0.13, 20.0),
                legroom: 0.95,
            }
        }
        VehicleParams::Boat(_) => free(feet),
        VehicleParams::Built(b) => built(b, seat, feet),
    }
}

/// Place d'un véhicule de l'atelier, d'après ses pièces.
fn built(b: &crate::Built, seat: usize, feet: Vec3) -> Layout {
    let Some(part) = b.seat_parts().get(seat).copied() else {
        return if b.family == VehicleKind::Car {
            let (low, high) = b.body_height();
            car(feet, low - 0.25, high - low + 0.25, seat / 2)
        } else {
            free(feet)
        };
    };
    let (at, size) = (part.at, part.size);
    if b.family == VehicleKind::Moto {
        // Selle et guidon dessinés par l'atelier (`shape_land::saddle`).
        let powered = b.design.parts.iter().any(|p| p.kind == PartKind::Tank);
        let (reach, half) = if powered { (-0.5, 0.36) } else { (-0.52, 0.28) };
        let front = b.seat_parts().first().map_or(at, |p| p.at);
        let back = if powered { 0.12 } else { 0.05 };
        let cushion = at + Vec3::new(0.0, -size.y * 0.4 + 0.01, back);
        return Layout {
            style: SeatStyle::Saddle,
            cushion,
            floor: cushion.y - 0.6,
            roof: None,
            recline: if powered { -0.3 } else { -0.45 },
            wheel: wheel(front + Vec3::new(0.0, -size.y * 0.16, reach), half, 90.0),
            legroom: 1.0,
        };
    }
    // Siège à dossier : l'assise est au tiers de la pièce.
    let cushion = at + Vec3::new(0.0, -size.y * 0.2, size.z * 0.15);
    // Caisse fermée au-dessus de la place.
    let roof = b
        .design
        .parts
        .iter()
        .filter(|p| p.kind == PartKind::Body)
        .filter_map(|p| {
            let (c, h) = (Vec3::from_array(p.position), Vec3::from_array(p.size) * 0.5);
            let over = (c.z - at.z).abs() <= h.z && (c.x - at.x).abs() <= h.x;
            (over && c.y + h.y > cushion.y + 0.6).then_some(c.y + h.y - 0.05)
        })
        .reduce(f32::max);
    let steered = matches!(
        b.family,
        VehicleKind::Car | VehicleKind::Boat | VehicleKind::Plane
    );
    Layout {
        style: SeatStyle::Chair,
        cushion,
        floor: cushion.y - 0.36,
        roof,
        recline: 10f32.to_radians(),
        wheel: if steered {
            wheel(cushion + Vec3::new(0.0, 0.32, -0.52), 0.18, 30.0)
        } else {
            None
        },
        legroom: 0.95,
    }
}

impl Vehicle {
    /// Place `seat` : pieds, coussin, toit, plancher et volant, réglages compris.
    #[must_use]
    pub fn seat_place(&self, seat: usize) -> SeatPlace {
        let mut offset = seat_offset(&self.params, seat);
        let mut l = layout(&self.params, seat, offset);
        let set = &self.cabin;
        if let Some(at) = set.cushions.get(seat) {
            let at = Vec3::from_array(*at);
            // Les pieds et le volant suivent le siège.
            let shift = at - l.cushion;
            offset += Vec3::new(shift.x, 0.0, shift.z);
            if let Some(w) = &mut l.wheel {
                w.center += shift;
            }
            l.cushion = at;
        }
        l.style = set.style.unwrap_or(l.style);
        l.floor = set.floor.unwrap_or(l.floor);
        l.roof = set.roof.or(l.roof);
        l.recline = set.recline.map_or(l.recline, f32::to_radians);
        if set.wheel.is_some() || set.wheel_radius.is_some() || set.wheel_tilt.is_some() {
            let mut w = l.wheel.unwrap_or(HandWheel {
                center: l.cushion + Vec3::new(0.0, 0.32, -0.55),
                radius: 0.18,
                tilt: 0.4,
            });
            w.center = set.wheel.map_or(w.center, Vec3::from_array);
            w.radius = set.wheel_radius.unwrap_or(w.radius);
            w.tilt = set.wheel_tilt.map_or(w.tilt, f32::to_radians);
            l.wheel = Some(w);
        }
        if let Some(style) = set.style
            && style != SeatStyle::Free
            && self.params.kind() == VehicleKind::Boat
        {
            offset.y = l.floor;
        }
        // Seul le conducteur tient le volant ; à deux sur une moto, on se tient à la selle.
        let wheel = l.wheel.filter(|_| seat == 0).map(|w| HandWheel {
            center: w.center - offset,
            ..w
        });
        let width = self.params.width();
        let side = if l.style == SeatStyle::Saddle || seat.is_multiple_of(2) {
            -1.0
        } else {
            1.0
        };
        let ground = -self.params.standing_height();
        let out = match l.style {
            SeatStyle::Saddle => 0.45f32.max(width * 0.5 + 0.12).min(0.75),
            _ => (width * 0.5 + 0.28).min(l.cushion.x.abs() + 1.2),
        };
        let door = Vec3::new(side * out, ground, l.cushion.z - 0.12);
        SeatPlace {
            offset,
            space: SeatSpace {
                style: l.style,
                cushion: l.cushion - offset,
                recline: l.recline,
                floor: l.floor - offset.y,
                legroom: l.legroom,
                roof: l.roof.map(|r| r - offset.y),
                wheel,
                door: door - offset,
            },
        }
    }

    /// Perte de vitesse brutale (m/s) qui éjecte les occupants ; `None` : jamais.
    #[must_use]
    pub fn eject_speed(&self) -> Option<f32> {
        let speed = self
            .cabin
            .eject_speed
            .unwrap_or_else(|| default_eject(&self.params));
        (speed > 0.0).then_some(speed)
    }
}
