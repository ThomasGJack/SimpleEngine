//! Entrées, audio et traductions du jeu pour les scripts Luau (phase 7).
//!
//! Le projet fournit (facultatif) `assets/input.toml` et `assets/i18n/<langue>.json`.
//! À chaque image : clavier, souris et manettes → actions de chaque joueur de l'écran →
//! ressource [`ScriptActions`] (phase 131 : contextes, touches choisies par le joueur gardées
//! dans son dossier, vibrations) ;
//! après les ticks : demandes `audio.*` des scripts ([`ScriptAudio`]) → `se_audio`.
//! La carte son n'est ouverte qu'au premier son demandé.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::touch_view::TouchInput;
use se_access::{CommandSets, PlayerAssist};
use se_audio::contact::WorldSounds;
use se_audio::{
    AudioEmitter, AudioEngine, Bus, Listening, ListeningChoice, MIXER_CONFIG_FILE,
    MUSIC_CONFIG_FILE, MixDirector, MusicDirector, MusicTrigger, SpatialAudio, load_mix_director,
    load_music_director,
};
use se_ecs::world::World;
use se_i18n::Translator;
use se_input::{
    Binding, Capture, Gamepads, InputDevice, InputMap, InputState, LocalPlayers, Motion, PadChange,
    TouchOutput, TouchSettings,
};
use se_script::{AudioRequest, InputRequest, ScriptActions, ScriptAudio, ScriptI18n};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta};
use winit::keyboard::PhysicalKey;

/// Fichier des actions, relatif aux assets.
pub const INPUT_FILE: &str = "input.toml";
/// Touches et réglages choisis par le joueur, dans son dossier de données.
pub const USER_INPUT_FILE: &str = "input_user.toml";
/// Réglages tactiles choisis par le joueur, dans son dossier de données.
pub const USER_TOUCH_FILE: &str = "touch_user.toml";

/// Lit le gyroscope de l'appareil : rotation depuis la dernière lecture, `None` s'il n'y en a
/// pas. L'argument dit si le jeu s'en sert ; sinon l'appareil peut l'éteindre.
pub type MotionSource = Box<dyn FnMut(bool) -> Option<Motion>>;
/// Dossier des traductions, relatif aux assets.
pub const I18N_DIR: &str = "i18n";

/// Entrées du jeu : joueurs de l'écran, manettes, choix de touche en cours.
struct GameInput {
    players: LocalPlayers,
    /// Carte du jeu, sans les choix du joueur.
    base: InputMap,
    pads: Gamepads,
    /// Joueur et action dont on attend la nouvelle touche.
    rebinding: Option<(u8, String)>,
}

/// Durée (s) d'une vibration de pneu abîmé, relancée tant qu'il secoue.
const SHAKE_SECONDS: f32 = 0.15;
/// Fondu (s) des sons de la scène quittée.
const SCENE_FADE_SECS: f32 = 0.3;

/// Entrées, audio et traductions d'un jeu en cours.
pub struct GameIo {
    assets: PathBuf,
    /// Dossier des données du joueur (`None` : ses touches ne sont pas gardées).
    user_dir: Option<PathBuf>,
    input: Option<GameInput>,
    audio: Option<AudioEngine>,
    audio_failed: bool,
    /// Volumes de l'écran d'options déjà donnés à `audio`.
    volumes: Option<crate::player_options::Volumes>,
    spatial: SpatialAudio,
    wind: crate::wind_sound::WindVoices,
    last_audio_sync: Option<Instant>,
    /// Scène dont les sons sont en cours ; `None` : partie pas commencée.
    heard_scene: Option<se_core::SceneLoads>,
    /// Temps restant (s) de la vibration d'un pneu abîmé.
    shaken: f32,
    stamp: Option<SystemTime>,
    last_check: Instant,
    /// Écran tactile (phase 147) : `touch.toml` ou liaisons de manette.
    pub touch: TouchInput,
    /// Gyroscope (téléphone, ou essai).
    pub motion: Option<MotionSource>,
    /// Boutons tactiles changés depuis la dernière image, pour les écrans du jeu (« Pause »).
    touched: Vec<TouchOutput>,
    /// Contexte pour lequel les commandes utiles ont été choisies.
    shown_for: Option<Option<String>>,
    /// Langue des boutons tactiles.
    touch_language: Option<String>,
    /// Touches et boutons gardés par un menu ouvert.
    menu_keys: Vec<Binding>,
    /// Messages pour la console (chargement, sons illisibles…).
    pub messages: Vec<String>,
    /// Dernière relecture des sons à montrer.
    last_radar: Instant,
    /// Origine des dates des gestes du regard.
    started: Instant,
    /// Touches de changement et jeu de commandes montrés (une seule main).
    shown_sets: Option<(Vec<Binding>, bool)>,
}

/// La vue suit la souris à chaque image, entrées lues après l'attente de l'écran.
/// `SE_LIVE_LOOK=off` rend l'ancien comportement, pour mesurer le gain sur une même version.
#[must_use]
pub fn live_look() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("SE_LIVE_LOOK").as_deref() != Ok("off"))
}

