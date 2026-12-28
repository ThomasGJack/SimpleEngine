//! Boucle de l'audio spatial : lit le monde ECS (auditeur, sources, pièces, obstacles,
//! déclencheurs de musique) et règle le moteur audio. Aucun état de jeu ici : tout vient de
//! l'ECS, seules les voix kira en cours sont mémorisées (elles se recréent si on recharge).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use web_time::Instant;

use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::{EntityRef, World};
use se_ecs::{Environment, LivingSky};
use se_sky::{SkyNow, THUNDER_RATE};
use serde::Serialize;

use glam::{DVec3, Vec3};
use se_ecs::{Transform3d, local_origin, root_of};

use crate::acoustics::{Acoustics, Ambience, HearOptions, Hearing, Listener, Source};
use crate::components::{
    AudioEmitter, MusicTrigger, entity_pose_from, holders, local_listener, refresh_acoustics_from,
};
use crate::contact::{self, ContactVoices, WorldSounds};
use crate::horn::{self, Honk, Horn, HornDrive, HornVoices};
use crate::mixer::MixDirector;
use crate::motor::{EngineDrive, EngineVoices, MotorState, heard};
use crate::music::{MUSIC_CONFIG_FILE, MusicChange, MusicConfig, MusicDirector};
use crate::propagation::{Detour, count_detour};
use crate::{
    AudioEngine, AudioError, Bus, DeviceStatus, Listening, MixLevels, VoiceId, VoiceStats,
};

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
    looping: bool,
    distance: f32,
}

/// Dernier passage trouvé autour des murs pour une source.
struct KnownDetour {
    source: Vec3,
    ear: Vec3,
    /// Version des murs, et image du calcul.
    walls: u64,
    frame: u64,
    detour: Option<Detour>,
}

/// Passages recalculés au plus par mise à jour : les plus anciens d'abord.
const DETOURS_PER_UPDATE: usize = 6;
/// Points explorés par mise à jour : au-delà, les passages déjà connus attendent la suivante.
const STEPS_PER_UPDATE: usize = 120;
/// Déplacement à partir duquel un passage est à revoir (m).
const DETOUR_MOVE: f32 = 0.25;
/// Sources les plus proches qui ont droit à leurs premiers échos.
const ECHO_SOURCES: usize = 4;
const ECHOES: usize = 4;
/// Distance (m) sous laquelle un avertisseur silencieux est accordé d'avance.
const PREPARED: f32 = 400.0;
/// La pièce est mesurée de nouveau après ce déplacement (m), au plus à cet intervalle (s).
const ROOM_MOVE: f32 = 0.5;
const ROOM_SECS: f32 = 0.2;
/// Lissage de la vitesse des sources (s), et vitesse au-delà de laquelle c'est une
/// téléportation (m/s).
const MOTION_SECS: f32 = 0.08;
const TELEPORT_SPEED: f32 = 400.0;

/// Pilote de l'audio spatial et de la musique dynamique pour un monde.
#[derive(Default)]
pub struct SpatialAudio {
    voices: BTreeMap<Entity, ActiveVoice>,
    /// Sons non bouclés déjà joués (rejoués si `playing` repasse à vrai ou si le son change).
    played_once: BTreeMap<Entity, String>,
    /// Sons illisibles : pas de nouvel essai avant que la source change ou soit coupée.
    refused: BTreeMap<Entity, String>,
    /// Révision de la console déjà appliquée (une console refusée n'est pas réessayée).
    mixer_revision: Option<u64>,
    monitor_age: f32,
    storm: Storm,
    /// Murs de la dernière mise à jour : rien n'est refait s'ils n'ont pas bougé.
    acoustics: Acoustics,
    /// Point du monde d'où les positions sont mesurées ([`local_origin`]).
    origin: DVec3,
    walls: u64,
    frame: u64,
    /// Points explorés depuis le début de la mise à jour.
    detour_steps: usize,
    detours: BTreeMap<Entity, KnownDetour>,
    /// Dernière position et vitesse lissée de chaque source (effet Doppler).
    motions: BTreeMap<Entity, (Vec3, Vec3)>,
    /// Pièce mesurée : endroit, version des murs, âge.
    room: Option<(Ambience, Vec3, u64)>,
    room_age: f32,
    /// Chocs, frottements et pas (phase 130).
    contacts: ContactVoices,
    /// Moteurs calculés en direct.
    engines: EngineVoices,
    /// Avertisseurs calculés en direct (phase 227).
    horns: HornVoices,
    /// Oreille imposée, à la place de l'auditeur du monde.
    ear: Option<Listener>,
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
    /// Choix d'écoute du joueur, et si le son en relief du casque est en service.
    pub listening: Listening,
    /// Voir [`AudioEngine::is_binaural`].
    pub binaural: bool,
}

