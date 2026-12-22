//! Acoustique déterministe, sans carte son : ce qu'entend un auditeur d'une source.
//!
//! - **Distance** : volume plein jusqu'à `min_distance`, puis décroissance jusqu'au silence à
//!   `max_distance` ; l'air absorbe les aigus (ISO 9613-1) et le son met du temps à arriver.
//! - **Murs** : chaque paroi traversée retire ce que sa matière et son épaisseur retiennent,
//!   par bande d'octave (loi de masse, phase 129).
//! - **Ouvertures** : derrière un mur, le son fait aussi le tour par le plus court passage et
//!   perd à chaque coin ce que dit l'ISO 9613-2 ; on l'entend venir de ce passage.
//! - **Réverbération** : calculée depuis la forme de la pièce et l'absorption de ses parois,
//!   ou choisie par une `ReverbZone`.
//!
//! Tout est calculé en `f32` à partir des positions : même résultat sur le serveur, dans les
//! tests, pour l'ouïe des PNJ et pour l'outil MCP `audio_probe`.

use bevy_ecs::entity::Entity;
use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::AudioError;
use crate::bands::{BAND_HZ, BANDS, Bands, SPEED_IN_AIR, SPEED_IN_WATER, air_loss, broadband};
use crate::geometry::{Block, Tree, is_usable};
use crate::propagation::{Detour, find_detour, reflections};
use crate::room::RoomSound;
use crate::surface::Surface;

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
    /// Caractère de la réverbération ; `None` = calculé depuis la forme de la pièce.
    pub reverb: Option<ReverbParams>,
}

/// Obstacle qui atténue le son (mur, porte fermée, rocher…).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Obstacle {
    /// Forme de l'obstacle.
    pub block: Block,
    /// Ce qu'il laisse passer et renvoie.
    pub surface: Surface,
    /// Entité à laquelle il appartient (racine de son groupe) : elle ne se gêne pas elle-même.
    pub owner: Option<Entity>,
    /// `true` pour un `AudioOccluder` posé exprès ; `false` s'il vient d'un collider.
    pub explicit: bool,
}

impl Obstacle {
    /// Mur posé exprès.
    #[must_use]
    pub fn new(block: Block, surface: Surface) -> Self {
        Self {
            block,
            surface,
            owner: None,
            explicit: true,
        }
    }
}

/// Étendue d'eau : tout ce qui est sous sa surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterVolume {
    /// Centre de la surface (m).
    pub center: Vec3,
    /// Demi-tailles en X et Z (m).
    pub half: glam::Vec2,
}

impl WaterVolume {
    pub(crate) fn contains(&self, p: Vec3) -> bool {
        p.y < self.center.y
            && (p.x - self.center.x).abs() <= self.half.x
            && (p.z - self.center.z).abs() <= self.half.y
    }
}

/// L'auditeur (en général la caméra ou le joueur local).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Listener {
    /// Position en mètres.
    pub position: Vec3,
    /// Direction « droite » de l'auditeur.
    pub right: Vec3,
    /// Direction du regard.
    pub forward: Vec3,
    /// Jeu 2D : la scène est un plan face à l'auditeur, pas un espace autour de lui.
    pub flat: bool,
}

impl Listener {
    /// Auditeur debout en `position`, regard à l'horizontale, la droite du côté `right`.
    #[must_use]
    pub fn new(position: Vec3, right: Vec3) -> Self {
        Self {
            position,
            right,
            forward: Vec3::Y.cross(right).normalize_or(Vec3::NEG_Z),
            flat: false,
        }
    }

    /// Auditeur d'un jeu 2D.
    #[must_use]
    pub fn flat(position: Vec3) -> Self {
        Self {
            position,
            right: Vec3::X,
            forward: Vec3::NEG_Z,
            flat: true,
        }
    }

    /// Direction de `point` dans le repère de la tête : x à droite, y en haut, z devant.
    #[must_use]
    pub fn direction_to(&self, point: Vec3) -> Vec3 {
        let mut offset = point - self.position;
        if self.flat {
            // L'écran est devant les yeux : un son au bord droit n'est pas collé à l'oreille.
            offset += self.forward * (FLAT_DEPTH + offset.length() * 0.5);
        }
        let right = self.right.normalize_or(Vec3::X);
        let forward = self.forward.normalize_or(Vec3::NEG_Z);
        let up = right.cross(forward);
        Vec3::new(offset.dot(right), offset.dot(up), offset.dot(forward)).normalize_or(Vec3::Z)
    }
}