impl GameIo {
    /// Charge `input.toml` et `i18n/` s'ils existent, et installe les ressources des scripts.
    pub fn load(world: &mut World, assets: &Path) -> Self {
        let mut io = Self {
            assets: assets.to_path_buf(),
            user_dir: None,
            input: None,
            audio: None,
            audio_failed: false,
            volumes: None,
            spatial: SpatialAudio::new(),
            wind: crate::wind_sound::WindVoices::default(),
            last_audio_sync: None,
            heard_scene: None,
            shaken: 0.0,
            last_radar: Instant::now(),
            started: Instant::now(),
            shown_sets: None,
            stamp: None,
            last_check: Instant::now(),
            touch: TouchInput::default(),
            motion: None,
            touched: Vec::new(),
            shown_for: None,
            touch_language: None,
            menu_keys: crate::game_ui::menu_bindings(),
            messages: Vec::new(),
        };
        io.stamp = io.files_stamp();
        io.reload(world);
        io
    }

    /// Dossier des assets.
    #[must_use]
    pub fn assets(&self) -> &Path {
        &self.assets
    }

    /// Relit `input.toml` et les traductions (après une modification par l'IA, par exemple).
    pub fn reload(&mut self, world: &mut World) {
        let input_path = self.assets.join(INPUT_FILE);
        if input_path.exists() {
            match InputMap::load(&input_path) {
                Ok(map) => self.use_map(world, map),
                Err(err) => self.messages.push(err.to_string()),
            }
        }
        prepare_texts_and_sounds(world, &self.assets, &mut self.messages);
        self.load_touch(world);
    }

    /// Commandes tactiles, dans la langue du jeu : la traduction `action.<nom>` l'emporte sur le
    /// nom que le moteur donne à une action.
    fn load_touch(&mut self, world: &World) {
        let texts = world.get_resource::<ScriptI18n>().map(|i| &i.0);
        let french = texts.is_none_or(|t| t.language().starts_with("fr"));
        let name = |action: &str| {
            texts
                .and_then(|t| t.get(&format!("action.{action}")))
                .map_or_else(|| se_input::action_name(action, french), str::to_owned)
        };
        let map = self.input.as_ref().map(|i| &i.base);
        if let Err(err) = self.touch.load(&self.assets, map, &name) {
            self.messages.push(err);
        }
        self.touch_language = texts.map(|t| t.language().to_owned());
        self.shown_for = None;
    }

    /// Dossier des données du joueur : ses touches y sont relues et gardées.
    pub fn set_user_dir(&mut self, world: &mut World, dir: PathBuf) {
        let error = crate::accessibility::set_user_dir(world, &self.assets, &dir);
        self.messages.extend(error);
        self.messages
            .extend(crate::player_options::set_user_dir(world, &dir));
        self.messages
            .extend(crate::auto_tune::set_dir(world, &dir, true));
        let chosen = dir.join(USER_TOUCH_FILE);
        if chosen.exists() {
            match TouchSettings::load(&chosen) {
                Ok(settings) => self.touch.choose(Some(settings)),
                Err(err) => self
                    .messages
                    .push(format!("réglages tactiles du joueur ignorés : {err}")),
            }
        }
        self.user_dir = Some(dir);
        if let Some(base) = self.input.as_ref().map(|i| i.base.clone()) {
            self.use_map(world, base);
        }
    }

    /// Prend la carte du jeu, y applique les choix du joueur et prévient les scripts.
    fn use_map(&mut self, world: &mut World, base: InputMap) {
        let mut map = base.clone();
        if let Some(path) = self.user_dir.as_ref().map(|d| d.join(USER_INPUT_FILE))
            && path.exists()
        {
            match InputMap::load(&path) {
                Ok(user) => map.overlay(&user),
                Err(err) => self
                    .messages
                    .push(format!("touches du joueur ignorées : {err}")),
            }
        }
        let names: Vec<&str> = map.actions().collect();
        let contexts: Vec<&str> = map.contexts().map(|(n, _)| n).collect();
        self.messages.push(format!(
            "entrées : {} action(s) ({}){}{}",
            names.len(),
            names.join(", "),
            if contexts.is_empty() {
                String::new()
            } else {
                format!(", contextes : {}", contexts.join(", "))
            },
            match map.settings().players {
                1 => String::new(),
                n => format!(", {n} joueurs sur cet écran"),
            }
        ));
        let first = self.input.is_none();
        let input = self.input.get_or_insert_with(|| GameInput {
            players: LocalPlayers::new(map.clone()),
            base: base.clone(),
            pads: Gamepads::new(),
            rebinding: None,
        });
        let new_count = first || input.base.settings().players != base.settings().players;
        input.base = base;
        input.players.set_map(&map);
        if !world.contains_resource::<ScriptActions>() {
            world.insert_resource(ScriptActions::default());
        }
        if let Some(mut actions) = world.get_resource_mut::<ScriptActions>() {
            describe_map(&map, input.players.first_mut().active_map(), &mut actions);
            if new_count {
                actions.set_player_count(input.players.count());
            }
        }
        world.insert_resource(PlayerAssist {
            settings: map.assist(),
            ..PlayerAssist::default()
        });
        self.shown_sets = None;
    }

