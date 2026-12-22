//! Boucle de l'audio spatial : lit le monde ECS (auditeur, sources, pièces, obstacles,
//! déclencheurs de musique) et règle le moteur audio. Aucun état de jeu ici : tout vient de
//! l'ECS, seules les voix kira en cours sont mémorisées (elles se recréent si on recharge).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_ecs::{Environment, LivingSky};
use se_sky::{SkyNow, THUNDER_RATE};
use serde::Serialize;

use crate::acoustics::{Hearing, Listener, Source};
use crate::components::{
    AudioEmitter, MusicTrigger, collect_acoustics, entity_pose, find_listener,
};
use crate::mixer::MixDirector;
use crate::music::{MUSIC_CONFIG_FILE, MusicChange, MusicConfig, MusicDirector};
use crate::{AudioEngine, AudioError, Bus, DeviceStatus, MixLevels, VoiceId, VoiceStats};

/// Compte rendu d'une mise à jour (journal, outils MCP, tests).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SpatialReport {
    /// Pièce de l'auditeur (`None` = dehors).
    pub listener_zone: Option<String>,
    /// Voix spatiales en cours (réelles et virtuelles).
    pub voices: usize,
    /// Phase 102 : voix virtuelles (au-delà du plafond ou inaudibles).
    pub virtual_voices: usize,
    /// État musical joué.
    pub music_state: Option<String>,
    /// Changement de musique survenu pendant cette mise à jour.
    pub music_change: Option<MusicChange>,
    /// Coups de tonnerre entendus pendant cette mise à jour (phase 159).
    pub thunders: usize,
    /// Problèmes rencontrés (composant invalide, son illisible…).
    pub warnings: Vec<String>,
}

struct ActiveVoice {
    id: VoiceId,
    sound: String,
    bus: Bus,
}

/// Pilote de l'audio spatial et de la musique dynamique pour un monde.
#[derive(Default)]
pub struct SpatialAudio {
    voices: BTreeMap<Entity, ActiveVoice>,
    /// Sons non bouclés déjà joués (rejoués si `playing` repasse à vrai ou si le son change).
    played_once: BTreeMap<Entity, String>,
    /// Révision de la console déjà appliquée (une console refusée n'est pas réessayée).
    mixer_revision: Option<u64>,
    monitor_age: f32,
    storm: Storm,
}

/// Tonnerre en route vers l'oreille (phase 159).
#[derive(Default)]
struct Storm {
    /// Horloge du ciel à la dernière mise à jour.
    clock: Option<f64>,
    /// Temps restant (s) avant chaque son, et ses échantillons.
    coming: Vec<(f32, Vec<f32>)>,
}

/// Coups de tonnerre en route au plus : au-delà, un orage accéléré ne serait qu'un bruit.
const MAX_THUNDERS: usize = 12;

/// Intervalle entre deux publications des mesures (s).
const MONITOR_SECS: f32 = 0.5;

/// Dernières mesures du son en cours de jeu : carte son, niveaux, voix (outil MCP
/// `audio_status`, éditeur).
#[derive(Resource, Debug, Clone, Serialize)]
pub struct AudioMonitor {
    /// État de la carte son ; `None` = moteur muet.
    pub device: Option<DeviceStatus>,
    /// Niveaux de la dernière demi-seconde.
    pub levels: MixLevels,
    /// Voix spatiales.
    pub voices: VoiceStats,
}

/// Source décrite par un émetteur et sa position.
#[must_use]
pub fn emitter_source(emitter: &AudioEmitter, position: glam::Vec3) -> Source {
    Source {
        position,
        volume: emitter.volume,
        min_distance: emitter.min_distance,
        max_distance: emitter.max_distance,
    }
}

/// Charge `assets/audio/music.toml` (s'il existe) dans la ressource [`MusicDirector`].
/// Une ressource déjà présente garde ses demandes en cours (rechargement à chaud).
///
/// # Errors
/// [`AudioError::Music`] si le fichier existe mais est invalide.
pub fn load_music_director(world: &mut World, assets: &Path) -> Result<bool, AudioError> {
    let path = assets.join(MUSIC_CONFIG_FILE);
    if !path.exists() {
        return Ok(false);
    }
    let config = MusicConfig::load(&path)?;
    if let Some(mut director) = world.get_resource_mut::<MusicDirector>() {
        director.set_config(config);
    } else {
        world.insert_resource(MusicDirector::new(config));
    }
    Ok(true)
}

