//! Ce qu'un feu ou un objet brûlant envoie autour de lui.

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_matter::flame_height;

use crate::solid::Exposure;

/// Flux dans les flammes (W/m²), température (K) et échange (W/(m².K)) de leurs gaz.
const INSIDE: f64 = 18_000.0;
const FLAME_GAS: (f64, f64) = (1100.0, 12.0);
/// Flux le plus fort reçu à côté d'une flamme (W/m²).
const MOST: f64 = 60_000.0;

/// Feu, ou objet assez chaud pour chauffer ses voisins.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Emitter {
    /// Objet.
    pub entity: Entity,
    /// Centre du foyer (monde).
    pub base: Vec3,
    /// Pointe des flammes ; égale à `base` sans flamme.
    pub tip: Vec3,
    /// Rayon du foyer (m).
    pub radius: f32,
    /// Puissance rayonnée (W).
    pub radiated: f64,
    /// Puissance emportée par l'air chaud (W).
    pub convected: f64,
    /// Flux au contact de la surface (W/m²).
    pub most: f64,
    /// `true` : il y a une flamme.
    pub flame: bool,
}

impl Emitter {
    /// Feu de `power` W sur un foyer de rayon `radius`, couché par le vent (m/s, X et Z).
    #[must_use]
    pub fn fire(
        entity: Entity,
        base: Vec3,
        radius: f32,
        power: f64,
        radiant: f64,
        wind: [f32; 2],
    ) -> Self {
        let length = flame_height(power, 2.0 * f64::from(radius)).max(0.05) as f32;
        Self {
            entity,
            base,
            tip: base + lean(power, radius, wind) * length,
            radius,
            radiated: power * radiant,
            convected: power * (1.0 - radiant),
            most: MOST,
            flame: true,
        }
    }

    /// Distance au-delà de laquelle il chauffe moins que `flux` W/m².
    #[must_use]
    pub fn reach(&self, flux: f64) -> f32 {
        let far = (self.radiated / (4.0 * std::f64::consts::PI * flux)).sqrt() as f32;
        let height = (self.tip - self.base).length();
        // La colonne d'air chaud monte plus haut que les flammes.
        far.max(if self.flame { 4.0 * height } else { 0.0 }) + self.radius + height
    }

    /// `true` si une face de l'objet en feu baigne dans ses propres flammes : au-dessus du foyer
    /// dans leur largeur, ou tournée vers le bas, là où elles s'étalent comme sous un plafond.
    #[must_use]
    pub fn licks(&self, point: Vec3, normal: Vec3) -> bool {
        let height = (self.tip - self.base).length();
        let up = point.y - self.base.y;
        let aside = (point.x - self.base.x).hypot(point.z - self.base.z);
        if normal.y < -0.5 {
            up.abs() < 0.1 && aside < self.radius + 0.7 * height
        } else {
            up > 0.0 && up < height && aside < self.radius + 0.05 + 0.1 * up
        }
    }

    /// Flux des flammes sur une face qu'elles lèchent.
    pub fn lick(out: &mut Exposure) {
        out.radiation += INSIDE;
        hotter(out, FLAME_GAS);
        out.pilot = true;
    }

    /// Ajoute ce que reçoit une face en `point`, tournée vers `normal`, dans de l'air à `air` K.
    pub fn heat(&self, point: Vec3, normal: Vec3, air: f64, seen: bool, out: &mut Exposure) {
        let axis = self.tip - self.base;
        let height = axis.length();
        let along = if height > 0.0 {
            ((point - self.base).dot(axis) / (height * height)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let closest = self.base + axis * along;
        let distance = (point - closest).length();
        if !seen {
            return;
        }
        if self.flame {
            let width = self.radius * (1.0 - 0.5 * along) + 0.05;
            if distance <= width {
                out.radiation = out.radiation.max(INSIDE);
                hotter(out, FLAME_GAS);
                out.pilot = true;
                return;
            }
            if distance <= height.max(0.1) + self.radius {
                out.pilot = true;
            }
            // Panache au-dessus de la flamme (Heskestad), air à 20 °C.
            let up = f64::from(point.y - self.base.y);
            let aside = ((point.x - self.tip.x).powi(2) + (point.z - self.tip.z).powi(2)).sqrt();
            if up > f64::from(height) && f64::from(aside) < f64::from(self.radius) + 0.15 * up {
                let rise = (25.0 * (self.convected / 1000.0).powf(2.0 / 3.0) * up.powf(-5.0 / 3.0))
                    .min(800.0);
                if rise > 5.0 {
                    hotter(out, (air + rise, 20.0));
                }
            }
        }
        let toward = ((self.base + self.tip) / 2.0 - point).normalize_or_zero();
        let facing = f64::from(normal.dot(toward).max(0.0));
        let r = f64::from(distance).max(0.02);
        let flux = (self.radiated / (4.0 * std::f64::consts::PI * r * r)).min(self.most);
        out.radiation += flux * facing;
    }
}

/// Garde le gaz qui chauffe le plus.
pub fn hotter(out: &mut Exposure, gas: (f64, f64)) {
    if out.gas.1 == 0.0 || gas.0 > out.gas.0 {
        out.gas = gas;
    }
}

/// Direction de la flamme : couchée par le vent (corrélation de l'AGA).
fn lean(power: f64, radius: f32, wind: [f32; 2]) -> Vec3 {
    let speed = f64::from(wind[0].hypot(wind[1]));
    if speed < 1e-3 {
        return Vec3::Y;
    }
    // Vitesse de l'air appelé par le feu : (g Q / (ρ cp T D))^(1/3).
    let width = (2.0 * f64::from(radius)).max(0.05);
    let pull = (9.81 * power / (1.2 * 1005.0 * 293.0 * width))
        .cbrt()
        .max(0.1);
    let ratio = speed / pull;
    let cosine = if ratio <= 1.0 {
        1.0
    } else {
        1.0 / ratio.sqrt()
    };
    let sine = (1.0 - cosine * cosine).sqrt();
    let side = Vec3::new(wind[0], 0.0, wind[1]) / speed as f32;
    Vec3::Y * cosine as f32 + side * sine as f32
}