    /// Date de modification la plus récente d'`input.toml`, des traductions et de l'accessibilité.
    fn files_stamp(&self) -> Option<SystemTime> {
        let mut files = vec![
            self.assets.join(INPUT_FILE),
            self.assets.join(se_input::TOUCH_FILE),
            self.assets.join(MUSIC_CONFIG_FILE),
            self.assets.join(MIXER_CONFIG_FILE),
            self.assets.join(se_ui::ACCESSIBILITY_FILE),
        ];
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
            input.players.handle_key_event(event);
        }
    }

    /// Bouton de souris de la fenêtre.
    pub fn handle_mouse_button(&mut self, button: MouseButton, state: ElementState) {
        if let Some(input) = &mut self.input {
            input.players.handle_mouse_button(button, state);
        }
    }

    /// Molette de la fenêtre.
    pub fn handle_scroll(&mut self, delta: MouseScrollDelta) {
        if let Some(input) = &mut self.input {
            input.players.handle_scroll(delta);
        }
    }

    /// Mouvement brut de la souris (vers la droite, vers le bas).
    pub fn move_mouse(&mut self, right: f32, down: f32) {
        if let Some(input) = &mut self.input {
            input.players.move_mouse(right, down);
        }
    }

    /// Le jeu utilise cette touche : elle ne doit pas servir de raccourci à la fenêtre.
    #[must_use]
    pub fn uses_key(&self, event: &KeyEvent) -> bool {
        let PhysicalKey::Code(code) = event.physical_key else {
            return false;
        };
        let name = format!("{code:?}");
        self.uses(|b| matches!(b, Binding::Key(k) if *k == name))
    }

    /// Le jeu utilise la molette.
    #[must_use]
    pub fn uses_wheel(&self) -> bool {
        self.uses(|b| matches!(b, Binding::Wheel(_)))
    }

    fn uses(&self, test: impl Fn(&Binding) -> bool) -> bool {
        self.input.as_ref().is_some_and(|input| {
            let map = input.players.map();
            map.actions().any(|a| {
                map.contexts()
                    .map(|(name, _)| Some(name))
                    .chain([None])
                    .any(|c| map.bindings_in(c, a).iter().any(&test))
            })
        })
    }

    /// La souris doit être cachée et gardée dans la fenêtre : demande d'un script, sinon
    /// contexte du premier joueur.
    #[must_use]
    pub fn wants_mouse_capture(&self, world: &World) -> bool {
        let Some(input) = &self.input else {
            return false;
        };
        world
            .get_resource::<ScriptActions>()
            .and_then(|a| a.capture_mouse)
            .unwrap_or_else(|| {
                input
                    .players
                    .player(1)
                    .is_some_and(InputState::wants_mouse_capture)
            })
    }

    /// Application mise en arrière-plan (téléphone) : rend la carte son, ou la reprend.
    pub fn set_suspended(&mut self, suspended: bool) {
        if let Some(audio) = &mut self.audio {
            audio.set_suspended(suspended);
        }
        // Le téléphone bouge dans la poche ou sur une autre application : ce n'est pas une visée,
        // et le capteur éteint ménage la batterie.
        if suspended && let Some(read) = &mut self.motion {
            read(false);
        }
    }

    /// Boutons tactiles enfoncés ou relâchés depuis le dernier appel : les écrans du jeu les
    /// reçoivent comme ceux d'une manette.
    pub fn take_touched(&mut self) -> Vec<TouchOutput> {
        std::mem::take(&mut self.touched)
    }

    /// Relâche toutes les entrées (perte de focus).
    pub fn release_all(&mut self, world: &mut World) {
        self.touch.release_all();
        if let Some(input) = &mut self.input {
            input.players.release_all();
        }
        if let Some(mut actions) = world.get_resource_mut::<ScriptActions>() {
            actions.release_all();
        }
    }

    /// Avant les ticks : demandes des scripts, manettes, puis actions → [`ScriptActions`].
    /// `elapsed` est la durée de jeu que ces ticks vont couvrir (vitesse de visée au stick).
    pub fn before_ticks(&mut self, world: &mut World, elapsed: Duration) {
        self.reload_if_changed(world);
        self.apply_assist(world);
        let language = world.get_resource::<ScriptI18n>().map(|i| i.0.language());
        if language != self.touch_language.as_deref() {
            self.load_touch(world);
        }
        self.show_useful_controls();
        let dt = elapsed.as_secs_f32();
        let motion = self.read_motion();
        let has_gyro = motion.is_some();
        for output in self.touch.outputs(dt, motion) {
            if let Some((key, pressed)) = output.key() {
                crate::keys::set_key(world, key, pressed);
            }
            if let Some(input) = &mut self.input {
                output.apply(input.players.first_mut());
            }
            if matches!(output, TouchOutput::Press(..)) {
                self.touched.push(output);
            }
        }
        let menu_open = crate::game_ui::GameUi::takes_input(world);
        let Some(input) = &mut self.input else {
            return;
        };
        let device = input.players.first_mut().last_device();
        crate::key_labels::publish(world, Some(input.players.map()), device);
        let Some(mut actions) = world.get_resource_mut::<ScriptActions>() else {
            return;
        };
        let fingers = self.touch.touches();
        if actions.touch.fingers != fingers {
            actions.touch.fingers = fingers;
        }
        if actions.touch.gyro != has_gyro {
            actions.touch.gyro = has_gyro;
        }
        input.players.set_count(actions.player_count());
        for change in input.pads.poll_players(&mut input.players) {
            let (pad, text) = match change {
                PadChange::Joined(pad, player) => (pad, format!("branchée : joueur {player}")),
                PadChange::Left(pad, player) => {
                    (pad, format!("débranchée : joueur {player} en attente"))
                }
            };
            let name = input.pads.name(pad).unwrap_or_default();
            self.messages.push(format!("manette {name} {text}"));
        }
        for player in 1..=input.players.count() {
            let context = actions.player(player).ok().and_then(|p| p.context.clone());
            if let (Some(context), Some(state)) = (context, input.players.player_mut(player))
                && state.context() != Some(context.as_str())
                && let Err(err) = state.set_context(&context)
            {
                self.messages.push(err);
            }
        }
        for request in actions.drain_requests() {
            let base = input.base.clone();
            let mut map = input.players.map().clone();
            match request {
                InputRequest::Rebind { action, player } => {
                    if let Some(state) = input.players.player_mut(player) {
                        state.listen();
                        input.rebinding = Some((player, action));
                    }
                    continue;
                }
                InputRequest::CancelRebind => {
                    if let Some((player, _)) = input.rebinding.take()
                        && let Some(state) = input.players.player_mut(player)
                    {
                        state.stop_listening();
                    }
                    continue;
                }
                InputRequest::Touch(changes) => {
                    match changed_touch(&self.touch, changes) {
                        Ok(settings) => {
                            self.touch.choose(Some(settings));
                            save_touch(self.user_dir.as_deref(), &self.touch, &mut self.messages);
                        }
                        Err(err) => self.messages.push(err),
                    }
                    continue;
                }
                InputRequest::EditTouch(editing) => {
                    if self.touch.edit(editing) {
                        save_touch(self.user_dir.as_deref(), &self.touch, &mut self.messages);
                    }
                    continue;
                }
                InputRequest::ResetBindings => map = base,
                InputRequest::MouseScale(scale) => {
                    let mut settings = map.settings();
                    // `input.toml` refuse les sensibilités nulles et au-delà de 10.
                    settings.mouse_sensitivity =
                        (base.settings().mouse_sensitivity * scale).clamp(0.001, 10.0);
                    if let Err(err) = map.set_settings(settings) {
                        self.messages.push(err);
                        continue;
                    }
                }
                InputRequest::InvertMouse(on) => {
                    let mut settings = map.settings();
                    settings.invert_mouse_y = on;
                    if let Err(err) = map.set_settings(settings) {
                        self.messages.push(err);
                        continue;
                    }
                }
                InputRequest::MouseSensitivity(value) => {
                    let mut settings = map.settings();
                    settings.mouse_sensitivity = value;
                    if let Err(err) = map.set_settings(settings) {
                        self.messages.push(err);
                        continue;
                    }
                }
            }
            input.players.set_map(&map);
            describe_map(&map, input.players.first_mut().active_map(), &mut actions);
            save_user_map(self.user_dir.as_deref(), &map, input, &mut self.messages);
        }
        let settings = touch_json(&self.touch);
        if actions.touch.settings != settings {
            actions.touch.settings = settings;
        }
        let taken: &[Binding] = if menu_open { &self.menu_keys } else { &[] };
        input.players.reserve(taken);
        input.players.advance(elapsed.as_secs_f32());
        if let Some((player, action)) = input.rebinding.clone()
            && let Some(capture) = input
                .players
                .player_mut(player)
                .and_then(InputState::take_captured)
        {
            input.rebinding = None;
            if let Capture::Chosen(binding) = capture {
                let mut map = input.players.map().clone();
                let context = input
                    .players
                    .player(player)
                    .and_then(|s| s.context().map(str::to_owned));
                // L'action peut appartenir à un autre contexte que celui en cours (menu).
                let owner = context
                    .filter(|c| !map.bindings_in(Some(c), &action).is_empty())
                    .or_else(|| {
                        map.contexts()
                            .find(|(name, _)| !map.bindings_in(Some(name), &action).is_empty())
                            .filter(|_| map.bindings_in(None, &action).is_empty())
                            .map(|(name, _)| name.to_owned())
                    });
                match map.rebind(owner.as_deref(), &action, binding.clone()) {
                    Ok(done) => {
                        self.messages.push(format!(
                            "« {action} » : {binding}{}",
                            done.swapped_with
                                .map(|o| format!(" (échangée avec « {o} »)"))
                                .unwrap_or_default()
                        ));
                        input.players.set_map(&map);
                        describe_map(&map, input.players.first_mut().active_map(), &mut actions);
                        save_user_map(self.user_dir.as_deref(), &map, input, &mut self.messages);
                    }
                    Err(err) => self.messages.push(err),
                }
            }
        }
        let rebinding = input.rebinding.as_ref().map(|(_, action)| action.clone());
        if actions.rebinding != rebinding {
            actions.rebinding = rebinding;
        }
        // Commandes à une main : les touches à montrer changent avec le jeu de commandes.
        let state = input.players.first_mut();
        let sets = state
            .one_hand()
            .filter(|l| !l.switch.is_empty())
            .map(|l| (l.switch.clone(), state.second_set()));
        if self.shown_sets != sets {
            describe_map(state.map(), state.active_map(), &mut actions);
        }
        let names: Vec<String> = actions.known().map(str::to_owned).collect();
        for player in 1..=input.players.count() {
            let device = if input.players.has_device(player) {
                match input.players.player(player).map(InputState::last_device) {
                    _ if player > 1 => "gamepad",
                    Some(InputDevice::Gamepad) => "gamepad",
                    Some(InputDevice::Touch) => "touch",
                    _ => "keyboard",
                }
            } else {
                "none"
            };
            let (Some(state), Ok(seen)) =
                (input.players.player(player), actions.player_mut(player))
            else {
                continue;
            };
            if seen.device != device {
                device.clone_into(&mut seen.device);
            }
            for name in &names {
                seen.record(name, state.pressed(name), state.value(name));
                seen.record_motion(name, state.motion(name));
            }
        }
        let rumbles = actions.drain_rumbles();
        for player in 1..=input.players.count() {
            let Some(state) = input.players.player(player) else {
                continue;
            };
            let moves: Vec<(String, f32)> =
                names.iter().map(|n| (n.clone(), state.motion(n))).collect();
            let help = se_access::aim_moves(
                world,
                state.map(),
                state.context(),
                player,
                &moves,
                elapsed.as_secs_f32(),
            );
            if let (Some(help), Some(mut actions)) =
                (help, world.get_resource_mut::<ScriptActions>())
                && let Ok(seen) = actions.player_mut(player)
            {
                for (name, amount) in help {
                    seen.record_motion(&name, amount);
                }
            }
        }
        // Un pneu abîmé se sent dans la manette ; ce que demande le jeu passe avant.
        let shake = se_vehicle::felt_shake(world);
        self.shaken = (self.shaken - elapsed.as_secs_f32()).max(0.0);
        if shake > 0.05 && self.shaken == 0.0 && rumbles.is_empty() {
            self.shaken = SHAKE_SECONDS;
            for pad in input.players.pads_of(1) {
                input
                    .pads
                    .rumble(pad, 0.5 * shake, 0.25 * shake, SHAKE_SECONDS);
            }
        }
        for rumble in rumbles {
            for pad in input.players.pads_of(rumble.player) {
                input
                    .pads
                    .rumble(pad, rumble.strong, rumble.weak, rumble.seconds);
            }
        }
    }

    /// Aides changées dans le monde (écran d'options, IA, jeu) : appliquées et gardées.
    fn apply_assist(&mut self, world: &mut World) {
        let Some(input) = &mut self.input else {
            return;
        };
        let Some(wanted) = world.get_resource::<PlayerAssist>().cloned() else {
            return;
        };
        let mut map = input.players.map().clone();
        if wanted.settings != map.assist() {
            if let Err(err) = map.set_assist(wanted.settings) {
                self.messages.push(err);
            } else {
                input.players.set_map(&map);
                save_user_map(self.user_dir.as_deref(), &map, input, &mut self.messages);
                if let Some(mut actions) = world.get_resource_mut::<ScriptActions>() {
                    describe_map(&map, input.players.first_mut().active_map(), &mut actions);
                }
            }
            // Un réglage refusé ne reste pas affiché.
            if let Some(mut assist) = world.get_resource_mut::<PlayerAssist>() {
                assist.settings = map.assist();
            }
        }
        let state = input.players.first_mut();
        let sets = state
            .one_hand()
            .filter(|l| !l.switch.is_empty())
            .map(|l| (l.switch.clone(), state.second_set()));
        let left_out = state
            .one_hand()
            .map(|l| l.left_out.clone())
            .unwrap_or_default();
        if (self.shown_sets != sets || wanted.left_out != left_out)
            && let Some(mut assist) = world.get_resource_mut::<PlayerAssist>()
        {
            assist.sets = sets.as_ref().map(|(switch, second)| CommandSets {
                switch: switch
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" / "),
                second: *second,
            });
            assist.left_out = left_out;
            self.shown_sets = sets;
        }
    }

    /// Cache les commandes tactiles qui ne servent pas dans le contexte en cours. Une touche que
    /// la carte ne connaît pas est lue directement par un script : elle reste.
    fn show_useful_controls(&mut self) {
        let Some(input) = &self.input else { return };
        let context = input
            .players
            .player(1)
            .and_then(InputState::context)
            .map(str::to_owned);
        if self.shown_for.as_ref() == Some(&context) {
            return;
        }
        let map = input.players.map();
        self.touch
            .show_only(|b| map.may_serve(b, context.as_deref()));
        self.shown_for = Some(context);
    }

    /// Lit le gyroscope, et l'éteint quand aucun réglage ne s'en sert.
    fn read_motion(&mut self) -> Option<Motion> {
        let wanted = self
            .touch
            .controls()
            .is_some_and(|c| c.settings().gyro != se_input::GyroMode::Off);
        self.motion.as_mut().and_then(|read| read(wanted))
    }

    /// Regard immédiat ([`se_camera::live`]) : note ce que le joueur a fait, souris pas encore
    /// lue par la logique comprise. Après [`Self::before_ticks`], ou pour montrer une image
    /// pendant un tick long.
    pub fn sample_look(&self, world: &mut World) {
        if !live_look() {
            return;
        }
        let players = self.input.as_ref().map(|i| &i.players);
        se_camera::live::sample(world, self.look_clock(), |turning| {
            let Some(state) = players.and_then(|p| p.player(turning.player)) else {
                return glam::DVec2::ZERO;
            };
            let [left, right, up, down] = turning
                .actions
                .each_ref()
                .map(|a| f64::from(state.waiting_motion(a)));
            glam::DVec2::new(right - left, up - down)
        });
    }

    /// Tourne les caméras montrées vers le regard le plus récent, pour l'image à `alpha` entre
    /// les deux derniers ticks. `lag` : retard de l'affichage sur la logique.
    pub fn show_look(&self, world: &mut World, lag: Duration, alpha: f32) {
        if !live_look() {
            return;
        }
        se_camera::live::show(world, self.look_clock(), lag.as_secs_f64(), alpha);
    }

    fn look_clock(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Après les ticks : joue les demandes audio des scripts, puis l'audio spatial
    /// (sources, murs, pièces) et la musique dynamique de la scène.
    pub fn after_ticks(&mut self, world: &mut World) {
        let elapsed = self.last_radar.elapsed().as_secs_f32().min(0.25);
        crate::hud::listen(world, elapsed);
        se_vehicle::update_vehicle_sounds(world, elapsed, None);
        self.last_radar = Instant::now();
        let requests = world
            .get_resource_mut::<ScriptAudio>()
            .map(|mut q| q.drain())
            .unwrap_or_default();
        // Des voix en cours continuent d'être suivies : leur source a pu disparaître.
        let spatial = has_spatial_audio(world) || self.spatial.has_voices();
        let windy = self.wind.listen(world);
        let scene = world
            .get_resource::<se_core::SceneLoads>()
            .copied()
            .unwrap_or_default();
        let left = self
            .heard_scene
            .replace(scene)
            .is_some_and(|old| old != scene);
        if left && let Some(audio) = &mut self.audio {
            // Le clic du bouton « Retour » s'entend jusqu'au bout.
            audio.stop_sounds(Some(Bus::Ui), SCENE_FADE_SECS);
        }
        let idle = requests.is_empty() && !spatial && !windy && self.audio.is_none();
        if idle || self.audio_failed {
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
        self.apply_volumes(world);
        let Some(audio) = &mut self.audio else {
            return;
        };
        self.messages
            .extend(self.spatial.sync_console(world, audio));
        if let Err(err) = self.wind.play(audio) {
            let message = format!("son du vent : {err}");
            if !self.messages.contains(&message) {
                self.messages.push(message);
            }
        }
        for request in requests {
            let done = perform(world, audio, &self.assets, request);
            self.messages.extend(done.err());
        }
        let now = Instant::now();
        let dt = self
            .last_audio_sync
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32().min(0.25));
        self.last_audio_sync = Some(now);
        // Relu ici : une demande de musique vient peut-être de l'activer.
        if !spatial && !has_spatial_audio(world) {
            let warnings = self.spatial.sync_mix(world, audio, dt);
            self.messages.extend(warnings);
            return;
        }
        let report = self.spatial.sync(world, audio, &self.assets, dt);
        if let Some(change) = report.music_change {
            self.messages
                .push(format!("musique : « {} »", change.state));
        }
        for warning in report.warnings {
            if !self.messages.contains(&warning) {
                self.messages.push(warning);
            }
        }
    }

    /// Partie en ligne : joue les demandes `audio.*` des scripts du joueur sur `engine`, celui
    /// de la session, qui s'occupe déjà des sons du monde. Il s'ouvre au premier son demandé.
    pub fn play_scripts(&mut self, world: &mut World, engine: &mut Option<AudioEngine>) {
        let requests = world
            .get_resource_mut::<ScriptAudio>()
            .map(|mut q| q.drain())
            .unwrap_or_default();
        if requests.is_empty() || self.audio_failed {
            return;
        }
        if engine.is_none() {
            match AudioEngine::new_or_silent() {
                Ok(opened) => *engine = Some(opened),
                Err(err) => {
                    self.messages.push(err.to_string());
                    self.audio_failed = true;
                    return;
                }
            }
        }
        let Some(engine) = engine else {
            return;
        };
        for request in requests {
            let done = perform(world, engine, &self.assets, request);
            self.messages.extend(done.err());
        }
    }

    /// Volumes choisis par le joueur. À appeler aussi pendant une pause, où
    /// [`Self::after_ticks`] ne tourne pas : c'est là que les menus d'options s'ouvrent.
    pub fn apply_volumes(&mut self, world: &World) {
        if let Some(audio) = &mut self.audio {
            crate::player_options::apply_volumes(world, audio, &mut self.volumes);
        }
    }

    /// Partie en pause : fige les sons et la musique, qui reprennent ensuite où ils en étaient.
    pub fn set_paused(&mut self, paused: bool) {
        if let Some(audio) = &mut self.audio {
            audio.set_paused(paused);
        }
    }

    /// Arrêt de la simulation : coupe tous les sons et la musique, relâche les entrées.
    pub fn stop(&mut self, world: &mut World) {
        if let Some(audio) = &mut self.audio {
            // Un bus figé n'écouterait pas la demande d'arrêt.
            audio.set_paused(false);
            audio.stop_sounds(None, 0.0);
            audio.stop_music();
            self.spatial.stop_all(audio);
            self.wind.stop(audio);
        }
        self.last_audio_sync = None;
        self.heard_scene = None;
        self.release_all(world);
        if let Some(input) = &mut self.input {
            if let Some((player, _)) = input.rebinding.take()
                && let Some(state) = input.players.player_mut(player)
            {
                state.stop_listening();
            }
            for pad in (1..=input.players.count()).flat_map(|p| input.players.pads_of(p)) {
                input.pads.rumble(pad, 0.0, 0.0, 0.0);
            }
            if let Some(mut actions) = world.get_resource_mut::<ScriptActions>() {
                actions.reset_session();
                actions.set_player_count(input.base.settings().players);
            }
        }
        if let Some(mut director) = world.get_resource_mut::<MixDirector>() {
            director.release(None);
        }
        if let Some(mut queue) = world.get_resource_mut::<ScriptAudio>() {
            queue.clear_mix();
            queue.drain();
        }
    }

    /// Moteur audio, s'il a été ouvert (tests).
    #[must_use]
    pub fn audio(&self) -> Option<&AudioEngine> {
        self.audio.as_ref()
    }

    /// Entrées du premier joueur (tests : appuis simulés).
    pub fn input_mut(&mut self) -> Option<&mut InputState> {
        self.input.as_mut().map(|i| i.players.first_mut())
    }

    /// Entrées de tous les joueurs (tests : manettes simulées).
    pub fn players_mut(&mut self) -> Option<&mut LocalPlayers> {
        self.input.as_mut().map(|i| &mut i.players)
    }

    /// Moteur audio, ouvert au besoin ; `None` si la carte son est inutilisable.
    pub fn open_audio(&mut self, world: &World) -> Option<&mut AudioEngine> {
        if self.audio.is_none() && !self.audio_failed {
            match AudioEngine::new_or_silent() {
                Ok(engine) => self.audio = Some(engine),
                Err(err) => {
                    self.messages.push(err.to_string());
                    self.audio_failed = true;
                }
            }
        }
        self.apply_volumes(world);
        self.audio.as_mut()
    }

    /// Remplace le moteur audio (tests : moteur muet).
    pub fn set_audio(&mut self, audio: AudioEngine) {
        self.spatial = SpatialAudio::new();
        self.wind = crate::wind_sound::WindVoices::default();
        self.volumes = None;
        self.audio = Some(audio);
    }
}

