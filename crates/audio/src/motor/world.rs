//! Voix des véhicules du monde : une par moteur, placée comme les autres sons (distance, murs,
//! Doppler), avec un son différent dedans, devant et derrière.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{Quat, Vec3};
use se_ecs::entity::Entity;

use super::design::EngineSound;
use super::drive::EngineDrive;
use super::live::LiveShared;
use super::synth::{MotorState, Synth};
use crate::VoiceId;
use crate::acoustics::Source;

/// Portée d'un moteur (m), et distance où il est à plein volume.
const FARTHEST: f32 = 260.0;
const NEAR: f32 = 4.5;
/// Distance (m) jusqu'où un moteur est calculé à pleine fréquence.
const FINE: f32 = 35.0;
/// Moteurs calculés à la fois : les suivants, plus loin, se perdent dans le bruit des premiers.
const MOST: usize = 24;
/// Caractères différents gardés prêts.
const KEPT: usize = 48;

/// Une voix en cours.
pub(crate) struct EngineVoice {
    pub id: VoiceId,
    pub shared: Arc<LiveShared>,
    design: Arc<EngineSound>,
    pub distance: f32,
    coarse: bool,
}

/// Voix des moteurs.
#[derive(Default)]
pub(crate) struct EngineVoices {
    pub voices: BTreeMap<Entity, EngineVoice>,
    ready: Vec<(Arc<EngineSound>, Synth)>,
}

impl EngineVoices {
    /// Moteur réglé pour ce caractère : le réglage n'est fait qu'une fois par caractère.
    pub(crate) fn synth(&mut self, design: &Arc<EngineSound>) -> Synth {
        if let Some((_, s)) = self
            .ready
            .iter()
            .find(|(d, _)| Arc::ptr_eq(d, design) || d == design)
        {
            return s.clone();
        }
        let made = Synth::new(design);
        if self.ready.len() >= KEPT {
            self.ready.remove(0);
        }
        self.ready.push((design.clone(), made.clone()));
        made
    }

    /// Moteurs à jouer : les plus proches, avec un avantage à ceux qu'on entend déjà.
    pub(crate) fn nearest(&self, distances: &[(Entity, f32)]) -> Vec<Entity> {
        let mut order: Vec<(f32, Entity)> = distances
            .iter()
            .map(|(e, d)| {
                let playing = self.voices.contains_key(e);
                (if playing { 0.8 * d } else { *d }, *e)
            })
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        order.truncate(MOST);
        order.into_iter().map(|(_, e)| e).collect()
    }

    /// `true` si un moteur à `distance` m se calcule à demi-fréquence.
    pub(crate) fn coarse(distance: f32) -> bool {
        distance > FINE
    }

    pub(crate) fn add(
        &mut self,
        entity: Entity,
        id: VoiceId,
        shared: Arc<LiveShared>,
        drive: &EngineDrive,
        (distance, coarse): (f32, bool),
    ) {
        self.voices.insert(
            entity,
            EngineVoice {
                id,
                shared,
                design: drive.design.clone(),
                distance,
                coarse,
            },
        );
    }
}

impl EngineVoice {
    /// La voix joue bien ce caractère, avec la finesse que demande `distance`.
    pub(crate) fn plays(&self, design: &Arc<EngineSound>, distance: f32) -> bool {
        // Marge de 20 % : une voiture qui reste à la limite ne change pas sans cesse.
        let limit = FINE * if self.coarse { 0.8 } else { 1.2 };
        (Arc::ptr_eq(&self.design, design) || self.design == *design)
            && self.coarse == (distance > limit)
    }
}

/// Source d'un moteur, et ce que l'oreille en `ear` en reçoit.
pub(crate) fn heard(
    drive: &EngineDrive,
    position: Vec3,
    rotation: Quat,
    velocity: Vec3,
    ear: Vec3,
) -> (Source, MotorState) {
    let local = rotation.inverse() * (ear - position);
    // À un pas de l'habitacle, on entend déjà un mélange des deux.
    let out = (local.abs() - drive.cabin).max(Vec3::ZERO).length();
    let inside = (1.0 - out / 0.35).clamp(0.0, 1.0);
    let front = -local.z / local.length().max(1.0);
    let source = Source {
        position,
        volume: 1.0,
        min_distance: NEAR,
        max_distance: FARTHEST,
        velocity,
    };
    let state = MotorState {
        running: drive.running,
        rpm: drive.rpm,
        load: drive.load,
        speed: drive.speed,
        tyres: drive.tyres,
        tyre_volume: drive.tyre_volume,
        ground: drive.ground,
        wet: drive.wet,
        contact: drive.contact,
        faults: drive.faults,
        warmth: drive.warmth,
        inside,
        front,
    };
    (source, state)
}
