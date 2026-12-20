//! Acoustique déterministe, sans carte son : ce qu'entend un auditeur d'une source.
//!
//! - **Distance** : volume plein jusqu'à `min_distance`, puis décroissance jusqu'au silence à
//!   `max_distance`.
//! - **Occlusion** : chaque obstacle (boîte alignée) traversé par le segment source → auditeur
//!   absorbe une part du son (`absorption`) et coupe les aigus (filtre passe-bas).
//! - **Réverbération** : la pièce (zone) où se trouve la source fixe la part de son réverbéré ;
//!   la pièce où se trouve l'auditeur fixe le caractère de la réverbération entendue.
//!
//! Tout est calculé en `f32` à partir des positions : même résultat sur le serveur, dans les
//! tests et pour l'outil MCP `audio_probe`.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::AudioError;

/// Fréquence de coupure sans aucun obstacle (filtre passe-bas grand ouvert).
pub const OPEN_CUTOFF_HZ: f32 = 20_000.0;
/// Fréquence de coupure minimale (son entendu à travers plusieurs murs épais).
pub const MIN_CUTOFF_HZ: f32 = 300.0;

/// Caractère d'une réverbération (une pièce, une cave, l'extérieur…).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReverbParams {
    /// Longueur de la queue de réverbération (0 = sèche, 0,95 = très longue).
    pub feedback: f32,
    /// Absorption des aigus par les parois (0 = surfaces dures, 1 = très amorti).
    pub damping: f32,
    /// Part de son réverbéré envoyée par une source dans cette zone (0 à 1).
    pub mix: f32,
}

/// Préréglages de réverbération utilisables par nom dans les scènes et via MCP.
pub const REVERB_PRESETS: [(&str, ReverbParams); 7] = [
    (
        "outdoor",
        ReverbParams {
            feedback: 0.2,
            damping: 0.9,
            mix: 0.03,
        },
    ),
    (
        "room",
        ReverbParams {
            feedback: 0.55,
            damping: 0.6,
            mix: 0.25,
        },
    ),
    (
        "bedroom",
        ReverbParams {
            feedback: 0.45,
            damping: 0.85,
            mix: 0.15,
        },
    ),
    (
        "bathroom",
        ReverbParams {
            feedback: 0.75,
            damping: 0.2,
            mix: 0.4,
        },
    ),
    (
        "hall",
        ReverbParams {
            feedback: 0.85,
            damping: 0.4,
            mix: 0.45,
        },
    ),
    (
        "cave",
        ReverbParams {
            feedback: 0.92,
            damping: 0.3,
            mix: 0.6,
        },
    ),
    (
        "none",
        ReverbParams {
            feedback: 0.0,
            damping: 1.0,
            mix: 0.0,
        },
    ),
];

/// Préréglage utilisé hors de toute zone.
pub const OUTDOOR_PRESET: &str = "outdoor";

/// Paramètres d'un préréglage par nom.
///
/// # Errors
/// [`AudioError::UnknownPreset`] avec la liste des préréglages existants.
pub fn reverb_preset(name: &str) -> Result<ReverbParams, AudioError> {
    REVERB_PRESETS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, p)| *p)
        .ok_or_else(|| AudioError::UnknownPreset {
            name: name.to_owned(),
            known: reverb_preset_names().join(", "),
        })
}

/// Noms des préréglages, dans l'ordre.
#[must_use]
pub fn reverb_preset_names() -> Vec<&'static str> {
    REVERB_PRESETS.iter().map(|(n, _)| *n).collect()
}

/// Boîte alignée sur les axes (centre + demi-tailles), en mètres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    /// Centre.
    pub center: Vec3,
    /// Demi-tailles (toujours positives).
    pub half: Vec3,
}

impl Aabb {
    /// Boîte de centre `center` et de taille totale `size`.
    #[must_use]
    pub fn new(center: Vec3, size: Vec3) -> Self {
        Self {
            center,
            half: size.abs() * 0.5,
        }
    }

    /// `true` si `p` est dans la boîte (bords inclus).
    #[must_use]
    pub fn contains(&self, p: Vec3) -> bool {
        let d = (p - self.center).abs();
        d.x <= self.half.x && d.y <= self.half.y && d.z <= self.half.z
    }

    /// Volume en m³ (sert à choisir la zone la plus petite quand elles s'emboîtent).
    #[must_use]
    pub fn volume(&self) -> f32 {
        8.0 * self.half.x * self.half.y * self.half.z
    }

    /// `true` si le segment `a → b` traverse la boîte (méthode des dalles).
    /// Un segment qui commence ou finit dans la boîte la traverse aussi.
    #[must_use]
    pub fn hits_segment(&self, a: Vec3, b: Vec3) -> bool {
        let min = self.center - self.half;
        let max = self.center + self.half;
        let dir = b - a;
        let mut t0 = 0.0_f32;
        let mut t1 = 1.0_f32;
        for axis in 0..3 {
            let (o, d, lo, hi) = (a[axis], dir[axis], min[axis], max[axis]);
            if d.abs() < 1e-6 {
                if o < lo || o > hi {
                    return false;
                }
            } else {
                let inv = 1.0 / d;
                let (mut near, mut far) = ((lo - o) * inv, (hi - o) * inv);
                if near > far {
                    std::mem::swap(&mut near, &mut far);
                }
                t0 = t0.max(near);
                t1 = t1.min(far);
                if t0 > t1 {
                    return false;
                }
            }
        }
        true
    }
}