/// Décrit la carte aux scripts : actions, contextes, touches à afficher.
/// `shown` est la carte réellement jouée (disposition à une main comprise).
fn describe_map(map: &InputMap, shown: &InputMap, actions: &mut ScriptActions) {
    actions.set_known(
        map.actions().map(str::to_owned),
        map.contexts().map(|(name, _)| name.to_owned()),
        map.start_context().map(str::to_owned),
    );
    actions.bindings = map
        .actions()
        .map(|a| {
            let bindings = shown.bindings(a).iter().map(ToString::to_string).collect();
            (a.to_owned(), bindings)
        })
        .collect();
    actions.mouse_sensitivity = map.settings().mouse_sensitivity;
}

/// Réglages tactiles en place, tels que les scripts les lisent.
fn touch_json(touch: &TouchInput) -> serde_json::Map<String, serde_json::Value> {
    let Some(controls) = touch.controls() else {
        return serde_json::Map::new();
    };
    let mut map = match serde_json::to_value(controls.settings()) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    map.entry("places").or_insert_with(|| serde_json::json!({}));
    map
}

/// Réglages tactiles après les changements demandés par un script.
fn changed_touch(
    touch: &TouchInput,
    changes: serde_json::Map<String, serde_json::Value>,
) -> Result<TouchSettings, String> {
    let mut all = touch_json(touch);
    all.extend(changes);
    // Une table Luau vide n'est ni liste ni objet : aucune place choisie.
    if all.get("places").is_some_and(|p| !p.is_object()) {
        all.insert("places".to_owned(), serde_json::json!({}));
    }
    let settings: TouchSettings = serde_json::from_value(all.into())
        .map_err(|e| format!("input.set_touch_settings : {e}"))?;
    settings.check()?;
    Ok(settings)
}

