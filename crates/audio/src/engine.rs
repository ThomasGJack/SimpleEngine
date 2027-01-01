use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use kira::sound::PlaybackState;
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle};
use kira::track::{MainTrackBuilder, SendTrackBuilder, SendTrackHandle, TrackBuilder, TrackHandle};
use kira::{AudioManager, AudioManagerSettings, Capacities, Decibels, PlaybackRate, Tween};

use crate::acoustics::{Ambience, Hearing, ReverbParams, reverb_preset};
use crate::horn::{HornData, HornShared, HornSynth};
use crate::info::{load_sound, stream_sound};
use crate::limiter::{LimiterBuilder, LimiterMeter, LimiterShared, db_to_gain, gain_to_db};
use crate::mixer::{MixConfig, MixerConfig};
use crate::motor::{LiveData, LiveShared, MotorState, Synth};
use crate::output::{
    DeviceStatus, OFFLINE_BLOCK, OfflineBackend, OutputFactory, OutputTimings, SupervisedBackend,
    SupervisedSettings,
};
use crate::reverb::{ReverbBuilder, ReverbShared};
use crate::room::RoomSound;
use crate::shot::{ShotData, ShotShared};
use crate::stream::{StreamData, StreamShared};
use crate::strip::{DuckRule, StripBuilder, StripShared};
use crate::voice::{Mode, Stage, VoiceBuilder, VoiceShared};
use crate::{AudioError, Bus};

/// Où part le son.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioOutput {
    /// Vraie carte son (cpal), même si aucune n'est branchée pour l'instant : le son arrive
    /// dès qu'un périphérique apparaît (phase 128).
    Device,
    /// Moteur muet (serveur, tests, PC sans sortie audio) : tout fonctionne, rien n'est entendu.
    Silent,
}

/// Moteur en cours d'ouverture, demandé par [`AudioEngine::prepare`].
static PREPARED: Mutex<Option<JoinHandle<Result<AudioEngine, AudioError>>>> = Mutex::new(None);

/// Le gestionnaire kira dépend du backend ; on garde l'un ou l'autre.
enum Manager {
    Device(Box<AudioManager<SupervisedBackend>>),
    Silent(Box<AudioManager<OfflineBackend>>),
}

impl Manager {
    fn main_track(&mut self) -> &mut kira::track::MainTrackHandle {
        match self {
            Manager::Device(m) => m.main_track(),
            Manager::Silent(m) => m.main_track(),
        }
    }

    fn add_sub_track(&mut self, builder: TrackBuilder) -> Result<TrackHandle, AudioError> {
        match self {
            Manager::Device(m) => m.add_sub_track(builder),
            Manager::Silent(m) => m.add_sub_track(builder),
        }
        .map_err(|e| AudioError::Limit(e.to_string()))
    }

    fn add_send_track(&mut self, builder: SendTrackBuilder) -> Result<SendTrackHandle, AudioError> {
        match self {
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
/// Sons brefs (chocs, pas, casses) rendus avec tout leur relief : les plus forts. Au milieu de
/// ceux-là, les autres gardent leur volume, leur distance et leur côté.
const FULL_SHOTS: usize = 16;
/// Sons brefs simplifiés joués en plus des voix ci-dessus : ils coûtent quatre fois moins.
const LIGHT_SHOTS: usize = 90;
/// En dessous de ce volume, une voix n'est jamais jouée réellement (inaudible).
const AUDIBLE_GAIN: f32 = 0.001;
/// Avantage d'une voix déjà jouée sur une voix virtuelle (évite les bascules incessantes).
const KEEP_BONUS: f32 = 1.25;

/// Façon d'écouter les sons placés dans le monde (phase 129).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Listening {
    /// D'après le nom du périphérique : enceintes si c'en sont (écran, barre de son…), casque
    /// sinon.
    #[default]
    Auto,
    /// Casque ou écouteurs : son en relief tout autour de la tête.
    Headphones,
    /// Enceintes : gauche et droite seulement.
    Speakers,
}

impl Listening {
    /// Tous les choix, avec leur nom dans les réglages.
    pub const ALL: [(&'static str, Self); 3] = [
        ("auto", Self::Auto),
        ("headphones", Self::Headphones),
        ("speakers", Self::Speakers),
    ];

    /// Choix par nom.
    ///
    /// # Errors
    /// [`AudioError::UnknownListening`], avec la liste des noms.
    pub fn parse(name: &str) -> Result<Self, AudioError> {
        Self::ALL
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, l)| *l)
            .ok_or_else(|| AudioError::UnknownListening {
                name: name.to_owned(),
            })
    }

    /// `true` s'il faut le son en relief du casque sur le périphérique `device`.
    ///
    /// « Haut-parleurs » n'est pas retenu : Windows nomme ainsi la prise casque de la plupart
    /// des PC.
    #[must_use]
    pub fn is_binaural(self, device: Option<&str>) -> bool {
        const SPEAKERS: [&str; 7] = [
            "hdmi",
            "displayport",
            "soundbar",
            "barre de son",
            "monitor",
            "enceinte",
            "tv",
        ];
        match self {
            Self::Headphones => true,
            Self::Speakers => false,
            Self::Auto => device.is_none_or(|name| {
                let name = name.to_lowercase();
                !SPEAKERS.iter().any(|s| {
                    name.split(|c: char| !c.is_alphanumeric() && c != ' ')
                        .any(|part| {
                            part.split(' ')
                                .any(|word| word == *s || word == format!("{s}s"))
                                || (s.contains(' ') && part.contains(s))
                        })
                })
            }),
        }
    }
}

/// Partie kira d'une voix réellement jouée : son propre sous-bus, avec le son en relief.
struct RealVoice {
    /// Libère la piste quand il disparaît, une fois le son arrêté.
    _track: TrackHandle,
    shared: Arc<VoiceShared>,
    sound: Playing,
}

/// Son en cours d'une voix.
enum Playing {
    /// Son bref, et sa fréquence.
    Shot(Arc<ShotShared>, u32),
    /// Préparé d'avance.
    Static(StaticSoundHandle),
    /// Calculé pendant qu'on l'écoute ; mis à vrai pour l'éteindre.
    Live(Arc<AtomicBool>),
}

impl RealVoice {
    fn stop(&mut self) {
        self.shared.close();
        match &mut self.sound {
            Playing::Shot(shot, _) => shot.closing.store(true, Ordering::Relaxed),
            Playing::Static(sound) => sound.stop(smooth()),
            Playing::Live(closing) => closing.store(true, Ordering::Relaxed),
        }
    }