/// Déclencheurs de musique proches de l'auditeur + avance du chef d'orchestre.
/// Ne touche pas au moteur audio : utilisable sur le serveur et dans les tests.
pub fn drive_music(
    world: &mut World,
    listener: &Listener,
    dt: f32,
    warnings: &mut Vec<String>,
) -> Option<MusicChange> {
    if !world.contains_resource::<MusicDirector>() {
        return None;
    }
    let mut fired = BTreeSet::new();
    let mut has_triggers = false;
    for e in world.iter_entities() {
        let Some(trigger) = e.get::<MusicTrigger>() else {
            continue;
        };
        has_triggers = true;
        if let Some((pos, _)) = entity_pose(&e)
            && pos.distance(listener.position) <= trigger.radius
        {
            fired.insert(trigger.state.clone());
        }
    }
    let mut director = world.get_resource_mut::<MusicDirector>()?;
    if has_triggers {
        director.activate();
    }
    for state in fired {
        if let Err(err) = director.trigger(&state) {
            warnings.push(format!("MusicTrigger : {err}"));
        }
    }
    director.update(dt)
}

/// Ce que l'auditeur du monde entend de chaque émetteur actif (sans carte son).
#[must_use]
pub fn hear_all(world: &World) -> Vec<(Entity, Hearing)> {
    let listener = find_listener(world);
    let (acoustics, _) = collect_acoustics(world);
    world
        .iter_entities()
        .filter_map(|e| {
            let emitter = e.get::<AudioEmitter>()?;
            let (pos, _) = entity_pose(&e)?;
            Some((
                e.id(),
                acoustics.hear(&listener, &emitter_source(emitter, pos)),
            ))
        })
        .collect()
}

impl SpatialAudio {
    /// Pilote vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Voix associée à une entité émettrice.
    #[must_use]
    pub fn voice_of(&self, entity: Entity) -> Option<VoiceId> {
        self.voices.get(&entity).map(|v| v.id)
    }

    /// Une mise à jour : sources, réverbération de la pièce, musique dynamique.
    /// `assets` sert à résoudre les chemins des sons ; `dt` en secondes.
    pub fn sync(
        &mut self,
        world: &mut World,
        engine: &mut AudioEngine,
        assets: &Path,
        dt: f32,
    ) -> SpatialReport {
        let listener = find_listener(world);
        let (acoustics, mut warnings) = collect_acoustics(world);
        let ambience = acoustics.ambience(listener.position);
        engine.set_ambience(ambience.reverb);

        let mut wanted = BTreeMap::new();
        for e in world.iter_entities() {
            let (Some(emitter), Some((pos, _))) = (e.get::<AudioEmitter>(), entity_pose(&e)) else {
                continue;
            };
            if !emitter.playing {
                self.played_once.remove(&e.id());
                continue;
            }
            let bus = match engine.bus(&emitter.bus) {
                Ok(bus) => bus,
                Err(err) => {
                    warnings.push(format!("AudioEmitter {:?} : {err}", e.id()));
                    continue;
                }
            };
            let hearing = acoustics.hear(&listener, &emitter_source(emitter, pos));
            wanted.insert(e.id(), (emitter.clone(), bus, hearing));
        }

        // Voix devenues inutiles : entité supprimée, source coupée, son ou bus changé.
        let stale: Vec<Entity> = self
            .voices
            .iter()
            .filter(|(entity, v)| {
                wanted
                    .get(*entity)
                    .is_none_or(|(em, bus, _)| em.sound != v.sound || *bus != v.bus)
                    || engine.voice_finished(v.id)
            })
            .map(|(e, _)| *e)
            .collect();
        for entity in stale {
            if let Some(v) = self.voices.remove(&entity) {
                engine.stop_voice(v.id);
            }
        }
        self.played_once.retain(|e, _| wanted.contains_key(e));

        for (entity, (emitter, bus, hearing)) in wanted {
            if let Some(v) = self.voices.get(&entity) {
                engine.update_voice(v.id, &hearing);
                engine.set_voice_pitch(v.id, emitter.pitch);
                continue;
            }
            if !emitter.looping
                && self
                    .played_once
                    .get(&entity)
                    .is_some_and(|s| *s == emitter.sound)
            {
                continue;
            }
            match engine.play_spatial(
                bus,
                se_core::asset_path(assets, &emitter.sound),
                emitter.looping,
                &hearing,
            ) {
                Ok(id) => {
                    engine.set_voice_pitch(id, emitter.pitch);
                    self.voices.insert(
                        entity,
                        ActiveVoice {
                            id,
                            sound: emitter.sound.clone(),
                            bus,
                        },
                    );
                    if !emitter.looping {
                        self.played_once.insert(entity, emitter.sound.clone());
                    }
                }
                Err(err) => {
                    warnings.push(format!("AudioEmitter {entity:?} : {err}"));
                    // Ne pas réessayer à chaque image un son illisible.
                    self.played_once.insert(entity, emitter.sound.clone());
                }
            }
        }

        // Phase 102 : seules les voix les plus audibles sont réellement mixées.
        engine.rebalance(dt);
        let sheltered = if ambience.zone.is_some() { 0.35 } else { 1.0 };
        let thunders = self.thunder(world, engine, (listener.position, sheltered), dt);

        let music_change = drive_music(world, &listener, dt, &mut warnings);
        if let Some(change) = &music_change {
            let path =
                (!change.track.is_empty()).then(|| se_core::asset_path(assets, &change.track));
            if let Err(err) = engine.crossfade_music(path.as_deref(), change.fade_secs) {
                warnings.push(format!("musique « {} » : {err}", change.state));
            }
        }

        warnings.extend(self.sync_mix(world, engine, dt));

        SpatialReport {
            listener_zone: ambience.zone,
            voices: engine.voice_count(),
            virtual_voices: engine.voice_stats().virtual_voices,
            music_state: world
                .get_resource::<MusicDirector>()
                .and_then(|d| d.current().map(str::to_owned)),
            music_change,
            thunders,
            warnings,
        }
    }