/// Garde les réglages tactiles du joueur dans son dossier (rien si `dir` est absent).
fn save_touch(dir: Option<&Path>, touch: &TouchInput, messages: &mut Vec<String>) {
    let (Some(dir), Some(controls)) = (dir, touch.controls()) else {
        return;
    };
    let result = toml::to_string_pretty(controls.settings())
        .map_err(|e| e.to_string())
        .and_then(|text| {
            std::fs::create_dir_all(dir)
                .and_then(|()| std::fs::write(dir.join(USER_TOUCH_FILE), text))
                .map_err(|e| e.to_string())
        });
    if let Err(err) = result {
        messages.push(format!(
            "réglages tactiles non gardés dans « {} » : {err}",
            dir.display()
        ));
    }
}

/// Garde ce que le joueur a changé dans son dossier (rien si `dir` est absent).
fn save_user_map(
    dir: Option<&Path>,
    map: &InputMap,
    input: &GameInput,
    messages: &mut Vec<String>,
) {
    let Some(dir) = dir else { return };
    let result = map
        .changes_from(&input.base)
        .to_toml_string()
        .map_err(|e| e.to_string())
        .and_then(|text| {
            std::fs::create_dir_all(dir)
                .and_then(|()| std::fs::write(dir.join(USER_INPUT_FILE), text))
                .map_err(|e| e.to_string())
        });
    if let Err(err) = result {
        messages.push(format!(
            "touches du joueur non gardées dans « {} » : {err}",
            dir.display()
        ));
    }
}

