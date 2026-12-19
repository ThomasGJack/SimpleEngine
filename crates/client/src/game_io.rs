//! Entrées, audio et traductions du jeu pour les scripts Luau (phase 7).
//!
//! Le projet fournit (facultatif) `assets/input.toml` et `assets/i18n/<langue>.json`.
//! À chaque image : clavier + manettes → actions → ressource [`ScriptActions`] ;
//! après les ticks : demandes `audio.*` des scripts ([`ScriptAudio`]) → `se_audio`.
//! La carte son n'est ouverte qu'au premier son demandé.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use bevy_ecs::world::World;
use se_audio::{AudioEngine, Bus};
use se_i18n::Translator;
use se_input::{Gamepads, InputMap, InputState};
use se_script::{AudioRequest, ScriptActions, ScriptAudio, ScriptI18n};
use winit::event::KeyEvent;

/// Fichier des actions, relatif aux assets.
pub const INPUT_FILE: &str = "input.toml";
/// Dossier des traductions, relatif aux assets.
pub const I18N_DIR: &str = "i18n";

/// Entrées, audio et traductions d'un jeu en cours.
pub struct GameIo {
    assets: PathBuf,
    input: Option<InputState>,
    gamepads: Option<Gamepads>,
    audio: Option<AudioEngine>,
    audio_failed: bool,
    stamp: Option<SystemTime>,
    last_check: Instant,
    /// Messages pour la console (chargement, sons illisibles…).
    pub messages: Vec<String>,
}

impl GameIo {
    /// Charge `input.toml` et `i18n/` s'ils existent, et installe les ressources des scripts.
    pub fn load(world: &mut World, assets: &Path) -> Self {
        let mut io = Self {
            assets: assets.to_path_buf(),
            input: None,
            gamepads: None,
            audio: None,
            audio_failed: false,
            stamp: None,
            last_check: Instant::now(),
            messages: Vec::new(),
        };
        io.stamp = io.files_stamp();
        io.reload(world);
        io
    }

    /// Relit `input.toml` et les traductions (après une modification par l'IA, par exemple).
    pub fn reload(&mut self, world: &mut World) {
        let input_path = self.assets.join(INPUT_FILE);
        if input_path.exists() {
            match InputMap::load(&input_path) {
                Ok(map) => {
                    let names: Vec<String> = map.actions().map(str::to_owned).collect();
                    self.messages.push(format!(
                        "entrées : {} action(s) ({})",
                        names.len(),
                        names.join(", ")
                    ));
                    world.insert_resource(ScriptActions::new(names));
                    match &mut self.input {
                        Some(state) => state.set_map(map),
                        None => self.input = Some(InputState::new(map)),
                    }
                    if self.gamepads.is_none() {
                        self.gamepads = Some(Gamepads::new());
                    }
                }
                Err(err) => self.messages.push(err.to_string()),
            }
        }
        let i18n_dir = self.assets.join(I18N_DIR);
        if i18n_dir.is_dir() {
            match load_translator(&i18n_dir, world) {
                Ok(tr) => {
                    self.messages.push(format!(
                        "traductions : {} (langue : {})",
                        tr.languages().join(", "),
                        tr.language()
                    ));
                    world.insert_resource(ScriptI18n(tr));
                }
                Err(err) => self.messages.push(err.to_string()),
            }
        }
        if !world.contains_resource::<ScriptAudio>() {
            world.insert_resource(ScriptAudio::default());
        }
    }

