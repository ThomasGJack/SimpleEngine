//! Le micro d'un joueur, jusqu'aux oreilles d'un autre : deux vrais clients, un serveur, et un
//! micro simulé dans lequel on parle.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use client::voice_talk::{TalkInput, VOICE_MODE_SETTING, VoiceTalk};
use se_audio::SimulatedMicrophone;
use se_ecs::Transform;
use se_net::{ClientState, MoveInput, ServerConfig};
use se_ui::{UiFlow, UiValue};
use se_voice::{SAMPLE_RATE, VoiceMode, rms};
use server::GameServer;

/// Fréquence du micro simulé, celle de la plupart des cartes son.
const MIC_RATE: u32 = 48_000;
/// Voix simulée (Hz).
const PITCH: f32 = 300.0;
const TALK: TalkInput = TalkInput {
    talk: true,
    radio: false,
};
const RADIO: TalkInput = TalkInput {
    talk: false,
    radio: true,
};
const QUIET: TalkInput = TalkInput {
    talk: false,
    radio: false,
};

struct Stage {
    game: GameServer,
    speaker: NetSession,
    listener: NetSession,
    mic: SimulatedMicrophone,
    last: Instant,
    /// Échantillons déjà dits.
    said: u64,
}

/// Ce que l'autre joueur a entendu pendant une scène.
#[derive(Default)]
struct Heard {
    sound: Vec<f32>,
    modes: Vec<VoiceMode>,
    /// L'écran du premier joueur a dit que sa voix partait.
    shown: bool,
}

impl Heard {
    fn seconds(&self) -> f32 {
        let loud = self.sound.iter().filter(|s| s.abs() > 0.02).count();
        loud as f32 / SAMPLE_RATE as f32
    }

    /// Hauteur du son entendu (Hz), sur sa partie sonore.
    fn pitch(&self) -> f32 {
        let start = self.sound.iter().position(|s| s.abs() > 0.1).unwrap();
        let part = &self.sound[start + 1_600..start + 8_000];
        let rises = part
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        rises as f32 * SAMPLE_RATE as f32 / part.len() as f32
    }
}

fn join(game: &GameServer, name: &str) -> NetSession {
    let server = game.net.local_addr().unwrap().to_string();
    let cache = std::env::temp_dir().join(format!("se_micro_{}_{name}", std::process::id()));
    let args = [
        "--connect",
        &server,
        "--name",
        name,
        "--headless",
        "--resource-cache",
        cache.to_str().unwrap(),
    ];
    NetSession::new(NetOptions::parse(args.map(str::to_owned)).unwrap()).unwrap()
}

impl Stage {
    fn new() -> Self {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
        config.bind = [127, 0, 0, 1].into();
        config.port = 0;
        let game = GameServer::new(&config).unwrap();
        let mic = SimulatedMicrophone::new();
        let mut speaker = join(&game, "Alice");
        speaker.voice = VoiceTalk::new(mic.factory());
        let listener = join(&game, "Bob");
        let mut stage = Self {
            game,
            speaker,
            listener,
            mic,
            last: Instant::now(),
            said: 0,
        };
        let end = Instant::now() + Duration::from_secs(20);
        while [&stage.speaker, &stage.listener]
            .iter()
            .any(|s| s.net.state() != &ClientState::Connected)
        {
            assert!(Instant::now() < end, "connexion impossible");
            stage.play(0.05, QUIET, 0.0);
        }
        stage.play(0.5, QUIET, 0.0);
        stage
    }

    /// Joue `seconds` : le micro entend une voix de force `loudness`, touches `input` tenues.
    fn play(&mut self, seconds: f32, input: TalkInput, loudness: f32) -> Heard {
        let mut heard = Heard::default();
        let end = Instant::now() + Duration::from_secs_f32(seconds);
        while Instant::now() < end {
            let now = Instant::now();
            let dt = now - self.last;
            self.last = now;
            let count = (dt.as_secs_f64() * f64::from(MIC_RATE)).round() as u64;
            let voice: Vec<f32> = (self.said..self.said + count)
                .map(|i| {
                    let turn = i as f64 * f64::from(PITCH) / f64::from(MIC_RATE);
                    loudness * (turn.fract() as f32 * std::f32::consts::TAU).sin()
                })
                .collect();
            self.said += count;
            self.mic.say(&voice);
            self.game.poll();
            self.speaker.advance(dt, MoveInput::default());
            self.speaker.talk(input, dt);
            heard.shown |= self.speaker.voice.sending();
            self.listener.advance(dt, MoveInput::default());
            heard
                .sound
                .extend(self.listener.chat.voice_samples(dt.as_secs_f64()));
            heard
                .modes
                .extend(self.listener.chat.heard().iter().map(|v| v.mode));
            std::thread::sleep(Duration::from_millis(5));
        }
        heard
    }