/// Zone de réverbération (une pièce).
#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    /// Nom affiché (nom de l'entité ou du préréglage).
    pub name: String,
    /// Volume de la pièce.
    pub bounds: Aabb,
    /// Caractère de la réverbération.
    pub reverb: ReverbParams,
}

/// Obstacle qui atténue le son (mur, porte fermée, rocher…).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Obstacle {
    /// Forme de l'obstacle.
    pub bounds: Aabb,
    /// Part du son absorbée à la traversée (0 = transparent, 1 = bloque tout).
    pub absorption: f32,
}

/// L'auditeur (en général la caméra ou le joueur local).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Listener {
    /// Position en mètres.
    pub position: Vec3,
    /// Direction « droite » de l'auditeur (pour le panoramique gauche/droite).
    pub right: Vec3,
}

/// Une source sonore.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Source {
    /// Position en mètres.
    pub position: Vec3,
    /// Volume propre (0 à 1).
    pub volume: f32,
    /// Distance en dessous de laquelle le volume est plein.
    pub min_distance: f32,
    /// Distance au-delà de laquelle on n'entend plus rien.
    pub max_distance: f32,
}

/// Ce que l'auditeur entend d'une source, prêt à appliquer au mixage.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hearing {
    /// Distance source → auditeur (m).
    pub distance: f32,
    /// Volume final linéaire (0 à 1) : volume propre × distance × occlusion.
    pub gain: f32,
    /// Panoramique : −1 = tout à gauche, 0 = centre, 1 = tout à droite.
    pub pan: f32,
    /// Nombre d'obstacles traversés.
    pub obstacles: u32,
    /// Part du son qui passe les obstacles (1 = aucun obstacle).
    pub transmission: f32,
    /// Coupure du filtre passe-bas (Hz) : 20 000 = clair, quelques centaines = étouffé.
    pub cutoff_hz: f32,
    /// Part de son réverbéré (selon la pièce de la source).
    pub reverb_send: f32,
    /// Pièce de la source (`None` = dehors).
    pub source_zone: Option<String>,
}

/// Réverbération globale à appliquer, selon la pièce de l'auditeur.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ambience {
    /// Pièce de l'auditeur (`None` = dehors).
    pub zone: Option<String>,
    /// Caractère de la réverbération.
    pub reverb: ReverbParams,
}

/// Une scène acoustique : pièces + obstacles.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Acoustics {
    /// Zones de réverbération.
    pub zones: Vec<Zone>,
    /// Obstacles.
    pub obstacles: Vec<Obstacle>,
}

impl Acoustics {
    /// Zone la plus petite qui contient `p` (pièces emboîtées : la plus précise gagne).
    #[must_use]
    pub fn zone_at(&self, p: Vec3) -> Option<&Zone> {
        self.zones
            .iter()
            .filter(|z| z.bounds.contains(p))
            .min_by(|a, b| a.bounds.volume().total_cmp(&b.bounds.volume()))
    }

    /// Réverbération entendue à la position de l'auditeur.
    #[must_use]
    pub fn ambience(&self, listener: Vec3) -> Ambience {
        match self.zone_at(listener) {
            Some(z) => Ambience {
                zone: Some(z.name.clone()),
                reverb: z.reverb,
            },
            None => Ambience {
                zone: None,
                reverb: outdoor(),
            },
        }
    }

    /// Ce que `listener` entend de `source`.
    #[must_use]
    pub fn hear(&self, listener: &Listener, source: &Source) -> Hearing {
        let offset = source.position - listener.position;
        let distance = offset.length();
        let attenuation = distance_attenuation(distance, source.min_distance, source.max_distance);

        let mut transmission = 1.0_f32;
        let mut obstacles = 0;
        for o in &self.obstacles {
            // Un obstacle qui contient l'auditeur ET la source (ex. sol) ne sépare rien.
            if o.bounds.contains(listener.position) && o.bounds.contains(source.position) {
                continue;
            }
            if o.bounds.hits_segment(listener.position, source.position) {
                transmission *= 1.0 - o.absorption.clamp(0.0, 1.0);
                obstacles += 1;
            }
        }

        let cutoff_hz = if obstacles == 0 {
            OPEN_CUTOFF_HZ
        } else {
            // Interpolation logarithmique : chaque mur divise nettement les aigus.
            let t = transmission.clamp(0.0, 1.0).powf(0.75);
            (MIN_CUTOFF_HZ * (OPEN_CUTOFF_HZ / MIN_CUTOFF_HZ).powf(t) * 0.5).max(MIN_CUTOFF_HZ)
        };

        let right = listener.right.normalize_or_zero();
        let pan = if distance < 1e-4 || right == Vec3::ZERO {
            0.0
        } else {
            // Panoramique adouci : une source juste à droite n'est pas muette à gauche.
            (offset.dot(right) / distance * 0.8).clamp(-1.0, 1.0)
        };

        let zone = self.zone_at(source.position);
        let reverb_send = zone.map_or(outdoor().mix, |z| z.reverb.mix);

        Hearing {
            distance,
            gain: (source.volume.clamp(0.0, 1.0) * attenuation * transmission).clamp(0.0, 1.0),
            pan,
            obstacles,
            transmission,
            cutoff_hz,
            reverb_send,
            source_zone: zone.map(|z| z.name.clone()),
        }
    }
}

