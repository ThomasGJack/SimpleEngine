use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[cfg(feature = "device")]
use kira::DefaultBackend;
use kira::backend::mock::{MockBackend, MockBackendSettings};
use std::time::Duration;

use kira::effect::filter::{FilterBuilder, FilterHandle, FilterMode};
use kira::effect::reverb::{ReverbBuilder, ReverbHandle};
use kira::sound::FromFileError;
use kira::sound::PlaybackState;
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle};
use kira::sound::streaming::{StreamingSoundData, StreamingSoundHandle};
use kira::track::{SendTrackBuilder, SendTrackHandle, TrackBuilder, TrackHandle};
use kira::{AudioManager, AudioManagerSettings, Decibels, Mix, Panning, PlaybackRate, Tween};

use crate::AudioError;
use crate::acoustics::{Hearing, ReverbParams, reverb_preset};

/// Bus de mixage. Chaque bus a son propre volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Bus {
    /// Musique (une seule piste à la fois, en boucle).
    Music,
    /// Effets du jeu (rebonds, impacts…).
    Effects,
    /// Sons d'interface (navigation, validation).
    Ui,
}

impl Bus {
    /// Tous les bus, dans l'ordre.
    pub const ALL: [Bus; 3] = [Bus::Music, Bus::Effects, Bus::Ui];

    /// Nom texte du bus (`music`, `effects`, `ui`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Bus::Music => "music",
            Bus::Effects => "effects",
            Bus::Ui => "ui",
        }
    }

    fn index(self) -> usize {
        match self {
            Bus::Music => 0,
            Bus::Effects => 1,
            Bus::Ui => 2,
        }
    }
}

impl FromStr for Bus {
    type Err = AudioError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "music" => Ok(Bus::Music),
            "effects" => Ok(Bus::Effects),
            "ui" => Ok(Bus::Ui),
            other => Err(AudioError::UnknownBus {
                name: other.to_owned(),
            }),
        }
    }
}

/// Où part le son.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioOutput {
    /// Vraie carte son (cpal).
    Device,
    /// Moteur muet (serveur, tests, PC sans sortie audio) : tout fonctionne, rien n'est entendu.
    Silent,
}

/// Le gestionnaire kira dépend du backend ; on garde l'un ou l'autre.
enum Manager {
    #[cfg(feature = "device")]
    Device(Box<AudioManager<DefaultBackend>>),
    Silent(Box<AudioManager<MockBackend>>),
}

impl Manager {
    fn main_track(&mut self) -> &mut kira::track::MainTrackHandle {
        match self {
            #[cfg(feature = "device")]
            Manager::Device(m) => m.main_track(),
            Manager::Silent(m) => m.main_track(),
        }
    }

    fn add_sub_track(&mut self, builder: TrackBuilder) -> Result<TrackHandle, AudioError> {
        match self {
            #[cfg(feature = "device")]
            Manager::Device(m) => m.add_sub_track(builder),
            Manager::Silent(m) => m.add_sub_track(builder),
        }
        .map_err(|e| AudioError::Limit(e.to_string()))
    }

    fn add_send_track(&mut self, builder: SendTrackBuilder) -> Result<SendTrackHandle, AudioError> {
        match self {
            #[cfg(feature = "device")]
            Manager::Device(m) => m.add_send_track(builder),
            Manager::Silent(m) => m.add_send_track(builder),
        }
        .map_err(|e| AudioError::Limit(e.to_string()))
    }
}

/// Identifiant d'une voix spatiale (un son placé dans le monde).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VoiceId(pub u64);

/// Phase 102 : voix réellement jouées au plus (les autres sont virtuelles).
pub const DEFAULT_MAX_REAL_VOICES: usize = 48;
/// En dessous de ce volume, une voix n'est jamais jouée réellement (inaudible).
const AUDIBLE_GAIN: f32 = 0.001;
/// Avantage d'une voix déjà jouée sur une voix virtuelle (évite les bascules incessantes).
const KEEP_BONUS: f32 = 1.25;

/// Partie kira d'une voix réellement jouée : son propre sous-bus (filtre passe-bas + envoi
/// vers la réverbération).
struct RealVoice {
    track: TrackHandle,
    filter: FilterHandle,
    sound: StaticSoundHandle,
}