/// Exécute une demande `audio.*` d'un script.
fn perform(
    world: &mut World,
    audio: &mut AudioEngine,
    assets: &Path,
    request: AudioRequest,
) -> Result<(), String> {
    match request {
        AudioRequest::Play { bus, path } => audio
            .bus(&bus)
            .and_then(|bus| audio.play(bus, se_core::asset_path(assets, &path)))
            .map_err(|e| e.to_string()),
        AudioRequest::Music { path } => audio
            .play_music(se_core::asset_path(assets, &path))
            .map_err(|e| e.to_string()),
        AudioRequest::StopMusic => {
            audio.stop_music();
            Ok(())
        }
        AudioRequest::Listening { mode } => Listening::parse(&mode)
            .map(|choice| world.insert_resource(ListeningChoice(choice)))
            .map_err(|e| e.to_string()),
        AudioRequest::Volume { bus, volume } => audio
            .bus(&bus)
            .map(|bus| audio.set_volume(bus, volume))
            .map_err(|e| e.to_string()),
        AudioRequest::Mix { mix, fade_secs } => {
            match (world.get_resource_mut::<MixDirector>(), mix) {
                (Some(mut d), Some(mix)) => d.request(&mix, fade_secs).map_err(|e| e.to_string()),
                (Some(mut d), None) => {
                    d.release(fade_secs);
                    Ok(())
                }
                (None, _) => Ok(()),
            }
        }
        AudioRequest::MusicState {
            state,
            hold_secs,
            release,
        } => match world.get_resource_mut::<MusicDirector>() {
            Some(mut d) if release => {
                d.release(&state);
                Ok(())
            }
            Some(mut d) => d.request(&state, hold_secs).map_err(|e| e.to_string()),
            None => Err(format!(
                "audio.music_state(« {state} ») : pas de « {MUSIC_CONFIG_FILE} » dans les assets"
            )),
        },
    }
}

