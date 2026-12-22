//! Sons des objets de la carte (`AudioEmitter`) par la Web Audio du navigateur : volume selon la
//! distance avec la même courbe que sur PC, placement à gauche ou à droite du joueur.
//!
//! Un navigateur ne laisse rien sonner avant un premier geste du joueur : [`Sounds::unlock`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use glam::Vec3;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AudioBuffer, AudioBufferSourceNode, AudioContext, GainNode, StereoPannerNode};

use crate::canvas::fetch_bytes;
use crate::session::SoundSource;

/// Part du placement gauche / droite d'un son tout à fait sur le côté : l'autre oreille
/// l'entend encore un peu.
const SIDE: f32 = 0.8;

/// Fichier demandé : absent tant qu'il se télécharge, `None` s'il est illisible.
type Slot = Rc<RefCell<Option<Option<AudioBuffer>>>>;

struct Voice {
    path: String,
    source: AudioBufferSourceNode,
    gain: GainNode,
    pan: StereoPannerNode,
}

/// Sons en cours.
pub struct Sounds {
    context: Option<AudioContext>,
    base: String,
    files: HashMap<String, Slot>,
    voices: HashMap<u32, Voice>,
    /// Sons joués une seule fois, déjà lancés.
    played: HashMap<u32, String>,
    /// Volume général choisi par le joueur (0 à 1).
    pub volume: f32,
}

impl Sounds {
    /// `base` : dossier des assets, terminé par `/`.
    pub fn new(base: String) -> Self {
        Self {
            context: None,
            base,
            files: HashMap::new(),
            voices: HashMap::new(),
            played: HashMap::new(),
            volume: 1.0,
        }
    }

    /// Le joueur a touché la page : le son est permis.
    pub fn unlock(&mut self) {
        if self.context.is_none() {
            self.context = AudioContext::new().ok();
        }
    }

    /// Sons audibles à la dernière image.
    pub fn playing(&self) -> usize {
        self.voices.len()
    }

    fn file(&mut self, context: &AudioContext, path: &str) -> Option<AudioBuffer> {
        if let Some(slot) = self.files.get(path) {
            return slot.borrow().clone().flatten();
        }
        let slot = Slot::default();
        self.files.insert(path.to_owned(), slot.clone());
        let url = format!("{}{}", self.base, path.trim_start_matches('/'));
        let context = context.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let decoded = async {
                let bytes = fetch_bytes(&url).await?;
                let data = js_sys::Uint8Array::from(bytes.as_slice()).buffer();
                let unreadable = |_| format!("{url} : son illisible");
                let promise = context.decode_audio_data(&data).map_err(unreadable)?;
                let buffer = JsFuture::from(promise).await.map_err(unreadable)?;
                buffer
                    .dyn_into::<AudioBuffer>()
                    .map_err(|_| format!("{url} : son illisible"))
            }
            .await;
            if let Err(e) = &decoded {
                crate::browser::log(&format!("Toile : {e}"));
            }
            *slot.borrow_mut() = Some(decoded.ok());
        });
        None
    }

    fn start(context: &AudioContext, buffer: &AudioBuffer, sound: &SoundSource) -> Option<Voice> {
        let source = context.create_buffer_source().ok()?;
        source.set_buffer(Some(buffer));
        source.set_loop(sound.looping);
        let gain = context.create_gain().ok()?;
        let pan = context.create_stereo_panner().ok()?;
        source.connect_with_audio_node(&pan).ok()?;
        pan.connect_with_audio_node(&gain).ok()?;
        gain.connect_with_audio_node(&context.destination()).ok()?;
        source.start().ok()?;
        Some(Voice {
            path: sound.sound.clone(),
            source,
            gain,
            pan,
        })
    }

    /// Une image : `sounds` donne chaque source et sa place par rapport au joueur (X à droite).
    pub fn update(&mut self, sounds: &[(u32, Vec3, SoundSource)]) {
        let Some(context) = self.context.clone() else {
            return;
        };
        self.played
            .retain(|id, _| sounds.iter().any(|(i, _, s)| i == id && s.playing));
        self.voices.retain(|id, voice| {
            let kept = sounds.iter().any(|(i, at, s)| {
                i == id && s.playing && s.sound == voice.path && s.gain(at.length()) > 0.0
            });
            if !kept {
                let _ = web_sys::AudioScheduledSourceNode::stop(&voice.source);
                let _ = voice.gain.disconnect();
            }
            kept
        });
        for (id, at, sound) in sounds {
            let distance = at.length();
            let gain = sound.gain(distance);
            if !sound.playing || gain <= 0.0 {
                continue;
            }
            if !self.voices.contains_key(id) {
                if self.played.get(id) == Some(&sound.sound) {
                    continue;
                }
                let Some(buffer) = self.file(&context, &sound.sound) else {
                    continue;
                };
                let Some(voice) = Self::start(&context, &buffer, sound) else {
                    continue;
                };
                self.voices.insert(*id, voice);
                if !sound.looping {
                    self.played.insert(*id, sound.sound.clone());
                }
            }
            if let Some(voice) = self.voices.get(id) {
                voice.gain.gain().set_value(gain * self.volume);
                voice
                    .source
                    .playback_rate()
                    .set_value(sound.pitch.clamp(0.05, 8.0));
                let side = at.x / distance.max(sound.min_distance.max(0.01));
                voice.pan.pan().set_value(side.clamp(-1.0, 1.0) * SIDE);
            }
        }
    }
}