/// Une voix spatiale. Phase 102 : au-delà de [`AudioEngine::max_real_voices`], les voix les
/// moins audibles deviennent virtuelles : plus de sous-bus ni de mixage, seule leur
/// position de lecture avance ; elles reprennent au bon endroit quand elles redeviennent
/// parmi les plus audibles.
struct Voice {
    bus: Bus,
    data: StaticSoundData,
    looping: bool,
    hearing: Hearing,
    real: Option<RealVoice>,
    /// Position de lecture (s) tant que la voix est virtuelle.
    position: f64,
    /// Son non bouclé terminé pendant qu'il était virtuel.
    finished: bool,
    /// Vitesse de lecture (1 = normale).
    pitch: f32,
}

/// Musique en cours : décodée en flux (phase 102) ou en mémoire.
enum MusicHandle {
    Streaming(StreamingSoundHandle<FromFileError>),
    Static(StaticSoundHandle),
}

impl MusicHandle {
    fn stop(&mut self, tween: Tween) {
        match self {
            Self::Streaming(h) => h.stop(tween),
            Self::Static(h) => h.stop(tween),
        }
    }
}

/// Compteurs des voix (MCP, éditeur, bancs).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct VoiceStats {
    /// Voix spatiales (réelles + virtuelles).
    pub voices: usize,
    /// Voix réellement mixées.
    pub real: usize,
    /// Voix virtuelles (trop nombreuses ou inaudibles).
    pub virtual_voices: usize,
    /// Plafond de voix réelles.
    pub max_real: usize,
    /// Passages réel → virtuel depuis le démarrage.
    pub virtualized: u64,
    /// Passages virtuel → réel depuis le démarrage.
    pub revived: u64,
}

/// Tween court pour les changements continus (déplacements, portes) : évite les clics.
fn smooth() -> Tween {
    Tween {
        duration: Duration::from_millis(60),
        ..Tween::default()
    }
}

fn fade(secs: f32) -> Tween {
    Tween {
        duration: Duration::from_secs_f32(secs.clamp(0.0, 60.0)),
        ..Tween::default()
    }
}

/// Convertit un volume linéaire (0.0 à 1.0) en décibels kira (silence sous 0,1 %).
#[must_use]
pub fn volume_to_decibels(volume: f32) -> Decibels {
    let volume = volume.clamp(0.0, 1.0);
    if volume <= 0.001 {
        Decibels::SILENCE
    } else {
        Decibels(20.0 * volume.log10())
    }
}

/// Moteur audio : un gestionnaire kira, trois bus, un cache de sons.
pub struct AudioEngine {
    manager: Manager,
    tracks: Vec<TrackHandle>,
    volumes: [f32; 3],
    master: f32,
    cache: HashMap<PathBuf, StaticSoundData>,
    music: Option<(PathBuf, MusicHandle)>,
    played: [u64; 3],
    output: AudioOutput,
    reverb_send: SendTrackHandle,
    reverb: ReverbHandle,
    ambience: ReverbParams,
    voices: HashMap<VoiceId, Voice>,
    next_voice: u64,
    max_real: usize,
    virtualized: u64,
    revived: u64,
}

impl AudioEngine {
    /// Ouvre la carte son par défaut.
    ///
    /// # Errors
    /// [`AudioError::Device`] si aucun périphérique n'est disponible.
    pub fn new() -> Result<Self, AudioError> {
        #[cfg(feature = "device")]
        {
            let manager = AudioManager::<DefaultBackend>::new(AudioManagerSettings::default())
                .map_err(|e| AudioError::Device(e.to_string()))?;
            Self::with_manager(Manager::Device(Box::new(manager)), AudioOutput::Device)
        }
        #[cfg(not(feature = "device"))]
        Err(AudioError::Device(
            "se_audio compilé sans la fonctionnalité « device »".to_owned(),
        ))
    }