/// `true` si la scène a des sources sonores, des contacts bruyants, des déclencheurs ou une musique dynamique active.
pub(crate) fn has_spatial_audio(world: &mut World) -> bool {
    world
        .get_resource::<MusicDirector>()
        .is_some_and(MusicDirector::is_active)
        || world
            .get_resource::<WorldSounds>()
            .is_some_and(WorldSounds::is_audible)
        || world
            .query_filtered::<(), se_ecs::query::Or<(
                se_ecs::query::With<AudioEmitter>,
                se_ecs::query::With<MusicTrigger>,
                se_ecs::query::With<se_audio::EngineDrive>,
                se_ecs::query::With<se_audio::HornDrive>,
                se_ecs::query::With<se_audio::Horn>,
            )>>()
            .iter(world)
            .next()
            .is_some()
}

/// Prépare un jeu joué sans fenêtre, sans manette et sans carte son (testeur, phase 217) : ses
/// actions, ses textes et ses sons répondent aux scripts comme dans une vraie partie. Rend les
/// messages à montrer.
pub fn prepare_without_devices(world: &mut World, assets: &Path) -> Vec<String> {
    let mut messages = Vec::new();
    let input = assets.join(INPUT_FILE);
    if input.exists() {
        match InputMap::load(&input) {
            Ok(map) => {
                let mut players = LocalPlayers::new(map.clone());
                let mut actions = world.get_resource_or_insert_with(ScriptActions::default);
                describe_map(&map, players.first_mut().active_map(), &mut actions);
                actions.set_player_count(players.count());
                world.insert_resource(PlayerAssist {
                    settings: map.assist(),
                    ..PlayerAssist::default()
                });
            }
            Err(err) => messages.push(err.to_string()),
        }
    }
    prepare_texts_and_sounds(world, assets, &mut messages);
    messages
}