    /// Tonnerre du ciel vivant : chaque éclair s'entend après le temps que met le son à venir.
    /// Renvoie le nombre de coups partis pendant cette mise à jour.
    fn thunder(
        &mut self,
        world: &mut World,
        engine: &mut AudioEngine,
        (ear, loudness): (glam::Vec3, f32),
        dt: f32,
    ) -> usize {
        let storm = &mut self.storm;
        let mut query = world.query::<(&LivingSky, &Environment)>();
        let Some((sky, env)) = query.iter(world).next() else {
            *storm = Storm::default();
            return 0;
        };
        let speed = f64::from(sky.speed.max(0.01));
        // Un saut dans le temps (partie chargée, ciel réglé) ne rejoue pas l'orage manqué.
        if let Some(before) = storm.clock
            && (0.0..=2.0 * speed).contains(&(sky.clock - before))
            && sky.clock > before
        {
            for strike in SkyNow::new(sky, env).strikes(before, sky.clock) {
                if storm.coming.len() >= MAX_THUNDERS {
                    break;
                }
                if let Some(heard) = strike.thunder(ear, sky.temperature) {
                    let since = ((sky.clock - strike.at) / speed) as f32;
                    storm.coming.push((heard.delay - since + dt, heard.samples));
                }
            }
        }
        storm.clock = Some(sky.clock);
        let mut started = 0;
        storm.coming.retain_mut(|(left, samples)| {
            *left -= dt;
            if *left > 0.0 {
                return true;
            }
            for s in samples.iter_mut() {
                *s *= loudness;
            }
            // Trop de sons à la fois : ce coup se perd dans les autres.
            if engine
                .play_pcm(Bus::Ambience, samples, THUNDER_RATE)
                .is_ok()
            {
                started += 1;
            }
            false
        });
        started
    }

    /// Applique la console du projet si elle a changé : à faire avant de jouer un son sur un
    /// de ses bus. Renvoie les problèmes.
    pub fn sync_console(&mut self, world: &World, engine: &mut AudioEngine) -> Vec<String> {
        let Some(director) = world.get_resource::<MixDirector>() else {
            return Vec::new();
        };
        // Le numéro évite de réessayer à chaque image une console refusée.
        let seen = self.mixer_revision.replace(director.revision());
        if seen == Some(director.revision()) || engine.mixer() == director.config() {
            return Vec::new();
        }
        engine
            .set_mixer(director.config())
            .err()
            .map(|e| e.to_string())
            .into_iter()
            .collect()
    }

    /// Mixage seulement (phase 128) : applique le mixage demandé dans le monde et publie les
    /// mesures ([`AudioMonitor`]). Fait aussi partie de [`Self::sync`]. Renvoie les problèmes.
    pub fn sync_mix(
        &mut self,
        world: &mut World,
        engine: &mut AudioEngine,
        dt: f32,
    ) -> Vec<String> {
        let mut warnings = self.sync_console(world, engine);
        if let Some(director) = world.get_resource::<MixDirector>() {
            let music = world
                .get_resource::<MusicDirector>()
                .and_then(MusicDirector::current);
            if let Some((mix, fade)) = director.desired(music)
                && engine.mix() != mix
                && let Err(err) = engine.set_mix(mix, Some(fade))
            {
                warnings.push(err.to_string());
            }
        }
        self.monitor_age += dt;
        if self.monitor_age >= MONITOR_SECS || !world.contains_resource::<AudioMonitor>() {
            self.monitor_age = 0.0;
            world.insert_resource(AudioMonitor {
                device: engine.device_status(),
                levels: engine.take_levels(),
                voices: engine.voice_stats(),
            });
        }
        warnings
    }

    /// `true` si des voix placées dans le monde sont en cours.
    #[must_use]
    pub fn has_voices(&self) -> bool {
        !self.voices.is_empty()
    }

    /// Arrête toutes les voix (changement de scène, arrêt du jeu).
    pub fn stop_all(&mut self, engine: &mut AudioEngine) {
        for (_, v) in std::mem::take(&mut self.voices) {
            engine.stop_voice(v.id);
        }
        self.played_once.clear();
    }
}