    /// Moteur muet : mêmes fonctions, aucun son émis (serveur headless, tests).
    ///
    /// # Errors
    /// [`AudioError::Limit`] si kira refuse de créer les bus (ne devrait pas arriver).
    pub fn new_silent() -> Result<Self, AudioError> {
        let settings = AudioManagerSettings {
            backend_settings: MockBackendSettings {
                sample_rate: 48_000,
            },
            ..AudioManagerSettings::default()
        };
        let manager = AudioManager::<MockBackend>::new(settings)
            .map_err(|e| AudioError::Device(format!("{e:?}")))?;
        Self::with_manager(Manager::Silent(Box::new(manager)), AudioOutput::Silent)
    }

    /// Ouvre la carte son, ou se rabat sur un moteur muet (avec un message sur `stderr`).
    ///
    /// # Errors
    /// Seulement si le moteur muet lui-même ne peut pas être créé (ne devrait pas arriver).
    pub fn new_or_silent() -> Result<Self, AudioError> {
        Self::new().or_else(|err| {
            eprintln!("[se_audio] {err} ; audio coupé");
            Self::new_silent()
        })
    }

    fn with_manager(mut manager: Manager, output: AudioOutput) -> Result<Self, AudioError> {
        let mut tracks = Vec::with_capacity(3);
        for _ in Bus::ALL {
            tracks.push(manager.add_sub_track(TrackBuilder::new())?);
        }
        // Réverbération partagée : chaque voix spatiale y envoie une part de son signal.
        let ambience = reverb_preset(crate::acoustics::OUTDOOR_PRESET)?;
        let mut send = SendTrackBuilder::new();
        let reverb = send.add_effect(
            ReverbBuilder::new()
                .feedback(f64::from(ambience.feedback))
                .damping(f64::from(ambience.damping))
                .mix(Mix::WET),
        );
        let reverb_send = manager.add_send_track(send)?;
        let mut engine = Self {
            manager,
            tracks,
            volumes: [1.0; 3],
            master: 1.0,
            cache: HashMap::new(),
            music: None,
            played: [0; 3],
            output,
            reverb_send,
            reverb,
            ambience,
            voices: HashMap::new(),
            next_voice: 1,
            max_real: DEFAULT_MAX_REAL_VOICES,
            virtualized: 0,
            revived: 0,
        };
        engine.set_master_volume(1.0);
        Ok(engine)
    }

    /// Sortie utilisée (carte son ou muet).
    #[must_use]
    pub fn output(&self) -> AudioOutput {
        self.output
    }

    /// Règle le volume d'un bus (0.0 à 1.0, linéaire). Effet immédiat, y compris sur les sons en cours.
    pub fn set_volume(&mut self, bus: Bus, volume: f32) {
        let volume = volume.clamp(0.0, 1.0);
        self.volumes[bus.index()] = volume;
        if let Some(track) = self.tracks.get_mut(bus.index()) {
            track.set_volume(volume_to_decibels(volume), Tween::default());
        }
    }

    /// Volume actuel d'un bus.
    #[must_use]
    pub fn volume(&self, bus: Bus) -> f32 {
        self.volumes[bus.index()]
    }

    /// Volume général (appliqué après les bus).
    pub fn set_master_volume(&mut self, volume: f32) {
        self.master = volume.clamp(0.0, 1.0);
        self.manager
            .main_track()
            .set_volume(volume_to_decibels(self.master), Tween::default());
    }

    /// Volume général actuel.
    #[must_use]
    pub fn master_volume(&self) -> f32 {
        self.master
    }

    /// Charge (une fois) un son en mémoire.
    ///
    /// # Errors
    /// [`AudioError::Load`] si le fichier est absent ou n'est pas un .ogg/.wav valide.
    pub fn preload(&mut self, path: impl AsRef<Path>) -> Result<(), AudioError> {
        self.sound(path.as_ref()).map(|_| ())
    }

