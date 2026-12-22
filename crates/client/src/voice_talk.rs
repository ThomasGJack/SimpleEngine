//! Micro du joueur en ligne : tant qu'il tient la touche, sa voix part au serveur, qui choisit
//! qui l'entend.
//!
//! Le micro reste fermé tant que le joueur n'a rien demandé. Il s'ouvre à la première phrase,
//! puis se referme [`KEEP_OPEN`] secondes après la dernière. Un texte à l'écran dit quand la
//! voix part, ou pourquoi elle ne part pas.

use se_audio::{InputFactory, Microphone};
use se_net::{ClientState, NetClient};
use se_voice::{FLAG_CHANNEL, FLAG_RADIO, Talker};
use winit::keyboard::KeyCode;

/// Parler à ceux qui sont autour, et au téléphone pendant un appel.
pub const TALK_KEY: KeyCode = KeyCode::KeyT;
/// Parler aussi à la radio et au canal vocal du joueur (`/radio`, `/vc`).
pub const RADIO_KEY: KeyCode = KeyCode::KeyB;
/// Réglage du joueur, dans l'écran « Audio » fourni.
pub const VOICE_MODE_SETTING: &str = "options.audio.voice_mode";

/// Secondes d'attente avant de refermer le micro : la phrase suivante part sans délai.
const KEEP_OPEN: f32 = 3.0;
/// Durée d'affichage d'un problème (s).
const NOTICE_SECONDS: f32 = 5.0;

/// Quand le micro écoute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TalkMode {
    /// Tant qu'une touche est tenue.
    #[default]
    PushToTalk,
    /// Dès que le joueur parle.
    Activation,
    /// Jamais.
    Off,
}

impl TalkMode {
    /// Lit la valeur du réglage [`VOICE_MODE_SETTING`]. Un texte inconnu garde la touche à
    /// tenir : le micro ne s'ouvre jamais par erreur.
    #[must_use]
    pub fn from_setting(text: &str) -> Self {
        match text {
            "Activation vocale" => Self::Activation,
            "Désactivé" => Self::Off,
            _ => Self::PushToTalk,
        }
    }
}

/// Ce que le joueur demande à cette image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TalkInput {
    /// Touche « parler » tenue.
    pub talk: bool,
    /// Touche « radio » tenue.
    pub radio: bool,
}

/// Voix du joueur, du micro au serveur.
pub struct VoiceTalk {
    /// Micro utilisé ; les tests en branchent un simulé.
    pub source: InputFactory,
    /// Quand le micro écoute.
    pub mode: TalkMode,
    microphone: Option<Microphone>,
    talker: Option<Talker>,
    /// Secondes depuis la dernière demande.
    idle: f32,
    was_wanted: bool,
    sending: bool,
    radio: bool,
    /// Problème déjà dit pour cette demande.
    refused: bool,
    notice: Option<(String, f32)>,
}

impl Default for VoiceTalk {
    fn default() -> Self {
        Self::new(se_audio::system_microphone())
    }
}

impl VoiceTalk {
    /// Micro fermé.
    #[must_use]
    pub fn new(source: InputFactory) -> Self {
        Self {
            source,
            mode: TalkMode::default(),
            microphone: None,
            talker: None,
            idle: 0.0,
            was_wanted: false,
            sending: false,
            radio: false,
            refused: false,
            notice: None,
        }
    }

    /// Une image : ouvre ou ferme le micro, et envoie ce qu'il a entendu.
    pub fn frame(&mut self, net: &mut NetClient, input: TalkInput, dt: f32) {
        if let Some((_, left)) = &mut self.notice {
            *left -= dt;
            if *left <= 0.0 {
                self.notice = None;
            }
        }
        self.sending = false;
        self.radio = input.radio;
        let held = input.talk || input.radio;
        if self.mode == TalkMode::Off || net.state() != &ClientState::Connected {
            if held && !self.was_wanted && self.mode == TalkMode::Off {
                self.say("Micro désactivé dans les options audio".to_owned());
            }
            self.was_wanted = held;
            self.close();
            return;
        }
        let gate = self.mode == TalkMode::Activation && !held;
        let wanted = held || gate;
        let begins = wanted && !self.was_wanted;
        self.was_wanted = wanted;
        if begins {
            self.refused = false;
        }
        if wanted {
            self.idle = 0.0;
            if self.microphone.is_none() {
                self.microphone = Some(Microphone::open(&self.source));
            }
        } else {
            self.idle += dt;
            if self.idle > KEEP_OPEN {
                self.close();
            }
        }
        let Some(microphone) = &self.microphone else {
            return;
        };
        let samples = microphone.take();
        if !wanted {
            return;
        }
        if let Some(problem) = microphone.problem() {
            self.refuse(format!("Micro indisponible : {problem}"));
            return;
        }
        let Some(rate) = microphone.sample_rate() else {
            return;
        };
        if self.talker.as_ref().is_none_or(|t| t.rate() != rate) {
            match Talker::new(rate) {
                Ok(talker) => self.talker = Some(talker),
                Err(e) => {
                    self.refuse(format!("Micro indisponible : {e}"));
                    return;
                }
            }
        }
        let Some(talker) = &mut self.talker else {
            return;
        };
        // Le son capté entre deux phrases, touche relâchée, n'est jamais envoyé.
        if begins {
            talker.pause();
            self.sending = !gate;
            return;
        }
        let flags = if input.radio {
            FLAG_RADIO | FLAG_CHANNEL
        } else {
            0
        };
        match talker.push(&samples, flags, gate) {
            Ok(frames) => {
                self.sending = !gate || talker.speaking();
                for frame in frames {
                    net.send_voice(&frame.encode());
                }
            }
            Err(e) => self.refuse(format!("Voix non envoyée : {e}")),
        }
    }

    /// Referme le micro (application en arrière-plan, partie quittée).
    pub fn close(&mut self) {
        self.microphone = None;
        self.talker = None;
        self.sending = false;
    }

    /// La voix du joueur part-elle en ce moment ?
    #[must_use]
    pub fn sending(&self) -> bool {
        self.sending
    }

    /// Texte à montrer : la voix part, ou la raison pour laquelle elle ne part pas.
    #[must_use]
    pub fn status(&self) -> Option<&str> {
        if self.sending {
            return Some(if self.radio {
                "Micro ouvert (radio)"
            } else {
                "Micro ouvert"
            });
        }
        self.notice.as_ref().map(|(text, _)| text.as_str())
    }

    /// Dit un problème une fois par demande : tenir la touche ne le répète pas.
    fn refuse(&mut self, text: String) {
        if !std::mem::replace(&mut self.refused, true) {
            self.say(text);
        }
    }

    fn say(&mut self, text: String) {
        eprintln!("{text}");
        self.notice = Some((text, NOTICE_SECONDS));
    }
}
