//! Un système d'astres : chacun suit son orbite, tous attirent les vaisseaux.

use std::f64::consts::TAU;

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::kepler::{G, Motion, Orbit};

/// Astre : étoile, planète, lune ou petite planète de jeu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    /// Nom, unique dans le système.
    pub name: String,
    /// Rayon (m).
    pub radius: f64,
    /// Pesanteur à la surface (m/s²).
    pub gravity: f64,
    /// Durée d'un tour sur lui-même (s, vers l'est) ; 0 = ne tourne pas.
    #[serde(default)]
    pub day: f64,
    /// Air, s'il y en a.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub air: Option<Air>,
    /// Modèle affiché, un globe de 1 m de diamètre. Par défaut `@planete_bleue` si l'astre a
    /// de l'air, `@planete_grise` sinon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Astre autour duquel il tourne ; absent pour le centre du système.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub around: Option<String>,
    /// Orbite autour de `around`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orbit: Option<Orbit>,
}

/// Atmosphère : sa densité décroît d'un facteur 2,718 tous les `scale` mètres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Air {
    /// Densité au sol (kg/m³).
    pub density: f64,
    /// Hauteur d'échelle (m).
    pub scale: f64,
    /// Au-dessus (m), plus d'air du tout.
    pub top: f64,
}

impl Default for Air {
    fn default() -> Self {
        Self {
            density: 1.225,
            scale: 8_500.0,
            top: 140_000.0,
        }
    }
}

impl Air {
    /// Densité (kg/m³) à `altitude` mètres.
    #[must_use]
    pub fn density_at(&self, altitude: f64) -> f64 {
        if altitude >= self.top {
            0.0
        } else {
            self.density * (-altitude.max(0.0) / self.scale).exp()
        }
    }
}

impl Body {
    /// `µ = g R²` (m³/s²), qui règle toutes les orbites autour de cet astre.
    #[must_use]
    pub fn mu(&self) -> f64 {
        self.gravity * self.radius * self.radius
    }

    /// Masse (kg).
    #[must_use]
    pub fn mass(&self) -> f64 {
        self.mu() / G
    }

    /// Vitesse de rotation (rad/s).
    #[must_use]
    pub fn spin(&self) -> f64 {
        if self.day == 0.0 { 0.0 } else { TAU / self.day }
    }

    /// Vitesse (m/s) du sol et de l'air entraînés par la rotation, en `position`.
    #[must_use]
    pub fn surface_velocity(&self, position: DVec3) -> DVec3 {
        (DVec3::Y * self.spin()).cross(position)
    }
}

/// Astres d'un système, le centre en premier, chaque astre après celui qu'il suit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sky {
    bodies: Vec<Body>,
    parents: Vec<Option<usize>>,
    /// Rayon où l'astre l'emporte sur celui qu'il suit (m).
    reach: Vec<f64>,
}

/// Astres au plus dans un système.
pub const MAX_BODIES: usize = 64;

impl Sky {
    /// Range et vérifie les astres.
    ///
    /// # Errors
    /// Nom en double ou inconnu, valeur impossible, astres qui tournent l'un autour de l'autre.
    pub fn new(bodies: Vec<Body>) -> Result<Self, String> {
        if bodies.len() > MAX_BODIES {
            return Err(format!("{} astres : au plus {MAX_BODIES}", bodies.len()));
        }
        let names = |list: &[Body]| {
            let names: Vec<&str> = list.iter().map(|b| b.name.as_str()).collect();
            names.join(", ")
        };
        for (i, b) in bodies.iter().enumerate() {
            let name = &b.name;
            if name.is_empty() || bodies[..i].iter().any(|o| o.name == *name) {
                return Err(format!(
                    "astre « {name} » : il faut un nom, différent des autres"
                ));
            }
            if !(b.radius.is_finite() && b.radius > 0.0 && b.gravity.is_finite() && b.gravity > 0.0)
                || !b.day.is_finite()
            {
                return Err(format!(
                    "astre « {name} » : radius = {} m, gravity = {} m/s², day = {} s (attendu : rayon et gravité > 0)",
                    b.radius, b.gravity, b.day
                ));
            }
            if b.around.is_some() != b.orbit.is_some() {
                return Err(format!(
                    "astre « {name} » : « around » et « orbit » vont ensemble"
                ));
            }
            if let Some(orbit) = &b.orbit {
                orbit
                    .validate()
                    .map_err(|e| format!("astre « {name} » : {e}"))?;
            }
        }
        let centers = bodies.iter().filter(|b| b.around.is_none()).count();
        if !bodies.is_empty() && centers != 1 {
            return Err(format!(
                "{centers} astres sans « around » : il en faut un seul, le centre (astres : {})",
                names(&bodies)
            ));
        }
        let mut waiting = bodies;
        let mut sky = Self::default();
        while !waiting.is_empty() {
            let ready = waiting.iter().position(|b| {
                (b.around.as_ref()).is_none_or(|p| sky.bodies.iter().any(|o| o.name == *p))
            });
            let Some(next) = ready else {
                return Err(format!(
                    "« around » inconnu ou en boucle pour : {} ; astres rangés : {}",
                    names(&waiting),
                    names(&sky.bodies)
                ));
            };
            let body = waiting.remove(next);
            let parent = body.around.as_deref().and_then(|p| sky.find(p));
            sky.reach.push(match (parent, &body.orbit) {
                // Laplace : r = a (m / M)^(2/5).
                (Some(p), Some(orbit)) => {
                    orbit.semi_major_axis.abs() * (body.mu() / sky.bodies[p].mu()).powf(0.4)
                }
                _ => f64::INFINITY,
            });
            sky.parents.push(parent);
            sky.bodies.push(body);
        }
        Ok(sky)
    }