/// Recul de l'auditeur devant une scène 2D (m).
const FLAT_DEPTH: f32 = 2.0;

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
    /// Vitesse de la source (m/s) : le son entendu est parti d'où elle était, pas d'où elle est.
    pub velocity: Vec3,
}

impl Source {
    /// La même, aux réglages lisibles : muette si l'un d'eux n'est pas un nombre.
    fn sane(&self) -> Self {
        let number = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1e6) };
        Self {
            position: self.position,
            volume: number(self.volume),
            min_distance: number(self.min_distance),
            max_distance: number(self.max_distance),
            velocity: if is_usable(self.velocity) {
                self.velocity
            } else {
                Vec3::ZERO
            },
        }
    }
}

/// D'où vient un trajet du son.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArrivalKind {
    /// En ligne droite, sans rien traverser.
    Direct,
    /// En ligne droite, à travers des parois.
    Through,
    /// Par une ouverture ou autour d'un obstacle.
    Around,
    /// Renvoyé par une paroi.
    Reflection,
}

/// Un trajet du son jusqu'à l'oreille.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Arrival {
    /// Genre de trajet.
    pub kind: ArrivalKind,
    /// Numéro stable du trajet : tant qu'il ne change pas, c'est le même qui évolue.
    #[serde(skip)]
    pub key: u64,
    /// Direction d'arrivée dans le repère de la tête (x à droite, y en haut, z devant).
    pub direction: Vec3,
    /// Longueur parcourue (m).
    pub length: f32,
    /// Temps de parcours (s).
    pub delay: f32,
    /// Amplitude par bande d'octave (63 Hz à 8 kHz), volume de la source compris.
    pub gains: Bands,
}

/// Ce que l'auditeur entend d'une source, prêt à appliquer au mixage.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hearing {
    /// Distance source → auditeur (m).
    pub distance: f32,
    /// Volume final linéaire (0 à 1) : volume propre × distance × parois, tous trajets réunis.
    pub gain: f32,
    /// Panoramique : −1 = tout à gauche, 0 = centre, 1 = tout à droite.
    pub pan: f32,
    /// Nombre d'obstacles traversés en ligne droite.
    pub obstacles: u32,
    /// Part du son qui reste après les obstacles (1 = aucun), par le meilleur trajet.
    pub transmission: f32,
    /// Coupure des aigus (Hz) : 20 000 = clair, quelques centaines = étouffé.
    pub cutoff_hz: f32,
    /// Son envoyé à la réverbération, par rapport au volume entendu. Préréglage : `mix` de la
    /// pièce de la source. Pièce calculée : plus de 1 au loin, car la réverbération ne baisse
    /// pas avec la distance.
    pub reverb_send: f32,
    /// Pièce de la source (`None` = dehors).
    pub source_zone: Option<String>,
    /// Trajets du son, le plus direct d'abord. Vide : seuls `gain`, `pan` et `cutoff_hz`
    /// comptent.
    pub arrivals: Vec<Arrival>,
    /// Vitesse du son autour de l'auditeur (m/s) : 343 dans l'air, 1482 sous l'eau.
    pub speed: f32,
    /// Plus long temps de parcours possible de cette source (s), selon sa portée.
    pub max_delay: f32,
}

impl Default for Hearing {
    fn default() -> Self {
        Self {
            distance: 1.0,
            gain: 1.0,
            pan: 0.0,
            obstacles: 0,
            transmission: 1.0,
            cutoff_hz: OPEN_CUTOFF_HZ,
            reverb_send: 0.0,
            source_zone: None,
            arrivals: Vec::new(),
            speed: SPEED_IN_AIR,
            max_delay: 0.0,
        }
    }
}