    fn set_mode(&mut self, mode: &str) {
        let mut flow = self
            .speaker
            .engine
            .world
            .get_non_send_mut::<UiFlow>()
            .unwrap();
        let mut values = flow.values().clone();
        values.insert(
            VOICE_MODE_SETTING.to_owned(),
            UiValue::Text(mode.to_owned()),
        );
        flow.set_values(values).unwrap();
    }
}

#[test]
fn a_player_who_holds_the_key_is_heard_by_the_other() {
    let mut stage = Stage::new();
    stage.mic.plug(MIC_RATE);

    // Le joueur parle sans rien demander : le micro n'est même pas ouvert.
    let heard = stage.play(0.6, QUIET, 0.4);
    assert!(!stage.mic.is_open() && !heard.shown);
    assert!(heard.sound.is_empty(), "entendu sans la touche");

    // Touche tenue : l'autre entend la même voix, à la bonne hauteur.
    let heard = stage.play(2.0, TALK, 0.4);
    assert!(heard.shown);
    assert!(heard.seconds() > 1.2, "{} s entendues", heard.seconds());
    assert!((heard.pitch() - PITCH).abs() < 10.0, "{} Hz", heard.pitch());
    assert!(heard.modes.iter().all(|m| *m == VoiceMode::Proximity));

    // Touche relâchée : plus rien ne part, puis le micro se referme.
    stage.play(0.6, QUIET, 0.4);
    let heard = stage.play(0.6, QUIET, 0.4);
    assert!(rms(&heard.sound) < 1e-3 || heard.sound.is_empty());
    stage.play(3.0, QUIET, 0.4);
    assert!(!stage.mic.is_open(), "le micro reste ouvert");

    // L'autre s'éloigne : la voix ne porte plus jusqu'à lui.
    let far = stage.listener.net.player().unwrap();
    let entity = stage.game.net.entity_of(far).unwrap();
    let world = &mut stage.game.engine.world;
    world.get_mut::<Transform>(entity).unwrap().translation.x += 60.0;
    stage.play(0.5, QUIET, 0.0);
    let heard = stage.play(0.8, TALK, 0.4);
    assert!(
        heard.shown && heard.sound.is_empty(),
        "entendu de trop loin"
    );

    // Radio : sur la même fréquence, il entend quand même.
    stage.speaker.net.send_chat("/radio 101.5");
    stage.listener.net.send_chat("/radio 101.5");
    stage.play(0.5, QUIET, 0.0);
    let heard = stage.play(1.5, RADIO, 0.4);
    assert!(heard.seconds() > 0.5, "{} s entendues", heard.seconds());
    assert!(heard.modes.iter().all(|m| *m == VoiceMode::Radio));
}

#[test]
fn voice_activation_and_the_off_setting_are_obeyed() {
    let mut stage = Stage::new();
    stage.mic.plug(MIC_RATE);
    stage.set_mode("Activation vocale");
    let heard = stage.play(1.0, QUIET, 0.001);
    assert!(stage.mic.is_open() && !heard.shown);
    assert!(heard.sound.is_empty(), "le souffle du micro est envoyé");
    let heard = stage.play(1.5, QUIET, 0.4);
    assert!(heard.shown && heard.seconds() > 0.8, "{}", heard.seconds());

    stage.set_mode("Désactivé");
    stage.play(1.0, QUIET, 0.4);
    let heard = stage.play(0.6, TALK, 0.4);
    assert!(!stage.mic.is_open() && !heard.shown);
    let said = stage.speaker.voice.status().unwrap().to_owned();
    assert!(said.contains("désactivé"), "{said}");
}

#[test]
fn a_missing_microphone_is_explained_then_used_once_plugged() {
    let mut stage = Stage::new();
    let heard = stage.play(0.5, TALK, 0.4);
    assert!(!heard.shown);
    let said = stage.speaker.voice.status().unwrap().to_owned();
    assert!(
        said.contains("indisponible") && said.contains("aucun micro"),
        "{said}"
    );
    stage.mic.plug(MIC_RATE);
    let heard = stage.play(2.0, TALK, 0.4);
    assert!(heard.shown && heard.seconds() > 0.5, "{}", heard.seconds());
}