    fn sound(&mut self, path: &Path) -> Result<StaticSoundData, AudioError> {
        if let Some(data) = self.cache.get(path) {
            return Ok(data.clone());
        }
        let data = StaticSoundData::from_file(path).map_err(|e| AudioError::Load {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;
        self.cache.insert(path.to_path_buf(), data.clone());
        Ok(data)
    }

    /// Joue un son une fois sur un bus.
    ///
    /// # Errors
    /// [`AudioError::Load`] si le son est illisible, [`AudioError::Limit`] si trop de sons jouent.
    pub fn play(&mut self, bus: Bus, path: impl AsRef<Path>) -> Result<(), AudioError> {
        let data = self.sound(path.as_ref())?;
        self.play_data(bus, data).map(|_| ())
    }

    /// Joue un bloc d'échantillons mono (−1.0 à 1.0) à `sample_rate` Hz sur un bus. Sert au
    /// mixage de la voix (phase 36) : le client y envoie, bloc par bloc, le mélange des voix
    /// reçues. Un bloc vide est ignoré.
    ///
    /// # Errors
    /// Fréquence nulle, bus inconnu ou trop de sons simultanés.
    pub fn play_pcm(
        &mut self,
        bus: Bus,
        samples: &[f32],
        sample_rate: u32,
    ) -> Result<(), AudioError> {
        if samples.is_empty() {
            return Ok(());
        }
        if sample_rate == 0 {
            return Err(AudioError::Limit(
                "fréquence d'échantillonnage nulle (8000 attendu pour la voix)".to_owned(),
            ));
        }
        let frames: std::sync::Arc<[kira::Frame]> = samples
            .iter()
            .map(|s| kira::Frame::from_mono(s.clamp(-1.0, 1.0)))
            .collect();
        let data = StaticSoundData {
            sample_rate,
            frames,
            settings: kira::sound::static_sound::StaticSoundSettings::default(),
            slice: None,
        };
        self.play_data(bus, data).map(|_| ())
    }

    fn play_data(
        &mut self,
        bus: Bus,
        data: StaticSoundData,
    ) -> Result<StaticSoundHandle, AudioError> {
        let track = self
            .tracks
            .get_mut(bus.index())
            .ok_or_else(|| AudioError::UnknownBus {
                name: bus.name().to_owned(),
            })?;
        let handle = track
            .play(data)
            .map_err(|e| AudioError::Limit(e.to_string()))?;
        self.played[bus.index()] += 1;
        Ok(handle)
    }

    /// Phase 102 : musique décodée en flux (pas tout le fichier en mémoire), en boucle,
    /// avec un fondu d'entrée facultatif.
    fn start_music(
        &mut self,
        path: &Path,
        fade_in: Option<Tween>,
    ) -> Result<MusicHandle, AudioError> {
        let load_error = |e: FromFileError| AudioError::Load {
            path: path.to_path_buf(),
            reason: e.to_string(),
        };
        let mut data = StreamingSoundData::from_file(path)
            .map_err(load_error)?
            .loop_region(..);
        if let Some(t) = fade_in {
            data = data.fade_in_tween(t);
        }
        let track =
            self.tracks
                .get_mut(Bus::Music.index())
                .ok_or_else(|| AudioError::UnknownBus {
                    name: Bus::Music.name().to_owned(),
                })?;
        let handle = track
            .play(data)
            .map_err(|e| AudioError::Limit(e.to_string()))?;
        self.played[Bus::Music.index()] += 1;
        Ok(MusicHandle::Streaming(handle))
    }

    /// Lance une musique en boucle sur le bus musique (remplace la précédente, sauf si c'est la même).
    ///
    /// # Errors
    /// Voir [`AudioEngine::play`].
    pub fn play_music(&mut self, path: impl AsRef<Path>) -> Result<(), AudioError> {
        let path = path.as_ref();
        if self.music.as_ref().is_some_and(|(p, _)| p == path) {
            return Ok(());
        }
        let handle = self.start_music(path, None)?;
        self.stop_music();
        self.music = Some((path.to_path_buf(), handle));
        Ok(())
    }

    /// Joue une musique déjà décodée en mémoire (sons courts, tests) au lieu du flux.
    ///
    /// # Errors
    /// Voir [`AudioEngine::play`].
    pub fn play_music_static(&mut self, path: impl AsRef<Path>) -> Result<(), AudioError> {
        let path = path.as_ref();
        let data = self.sound(path)?.loop_region(..);
        let handle = self.play_data(Bus::Music, data)?;
        self.stop_music();
        self.music = Some((path.to_path_buf(), MusicHandle::Static(handle)));
        Ok(())
    }

    /// Arrête la musique (fondu court).
    pub fn stop_music(&mut self) {
        if let Some((_, mut handle)) = self.music.take() {
            handle.stop(Tween::default());
        }
    }

    /// Chemin de la musique en cours.
    #[must_use]
    pub fn current_music(&self) -> Option<&Path> {
        self.music.as_ref().map(|(p, _)| p.as_path())
    }

    /// Fondu enchaîné vers une autre musique en boucle (`None` = fondu vers le silence).
    /// Rien ne change si c'est déjà la musique en cours.
    ///
    /// # Errors
    /// Voir [`AudioEngine::play`] ; en cas d'erreur la musique actuelle continue.
    pub fn crossfade_music(
        &mut self,
        path: Option<&Path>,
        fade_secs: f32,
    ) -> Result<(), AudioError> {
        if self.current_music() == path {
            return Ok(());
        }
        let next = match path {
            Some(p) => Some((p.to_path_buf(), self.start_music(p, Some(fade(fade_secs)))?)),
            None => None,
        };
        if let Some((_, mut old)) = self.music.take() {
            old.stop(fade(fade_secs));
        }
        self.music = next;
        Ok(())
    }

    /// Change le caractère de la réverbération (pièce où se trouve l'auditeur), en fondu.
    pub fn set_ambience(&mut self, reverb: ReverbParams) {
        if reverb == self.ambience {
            return;
        }
        let tween = fade(0.4);
        self.reverb
            .set_feedback(f64::from(reverb.feedback.clamp(0.0, 0.98)), tween);
        self.reverb
            .set_damping(f64::from(reverb.damping.clamp(0.0, 1.0)), tween);
        self.ambience = reverb;
    }

    /// Réverbération actuellement appliquée.
    #[must_use]
    pub fn ambience(&self) -> ReverbParams {
        self.ambience
    }

    /// Lance un son placé dans le monde avec ce que l'auditeur en entend. Au-delà du
    /// plafond de voix réelles, la voix la moins audible devient virtuelle (phase 102).
    ///
    /// # Errors
    /// [`AudioError::Load`] si le son est illisible, [`AudioError::UnknownBus`].
    pub fn play_spatial(
        &mut self,
        bus: Bus,
        path: impl AsRef<Path>,
        looping: bool,
        hearing: &Hearing,
    ) -> Result<VoiceId, AudioError> {
        let mut data = self.sound(path.as_ref())?;
        if looping {
            data = data.loop_region(..);
        }
        if self.tracks.get(bus.index()).is_none() {
            return Err(AudioError::UnknownBus {
                name: bus.name().to_owned(),
            });
        }
        self.played[bus.index()] += 1;
        let id = VoiceId(self.next_voice);
        self.next_voice += 1;
        self.voices.insert(
            id,
            Voice {
                bus,
                data,
                looping,
                hearing: hearing.clone(),
                real: None,
                position: 0.0,
                finished: false,
                pitch: 1.0,
            },
        );
        self.rebalance(0.0);
        Ok(id)
    }

    /// Crée la partie kira d'une voix, à la position `position` (s).
    fn start_real(&mut self, id: VoiceId) -> Result<(), AudioError> {
        let send_id = self.reverb_send.id();
        let Some(voice) = self.voices.get(&id) else {
            return Ok(());
        };
        let hearing = voice.hearing.clone();
        let data = voice
            .data
            .clone()
            .start_position(voice.position)
            .volume(volume_to_decibels(hearing.gain))
            .panning(Panning(hearing.pan))
            .playback_rate(PlaybackRate(f64::from(voice.pitch)));
        let parent =
            self.tracks
                .get_mut(voice.bus.index())
                .ok_or_else(|| AudioError::UnknownBus {
                    name: voice.bus.name().to_owned(),
                })?;
        let mut builder = TrackBuilder::new()
            .sound_capacity(4)
            .with_send(send_id, volume_to_decibels(hearing.reverb_send));
        let filter = builder.add_effect(
            FilterBuilder::new()
                .mode(FilterMode::LowPass)
                .cutoff(f64::from(hearing.cutoff_hz)),
        );
        let mut track = parent
            .add_sub_track(builder)
            .map_err(|e| AudioError::Limit(e.to_string()))?;
        let sound = track
            .play(data)
            .map_err(|e| AudioError::Limit(e.to_string()))?;
        if let Some(v) = self.voices.get_mut(&id) {
            v.real = Some(RealVoice {
                track,
                filter,
                sound,
            });
        }
        Ok(())
    }

    /// Phase 102 : avance les voix virtuelles de `dt` secondes et choisit les voix réelles :
    /// les [`Self::max_real_voices`] plus audibles (une voix déjà jouée garde un avantage de
    /// 25 % pour éviter les bascules). Appelé par l'audio spatial à chaque mise à jour.
    pub fn rebalance(&mut self, dt: f32) {
        let dt = f64::from(dt.max(0.0));
        for v in self.voices.values_mut() {
            if v.real.is_some() || v.finished {
                continue;
            }
            v.position += dt * f64::from(v.pitch);
            let duration = v.data.duration().as_secs_f64();
            if v.looping {
                if duration > 0.0 {
                    v.position %= duration;
                }
            } else if v.position >= duration {
                v.finished = true;
            }
        }
        let mut ranked: Vec<(f32, VoiceId)> = self
            .voices
            .iter()
            .filter(|(_, v)| !v.finished && v.hearing.gain > AUDIBLE_GAIN)
            .map(|(id, v)| {
                let bonus = if v.real.is_some() { KEEP_BONUS } else { 1.0 };
                (v.hearing.gain * bonus, *id)
            })
            .collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let keep: std::collections::HashSet<VoiceId> = ranked
            .iter()
            .take(self.max_real)
            .map(|(_, id)| *id)
            .collect();
        // Rétrogradées : la position est notée, le sous-bus libéré.
        let mut demote: Vec<VoiceId> = self
            .voices
            .iter()
            .filter(|(id, v)| v.real.is_some() && !keep.contains(id))
            .map(|(id, _)| *id)
            .collect();
        demote.sort_unstable();
        for id in demote {
            if let Some(v) = self.voices.get_mut(&id)
                && let Some(mut real) = v.real.take()
            {
                if real.sound.state() == PlaybackState::Stopped {
                    v.finished = !v.looping;
                }
                v.position = real.sound.position();
                real.sound.stop(smooth());
                self.virtualized += 1;
            }
        }
        // Promues : reprises à leur position.
        let mut promote: Vec<VoiceId> = keep
            .into_iter()
            .filter(|id| self.voices.get(id).is_some_and(|v| v.real.is_none()))
            .collect();
        promote.sort_unstable();
        for id in promote {
            let fresh = self.voices.get(&id).is_some_and(|v| v.position == 0.0);
            if self.start_real(id).is_ok() && !fresh {
                self.revived += 1;
            }
        }
    }

    /// Moteur muet seulement : fait calculer `blocks` blocs de 128 images de mixage, comme
    /// le ferait une carte son (bancs : coût réel du mixage ; tests : avance des sons).
    /// Renvoie `false` avec une vraie carte son (elle mixe toute seule).
    pub fn render_silent(&mut self, blocks: usize) -> bool {
        match &mut self.manager {
            Manager::Silent(m) => {
                let backend = m.backend_mut();
                for _ in 0..blocks {
                    backend.on_start_processing();
                    backend.process();
                }
                true
            }
            #[cfg(feature = "device")]
            Manager::Device(_) => false,
        }
    }

    /// Plafond de voix réellement mixées.
    #[must_use]
    pub fn max_real_voices(&self) -> usize {
        self.max_real
    }

    /// Change le plafond de voix réellement mixées (appliqué tout de suite).
    pub fn set_max_real_voices(&mut self, max: usize) {
        self.max_real = max;
        self.rebalance(0.0);
    }

    /// `true` si la voix est réellement mixée (pas virtuelle).
    #[must_use]
    pub fn voice_is_real(&self, id: VoiceId) -> bool {
        self.voices.get(&id).is_some_and(|v| v.real.is_some())
    }

    /// Compteurs des voix.
    #[must_use]
    pub fn voice_stats(&self) -> VoiceStats {
        let real = self.voices.values().filter(|v| v.real.is_some()).count();
        VoiceStats {
            voices: self.voices.len(),
            real,
            virtual_voices: self.voices.len() - real,
            max_real: self.max_real,
            virtualized: self.virtualized,
            revived: self.revived,
        }
    }

    /// Met à jour une voix (l'auditeur ou la source a bougé, une porte s'est fermée…).
    /// Renvoie `false` si la voix n'existe plus.
    pub fn update_voice(&mut self, id: VoiceId, hearing: &Hearing) -> bool {
        let send_id = self.reverb_send.id();
        let Some(voice) = self.voices.get_mut(&id) else {
            return false;
        };
        if voice.hearing != *hearing {
            if let Some(real) = &mut voice.real {
                let t = smooth();
                real.sound.set_volume(volume_to_decibels(hearing.gain), t);
                real.sound.set_panning(Panning(hearing.pan), t);
                real.filter.set_cutoff(f64::from(hearing.cutoff_hz), t);
                let _ = real
                    .track
                    .set_send(send_id, volume_to_decibels(hearing.reverb_send), t);
            }
            voice.hearing = hearing.clone();
        }
        true
    }

    /// Vitesse de lecture d'une voix (0,1 à 8 ; 1 = normale) : régime d'un moteur, ralenti.
    /// Renvoie `false` si la voix n'existe plus.
    pub fn set_voice_pitch(&mut self, id: VoiceId, pitch: f32) -> bool {
        let Some(voice) = self.voices.get_mut(&id) else {
            return false;
        };
        let pitch = if pitch.is_finite() {
            pitch.clamp(0.1, 8.0)
        } else {
            1.0
        };
        if voice.pitch != pitch {
            voice.pitch = pitch;
            if let Some(real) = &mut voice.real {
                real.sound
                    .set_playback_rate(PlaybackRate(f64::from(pitch)), smooth());
            }
        }
        true
    }

    /// Vitesse de lecture d'une voix.
    #[must_use]
    pub fn voice_pitch(&self, id: VoiceId) -> Option<f32> {
        self.voices.get(&id).map(|v| v.pitch)
    }

    /// Arrête une voix (fondu court) et libère son sous-bus.
    pub fn stop_voice(&mut self, id: VoiceId) {
        if let Some(voice) = self.voices.remove(&id)
            && let Some(mut real) = voice.real
        {
            real.sound.stop(smooth());
        }
    }

    /// `true` si la voix a fini de jouer (son non bouclé terminé) ou n'existe pas.
    #[must_use]
    pub fn voice_finished(&self, id: VoiceId) -> bool {
        self.voices.get(&id).is_none_or(|v| match &v.real {
            Some(real) => real.sound.state() == PlaybackState::Stopped,
            None => v.finished,
        })
    }

    /// Dernier réglage appliqué à une voix.
    #[must_use]
    pub fn voice_hearing(&self, id: VoiceId) -> Option<&Hearing> {
        self.voices.get(&id).map(|v| &v.hearing)
    }

    /// Nombre de voix spatiales en cours (réelles et virtuelles).
    #[must_use]
    pub fn voice_count(&self) -> usize {
        self.voices.len()
    }

    /// Nombre de sons lancés sur un bus depuis le démarrage (tests, métriques).
    #[must_use]
    pub fn played_count(&self, bus: Bus) -> u64 {
        self.played[bus.index()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decibels_mapping() {
        assert_eq!(volume_to_decibels(1.0), Decibels(0.0));
        assert_eq!(volume_to_decibels(0.0), Decibels::SILENCE);
        assert!((volume_to_decibels(0.5).0 + 6.02).abs() < 0.01);
        assert_eq!(volume_to_decibels(3.0), Decibels(0.0));
    }

    #[test]
    fn bus_names_roundtrip() {
        for bus in Bus::ALL {
            assert_eq!(bus.name().parse::<Bus>().unwrap(), bus);
        }
        let err = "voix".parse::<Bus>().unwrap_err().to_string();
        assert!(err.contains("music, effects, ui"), "{err}");
    }
}