/// Écoute choisie par le joueur (casque, enceintes, automatique), posée par un script, l'IA ou
/// un menu d'options ; appliquée à la prochaine mise à jour du son.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListeningChoice(pub Listening);

/// Source décrite par un émetteur et sa position.
#[must_use]
pub fn emitter_source(emitter: &AudioEmitter, position: glam::Vec3) -> Source {
    Source {
        position,
        volume: emitter.volume,
        min_distance: emitter.min_distance,
        max_distance: emitter.max_distance,
        velocity: glam::Vec3::ZERO,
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
    listener: DVec3,
    dt: f32,
    warnings: &mut Vec<String>,
) -> Option<MusicChange> {
    if !world.contains_resource::<MusicDirector>() {
        return None;
    }
    let mut fired = BTreeSet::new();
    let mut has_triggers = false;
    for e in holders::<MusicTrigger>(world) {
        let Some(trigger) = e.get::<MusicTrigger>() else {
            continue;
        };
        has_triggers = true;
        if let Some((pos, _)) = entity_pose_from(&e, listener)
            && pos.length() <= trigger.radius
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
    let (origin, ear, listener) = local_listener(world);
    let mut acoustics = Acoustics::default();
    let _ = refresh_acoustics_from(world, &mut acoustics, origin);
    let mut heard: Vec<_> = holders::<AudioEmitter>(world)
        .iter()
        .filter_map(|e| {
            let emitter = e.get::<AudioEmitter>()?;
            let (pos, _) = entity_pose_from(e, origin)?;
            let options = HearOptions {
                ignore: [Some(e.id()), ear].map(|e| e.map(|e| root_of(world, e))),
                ..HearOptions::default()
            };
            let source = emitter_source(emitter, pos);
            Some((e.id(), acoustics.hear_with(&listener, &source, &options)))
        })
        .collect();
    heard.sort_by_key(|(e, _)| *e);
    heard
}

impl SpatialAudio {
    /// Pilote vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Écoute depuis `ear` au lieu de l'auditeur du monde (enregistrement à un endroit donné).
    pub fn listen_from(&mut self, ear: Option<Listener>) {
        self.ear = ear;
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
        let start = Instant::now();
        let report = self.sync_sounds(world, engine, assets, dt);
        let silent = engine.voice_stats().virtual_voices;
        let eased = (silent > 0).then(|| {
            format!("sons trop nombreux ou trop faibles, suivis sans être joués : {silent}")
        });
        se_detail::announce(world, "sound", "son", start.elapsed(), eased);
        report
    }

    fn sync_sounds(
        &mut self,
        world: &mut World,
        engine: &mut AudioEngine,
        assets: &Path,
        dt: f32,
    ) -> SpatialReport {
        let (origin, ear, listener) = match self.ear {
            Some(listener) => {
                let at = listener.position.as_dvec3();
                let origin = local_origin(at);
                let position = (at - origin).as_vec3();
                (
                    origin,
                    None,
                    Listener {
                        position,
                        ..listener
                    },
                )
            }
            None => local_listener(world),
        };
        self.measure_from(origin);
        let before = self.acoustics.revision();
        let mut warnings = refresh_acoustics_from(world, &mut self.acoustics, origin);
        if self.acoustics.revision() != before {
            self.walls += 1;
        }
        self.frame += 1;
        self.detour_steps = 0;
        let ambience = self.measure_room(listener.position, dt);
        engine.set_room(&ambience);

        let mut sources = Vec::new();
        for e in holders::<AudioEmitter>(world) {
            let (Some(emitter), Some((pos, _))) =
                (e.get::<AudioEmitter>(), entity_pose_from(&e, origin))
            else {
                continue;
            };
            if !emitter.playing {
                self.played_once.remove(&e.id());
                self.refused.remove(&e.id());
                continue;
            }
            match engine.bus(&emitter.bus) {
                Ok(bus) => sources.push((e.id(), emitter.clone(), bus, pos)),
                Err(err) => warnings.push(format!("AudioEmitter {:?} : {err}", e.id())),
            }
        }
        // Les plus proches d'abord : elles seules ont leurs premiers échos.
        let away = |p: Vec3| p.distance_squared(listener.position);
        sources.sort_by(|a, b| away(a.3).total_cmp(&away(b.3)).then(a.0.cmp(&b.0)));
        let refresh_before = self.oldest_detours();
        let running = self.engine_sources(world, (origin, ear, &listener), refresh_before, dt);
        let horns = self.horn_sources(
            world,
            (origin, ear, &listener),
            (refresh_before, engine.is_offline()),
            dt,
        );
        let mut wanted = BTreeMap::new();
        for (rank, (entity, emitter, bus, pos)) in sources.into_iter().enumerate() {
            let options = HearOptions {
                reflections: if rank < ECHO_SOURCES { ECHOES } else { 0 },
                ignore: [Some(entity), ear].map(|e| e.map(|e| root_of(world, e))),
                ..HearOptions::default()
            };
            let source = Source {
                velocity: self.follow(entity, pos, dt),
                ..emitter_source(&emitter, pos)
            };
            let hearing = self.hear(entity, &listener, &source, &options, refresh_before);
            wanted.insert(entity, (emitter, bus, hearing));
        }
        let used =
            |e: &Entity| wanted.contains_key(e) || running.contains_key(e) || horns.contains_key(e);
        self.detours.retain(|e, _| used(e));
        self.motions.retain(|e, _| used(e));
        self.sync_engines(engine, running, dt, &mut warnings);
        self.sync_horns(engine, horns, dt, &mut warnings);

        // Voix devenues inutiles : entité supprimée, source coupée, son, bus ou boucle changé.
        let stale: Vec<Entity> = self
            .voices
            .iter()
            .filter(|(entity, v)| {
                wanted.get(*entity).is_none_or(|(em, bus, _)| {
                    em.sound != v.sound || *bus != v.bus || em.looping != v.looping
                }) || engine.voice_finished(v.id)
            })
            .map(|(e, _)| *e)
            .collect();
        for entity in stale {
            if let Some(v) = self.voices.remove(&entity) {
                engine.stop_voice(v.id);
            }
        }
        self.played_once.retain(|e, _| wanted.contains_key(e));
        self.refused
            .retain(|e, sound| wanted.get(e).is_some_and(|(em, _, _)| em.sound == *sound));

        for (entity, (emitter, bus, hearing)) in wanted {
            if let Some(v) = self.voices.get_mut(&entity) {
                // Trop vite pour être un mouvement : téléportation, sans effet Doppler.
                let moved = (hearing.distance - v.distance).abs();
                let jump = moved > 2.0 + 300.0 * dt;
                v.distance = hearing.distance;
                engine.move_voice(v.id, &hearing, dt, jump);
                engine.set_voice_pitch(v.id, emitter.pitch);
                continue;
            }
            if self.refused.contains_key(&entity) {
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
                            looping: emitter.looping,
                            distance: hearing.distance,
                        },
                    );
                    if !emitter.looping {
                        self.played_once.insert(entity, emitter.sound.clone());
                    }
                }
                Err(err) => {
                    warnings.push(format!("AudioEmitter {entity:?} : {err}"));
                    self.refused.insert(entity, emitter.sound.clone());
                }
            }
        }

        let (sounds, rubs) = world
            .get_resource_mut::<WorldSounds>()
            .map(|mut s| (s.take(), s.rubs().to_vec()))
            .unwrap_or_default();
        if (!sounds.is_empty() || !rubs.is_empty() || !self.contacts.is_empty())
            && let Some(library) = contact::library(world)
        {
            warnings.extend(self.contacts.sync(
                engine,
                library,
                &self.acoustics,
                &listener,
                (sounds, &rubs),
                dt,
            ));
        }

        // Phase 102 : seules les voix les plus audibles sont réellement mixées.
        engine.rebalance(dt);
        let sheltered = if ambience.zone.is_some() { 0.35 } else { 1.0 };
        let thunders = self.thunder(world, engine, (listener.position, sheltered), dt);

        let music_change = drive_music(
            world,
            origin + listener.position.as_dvec3(),
            dt,
            &mut warnings,
        );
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

    /// Moteurs du monde, et ce que l'auditeur en reçoit.
    fn engine_sources(
        &mut self,
        world: &World,
        (origin, ear, listener): (DVec3, Option<Entity>, &Listener),
        refresh_before: u64,
        dt: f32,
    ) -> BTreeMap<Entity, (EngineDrive, MotorState, Hearing)> {
        let mut out = BTreeMap::new();
        for e in holders::<EngineDrive>(world) {
            let (Some(drive), Some(t)) = (e.get::<EngineDrive>(), e.get::<Transform3d>()) else {
                continue;
            };
            // À l'arrêt, moteur coupé : rien à entendre.
            if !drive.running && drive.speed < 0.3 {
                continue;
            }
            let position = t.seen_from(origin).translation;
            let velocity = self.follow(e.id(), position, dt);
            let (source, state) = heard(drive, position, t.quat(), velocity, listener.position);
            let options = HearOptions {
                ignore: [Some(e.id()), ear].map(|e| e.map(|e| root_of(world, e))),
                reflections: 0,
                ..HearOptions::default()
            };
            let hearing = self.hear(e.id(), listener, &source, &options, refresh_before);
            out.insert(e.id(), (drive.clone(), state, hearing));
        }
        out
    }

    /// Lance, suit et arrête les voix des moteurs.
    fn sync_engines(
        &mut self,
        engine: &mut AudioEngine,
        mut running: BTreeMap<Entity, (EngineDrive, MotorState, Hearing)>,
        dt: f32,
        warnings: &mut Vec<String>,
    ) {
        let distances: Vec<(Entity, f32)> =
            running.iter().map(|(e, r)| (*e, r.2.distance)).collect();
        let nearest = self.engines.nearest(&distances);
        running.retain(|e, _| nearest.contains(e));
        self.engines.voices.retain(|e, v| {
            let keep = running
                .get(e)
                .is_some_and(|(d, _, h)| v.plays(&d.design, h.distance));
            if !keep {
                engine.stop_voice(v.id);
            }
            keep
        });
        for (entity, (drive, state, hearing)) in running {
            if let Some(v) = self.engines.voices.get_mut(&entity) {
                let jump = (hearing.distance - v.distance).abs() > 2.0 + 300.0 * dt;
                v.distance = hearing.distance;
                v.shared.set(state);
                engine.move_voice(v.id, &hearing, dt, jump);
                continue;
            }
            let synth = self.engines.synth(&drive.design);
            let coarse = EngineVoices::coarse(hearing.distance);
            match engine.place_motor(Bus::Effects, synth, (state, coarse), &hearing) {
                Ok((id, shared)) => {
                    self.engines
                        .add(entity, id, shared, &drive, (hearing.distance, coarse));
                }
                Err(err) => warnings.push(format!("moteur {entity:?} : {err}")),
            }
        }
    }

    /// Avertisseurs qui sonnent ou dont la traîne s'entend encore, et ce que l'auditeur en reçoit.
    fn horn_sources(
        &mut self,
        world: &World,
        (origin, ear, listener): (DVec3, Option<Entity>, &Listener),
        (refresh_before, wait): (u64, bool),
        dt: f32,
    ) -> BTreeMap<Entity, (Honk, Hearing)> {
        let mut honks = BTreeMap::new();
        let mut add = |e: &EntityRef<'_>, design: &Horn, held: bool| {
            if let Some((position, _)) = entity_pose_from(e, origin) {
                let honk = Honk {
                    design: design.safe(),
                    held,
                    position,
                    velocity: Vec3::ZERO,
                };
                honks.insert(e.id(), honk);
            }
        };
        for e in holders::<Horn>(world) {
            if let (Some(horn), None) = (e.get::<Horn>(), e.get::<HornDrive>()) {
                add(&e, horn, horn.sounding);
            }
        }
        for e in holders::<HornDrive>(world) {
            if let Some(drive) = e.get::<HornDrive>() {
                add(&e, &drive.design, drive.held);
            }
        }
        let mut out = BTreeMap::new();
        for (entity, mut honk) in honks {
            if !honk.held && !self.horns.lingers(entity) {
                // Assez près pour qu'on l'entende bientôt : accordé d'avance.
                if honk.position.distance(listener.position) < PREPARED {
                    self.horns.prepare(&honk.design);
                }
                continue;
            }
            // Le moteur du même véhicule a peut-être déjà fait suivre sa position.
            honk.velocity = match self.motions.get(&entity) {
                Some((at, velocity)) if *at == honk.position => *velocity,
                _ => self.follow(entity, honk.position, dt),
            };
            let Some(level) = self.horns.level_db(&honk.design, wait) else {
                continue;
            };
            let options = HearOptions {
                ignore: [Some(entity), ear].map(|e| e.map(|e| root_of(world, e))),
                reflections: ECHOES,
                ..HearOptions::default()
            };
            let source = horn::source(&honk, level);
            let hearing = self.hear(entity, listener, &source, &options, refresh_before);
            out.insert(entity, (honk, hearing));
        }
        out
    }

    /// Lance, relâche et arrête les voix des avertisseurs.
    fn sync_horns(
        &mut self,
        engine: &mut AudioEngine,
        mut honks: BTreeMap<Entity, (Honk, Hearing)>,
        dt: f32,
        warnings: &mut Vec<String>,
    ) {
        let distances: Vec<(Entity, f32)> = honks.iter().map(|(e, h)| (*e, h.1.distance)).collect();
        let nearest = self.horns.nearest(&distances);
        honks.retain(|e, _| nearest.contains(e));
        self.horns.voices.retain(|e, v| {
            let keep = honks.get(e).is_some_and(|(h, _)| v.plays(&h.design));
            if !keep {
                engine.stop_voice(v.id);
            }
            keep
        });
        for (entity, (honk, hearing)) in honks {
            let state = (honk.held, honk.design.volume);
            if let Some(v) = self.horns.voices.get_mut(&entity) {
                let jump = (hearing.distance - v.distance).abs() > 2.0 + 300.0 * dt;
                v.distance = hearing.distance;
                v.shared.set(state.0, state.1);
                engine.move_voice(v.id, &hearing, dt, jump);
                continue;
            }
            if !honk.held {
                continue;
            }
            let Some(synth) = self.horns.synth(&honk.design, true) else {
                continue;
            };
            match engine.place_horn(Bus::Effects, synth, state, &hearing) {
                Ok(voice) => {
                    self.horns
                        .add(entity, voice, &honk.design, hearing.distance);
                }
                Err(err) => warnings.push(format!("avertisseur {entity:?} : {err}")),
            }
        }
    }

    /// Change le point d'où tout est mesuré : ce qui est gardé d'une image à l'autre suit.
    fn measure_from(&mut self, origin: DVec3) {
        if origin == self.origin {
            return;
        }
        let shift = (self.origin - origin).as_vec3();
        for (position, _) in self.motions.values_mut() {
            *position += shift;
        }
        self.detours.clear();
        self.room = None;
        self.origin = origin;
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
        // L'horloge d'un joueur recule d'un rien quand elle se recale sur le serveur : ce qui a
        // déjà été entendu ne l'est pas deux fois.
        storm.clock = Some(match storm.clock {
            Some(before) if (0.0..=2.0 * speed).contains(&(before - sky.clock)) => before,
            _ => sky.clock,
        });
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

    /// Réverbération autour de l'auditeur ; les murs ne sont sondés que s'il a bougé.
    fn measure_room(&mut self, ear: Vec3, dt: f32) -> Ambience {
        self.room_age += dt;
        let calculated = self
            .acoustics
            .zone_at(ear)
            .is_none_or(|z| z.reverb.is_none());
        if calculated && let Some((ambience, at, walls)) = &self.room {
            let zone = self.acoustics.zone_at(ear).map(|z| &z.name);
            let fresh = *walls == self.walls && at.distance(ear) < ROOM_MOVE;
            if ambience.zone.as_ref() == zone && (fresh || self.room_age < ROOM_SECS) {
                return ambience.clone();
            }
        }
        self.room_age = 0.0;
        let ambience = self.acoustics.ambience(ear);
        self.room = calculated.then(|| (ambience.clone(), ear, self.walls));
        ambience
    }

    /// Vitesse d'une source, d'après ses positions successives.
    fn follow(&mut self, entity: Entity, position: Vec3, dt: f32) -> Vec3 {
        let (last, speed) = self
            .motions
            .get(&entity)
            .copied()
            .unwrap_or((position, Vec3::ZERO));
        let measured = (position - last) / dt.max(1e-3);
        let speed = if measured.length() > TELEPORT_SPEED {
            Vec3::ZERO
        } else {
            // Un pas de simulation tombe tantôt avant, tantôt après l'image : on lisse.
            speed.lerp(measured, 1.0 - (-dt / MOTION_SECS).exp())
        };
        self.motions.insert(entity, (position, speed));
        speed
    }

    /// Image avant laquelle un passage est à revoir : les plus anciens passent d'abord.
    fn oldest_detours(&self) -> u64 {
        let mut frames: Vec<u64> = self.detours.values().map(|d| d.frame).collect();
        if frames.len() <= DETOURS_PER_UPDATE {
            return u64::MAX;
        }
        *frames.select_nth_unstable(DETOURS_PER_UPDATE - 1).1
    }

    /// Ce qu'on entend d'une source, en gardant d'une image à l'autre le passage trouvé
    /// autour des murs.
    fn hear(
        &mut self,
        entity: Entity,
        listener: &Listener,
        source: &Source,
        options: &HearOptions,
        refresh_before: u64,
    ) -> Hearing {
        let Self {
            acoustics,
            detours,
            walls,
            frame,
            detour_steps,
            ..
        } = self;
        acoustics.hear_by(listener, source, options, |crossing| {
            if crossing.obstacles == 0 || listener.flat {
                return None;
            }
            let ear = listener.position;
            if let Some(known) = detours.get(&entity) {
                let still = known.walls == *walls
                    && known.source.distance(source.position) < DETOUR_MOVE
                    && known.ear.distance(ear) < DETOUR_MOVE;
                if still || known.frame > refresh_before || *detour_steps >= STEPS_PER_UPDATE {
                    return known.detour;
                }
            }
            let detour = count_detour(
                acoustics,
                source.position,
                ear,
                source.max_distance,
                &options.ignore,
                detour_steps,
            );
            detours.insert(
                entity,
                KnownDetour {
                    source: source.position,
                    ear,
                    walls: *walls,
                    frame: *frame,
                    detour,
                },
            );
            detour
        })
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
        if let Some(ListeningChoice(choice)) = world.get_resource().copied()
            && engine.listening() != choice
        {
            engine.set_listening(choice);
        }
        self.monitor_age += dt;
        if self.monitor_age >= MONITOR_SECS || !world.contains_resource::<AudioMonitor>() {
            self.monitor_age = 0.0;
            engine.update_listening();
            world.insert_resource(AudioMonitor {
                device: engine.device_status(),
                levels: engine.take_levels(),
                voices: engine.voice_stats(),
                listening: engine.listening(),
                binaural: engine.is_binaural(),
            });
        }
        warnings
    }

    /// `true` si des voix placées dans le monde sont en cours.
    #[must_use]
    pub fn has_voices(&self) -> bool {
        !self.voices.is_empty()
            || !self.contacts.is_empty()
            || !self.engines.voices.is_empty()
            || !self.horns.voices.is_empty()
    }

    /// Arrête toutes les voix (changement de scène, arrêt du jeu).
    pub fn stop_all(&mut self, engine: &mut AudioEngine) {
        for (_, v) in std::mem::take(&mut self.voices) {
            engine.stop_voice(v.id);
        }
        self.contacts.stop_all(engine);
        for (_, v) in std::mem::take(&mut self.engines.voices) {
            engine.stop_voice(v.id);
        }
        for (_, v) in std::mem::take(&mut self.horns.voices) {
            engine.stop_voice(v.id);
        }
        self.played_once.clear();
        self.refused.clear();
        self.detours.clear();
        self.motions.clear();
    }
}