    /// Astres, dans l'ordre des indices.
    #[must_use]
    pub fn bodies(&self) -> &[Body] {
        &self.bodies
    }

    /// Indice de l'astre `name`.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<usize> {
        self.bodies.iter().position(|b| b.name == name)
    }

    /// Astre que suit `body`.
    #[must_use]
    pub fn parent(&self, body: usize) -> Option<usize> {
        self.parents.get(body).copied().flatten()
    }

    /// Distance (m) sous laquelle `body` attire plus que ce qui l'entoure.
    #[must_use]
    pub fn reach(&self, body: usize) -> f64 {
        self.reach.get(body).copied().unwrap_or(0.0)
    }

    /// Mouvement de `body` autour de son parent à l'instant `time` (s).
    #[must_use]
    pub fn local(&self, body: usize, time: f64) -> Motion {
        match (self.parent(body), &self.bodies[body].orbit) {
            (Some(p), Some(orbit)) => orbit.at(self.bodies[p].mu(), time),
            _ => Motion::default(),
        }
    }

    /// Mouvement de tous les astres vus du centre du système.
    #[must_use]
    pub fn motions(&self, time: f64) -> Vec<Motion> {
        let mut out: Vec<Motion> = Vec::with_capacity(self.bodies.len());
        for body in 0..self.bodies.len() {
            let mut motion = self.local(body, time);
            if let Some(p) = self.parent(body) {
                motion.position += out[p].position;
                motion.velocity += out[p].velocity;
            }
            out.push(motion);
        }
        out
    }

    /// Attraction (m/s²) des autres astres sur un corps en `position` par rapport à `body`,
    /// moins celle que reçoit `body` lui-même : ce qui écarte le corps de son orbite.
    #[must_use]
    pub fn perturbation(&self, body: usize, motions: &[Motion], position: DVec3) -> DVec3 {
        let here = motions[body].position;
        let mut pull = DVec3::ZERO;
        for (other, b) in self.bodies.iter().enumerate() {
            if other == body {
                continue;
            }
            // Différence de deux nombres presque égaux : forme de Battin, sans perte de chiffres.
            let s = motions[other].position - here;
            let d = position - s;
            let q = position.dot(position - 2.0 * s) / s.length_squared();
            let f = q * (3.0 + 3.0 * q + q * q) / (1.0 + (1.0 + q).powf(1.5));
            pull -= (position + s * f) * (b.mu() / d.length().powi(3));
        }
        pull
    }

    /// Attraction totale (m/s²) en `position` par rapport à `body`, dans ses axes fixes.
    #[must_use]
    pub fn gravity(&self, body: usize, motions: &[Motion], position: DVec3) -> DVec3 {
        let r = position.length().max(1.0);
        self.perturbation(body, motions, position) - position * (self.bodies[body].mu() / r.powi(3))
    }

    /// Astre qui domine un corps placé en `motion` par rapport à `body`, avec son mouvement
    /// autour de cet astre. `None` tant que `body` le garde.
    #[must_use]
    pub fn handover(
        &self,
        body: usize,
        motions: &[Motion],
        motion: &Motion,
    ) -> Option<(usize, Motion)> {
        let seen_from = |other: usize| Motion {
            position: motion.position + (motions[body].position - motions[other].position),
            velocity: motion.velocity + (motions[body].velocity - motions[other].velocity),
        };
        // Une marge de 1 % : un corps à la limite ne change pas d'astre à chaque pas.
        if motion.position.length() > self.reach(body) * 1.01
            && let Some(p) = self.parent(body)
        {
            return Some((p, seen_from(p)));
        }
        (0..self.bodies.len())
            .filter(|&c| self.parent(c) == Some(body))
            .map(|c| (c, seen_from(c)))
            .find(|(c, seen)| seen.position.length() < self.reach(*c))
    }

    /// Avance un corps de `dt` secondes : Kepler exact autour de son astre, plus `push`
    /// (m/s², moteurs et air) et les autres astres en demi-pas avant et après. Sans poussée ni
    /// autre astre, le résultat est exact quel que soit `dt`.
    #[must_use]
    pub fn drift(&self, body: usize, motion: Motion, push: DVec3, time: f64, dt: f64) -> Motion {
        let alone = self.bodies.len() == 1;
        let kick = |m: Motion, t: f64| {
            let mut pull = push;
            if !alone {
                pull += self.perturbation(body, &self.motions(t), m.position);
            }
            Motion {
                velocity: m.velocity + pull * (dt / 2.0),
                ..m
            }
        };
        let half = kick(motion, time);
        let moved = crate::kepler::propagate(self.bodies[body].mu(), half, dt);
        kick(moved, time + dt)
    }
}

/// La Terre (rayon moyen, pesanteur de l'attraction seule `µ / R²`, jour sidéral).
#[must_use]
pub fn earth() -> Body {
    Body {
        model: None,
        name: "Terre".to_owned(),
        radius: 6_371_000.0,
        gravity: 9.820_25,
        day: 86_164.1,
        air: Some(Air::default()),
        around: None,
        orbit: None,
    }
}

/// La Lune autour de la Terre.
#[must_use]
pub fn moon() -> Body {
    Body {
        model: None,
        name: "Lune".to_owned(),
        radius: 1_737_400.0,
        gravity: 1.624_2,
        day: 2_360_591.5,
        air: None,
        around: Some("Terre".to_owned()),
        orbit: Some(Orbit {
            semi_major_axis: 384_399_000.0,
            eccentricity: 0.0549,
            inclination: 5.145,
            ..Orbit::default()
        }),
    }
}
