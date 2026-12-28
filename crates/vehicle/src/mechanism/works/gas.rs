//! Bouffées de gaz dans l'échappement : une par combustion, dans l'ordre d'allumage.
//!
//! La place d'une bouffée est une fonction de l'angle du vilebrequin : à chaque tour, le moteur
//! pousse toujours le même volume dans le même tuyau. Rien n'est donc simulé ni retenu.

use std::f64::consts::PI;

use glam::Vec3;

use super::plan::{EnginePlan, VALVES};

/// Température des gaz au collecteur et à la sortie (°C), relevées sur la voiture de référence.
pub const HOT: f32 = 800.0;
/// Température à la sortie (°C).
pub const COOL: f32 = 200.0;
/// Bouffées montrées au plus.
const MOST: usize = 64;

/// Trajets des gaz.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Gas {
    /// De chaque cylindre au collecteur.
    pub ports: Vec<Vec<Vec3>>,
    /// Du collecteur de chaque rangée jusqu'à la sortie.
    pub mains: Vec<Vec<Vec3>>,
    /// Rangée de chaque cylindre.
    pub banks: Vec<usize>,
    /// Rayon de la ligne (m).
    pub pipe: f32,
    /// Mètres parcourus dans la ligne par radian de vilebrequin, à pleine charge.
    pub pace: f64,
}

/// Une bouffée.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Puff {
    /// Cylindre d'où elle vient.
    pub cylinder: usize,
    /// Centre.
    pub at: Vec3,
    /// Direction du tuyau.
    pub along: Vec3,
    /// Demi-longueur et rayon (m).
    pub half: f32,
    /// Rayon.
    pub radius: f32,
    /// Température (°C).
    pub heat: f32,
    /// Force : 1 à la sortie de la soupape, presque rien quand le silencieux a lissé le débit.
    pub strength: f32,
    /// Distance parcourue (m).
    pub travelled: f32,
}

fn length(path: &[Vec3]) -> f32 {
    path.windows(2).map(|p| p[0].distance(p[1])).sum()
}

/// Point et direction à `s` mètres du début de `path`.
fn point(path: &[Vec3], mut s: f32) -> Option<(Vec3, Vec3)> {
    for p in path.windows(2) {
        let step = p[0].distance(p[1]);
        if s <= step {
            return Some((
                p[0].lerp(p[1], s / step.max(1e-6)),
                (p[1] - p[0]) / step.max(1e-6),
            ));
        }
        s -= step;
    }
    None
}

impl Gas {
    /// Vitesse des gaz pour ce moteur : son volume, dilaté par la chaleur, dans son tuyau.
    pub(super) fn measure(&mut self, engine: Option<&EnginePlan>) {
        let Some(e) = engine else { return };
        let area = PI * f64::from(self.pipe).powi(2) * self.mains.len().max(1) as f64;
        // Gaz à 500 °C en moyenne : 2,6 fois le volume aspiré.
        self.pace = f64::from(e.displacement()) * 1e-3 / (4.0 * PI) * 2.6 / area.max(1e-6);
    }

    /// Longueur parcourue par les gaz du cylindre `i` (m).
    #[must_use]
    pub fn reach(&self, cylinder: usize) -> f32 {
        let bank = self.banks.get(cylinder).copied().unwrap_or(0);
        let main = self.mains.get(bank).or_else(|| self.mains.first());
        self.ports.get(cylinder).map_or(0.0, |p| length(p)) + main.map_or(0.0, |m| length(m))
    }

    /// Bouffées dans la ligne quand le vilebrequin a tourné de `crank` (rad). `load` : part de
    /// remplissage (0 à 1). `dead` : cylindres qui n'allument plus.
    #[must_use]
    pub fn puffs(
        &self,
        engine: &EnginePlan,
        crank: f64,
        load: f32,
        dead: &dyn Fn(usize) -> bool,
    ) -> Vec<Puff> {
        let mut out = Vec::new();
        let fill = 0.45 + 0.55 * load.clamp(0.0, 1.0);
        let pace = self.pace * f64::from(fill);
        if pace <= 0.0 {
            return out;
        }
        for (i, c) in engine.cylinders.iter().enumerate() {
            if dead(i) {
                continue;
            }
            let bank = self.banks.get(i).copied().unwrap_or(0);
            let (Some(port), Some(main)) = (
                self.ports.get(i),
                self.mains.get(bank).or_else(|| self.mains.first()),
            ) else {
                continue;
            };
            let (first, whole) = (length(port), self.reach(i));
            let open = f64::from(c.fire + VALVES[1].0).to_radians();
            let mut since = (crank - open).rem_euclid(4.0 * PI);
            while out.len() < MOST {
                let s = (since * pace) as f32;
                if s >= whole {
                    break;
                }
                let t = s / whole;
                let place = if s < first {
                    point(port, s)
                } else {
                    point(main, s - first)
                };
                if let Some((at, along)) = place {
                    // Elle s'étale en avançant : le débit devient continu.
                    let half = (0.05 + 0.11 * t) * fill.sqrt();
                    out.push(Puff {
                        cylinder: i,
                        at,
                        along,
                        half,
                        radius: if s < first {
                            self.pipe * 0.55
                        } else {
                            self.pipe * 0.8
                        },
                        heat: COOL + (HOT - COOL) * (-2.2 * t).exp() * (1.0 - 0.6 * t),
                        strength: (1.0 - t).powf(1.4) * (s / 0.03).min(1.0),
                        travelled: s,
                    });
                }
                since += 4.0 * PI;
            }
        }
        out
    }
}