/// Traductions, accessibilité, console de mixage et musique du jeu.
fn prepare_texts_and_sounds(world: &mut World, assets: &Path, messages: &mut Vec<String>) {
    let i18n_dir = assets.join(I18N_DIR);
    if i18n_dir.is_dir() {
        match load_translator(&i18n_dir, world) {
            Ok(tr) => {
                messages.push(format!(
                    "traductions : {} (langue : {})",
                    tr.languages().join(", "),
                    tr.language()
                ));
                world.insert_resource(ScriptI18n(tr));
            }
            Err(err) => messages.push(err.to_string()),
        }
    }
    if let Some(err) = crate::accessibility::load(world, assets) {
        messages.push(err);
    }
    if !world.contains_resource::<ScriptAudio>() {
        world.insert_resource(ScriptAudio::default());
    }
    load_console(world, assets, messages);
    match load_music_director(world, assets) {
        Ok(true) => {
            if let Some(d) = world.get_resource::<MusicDirector>() {
                messages.push(format!(
                    "musique dynamique : {} (défaut « {} »)",
                    d.config().names(),
                    d.config().default
                ));
            }
        }
        Ok(false) => {}
        Err(err) => messages.push(err.to_string()),
    }
}

/// Console de mixage (phase 128) : `audio/mixer.toml`, ou celle par défaut.
fn load_console(world: &mut World, assets: &Path, messages: &mut Vec<String>) {
    if let Err(err) = load_mix_director(world, assets) {
        messages.push(err.to_string());
        if !world.contains_resource::<MixDirector>() {
            world.insert_resource(MixDirector::default());
        }
    }
    let Some(config) = world
        .get_resource::<MixDirector>()
        .map(|d| d.config().clone())
    else {
        return;
    };
    if let Some(mut audio) = world.get_resource_mut::<ScriptAudio>() {
        audio.set_console(
            config.buses.into_iter().map(|b| b.name).collect(),
            config.mixes.into_iter().map(|m| m.name).collect(),
        );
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