    /// Date de modification la plus récente d'`input.toml` et des traductions.
    fn files_stamp(&self) -> Option<SystemTime> {
        let mut files = vec![self.assets.join(INPUT_FILE)];
        if let Ok(entries) = std::fs::read_dir(self.assets.join(I18N_DIR)) {
            files.extend(entries.filter_map(Result::ok).map(|e| e.path()));
        }
        files
            .iter()
            .filter_map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok())
            .max()
    }

    /// Relit les fichiers s'ils ont changé (au plus deux fois par seconde) : une IA qui
    /// modifie les actions ou les traductions par MCP voit l'effet sans redémarrer.
    pub fn reload_if_changed(&mut self, world: &mut World) {
        if self.last_check.elapsed() < Duration::from_millis(500) {
            return;
        }
        self.last_check = Instant::now();
        let stamp = self.files_stamp();
        if stamp != self.stamp {
            self.stamp = stamp;
            self.messages
                .push("entrées / traductions modifiées : rechargement".to_owned());
            self.reload(world);
        }
    }

    /// Le projet a des actions (`input.toml`).
    #[must_use]
    pub fn has_actions(&self) -> bool {
        self.input.is_some()
    }

    /// Événement clavier de la fenêtre.
    pub fn handle_key_event(&mut self, event: &KeyEvent) {
        if let Some(input) = &mut self.input {
            input.handle_key_event(event);
        }
    }

    /// Relâche toutes les entrées (perte de focus).
    pub fn release_all(&mut self, world: &mut World) {
        if let Some(input) = &mut self.input {
            input.release_all();
        }
        if let Some(mut actions) = world.get_resource_mut::<ScriptActions>() {
            actions.release_all();
        }
    }

    /// Avant les ticks : manettes, puis actions → [`ScriptActions`].
    pub fn before_ticks(&mut self, world: &mut World) {
        self.reload_if_changed(world);
        let Some(input) = &mut self.input else {
            return;
        };
        if let Some(pads) = &mut self.gamepads {
            pads.poll(input);
        }
        input.update();
        let Some(mut actions) = world.get_resource_mut::<ScriptActions>() else {
            return;
        };
        let names: Vec<String> = actions.known().map(str::to_owned).collect();
        for name in names {
            actions.record(&name, input.pressed(&name), input.value(&name));
        }
    }

    /// Après les ticks : joue les demandes audio des scripts.
    pub fn after_ticks(&mut self, world: &mut World) {
        let Some(mut queue) = world.get_resource_mut::<ScriptAudio>() else {
            return;
        };
        let requests = queue.drain();
        if requests.is_empty() || self.audio_failed {
            return;
        }
        if self.audio.is_none() {
            match AudioEngine::new_or_silent() {
                Ok(engine) => self.audio = Some(engine),
                Err(err) => {
                    self.messages.push(err.to_string());
                    self.audio_failed = true;
                    return;
                }
            }
        }
        let Some(audio) = &mut self.audio else {
            return;
        };
        for request in requests {
            let result = match request {
                AudioRequest::Play { bus, path } => bus
                    .parse::<Bus>()
                    .and_then(|bus| audio.play(bus, self.assets.join(path))),
                AudioRequest::Music { path } => audio.play_music(self.assets.join(path)),
                AudioRequest::StopMusic => {
                    audio.stop_music();
                    Ok(())
                }
                AudioRequest::Volume { bus, volume } => bus.parse::<Bus>().map(|bus| {
                    audio.set_volume(bus, volume);
                }),
            };
            if let Err(err) = result {
                self.messages.push(err.to_string());
            }
        }
    }

    /// Arrêt de la simulation : coupe la musique, relâche les entrées.
    pub fn stop(&mut self, world: &mut World) {
        if let Some(audio) = &mut self.audio {
            audio.stop_music();
        }
        self.release_all(world);
        if let Some(mut queue) = world.get_resource_mut::<ScriptAudio>() {
            queue.drain();
        }
    }

    /// Moteur audio, s'il a été ouvert (tests).
    #[must_use]
    pub fn audio(&self) -> Option<&AudioEngine> {
        self.audio.as_ref()
    }

    /// État des entrées (tests : appuis simulés).
    pub fn input_mut(&mut self) -> Option<&mut InputState> {
        self.input.as_mut()
    }

    /// Remplace le moteur audio (tests : moteur muet).
    pub fn set_audio(&mut self, audio: AudioEngine) {
        self.audio = Some(audio);
    }
}

/// Langue de départ : celle déjà choisie dans le monde, sinon « en », sinon la première.
fn load_translator(dir: &Path, world: &World) -> Result<Translator, se_i18n::I18nError> {
    let probe = Translator::load_dir(dir, "en").or_else(|_| {
        let first = std::fs::read_dir(dir)
            .ok()
            .and_then(|entries| {
                let mut names: Vec<String> = entries
                    .filter_map(Result::ok)
                    .filter_map(|e| {
                        let p = e.path();
                        (p.extension()? == "json")
                            .then(|| p.file_stem()?.to_str().map(str::to_owned))
                            .flatten()
                    })
                    .collect();
                names.sort();
                names.into_iter().next()
            })
            .unwrap_or_default();
        Translator::load_dir(dir, &first)
    })?;
    let mut tr = probe;
    if let Some(current) = world.get_resource::<ScriptI18n>() {
        let _ = tr.set_language(current.0.language());
    }
    Ok(tr)
}
