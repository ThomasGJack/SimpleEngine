//! Avertisseurs du monde : une voix par avertisseur qui sonne, placée comme les autres sons.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use glam::Vec3;
use se_ecs::component::Component;
use se_ecs::entity::Entity;

use super::design::Horn;
use super::live::HornShared;
use super::synth::HornSynth;
use crate::VoiceId;
use crate::acoustics::Source;

/// Avertisseurs entendus à la fois : les suivants, plus loin, se perdent dans les premiers.
const MOST: usize = 8;
/// Avertisseurs différents gardés prêts.
const KEPT: usize = 32;
/// Niveau (dB) ramené au plein volume : un avertisseur plus fort porte plus loin.
const FULL_DB: f32 = 108.0;

/// Avertisseur d'un véhicule, posé à chaque image par le jeu là où le son est joué.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct HornDrive {
    /// L'avertisseur.
    pub design: Arc<Horn>,
    /// Le conducteur appuie.
    pub held: bool,
}

/// Un avertisseur accordé, ou en train de l'être sur un autre fil.
type Prepared = Arc<OnceLock<HornSynth>>;

/// Une voix en cours.
pub(crate) struct HornVoice {
    pub id: VoiceId,
    pub shared: Arc<HornShared>,
    design: Horn,
    pub distance: f32,
}

/// Voix des avertisseurs.
#[derive(Default)]
pub(crate) struct HornVoices {
    pub voices: BTreeMap<Entity, HornVoice>,
    ready: Vec<(Horn, Prepared)>,
}

/// Ce que joue une entité.
pub(crate) struct Honk {
    pub design: Horn,
    pub held: bool,
    pub position: Vec3,
    pub velocity: Vec3,
}

impl HornVoices {
    /// Accorde `horn` d'avance, sans retenir l'image : il est prêt quand on appuie.
    pub(crate) fn prepare(&mut self, horn: &Horn) -> Prepared {
        let voice = horn.voice();
        if let Some((_, slot)) = self.ready.iter().find(|(d, _)| *d == voice) {
            return slot.clone();
        }
        let slot = Prepared::default();
        if self.ready.len() >= KEPT {
            self.ready.remove(0);
        }
        self.ready.push((voice.clone(), slot.clone()));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (own, voice) = (slot.clone(), voice.clone());
            let tuning = std::thread::Builder::new()
                .name("avertisseur".to_owned())
                .spawn(move || {
                    own.get_or_init(|| HornSynth::new(&voice));
                });
            if tuning.is_err() {
                slot.get_or_init(|| HornSynth::new(&horn.voice()));
            }
        }
        slot
    }

    /// Avertisseur accordé. `wait` : attend la fin de l'accord ; sinon `None` tant qu'il est en
    /// cours, et le son part à l'une des images suivantes.
    pub(crate) fn synth(&mut self, horn: &Horn, wait: bool) -> Option<HornSynth> {
        self.read(horn, wait, HornSynth::clone)
    }

    /// Niveau (dB) à deux mètres, aux mêmes conditions que [`Self::synth`].
    pub(crate) fn level_db(&mut self, horn: &Horn, wait: bool) -> Option<f32> {
        self.read(horn, wait, HornSynth::level_db)
    }

    fn read<T>(&mut self, horn: &Horn, wait: bool, take: impl Fn(&HornSynth) -> T) -> Option<T> {
        let slot = self.prepare(horn);
        if wait || cfg!(target_arch = "wasm32") {
            return Some(take(slot.get_or_init(|| HornSynth::new(&horn.voice()))));
        }
        slot.get().map(take)
    }

    /// Un avertisseur relâché s'entend encore, le temps de sa traîne.
    pub(crate) fn lingers(&self, entity: Entity) -> bool {
        self.voices
            .get(&entity)
            .is_some_and(|v| !v.shared.is_silent())
    }

    /// Avertisseurs à jouer : les plus proches, avec un avantage à ceux qu'on entend déjà.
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

    pub(crate) fn add(
        &mut self,
        entity: Entity,
        (id, shared): (VoiceId, Arc<HornShared>),
        design: &Horn,
        distance: f32,
    ) {
        let design = design.voice();
        let voice = HornVoice {
            id,
            shared,
            design,
            distance,
        };
        self.voices.insert(entity, voice);
    }
}

impl HornVoice {
    /// La voix joue bien cet avertisseur.
    pub(crate) fn plays(&self, design: &Horn) -> bool {
        self.design == design.voice()
    }
}

/// Source d'un avertisseur dont le niveau à deux mètres est `level_db`.
pub(crate) fn source(honk: &Honk, level_db: f32) -> Source {
    let near = (2.0 * 10.0_f32.powf((level_db - FULL_DB) / 20.0)).clamp(2.0, 40.0);
    Source {
        position: honk.position,
        volume: 1.0,
        min_distance: near,
        max_distance: (near * 60.0).max(150.0),
        velocity: honk.velocity,
    }
}