    /// Un son préparé est arrivé au bout.
    fn ended(&self) -> bool {
        match &self.sound {
            Playing::Shot(shot, _) => shot.ended(),
            Playing::Static(s) => s.state() == PlaybackState::Stopped,
            Playing::Live(_) => false,
        }
    }
}

/// Ce que joue une voix.
enum VoiceSound {
    Static(Box<StaticSoundData>),
    /// Moteur calculé en direct.
    /// Moteur calculé ; `true` : à demi-fréquence, de loin.
    Live(Box<Synth>, Arc<LiveShared>, bool),
    /// Avertisseur calculé en direct.
    Horn(Box<HornSynth>, Arc<HornShared>),
}

/// Une voix spatiale. Phase 102 : au-delà de [`AudioEngine::max_real_voices`], les voix les
/// moins audibles deviennent virtuelles : plus de sous-bus ni de mixage, seule leur
/// position de lecture avance ; elles reprennent au bon endroit quand elles redeviennent
/// parmi les plus audibles.
struct Voice {
    bus: Bus,
    data: VoiceSound,
    /// Son bref ; `Some(true)` : simplifié, voir [`FULL_SHOTS`].
    shot: Option<bool>,
    looping: bool,
    hearing: Hearing,
    real: Option<RealVoice>,
    /// Position de lecture (s) tant que la voix est virtuelle.
    position: f64,
    /// Son non bouclé terminé.
    finished: bool,
    /// Secondes depuis que le son est entièrement parti de la source : il peut être encore en
    /// route.
    in_flight: f32,
    /// Vitesse de lecture (1 = normale).
    pitch: f32,
}

impl Voice {
    /// Envoie les trajets au fil audio.
    fn send(&self, real: &RealVoice, bus_gain: f32, dt: f32, jump: bool) {
        let mut arrivals = self.hearing.playable();
        let max = crate::voice::MAX_ARRIVALS;
        arrivals.truncate(max);
        // La réverbération sort hors du bus : elle suit son volume ici.
        let wet = self.hearing.reverb_send * bus_gain;
        real.shared
            .set(&arrivals, wet, self.hearing.speed, dt, jump);
    }

    /// Temps que met le dernier son parti à arriver (s).
    fn longest_path(&self) -> f32 {
        let paths = self.hearing.arrivals.iter();
        paths.map(|a| a.delay).fold(0.0, f32::max) + 0.05
    }

    fn max_delay(&self) -> f32 {
        self.hearing.max_delay.max(self.longest_path())
    }
}

#[cfg(not(target_arch = "wasm32"))]
type StreamHandle = kira::sound::streaming::StreamingSoundHandle<kira::sound::FromFileError>;
#[cfg(target_arch = "wasm32")]
type StreamHandle = StaticSoundHandle;

/// Musique en cours : décodée en flux (phase 102) ou en mémoire.
enum MusicHandle {
    Streaming(StreamHandle),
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

/// Sons simultanés acceptés par bus (kira en prévoit 128).
const SOUNDS_PER_BUS: usize = 1024;
/// Fondu d'un réglage de volume fait à la main (évite les clics).
const VOLUME_FADE_SECS: f32 = 0.01;

/// Un bus en service : sa piste kira et sa tranche de console.
struct BusTrack {
    name: String,
    /// `false` : retiré de la console, ses sons finissent mais on ne peut plus le nommer.
    active: bool,
    track: TrackHandle,
    strip: Arc<StripShared>,
    /// Volume choisi par le joueur (0 à 1).
    volume: f32,
    /// Volume total envoyé à la tranche.
    gain: f32,
}

/// Niveau d'un bus depuis la lecture précédente (MCP, éditeur).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct BusLevel {
    /// Nom du bus.
    pub name: String,
    /// Crête en dBFS après volume (−120 = silence).
    pub peak_db: f32,
    /// Volume total : joueur × console × mixage × parents.
    pub gain: f32,
    /// Atténuation en cours sous un autre bus (dB, 0 = aucune).
    pub ducking_db: f32,
}

/// Mesures du mixage depuis la lecture précédente.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct MixLevels {
    /// Mixage appliqué.
    pub mix: String,
    /// Niveaux par bus.
    pub buses: Vec<BusLevel>,
    /// Limiteur de sortie.
    pub limiter: LimiterMeter,
}

/// Tween court pour les changements continus (déplacements, portes) : évite les clics.
fn smooth() -> Tween {
    Tween {
        duration: Duration::from_millis(60),
        ..Tween::default()
    }
}

fn fade(secs: f32) -> Tween {
    // Un « pas un nombre » venu d'un script vaut 0.
    let secs = if secs.is_nan() { 0.0 } else { secs };
    Tween {
        duration: Duration::from_secs_f32(secs.clamp(0.0, 60.0)),
        ..Tween::default()
    }
}