fn outdoor() -> ReverbParams {
    REVERB_PRESETS[0].1
}

/// Atténuation par la distance (1 jusqu'à `min`, 0 à `max`, courbe douce entre les deux).
#[must_use]
pub fn distance_attenuation(distance: f32, min: f32, max: f32) -> f32 {
    let min = min.max(0.01);
    let max = max.max(min + 0.01);
    if distance <= min {
        1.0
    } else if distance >= max {
        0.0
    } else {
        // Loi inverse de la distance, ramenée à 0 au bord pour éviter une coupure nette.
        let inverse = min / distance;
        let edge = 1.0 - (distance - min) / (max - min);
        (inverse * edge.sqrt()).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listener(x: f32, z: f32) -> Listener {
        Listener {
            position: Vec3::new(x, 1.7, z),
            right: Vec3::X,
        }
    }

    fn source(x: f32, z: f32) -> Source {
        Source {
            position: Vec3::new(x, 1.0, z),
            volume: 1.0,
            min_distance: 1.0,
            max_distance: 40.0,
        }
    }

    #[test]
    fn distance_curve() {
        assert_eq!(distance_attenuation(0.5, 1.0, 10.0), 1.0);
        assert_eq!(distance_attenuation(10.0, 1.0, 10.0), 0.0);
        let near = distance_attenuation(2.0, 1.0, 10.0);
        let far = distance_attenuation(6.0, 1.0, 10.0);
        assert!(near > far && far > 0.0, "{near} {far}");
    }

    #[test]
    fn segment_hits_wall() {
        let wall = Aabb::new(Vec3::new(0.0, 1.5, 0.0), Vec3::new(0.2, 3.0, 10.0));
        assert!(wall.hits_segment(Vec3::new(-2.0, 1.0, 0.0), Vec3::new(2.0, 1.0, 0.0)));
        assert!(!wall.hits_segment(Vec3::new(-2.0, 1.0, 0.0), Vec3::new(-1.0, 1.0, 0.0)));
        assert!(!wall.hits_segment(Vec3::new(-2.0, 4.0, 0.0), Vec3::new(2.0, 4.0, 0.0)));
    }

    #[test]
    fn wall_muffles_and_pan_follows_side() {
        let mut acoustics = Acoustics::default();
        let open = acoustics.hear(&listener(0.0, 0.0), &source(4.0, 0.0));
        assert_eq!(open.obstacles, 0);
        assert!(open.pan > 0.5, "source à droite : {}", open.pan);
        acoustics.obstacles.push(Obstacle {
            bounds: Aabb::new(Vec3::new(2.0, 1.5, 0.0), Vec3::new(0.2, 3.0, 6.0)),
            absorption: 0.7,
        });
        let walled = acoustics.hear(&listener(0.0, 0.0), &source(4.0, 0.0));
        assert_eq!(walled.obstacles, 1);
        assert!(walled.gain < open.gain * 0.5);
        assert!(walled.cutoff_hz < 5_000.0, "{}", walled.cutoff_hz);
    }

    #[test]
    fn smallest_zone_wins() {
        let acoustics = Acoustics {
            zones: vec![
                Zone {
                    name: "maison".into(),
                    bounds: Aabb::new(Vec3::ZERO, Vec3::splat(20.0)),
                    reverb: reverb_preset("room").unwrap(),
                },
                Zone {
                    name: "sdb".into(),
                    bounds: Aabb::new(Vec3::ZERO, Vec3::splat(4.0)),
                    reverb: reverb_preset("bathroom").unwrap(),
                },
            ],
            obstacles: Vec::new(),
        };
        assert_eq!(acoustics.ambience(Vec3::ZERO).zone.as_deref(), Some("sdb"));
        assert_eq!(
            acoustics.ambience(Vec3::splat(5.0)).zone.as_deref(),
            Some("maison")
        );
        assert_eq!(acoustics.ambience(Vec3::splat(50.0)).zone, None);
    }

    #[test]
    fn unknown_preset_lists_known() {
        let err = reverb_preset("eglise").unwrap_err().to_string();
        assert!(err.contains("bathroom") && err.contains("cave"), "{err}");
    }
}