impl Hearing {
    /// Trajets à jouer : ceux du calcul, sinon un seul, déduit de `gain`, `pan` et `cutoff_hz`.
    pub(crate) fn playable(&self) -> Vec<Arrival> {
        if !self.arrivals.is_empty() {
            return self.arrivals.clone();
        }
        let side = (self.pan / PAN_RANGE).clamp(-1.0, 1.0);
        vec![Arrival {
            kind: ArrivalKind::Direct,
            key: DIRECT_KEY,
            direction: Vec3::new(side, 0.0, (1.0 - side * side).sqrt()),
            length: self.distance,
            delay: 0.0,
            gains: BAND_HZ.map(|hz| {
                let g = if self.cutoff_hz >= OPEN_CUTOFF_HZ {
                    1.0
                } else {
                    (1.0 + (hz / self.cutoff_hz.max(20.0)).powi(4))
                        .sqrt()
                        .recip()
                };
                self.gain * g
            }),
        }]
    }
}

/// Part du panoramique d'un son juste à côté de l'oreille.
const PAN_RANGE: f32 = 0.8;
/// Numéros des trajets en ligne droite ; ceux des détours et des échos viennent des murs.
const DIRECT_KEY: u64 = 0;

/// Ce qu'on cherche dans un calcul.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HearOptions {
    /// Chercher un passage quand un mur sépare la source de l'auditeur.
    pub detours: bool,
    /// Ajouter les premiers échos sur les parois (jusqu'à ce nombre).
    pub reflections: usize,
    /// Entités dont les obstacles ne comptent pas : la source et l'auditeur.
    pub ignore: [Option<Entity>; 2],
}

impl Default for HearOptions {
    fn default() -> Self {
        Self {
            detours: true,
            reflections: 0,
            ignore: [None; 2],
        }
    }
}

/// Réverbération globale à appliquer, selon la pièce de l'auditeur.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ambience {
    /// Pièce de l'auditeur (`None` = dehors).
    pub zone: Option<String>,
    /// Caractère de la réverbération.
    pub reverb: ReverbParams,
    /// Réverbération par bande, telle qu'elle est jouée.
    pub room: RoomSound,
}

/// Une scène acoustique : pièces, obstacles et étendues d'eau.
#[derive(Debug, Clone, Default)]
pub struct Acoustics {
    zones: Vec<Zone>,
    obstacles: Vec<Obstacle>,
    waters: Vec<WaterVolume>,
    tree: Tree,
    /// Numéro unique de cette disposition des murs.
    revision: u64,
}

static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Un passage du son autour des obstacles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WayAround {
    /// Longueur parcourue (m).
    pub length: f32,
    /// Nombre de coins contournés.
    pub corners: usize,
    /// Affaiblissement par bande dû aux coins (dB), distance non comprise.
    pub loss_db: Bands,
}

/// Ce qu'une ligne droite rencontre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crossing {
    /// Nombre d'obstacles.
    pub obstacles: u32,
    /// Affaiblissement total par bande (dB).
    pub loss_db: Bands,
}