/// Échantillons mono en mémoire, prêts à jouer.
pub(crate) fn pcm(samples: &[f32], sample_rate: u32) -> StaticSoundData {
    StaticSoundData {
        sample_rate,
        frames: samples
            .iter()
            .map(|s| kira::Frame::from_mono(s.clamp(-1.0, 1.0)))
            .collect(),
        settings: kira::sound::static_sound::StaticSoundSettings::default(),
        slice: None,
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

/// Moteur audio : un gestionnaire kira, la console (bus, atténuations, limiteur), un cache de
/// sons.
pub struct AudioEngine {
    manager: Manager,
    /// Dans l'ordre de [`Bus::index`] ; on n'en retire jamais, pour garder les numéros.
    buses: Vec<BusTrack>,
    mixer: MixerConfig,
    /// Mixage appliqué.
    mix: String,
    limiter: Arc<LimiterShared>,
    master: f32,
    cache: HashMap<PathBuf, StaticSoundData>,
    music: Option<(PathBuf, MusicHandle)>,
    /// Sons joués une fois et encore en cours, avec leur bus : de quoi les arrêter.
    sounds: Vec<(Bus, StaticSoundHandle)>,
    /// Tous les bus sont figés ([`Self::set_paused`]).
    paused: bool,
    /// Son continu de chaque bus ([`Self::stream_pcm`]).
    streams: HashMap<usize, Arc<StreamShared>>,
    played: Vec<u64>,
    output: AudioOutput,
    /// Garde la piste de réverbération en vie.
    _reverb_track: SendTrackHandle,
    reverb: Arc<ReverbShared>,
    stage: Arc<Stage>,
    listening: Listening,
    ambience: ReverbParams,
    voices: HashMap<VoiceId, Voice>,
    next_voice: u64,
    max_real: usize,
    virtualized: u64,
    revived: u64,
}

/// Piste principale : le limiteur est le dernier traitement avant le volume général.
fn main_track() -> (MainTrackBuilder, Arc<LimiterShared>) {
    let limiter = LimiterShared::new(&crate::LimiterConfig::default());
    let track = MainTrackBuilder::new().with_effect(LimiterBuilder(limiter.clone()));
    (track, limiter)
}

fn capacities() -> Capacities {
    Capacities {
        // Les bus retirés gardent leur piste : de la marge pour les rechargements à chaud.
        sub_track_capacity: 4 * crate::mixer::MAX_BUSES,
        ..Capacities::default()
    }
}

impl AudioEngine {
    /// Ouvre la carte son par défaut. Sans périphérique, le moteur démarre quand même et le
    /// son arrive dès qu'il en apparaît un ; un casque débranché puis rebranché, ou un autre
    /// périphérique choisi dans le système, est repris tout seul (phase 128).
    ///
    /// # Errors
    /// [`AudioError::Device`] si `se_audio` est compilé sans « device ».
    pub fn new() -> Result<Self, AudioError> {
        #[cfg(feature = "device")]
        {
            Self::with_output(crate::device::system_output(), OutputTimings::default())
        }
        #[cfg(not(feature = "device"))]
        Err(AudioError::Device(
            "se_audio compilé sans la fonctionnalité « device »".to_owned(),
        ))
    }

    /// Moteur branché sur une autre sortie (carte simulée des tests et des vérifications).
    ///
    /// # Errors
    /// [`AudioError::Device`] si le fil de sortie ne démarre pas.
    pub fn with_output(factory: OutputFactory, timings: OutputTimings) -> Result<Self, AudioError> {
        let (main, limiter) = main_track();
        let manager = AudioManager::<SupervisedBackend>::new(AudioManagerSettings {
            capacities: capacities(),
            main_track_builder: main,
            internal_buffer_size: 128,
            backend_settings: SupervisedSettings { factory, timings },
        })?;
        Self::with_manager(
            Manager::Device(Box::new(manager)),
            limiter,
            AudioOutput::Device,
        )
    }

    /// Moteur muet : mêmes fonctions, aucun son émis (serveur headless, tests).
    ///
    /// # Errors
    /// [`AudioError::Limit`] si kira refuse de créer les bus (ne devrait pas arriver).
    pub fn new_silent() -> Result<Self, AudioError> {
        let (main, limiter) = main_track();
        let manager = AudioManager::<OfflineBackend>::new(AudioManagerSettings {
            capacities: capacities(),
            main_track_builder: main,
            internal_buffer_size: OFFLINE_BLOCK,
            backend_settings: (),
        })?;
        Self::with_manager(
            Manager::Silent(Box::new(manager)),
            limiter,
            AudioOutput::Silent,
        )
    }

    /// Ouvre la carte son, ou se rabat sur un moteur muet (avec un message sur `stderr`).
    ///
    /// # Errors
    /// Seulement si le moteur muet lui-même ne peut pas être créé (ne devrait pas arriver).
    pub fn new_or_silent() -> Result<Self, AudioError> {
        let prepared = PREPARED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        // Un fil qui a échoué sans réponse : on ouvre la carte ici.
        prepared
            .and_then(|thread| thread.join().ok())
            .unwrap_or_else(Self::open_or_silent)
    }

    /// Ouvre la carte son à l'avance, sans attendre : le prochain [`Self::new_or_silent`] la
    /// reçoit prête. Le système met jusqu'à une demi-seconde à répondre, et le jeu se figeait
    /// d'autant à son premier son. À appeler au lancement d'un jeu qui a une fenêtre.
    pub fn prepare() {
        let mut prepared = PREPARED.lock().unwrap_or_else(PoisonError::into_inner);
        if prepared.is_none() {
            // Sans fil disponible, le premier son ouvrira la carte comme avant.
            *prepared = std::thread::Builder::new()
                .name("se_audio_open".to_owned())
                .spawn(Self::open_or_silent)
                .ok();
        }
    }

    fn open_or_silent() -> Result<Self, AudioError> {
        Self::new().or_else(|err| {
            eprintln!("[se_audio] {err} ; audio coupé");
            Self::new_silent()
        })
    }

    fn with_manager(
        mut manager: Manager,
        limiter: Arc<LimiterShared>,
        output: AudioOutput,
    ) -> Result<Self, AudioError> {
        // Réverbération partagée : chaque voix spatiale y envoie une part de son signal.
        let ambience = reverb_preset(crate::acoustics::OUTDOOR_PRESET)?;
        let stage = Stage::new();
        let reverb = ReverbShared::new();
        reverb.set(&RoomSound::from_params(&ambience));
        let reverb_track =
            manager.add_send_track(SendTrackBuilder::new().with_effect(ReverbBuilder {
                shared: reverb.clone(),
                stage: stage.clone(),
            }))?;
        let mixer = MixerConfig::default();
        let mut engine = Self {
            manager,
            buses: Vec::new(),
            mix: mixer.default_mix.clone(),
            mixer: mixer.clone(),
            limiter,
            master: 1.0,
            cache: HashMap::new(),
            music: None,
            sounds: Vec::new(),
            paused: false,
            streams: HashMap::new(),
            played: Vec::new(),
            output,
            _reverb_track: reverb_track,
            reverb,
            stage,
            listening: Listening::Auto,
            ambience,
            voices: HashMap::new(),
            next_voice: 1,
            max_real: DEFAULT_MAX_REAL_VOICES,
            virtualized: 0,
            revived: 0,
        };
        for bus in Bus::ALL {
            engine.add_bus(bus.name())?;
        }
        engine.set_mixer(&mixer)?;
        engine.set_master_volume(1.0);
        Ok(engine)
    }

    fn add_bus(&mut self, name: &str) -> Result<(), AudioError> {
        let strip = StripShared::new();
        let builder = TrackBuilder::new()
            .sound_capacity(SOUNDS_PER_BUS)
            .sub_track_capacity(256)
            .with_effect(StripBuilder(strip.clone()));
        let mut track = self.manager.add_sub_track(builder)?;
        if self.paused {
            track.pause(smooth());
        }
        self.buses.push(BusTrack {
            name: name.to_owned(),
            active: true,
            track,
            strip,
            volume: 1.0,
            gain: 1.0,
        });
        self.played.push(0);
        Ok(())
    }

    /// Applique une console (`audio/mixer.toml`) : bus, filtres, atténuations, limiteur. Les
    /// sons en cours et les volumes du joueur sont gardés ; un bus retiré finit ses sons.
    ///
    /// # Errors
    /// [`AudioError::Limit`] si la console est incohérente ou si kira refuse un bus.
    pub fn set_mixer(&mut self, config: &MixerConfig) -> Result<(), AudioError> {
        config.validate().map_err(AudioError::Limit)?;
        for bus in &config.buses {
            if !self.buses.iter().any(|b| b.name == bus.name) {
                self.add_bus(&bus.name)?;
            }
        }
        for bus in &mut self.buses {
            let settings = config.bus(&bus.name);
            bus.active = settings.is_some();
            bus.strip.set_band(
                settings.map_or(0.0, |b| b.low_cut_hz),
                settings.map_or(0.0, |b| b.high_cut_hz),
            );
        }
        for bus in &self.buses {
            let mut rules = Vec::new();
            for d in &config.ducking {
                if !d.targets.iter().any(|t| config.is_inside(&bus.name, t)) {
                    continue;
                }
                let triggers = self
                    .buses
                    .iter()
                    .filter(|b| config.is_inside(&b.name, &d.trigger));
                rules.extend(triggers.map(|b| DuckRule {
                    trigger: b.strip.clone(),
                    threshold: db_to_gain(d.threshold_db),
                    amount: db_to_gain(d.amount_db),
                    attack_secs: d.attack_secs,
                    hold_secs: d.hold_secs,
                    release_secs: d.release_secs,
                    gain: 1.0,
                    hold_left: 0.0,
                }));
            }
            bus.strip.set_rules(rules);
        }
        self.limiter.set(&config.limiter);
        self.mixer = config.clone();
        if self.mixer.mix(&self.mix).is_none() {
            self.mix = self.mixer.default_mix.clone();
        }
        self.apply_gains(VOLUME_FADE_SECS);
        Ok(())
    }

    /// Console en place.
    #[must_use]
    pub fn mixer(&self) -> &MixerConfig {
        &self.mixer
    }

    /// Passe à un mixage de la console (menu, pause…) en `fade_secs` secondes, ou avec le
    /// fondu prévu par la console.
    ///
    /// # Errors
    /// [`AudioError::UnknownMix`] avec la liste des mixages.
    pub fn set_mix(&mut self, name: &str, fade_secs: Option<f32>) -> Result<(), AudioError> {
        let Some(mix) = self.mixer.mix(name) else {
            return Err(AudioError::UnknownMix {
                name: name.to_owned(),
                known: self.mixer.mix_names(),
            });
        };
        let fade = fade_secs.unwrap_or(mix.fade_secs).max(VOLUME_FADE_SECS);
        self.mix = name.to_owned();
        self.apply_gains(fade);
        Ok(())
    }

    /// Mixage appliqué.
    #[must_use]
    pub fn mix(&self) -> &str {
        &self.mix
    }

    /// Recalcule le volume total de chaque bus : joueur × console × mixage, pour lui et ses
    /// parents.
    fn apply_gains(&mut self, fade_secs: f32) {
        let user: HashMap<&str, f32> = self
            .buses
            .iter()
            .map(|b| (b.name.as_str(), b.volume))
            .collect();
        let mix: Option<&MixConfig> = self.mixer.mix(&self.mix);
        let gains: Vec<f32> = self
            .buses
            .iter()
            .map(|bus| {
                if !bus.active {
                    return bus.volume;
                }
                self.mixer
                    .chain(&bus.name)
                    .map(|b| {
                        let state = mix.and_then(|m| m.volumes.get(&b.name)).unwrap_or(&1.0);
                        b.volume * state * user.get(b.name.as_str()).unwrap_or(&1.0)
                    })
                    .product()
            })
            .collect();
        let mut changed = Vec::new();
        for (i, (bus, gain)) in self.buses.iter_mut().zip(gains).enumerate() {
            if bus.gain != gain {
                bus.gain = gain;
                bus.strip.set_gain(gain, fade_secs);
                changed.push(i);
            }
        }
        // L'écho des voix suit le volume de leur bus.
        for voice in self.voices.values() {
            if changed.contains(&voice.bus.index())
                && let Some(real) = &voice.real
                && let Some(bus) = self.buses.get(voice.bus.index())
            {
                voice.send(real, bus.gain, 0.0, false);
            }
        }
    }

    /// Bus par nom, standard ou défini par la console du projet.
    ///
    /// # Errors
    /// [`AudioError::UnknownBus`] avec la liste des bus.
    pub fn bus(&self, name: &str) -> Result<Bus, AudioError> {
        self.buses
            .iter()
            .position(|b| b.active && b.name == name)
            .map(Bus::from_index)
            .ok_or_else(|| AudioError::UnknownBus {
                name: name.to_owned(),
                known: self.mixer.bus_names(),
            })
    }

    /// Nom d'un bus, y compris ceux du projet.
    #[must_use]
    pub fn bus_name(&self, bus: Bus) -> &str {
        self.buses
            .get(bus.index())
            .map_or(bus.name(), |b| b.name.as_str())
    }

    fn unknown_bus(&self, bus: Bus) -> AudioError {
        AudioError::UnknownBus {
            name: self.bus_name(bus).to_owned(),
            known: self.mixer.bus_names(),
        }
    }

    /// Niveaux et limiteur depuis l'appel précédent (les crêtes repartent de zéro).
    pub fn take_levels(&mut self) -> MixLevels {
        MixLevels {
            mix: self.mix.clone(),
            buses: self
                .buses
                .iter()
                .filter(|b| b.active)
                .map(|b| BusLevel {
                    name: b.name.clone(),
                    peak_db: gain_to_db(b.strip.take_peak()),
                    gain: b.gain,
                    ducking_db: gain_to_db(b.strip.duck()),
                })
                .collect(),
            limiter: self.limiter.take_meter(),
        }
    }

    /// État de la carte son ; `None` pour un moteur muet.
    pub fn device_status(&mut self) -> Option<DeviceStatus> {
        match &mut self.manager {
            Manager::Device(m) => Some(m.backend_mut().status()),
            Manager::Silent(_) => None,
        }
    }

    /// Application en arrière-plan (téléphone) : rend la carte son et fige musique et sons ;
    /// `false` reprend là où ils en étaient.
    pub fn set_suspended(&mut self, suspended: bool) {
        if let Manager::Device(m) = &mut self.manager {
            m.backend_mut().set_suspended(suspended);
        }
    }

    /// Sortie utilisée (carte son ou muet).
    #[must_use]
    pub fn output(&self) -> AudioOutput {
        self.output
    }

    /// Règle le volume d'un bus (0.0 à 1.0, linéaire), et donc de ses sous-bus. Effet immédiat,
    /// y compris sur les sons en cours.
    pub fn set_volume(&mut self, bus: Bus, volume: f32) {
        if let Some(b) = self.buses.get_mut(bus.index()) {
            b.volume = volume.clamp(0.0, 1.0);
            self.apply_gains(VOLUME_FADE_SECS);
        }
    }

    /// Volume réglé sur un bus (celui du joueur, sans la console ni le mixage).
    #[must_use]
    pub fn volume(&self, bus: Bus) -> f32 {
        self.buses.get(bus.index()).map_or(0.0, |b| b.volume)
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

    /// Garde un son décodé d'avance ([`crate::decode_sound`]) : son premier jeu n'attend plus le
    /// disque.
    pub fn keep(&mut self, sound: crate::DecodedSound) {
        self.cache.insert(sound.path, sound.data);
    }

    /// Mémoire des sons décodés : fichier, octets.
    pub fn sound_memory(&self) -> impl Iterator<Item = (&Path, u64)> {
        (self.cache.iter()).map(|(path, data)| {
            let bytes = std::mem::size_of_val(data.frames.as_ref()) as u64;
            (path.as_path(), bytes)
        })
    }

    fn sound(&mut self, path: &Path) -> Result<StaticSoundData, AudioError> {
        if let Some(data) = self.cache.get(path) {
            return Ok(data.clone());
        }
        let data = load_sound(path)?;
        self.cache.insert(path.to_path_buf(), data.clone());
        Ok(data)
    }

    /// Joue un son une fois sur un bus.
    ///
    /// # Errors
    /// [`AudioError::Load`] si le son est illisible, [`AudioError::Limit`] si trop de sons jouent.
    pub fn play(&mut self, bus: Bus, path: impl AsRef<Path>) -> Result<(), AudioError> {
        let data = self.sound(path.as_ref())?;
        self.play_once(bus, data)
    }

    /// Joue un bloc d'échantillons mono (−1.0 à 1.0) à `sample_rate` Hz sur un bus. Un bloc vide
    /// est ignoré. Pour un son qui arrive par morceaux : [`Self::stream_pcm`].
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
        let data = pcm(samples, sample_rate);
        self.play_once(bus, data)
    }

    fn play_once(&mut self, bus: Bus, data: StaticSoundData) -> Result<(), AudioError> {
        let handle = self.play_data(bus, data)?;
        self.sounds
            .retain(|(_, s)| s.state() != PlaybackState::Stopped);
        self.sounds.push((bus, handle));
        Ok(())
    }

    /// Arrête en `fade_secs` les sons lancés par [`Self::play`] et [`Self::play_pcm`], sauf
    /// ceux du bus `keep`. La musique et les voix placées dans le monde continuent.
    pub fn stop_sounds(&mut self, keep: Option<Bus>, fade_secs: f32) {
        self.sounds.retain_mut(|(bus, sound)| {
            let kept = Some(*bus) == keep;
            if !kept {
                sound.stop(fade(fade_secs));
            }
            kept
        });
    }

    /// Fige tous les sons et la musique (partie en pause) ; `false` les reprend là où ils en
    /// étaient. La carte son reste ouverte.
    pub fn set_paused(&mut self, paused: bool) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        for bus in &mut self.buses {
            if paused {
                bus.track.pause(smooth());
            } else {
                bus.track.resume(smooth());
            }
        }
    }

    /// Ajoute des échantillons mono à un son continu sur un bus : les blocs donnés d'une image à
    /// l'autre se suivent sans trou ni recouvrement, même quand les images sont irrégulières.
    /// Un seul flux par bus ; il commence après 50 ms de réserve.
    ///
    /// # Errors
    /// Fréquence nulle, bus inconnu ou trop de sons simultanés.
    pub fn stream_pcm(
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
                "fréquence d'échantillonnage nulle".to_owned(),
            ));
        }
        let current = self.streams.get(&bus.index());
        if current.is_none_or(|s| s.rate() != sample_rate) {
            let unknown = self.unknown_bus(bus);
            let target = self.buses.get_mut(bus.index()).ok_or(unknown)?;
            let shared = StreamShared::new(sample_rate);
            target
                .track
                .play(StreamData(shared.clone()))
                .map_err(|e| AudioError::Limit(e.to_string()))?;
            self.played[bus.index()] += 1;
            if let Some(old) = self.streams.insert(bus.index(), shared) {
                old.close();
            }
        }
        if let Some(stream) = self.streams.get(&bus.index()) {
            stream.push(samples);
        }
        Ok(())
    }

    fn play_data(
        &mut self,
        bus: Bus,
        data: StaticSoundData,
    ) -> Result<StaticSoundHandle, AudioError> {
        let unknown = self.unknown_bus(bus);
        let target = self.buses.get_mut(bus.index()).ok_or(unknown)?;
        let handle = target
            .track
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
        let mut data = stream_sound(path)?.loop_region(..);
        if let Some(t) = fade_in {
            data = data.fade_in_tween(t);
        }
        let unknown = self.unknown_bus(Bus::Music);
        let target = self.buses.get_mut(Bus::Music.index()).ok_or(unknown)?;
        let handle = target
            .track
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

    /// Change le caractère de la réverbération (pièce où se trouve l'auditeur), en fondu, avec
    /// un préréglage.
    pub fn set_ambience(&mut self, reverb: ReverbParams) {
        if reverb != self.ambience {
            self.ambience = reverb;
            self.reverb.set(&RoomSound::from_params(&reverb));
        }
    }

    /// Applique la réverbération calculée ou choisie pour une pièce, en fondu.
    pub fn set_room(&mut self, ambience: &Ambience) {
        self.ambience = ambience.reverb;
        if self.reverb.room() != ambience.room {
            self.reverb.set(&ambience.room);
        }
    }

    /// Réverbération par bande actuellement appliquée.
    #[must_use]
    pub fn room(&self) -> RoomSound {
        self.reverb.room()
    }

    /// Casque, enceintes ou choix automatique.
    pub fn set_listening(&mut self, listening: Listening) {
        self.listening = listening;
        self.update_listening();
    }

    /// Choix d'écoute du joueur.
    #[must_use]
    pub fn listening(&self) -> Listening {
        self.listening
    }

    /// `true` si le son en relief du casque est en service.
    #[must_use]
    pub fn is_binaural(&self) -> bool {
        self.stage.mode() == Mode::Binaural
    }

    /// Suit le périphérique branché.
    pub(crate) fn update_listening(&mut self) {
        let device = self.device_status().and_then(|s| s.device).map(|d| d.name);
        let binaural = self.listening.is_binaural(device.as_deref());
        self.stage.set_mode(if binaural {
            Mode::Binaural
        } else {
            Mode::Panned
        });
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
        let data = self.sound(path.as_ref())?;
        self.place(bus, data, looping, hearing)
    }

    /// Comme [`Self::play_spatial`], avec un son mono en mémoire à `sample_rate` Hz (voix,
    /// vérifications).
    ///
    /// # Errors
    /// Fréquence nulle ou bus inconnu.
    pub fn play_spatial_pcm(
        &mut self,
        bus: Bus,
        samples: &[f32],
        sample_rate: u32,
        looping: bool,
        hearing: &Hearing,
    ) -> Result<VoiceId, AudioError> {
        if sample_rate == 0 {
            return Err(AudioError::Limit(
                "fréquence d'échantillonnage nulle".to_owned(),
            ));
        }
        self.place(bus, pcm(samples, sample_rate), looping, hearing)
    }

    pub(crate) fn place(
        &mut self,
        bus: Bus,
        mut data: StaticSoundData,
        looping: bool,
        hearing: &Hearing,
    ) -> Result<VoiceId, AudioError> {
        if looping {
            data = data.loop_region(..);
        }
        let sound = VoiceSound::Static(Box::new(data));
        self.place_sound(bus, sound, (looping, None), hearing)
    }

    /// Place un son bref en mémoire, joué une fois à vitesse normale (choc, pas, casse).
    ///
    /// # Errors
    /// Fréquence nulle ou bus inconnu.
    pub fn play_shot(
        &mut self,
        bus: Bus,
        samples: &[f32],
        sample_rate: u32,
        hearing: &Hearing,
    ) -> Result<VoiceId, AudioError> {
        if sample_rate == 0 {
            return Err(AudioError::Limit(
                "fréquence d'échantillonnage nulle".to_owned(),
            ));
        }
        self.place_shot(bus, pcm(samples, sample_rate), hearing)
    }

    pub(crate) fn place_shot(
        &mut self,
        bus: Bus,
        data: StaticSoundData,
        hearing: &Hearing,
    ) -> Result<VoiceId, AudioError> {
        let louder = self
            .voices
            .values()
            .filter(|v| v.shot == Some(false) && !v.finished && v.hearing.gain >= hearing.gain)
            .count();
        let sound = VoiceSound::Static(Box::new(data));
        self.place_sound(bus, sound, (false, Some(louder >= FULL_SHOTS)), hearing)
    }

    /// Place un moteur calculé en direct ; `state` se règle ensuite par le partage rendu.
    pub(crate) fn place_motor(
        &mut self,
        bus: Bus,
        synth: Synth,
        (state, coarse): (MotorState, bool),
        hearing: &Hearing,
    ) -> Result<(VoiceId, Arc<LiveShared>), AudioError> {
        let shared = LiveShared::new(state);
        let sound = VoiceSound::Live(Box::new(synth), shared.clone(), coarse);
        Ok((self.place_sound(bus, sound, (true, None), hearing)?, shared))
    }

    /// Place un avertisseur calculé en direct ; on le relâche ensuite par le partage rendu.
    pub(crate) fn place_horn(
        &mut self,
        bus: Bus,
        synth: HornSynth,
        (held, volume): (bool, f32),
        hearing: &Hearing,
    ) -> Result<(VoiceId, Arc<HornShared>), AudioError> {
        let shared = HornShared::new(held, volume);
        let sound = VoiceSound::Horn(Box::new(synth), shared.clone());
        Ok((self.place_sound(bus, sound, (true, None), hearing)?, shared))
    }

    fn place_sound(
        &mut self,
        bus: Bus,
        data: VoiceSound,
        (looping, shot): (bool, Option<bool>),
        hearing: &Hearing,
    ) -> Result<VoiceId, AudioError> {
        if self.buses.get(bus.index()).is_none() {
            return Err(self.unknown_bus(bus));
        }
        self.played[bus.index()] += 1;
        let id = VoiceId(self.next_voice);
        self.next_voice += 1;
        self.voices.insert(
            id,
            Voice {
                bus,
                data,
                shot,
                looping,
                hearing: hearing.clone(),
                real: None,
                position: 0.0,
                finished: false,
                in_flight: 0.0,
                pitch: 1.0,
            },
        );
        self.rebalance(0.0);
        Ok(id)
    }

    /// Crée la partie kira d'une voix, à la position `position` (s).
    fn start_real(&mut self, id: VoiceId) -> Result<(), AudioError> {
        let Some(voice) = self.voices.get(&id) else {
            return Ok(());
        };
        let too_many = |e: &dyn std::fmt::Display| AudioError::Limit(e.to_string());
        let shared = VoiceShared::new();
        let effect = VoiceBuilder {
            shared: shared.clone(),
            stage: self.stage.clone(),
            max_delay: voice.max_delay(),
            simple: voice.shot == Some(true),
        };
        let unknown = self.unknown_bus(voice.bus);
        let parent = self.buses.get_mut(voice.bus.index()).ok_or(unknown)?;
        let bus_gain = parent.gain;
        let builder = TrackBuilder::new()
            .sound_capacity(4)
            .persist_until_sounds_finish(true)
            .with_effect(effect);
        let mut track = parent
            .track
            .add_sub_track(builder)
            .map_err(|e| AudioError::Limit(e.to_string()))?;
        let sound = match &voice.data {
            VoiceSound::Static(data) if voice.shot.is_some() => {
                let shot = ShotData::new(data, voice.position);
                let playing = Playing::Shot(shot.shared.clone(), shot.rate);
                track.play(shot).map_err(|e| too_many(&e))?;
                playing
            }
            VoiceSound::Static(data) => {
                let mut data = StaticSoundData::clone(data)
                    .start_position(voice.position)
                    .playback_rate(PlaybackRate(f64::from(voice.pitch)));
                if voice.position > 0.0 {
                    // Reprise en cours de son : sans claquement.
                    data = data.fade_in_tween(smooth());
                }
                Playing::Static(track.play(data).map_err(|e| too_many(&e))?)
            }
            VoiceSound::Horn(synth, shared) => {
                let closing = Arc::new(AtomicBool::new(false));
                let data = HornData {
                    shared: shared.clone(),
                    closing: closing.clone(),
                    synth: (**synth).clone(),
                };
                track.play(data).map_err(|e| too_many(&e))?;
                Playing::Live(closing)
            }
            VoiceSound::Live(synth, shared, coarse) => {
                let closing = Arc::new(AtomicBool::new(false));
                let data = LiveData {
                    shared: shared.clone(),
                    closing: closing.clone(),
                    synth: (**synth).clone(),
                    coarse: *coarse,
                };
                track.play(data).map_err(|e| too_many(&e))?;
                Playing::Live(closing)
            }
        };
        if let Some(v) = self.voices.get_mut(&id) {
            let real = RealVoice {
                _track: track,
                shared,
                sound,
            };
            v.send(&real, bus_gain, 0.0, false);
            v.real = Some(real);
        }
        Ok(())
    }

    /// Phase 102 : avance les voix virtuelles de `dt` secondes et choisit les voix réelles :
    /// les [`Self::max_real_voices`] plus audibles (une voix déjà jouée garde un avantage de
    /// 25 % pour éviter les bascules). Appelé par l'audio spatial à chaque mise à jour.
    pub fn rebalance(&mut self, dt: f32) {
        let dt = f64::from(dt.max(0.0));
        for v in self.voices.values_mut() {
            if let Some(real) = &v.real
                && real.ended()
            {
                #[allow(clippy::cast_possible_truncation)]
                let dt = dt as f32;
                v.in_flight += dt;
                v.finished |= v.in_flight >= v.longest_path();
            }
            if v.real.is_some() || v.finished {
                continue;
            }
            let VoiceSound::Static(data) = &v.data else {
                continue;
            };
            v.position += dt * f64::from(v.pitch);
            let duration = data.duration().as_secs_f64();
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
        let (mut full, mut light) = (self.max_real, LIGHT_SHOTS.min(2 * self.max_real));
        let keep: std::collections::HashSet<VoiceId> = ranked
            .iter()
            .map(|(_, id)| *id)
            .filter(|id| {
                let simple = self.voices.get(id).is_some_and(|v| v.shot == Some(true));
                let left = if simple { &mut light } else { &mut full };
                let kept = *left > 0;
                *left = left.saturating_sub(1);
                kept
            })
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
                if real.ended() {
                    v.finished = !v.looping;
                }
                match &real.sound {
                    Playing::Static(sound) => v.position = sound.position(),
                    Playing::Shot(shot, rate) => v.position = shot.position(*rate),
                    Playing::Live(_) => {}
                }
                real.stop();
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

    /// Sans carte son : le temps n'y passe pas tout seul, un calcul long s'y attend.
    pub(crate) fn is_offline(&self) -> bool {
        matches!(self.manager, Manager::Silent(_))
    }

    /// Moteur muet seulement : fait calculer `blocks` blocs de 128 images de mixage, comme
    /// le ferait une carte son (bancs : coût réel du mixage ; tests : avance des sons).
    /// Renvoie `false` avec une vraie carte son (elle mixe toute seule).
    pub fn render_silent(&mut self, blocks: usize) -> bool {
        self.render_offline(blocks, |_| ())
    }

    /// Comme [`Self::render_silent`], en donnant chaque bloc stéréo entrelacé à `listen` :
    /// exactement ce qu'une carte son recevrait.
    pub fn render_offline(&mut self, blocks: usize, mut listen: impl FnMut(&[f32])) -> bool {
        match &mut self.manager {
            Manager::Silent(m) => {
                let backend = m.backend_mut();
                for _ in 0..blocks {
                    listen(&backend.render());
                }
                true
            }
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
        self.move_voice(id, hearing, 1.0 / 60.0, false)
    }

    /// Comme [`Self::update_voice`], pour une source qui se déplace : `dt` est le temps jusqu'à
    /// la prochaine mise à jour (l'effet Doppler glisse dessus) ; `jump` = téléportation, sans
    /// Doppler.
    pub fn move_voice(&mut self, id: VoiceId, hearing: &Hearing, dt: f32, jump: bool) -> bool {
        let Some(voice) = self.voices.get_mut(&id) else {
            return false;
        };
        if voice.hearing != *hearing || jump {
            voice.hearing = hearing.clone();
            if let Some(real) = &voice.real {
                let bus_gain = self.buses.get(voice.bus.index()).map_or(1.0, |b| b.gain);
                voice.send(real, bus_gain, dt, jump);
            }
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
            if let Some(real) = &mut voice.real
                && let Playing::Static(sound) = &mut real.sound
            {
                sound.set_playback_rate(PlaybackRate(f64::from(pitch)), smooth());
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
            real.stop();
        }
    }

    /// `true` si la voix a fini de jouer (son non bouclé terminé) ou n'existe pas.
    #[must_use]
    pub fn voice_finished(&self, id: VoiceId) -> bool {
        self.voices.get(&id).is_none_or(|v| v.finished)
    }

    /// Dernier réglage appliqué à une voix.
    #[must_use]
    pub fn voice_hearing(&self, id: VoiceId) -> Option<&Hearing> {
        self.voices.get(&id).map(|v| &v.hearing)
    }

    /// Volume entendu de chaque voix spatiale en cours.
    #[must_use]
    pub fn voice_gains(&self) -> Vec<f32> {
        let playing = self.voices.values().filter(|v| !v.finished);
        playing.map(|v| v.hearing.gain).collect()
    }

    /// Nombre de voix spatiales en cours (réelles et virtuelles).
    #[must_use]
    pub fn voice_count(&self) -> usize {
        self.voices.len()
    }

    /// Nombre de sons lancés sur un bus depuis le démarrage (tests, métriques).
    #[must_use]
    pub fn played_count(&self, bus: Bus) -> u64 {
        self.played.get(bus.index()).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prepared_engine_is_handed_over_once() {
        AudioEngine::prepare();
        AudioEngine::prepare();
        assert!(AudioEngine::new_or_silent().is_ok());
        assert!(PREPARED.lock().unwrap().is_none());
        assert!(AudioEngine::new_or_silent().is_ok());
    }

    #[test]
    fn decibels_mapping() {
        assert_eq!(volume_to_decibels(1.0), Decibels(0.0));
        assert_eq!(volume_to_decibels(0.0), Decibels::SILENCE);
        assert!((volume_to_decibels(0.5).0 + 6.02).abs() < 0.01);
        assert_eq!(volume_to_decibels(3.0), Decibels(0.0));
    }
}