impl Acoustics {
    /// Prépare une scène.
    #[must_use]
    pub fn new(zones: Vec<Zone>, obstacles: Vec<Obstacle>, waters: Vec<WaterVolume>) -> Self {
        let bounds: Vec<Aabb> = obstacles.iter().map(|o| o.block.bounds()).collect();
        Self {
            zones,
            tree: Tree::build(&bounds),
            obstacles,
            waters,
            revision: REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }

    /// Change dès que les murs changent.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Zones de réverbération.
    #[must_use]
    pub fn zones(&self) -> &[Zone] {
        &self.zones
    }

    /// Obstacles.
    #[must_use]
    pub fn obstacles(&self) -> &[Obstacle] {
        &self.obstacles
    }

    pub(crate) fn tree(&self) -> &Tree {
        &self.tree
    }

    /// Même géométrie : rien à recalculer.
    pub(crate) fn same_walls(&self, obstacles: &[Obstacle]) -> bool {
        self.obstacles == obstacles
    }

    pub(crate) fn set_zones(&mut self, zones: Vec<Zone>, waters: Vec<WaterVolume>) {
        self.zones = zones;
        self.waters = waters;
    }

    /// Zone la plus petite qui contient `p` (pièces emboîtées : la plus précise gagne).
    #[must_use]
    pub fn zone_at(&self, p: Vec3) -> Option<&Zone> {
        self.zones
            .iter()
            .filter(|z| z.bounds.contains(p))
            .min_by(|a, b| a.bounds.volume().total_cmp(&b.bounds.volume()))
    }

    /// Réverbération entendue à la position de l'auditeur. Sans zone, ou avec une zone
    /// `auto`, elle est calculée depuis les murs autour de lui.
    #[must_use]
    pub fn ambience(&self, listener: Vec3) -> Ambience {
        let zone = self.zone_at(listener);
        let name = zone.map(|z| z.name.clone());
        if let Some(reverb) = zone.and_then(|z| z.reverb) {
            return Ambience {
                zone: name,
                reverb,
                room: RoomSound::from_params(&reverb),
            };
        }
        let room = RoomSound::measure(self, listener);
        Ambience {
            zone: name,
            reverb: room.to_params(),
            room,
        }
    }

    /// `true` si l'obstacle ne sépare rien pour ce trajet.
    pub(crate) fn skips(&self, index: usize, ignore: &[Option<Entity>; 2]) -> bool {
        let owner = self.obstacles[index].owner;
        owner.is_some() && ignore.contains(&owner)
    }

    /// Obstacles rencontrés en ligne droite de `a` à `b`.
    #[must_use]
    pub fn crossing(&self, a: Vec3, b: Vec3, ignore: &[Option<Entity>; 2]) -> Crossing {
        let mut out = Crossing {
            obstacles: 0,
            loss_db: [0.0; BANDS],
        };
        self.tree.along(a, b, |i| {
            let o = &self.obstacles[i];
            if self.skips(i, ignore) || o.block.span(a, b).is_none() {
                return true;
            }
            let (from, to) = (o.block.contains(a), o.block.contains(b));
            // Un obstacle qui contient l'auditeur ET la source ne sépare rien. Un collider
            // autour d'un seul des deux est son support (table, enceinte), pas un mur.
            if (from && to) || (!o.explicit && (from || to)) {
                return true;
            }
            out.obstacles += 1;
            for (sum, loss) in out.loss_db.iter_mut().zip(o.surface.loss_db) {
                *sum += loss;
            }
            true
        });
        out
    }

    /// Meilleur passage du son de `a` à `b` autour des obstacles (porte ouverte, couloir, haut
    /// d'un mur), en `reach` mètres au plus. `None` : tout est fermé, ou c'est trop loin.
    #[must_use]
    pub fn way_around(
        &self,
        a: Vec3,
        b: Vec3,
        reach: f32,
        ignore: &[Option<Entity>; 2],
    ) -> Option<WayAround> {
        find_detour(self, a, b, reach, ignore).map(|d| WayAround {
            length: d.length,
            corners: d.corners,
            loss_db: d.loss_db,
        })
    }

    /// Ce que `listener` entend de `source`, murs et ouvertures compris.
    #[must_use]
    pub fn hear(&self, listener: &Listener, source: &Source) -> Hearing {
        self.hear_with(listener, source, &HearOptions::default())
    }

    /// Comme [`Self::hear`], en choisissant ce qu'on cherche.
    #[must_use]
    pub fn hear_with(
        &self,
        listener: &Listener,
        source: &Source,
        options: &HearOptions,
    ) -> Hearing {
        let detour = |crossing: &Crossing| {
            (options.detours && crossing.obstacles > 0 && !listener.flat)
                .then(|| {
                    find_detour(
                        self,
                        source.position,
                        listener.position,
                        source.max_distance,
                        &options.ignore,
                    )
                })
                .flatten()
        };
        self.hear_by(listener, source, options, detour)
    }

    /// Calcul complet ; `detour` fournit le passage quand un mur sépare la source de l'auditeur.
    pub(crate) fn hear_by(
        &self,
        listener: &Listener,
        source: &Source,
        options: &HearOptions,
        detour: impl FnOnce(&Crossing) -> Option<Detour>,
    ) -> Hearing {
        if !is_usable(source.position) || !is_usable(listener.position) {
            return Hearing {
                gain: 0.0,
                transmission: 0.0,
                ..Hearing::default()
            };
        }
        let source = &source.sane();
        let distance = source.position.distance(listener.position);
        let volume = source.volume.clamp(0.0, 1.0);
        let medium = self.medium(source, listener.position);
        let attenuation = |length: f32| {
            volume * distance_attenuation(length, source.min_distance, source.max_distance)
        };
        // L'air mange les aigus ; l'eau presque rien (moins d'un dB par km sous 8 kHz).
        let gains = |length: f32, loss: &Bands| -> Bands {
            let level = attenuation(length);
            let air = air_loss();
            std::array::from_fn(|b| {
                let db = loss[b] + air[b] * length * medium.air_share + medium.loss_db;
                level * crate::bands::from_db(-db)
            })
        };

        let crossing = if distance < source.max_distance {
            self.crossing(source.position, listener.position, &options.ignore)
        } else {
            Crossing {
                obstacles: 0,
                loss_db: [0.0; BANDS],
            }
        };
        let straight = Arrival {
            kind: if crossing.obstacles == 0 {
                ArrivalKind::Direct
            } else {
                ArrivalKind::Through
            },
            key: DIRECT_KEY,
            direction: if distance < 1e-4 {
                Vec3::Z
            } else {
                listener.direction_to(source.position)
            },
            length: distance,
            delay: medium.delay(distance),
            gains: gains(distance, &crossing.loss_db),
        };
        let mut arrivals = vec![straight];
        // Gains des seuls obstacles, pour dire à quel point le son est étouffé.
        let mut open: Bands = crossing.loss_db.map(|db| crate::bands::from_db(-db));
        if distance < source.max_distance
            && let Some(d) = detour(&crossing)
        {
            let level = attenuation(d.length) / attenuation(distance).max(1e-6);
            for (o, loss) in open.iter_mut().zip(d.loss_db) {
                *o = o.hypot(level * crate::bands::from_db(-loss)).min(1.0);
            }
            arrivals.push(Arrival {
                kind: ArrivalKind::Around,
                key: d.key,
                direction: listener.direction_to(d.last_corner),
                length: d.length,
                delay: medium.delay(d.length),
                gains: gains(d.length, &d.loss_db),
            });
        }
        let heard = energy_sum(&arrivals);
        if options.reflections > 0 && crossing.obstacles == 0 && !listener.flat {
            let echoes = reflections(
                self,
                source.position,
                listener.position,
                source.max_distance,
                options,
            );
            arrivals.extend(echoes.into_iter().map(|e| Arrival {
                kind: ArrivalKind::Reflection,
                key: e.key,
                direction: listener.direction_to(e.point),
                length: e.length,
                delay: medium.delay(e.length),
                gains: gains(e.length, &e.loss_db),
            }));
        }

        let (cutoff_hz, transmission) = if crossing.obstacles == 0 {
            (OPEN_CUTOFF_HZ, 1.0)
        } else {
            (cutoff(&open), broadband(&open))
        };
        let pan = if distance < 1e-4 || listener.right == Vec3::ZERO {
            0.0
        } else {
            // Panoramique adouci, dans la direction du trajet le plus fort.
            let strongest = arrivals
                .iter()
                .filter(|a| a.kind != ArrivalKind::Reflection)
                .max_by(|a, b| broadband(&a.gains).total_cmp(&broadband(&b.gains)));
            strongest.map_or(0.0, |a| a.direction.x * PAN_RANGE)
        };

        let zone = self.zone_at(source.position);
        let reverb_send = match zone.map(|z| z.reverb) {
            Some(Some(reverb)) => reverb.mix,
            // Pièce calculée : la réverbération a le même niveau partout dans la pièce, elle
            // ne baisse pas avec la distance comme le son direct.
            _ if crossing.obstacles == 0 => {
                distance.max(source.min_distance) * (2.0 / source.min_distance.max(0.01)).min(1.0)
            }
            _ => 1.0,
        };

        Hearing {
            distance,
            gain: broadband(&heard).clamp(0.0, 1.0),
            pan,
            obstacles: crossing.obstacles,
            transmission,
            cutoff_hz,
            reverb_send,
            source_zone: zone.map(|z| z.name.clone()),
            arrivals,
            speed: medium.ear_speed,
            max_delay: source.max_distance / SPEED_IN_AIR,
        }
    }

    /// `true` si `p` est sous l'eau.
    #[must_use]
    pub fn under_water(&self, p: Vec3) -> bool {
        self.waters.iter().any(|w| w.contains(p))
    }

    /// Air ou eau entre deux points.
    fn medium(&self, source: &Source, b: Vec3) -> Medium {
        let a = source.position;
        let (wet_a, wet_b) = (self.under_water(a), self.under_water(b));
        let ear_speed = if wet_b { SPEED_IN_WATER } else { SPEED_IN_AIR };
        let (air_share, loss_db) = match (wet_a, wet_b) {
            (false, false) => (1.0, 0.0),
            (true, true) => (0.0, 0.0),
            _ => {
                let (wet, dry) = if wet_a { (a, b) } else { (b, a) };
                let level = self
                    .waters
                    .iter()
                    .filter(|w| w.contains(wet))
                    .map(|w| w.center.y)
                    .fold(f32::NEG_INFINITY, f32::max);
                let height = (dry.y - wet.y).max(1e-3);
                (((dry.y - level) / height).clamp(0.0, 1.0), WATER_SURFACE_DB)
            }
        };
        // Une source qui approche à la vitesse v était plus loin quand le son est parti :
        // c t = d + v t, soit t = d / (c − v). C'est l'effet Doppler exact.
        let closing = source.velocity.dot((b - a).normalize_or_zero()) / ear_speed;
        Medium {
            air_share,
            loss_db,
            ear_speed,
            stretch: 1.0 / (1.0 - closing.clamp(-MAX_MACH, MAX_MACH)),
        }
    }
}

/// Perte au passage de la surface de l'eau (dB) : 4 z₁z₂ / (z₁ + z₂)² avec 413 et
/// 1,48 million de Pa·s/m pour l'air et l'eau.
const WATER_SURFACE_DB: f32 = 29.5;

/// Milieu traversé.
struct Medium {
    /// Part du trajet dans l'air.
    air_share: f32,
    loss_db: f32,
    ear_speed: f32,
    /// Allongement du temps de parcours dû au mouvement de la source.
    stretch: f32,
}

/// Au-delà de cette part de la vitesse du son, le mouvement d'une source est borné.
const MAX_MACH: f32 = 0.8;

impl Medium {
    fn delay(&self, length: f32) -> f32 {
        let rate = self.air_share / SPEED_IN_AIR + (1.0 - self.air_share) / SPEED_IN_WATER;
        length * rate * self.stretch
    }
}

/// Amplitudes par bande de plusieurs trajets réunis (en énergie).
fn energy_sum(arrivals: &[Arrival]) -> Bands {
    std::array::from_fn(|b| {
        arrivals
            .iter()
            .map(|a| a.gains[b].powi(2))
            .sum::<f32>()
            .sqrt()
    })
}

/// Fréquence où le son a perdu 6 dB de plus que dans les graves.
fn cutoff(gains: &Bands) -> f32 {
    let floor = gains[0].max(gains[1]) * 0.5;
    for b in 1..BANDS {
        if gains[b] < floor {
            let (above, below) = (gains[b - 1].max(1e-9), gains[b].max(1e-9));
            let t = if above > below {
                ((above / floor).ln() / (above / below).ln()).clamp(0.0, 1.0)
            } else {
                0.0
            };
            return (BAND_HZ[b - 1] * 2.0_f32.powf(t)).max(MIN_CUTOFF_HZ);
        }
    }
    OPEN_CUTOFF_HZ * 0.6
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
        Listener::new(Vec3::new(x, 1.7, z), Vec3::X)
    }

    fn source(x: f32, z: f32) -> Source {
        Source {
            position: Vec3::new(x, 1.0, z),
            volume: 1.0,
            min_distance: 1.0,
            max_distance: 40.0,
            velocity: Vec3::ZERO,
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
        let acoustics = Acoustics::default();
        let open = acoustics.hear(&listener(0.0, 0.0), &source(4.0, 0.0));
        assert_eq!(open.obstacles, 0);
        assert!(open.pan > 0.5, "source à droite : {}", open.pan);
        let wall = Block::new(
            Vec3::new(2.0, 1.5, 0.0),
            Vec3::new(0.2, 3.0, 6.0),
            glam::Quat::IDENTITY,
        );
        let wall = Obstacle::new(wall, Surface::blocking(0.7));
        let acoustics = Acoustics::new(Vec::new(), vec![wall], Vec::new());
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
                    reverb: reverb_preset("room").ok(),
                },
                Zone {
                    name: "sdb".into(),
                    bounds: Aabb::new(Vec3::ZERO, Vec3::splat(4.0)),
                    reverb: reverb_preset("bathroom").ok(),
                },
            ],
            ..Acoustics::default()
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
