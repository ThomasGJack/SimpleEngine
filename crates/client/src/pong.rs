//! Démo phase 7 : Pong avec menu principal traduit (FR/EN), jouable au clavier et à la manette,
//! musique et effets réglables séparément.
//!
//! Tout passe par les briques du moteur : actions `se_input` (`assets/pong/input.toml`),
//! bus `se_audio`, UI `se_ui` (taffy) et textes `se_i18n` (`assets/pong/i18n/*.json`).
//! Cette logique ne dépend pas de la fenêtre : le binaire d'exemple `pong_menu` l'affiche,
//! les tests la pilotent avec des entrées simulées.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use glam::Vec2;
use se_audio::{AudioEngine, AudioSettings, Bus};
use se_core::FixedClock;
use se_i18n::Translator;
use se_input::{InputDevice, InputMap, InputState};
use se_render::{Camera2d, ImageData, Sprite, TextureFilter, TextureId};
use se_ui::taffy::prelude::{JustifyContent, Size, length, percent};
use se_ui::{
    ButtonStyle, Color, Font, PanelStyle, TextStyle, TextureLoader, Ui, UiInput, UiRenderer,
    WidgetId,
};
use serde::{Deserialize, Serialize};

/// Hauteur visible du terrain (mètres) ; largeur 16 m en 16:9.
pub const FIELD_HEIGHT: f32 = 9.0;
/// Demi-largeur du terrain.
pub const FIELD_HALF_WIDTH: f32 = 8.0;
/// Points pour gagner.
pub const WINNING_SCORE: u32 = 5;
/// Fréquence de la logique du Pong.
pub const PONG_TICK_HZ: f64 = 60.0;

const PADDLE_SIZE: Vec2 = Vec2::new(0.3, 1.7);
const PADDLE_X: f32 = 7.2;
const PADDLE_SPEED: f32 = 9.0;
const BALL_SIZE: f32 = 0.3;
const BALL_START_SPEED: f32 = 7.0;
const BALL_MAX_SPEED: f32 = 16.0;
const CPU_SPEED: f32 = 6.0;
const VOLUME_STEP: f32 = 0.1;
/// Fond des panneaux (thème « Forge »).
const PANEL_BG: Color = [0.0103, 0.0103, 0.0137, 0.94];
/// Couleur de fond du terrain (sRGB #16161a, linéaire), pour `clear_color`.
pub const CLEAR_COLOR: [f64; 4] = [0.008, 0.008, 0.0103, 1.0];

/// Réglages du joueur enregistrés entre deux parties.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PongSettings {
    /// Version du format.
    pub version: u32,
    /// Code de langue.
    pub language: String,
    /// Volumes.
    pub audio: AudioSettings,
}

impl Default for PongSettings {
    fn default() -> Self {
        Self {
            version: 1,
            language: "fr".to_owned(),
            audio: AudioSettings::default(),
        }
    }
}

impl PongSettings {
    /// Lit les réglages, ou les valeurs par défaut si le fichier n'existe pas ou est illisible.
    #[must_use]
    pub fn load_or_default(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Écrit les réglages (TOML).
    ///
    /// # Errors
    /// Si le dossier ou le fichier ne peut pas être écrit.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("création du dossier « {} »", dir.display()))?;
        }
        let text = toml::to_string_pretty(self)?;
        std::fs::write(path, text).with_context(|| format!("écriture de « {} »", path.display()))
    }

    /// Emplacement par défaut : `%APPDATA%\SimpleEngine\pong\settings.toml` (Windows)
    /// ou `~/.config/SimpleEngine/pong/settings.toml`.
    #[must_use]
    pub fn default_path() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(std::env::temp_dir);
        base.join("SimpleEngine").join("pong").join("settings.toml")
    }
}

/// Écran affiché.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Menu principal.
    Main,
    /// Options (volumes, langue) ; `from_pause` pour y revenir.
    Options {
        /// Ouvert depuis la pause.
        from_pause: bool,
    },
    /// Partie en cours.
    Playing,
    /// Pause.
    Paused,
    /// Fin de partie.
    GameOver,
}

/// Événements sonores de la partie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GameEvent {
    Paddle,
    Wall,
    Score,
}

/// État de la partie (positions en mètres, Y vers le haut).
#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    /// Hauteur de la raquette gauche.
    pub left_y: f32,
    /// Hauteur de la raquette droite.
    pub right_y: f32,
    /// Position de la balle.
    pub ball: Vec2,
    /// Vitesse de la balle.
    pub velocity: Vec2,
    /// Scores (gauche, droite).
    pub score: (u32, u32),
    /// La raquette droite est jouée par l'ordinateur.
    pub vs_cpu: bool,
    serve: u32,
}

impl Game {
    fn new(vs_cpu: bool) -> Self {
        let mut game = Self {
            left_y: 0.0,
            right_y: 0.0,
            ball: Vec2::ZERO,
            velocity: Vec2::ZERO,
            score: (0, 0),
            vs_cpu,
            serve: 0,
        };
        game.serve_ball(1.0);
        game
    }

    fn serve_ball(&mut self, direction: f32) {
        self.serve += 1;
        // Angle déterministe (pas d'aléatoire) : varie à chaque service.
        let angle = [0.35_f32, -0.2, 0.15, -0.4, 0.3][(self.serve % 5) as usize];
        self.ball = Vec2::ZERO;
        self.velocity = Vec2::new(direction * angle.cos(), angle.sin()) * BALL_START_SPEED;
    }

    /// Un pas de logique. `left`/`right` : commande des raquettes (-1 à 1).
    fn step(&mut self, dt: f32, left: f32, right: f32, events: &mut Vec<GameEvent>) {
        let limit = FIELD_HEIGHT * 0.5 - PADDLE_SIZE.y * 0.5;
        self.left_y = (self.left_y + left * PADDLE_SPEED * dt).clamp(-limit, limit);
        let right = if self.vs_cpu {
            let target = if self.velocity.x > 0.0 {
                self.ball.y
            } else {
                0.0
            };
            ((target - self.right_y) * 4.0).clamp(-1.0, 1.0) * CPU_SPEED / PADDLE_SPEED
        } else {
            right
        };
        self.right_y = (self.right_y + right * PADDLE_SPEED * dt).clamp(-limit, limit);

        self.ball += self.velocity * dt;
        let top = FIELD_HEIGHT * 0.5 - BALL_SIZE * 0.5;
        if self.ball.y.abs() > top {
            self.ball.y = top.copysign(self.ball.y);
            self.velocity.y = -self.velocity.y;
            events.push(GameEvent::Wall);
        }
        for (x, y, side) in [
            (-PADDLE_X, self.left_y, -1.0_f32),
            (PADDLE_X, self.right_y, 1.0),
        ] {
            let reach = PADDLE_SIZE.x * 0.5 + BALL_SIZE * 0.5;
            let moving_in = self.velocity.x * side > 0.0;
            if moving_in
                && (self.ball.x - x).abs() < reach
                && (self.ball.y - y).abs() < PADDLE_SIZE.y * 0.5 + BALL_SIZE * 0.5
            {
                // Rebond : l'angle dépend du point d'impact, la balle accélère.
                let offset = ((self.ball.y - y) / (PADDLE_SIZE.y * 0.5)).clamp(-1.0, 1.0);
                let speed = (self.velocity.length() * 1.06).min(BALL_MAX_SPEED);
                let angle = offset * 0.9;
                self.velocity = Vec2::new(-side * angle.cos(), angle.sin()) * speed;
                self.ball.x = x - side * reach;
                events.push(GameEvent::Paddle);
            }
        }
        if self.ball.x.abs() > FIELD_HALF_WIDTH + BALL_SIZE {
            if self.ball.x > 0.0 {
                self.score.0 += 1;
                self.serve_ball(-1.0);
            } else {
                self.score.1 += 1;
                self.serve_ball(1.0);
            }
            events.push(GameEvent::Score);
        }
    }

    fn winner(&self) -> Option<bool> {
        if self.score.0 >= WINNING_SCORE {
            Some(true)
        } else if self.score.1 >= WINNING_SCORE {
            Some(false)
        } else {
            None
        }
    }
}

/// Boutons de l'écran courant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Solo,
    Duo,
    Options,
    Quit,
    Volume(Bus),
    Language,
    Back,
    Resume,
    MainMenu,
    Replay,
}

/// L'application Pong (sans fenêtre).
pub struct Pong {
    /// Entrées (actions).
    pub input: InputState,
    /// Audio (trois bus).
    pub audio: AudioEngine,
    /// Traductions.
    pub tr: Translator,
    /// Réglages du joueur.
    pub settings: PongSettings,
    /// UI en jeu.
    pub ui: Ui,
    /// Partie (aussi visible derrière les menus).
    pub game: Game,
    screen: Screen,
    items: Vec<(WidgetId, Item)>,
    clock: FixedClock,
    settings_path: Option<PathBuf>,
    assets: PathBuf,
    quit: bool,
    white: Option<TextureId>,
    ball_texture: Option<TextureId>,
    last_device: InputDevice,
    winner_left: bool,
}

impl Pong {
    /// Charge les données de `assets/pong` (entrées, langues, police, sons).
    ///
    /// # Errors
    /// Si un fichier de données est absent ou invalide (message avec le chemin).
    pub fn new(assets: &Path, audio: AudioEngine, settings_path: Option<PathBuf>) -> Result<Self> {
        let map = InputMap::load(assets.join("pong/input.toml"))?;
        let mut tr = Translator::load_dir(assets.join("pong/i18n"), "en")?;
        let settings = settings_path
            .as_deref()
            .map(PongSettings::load_or_default)
            .unwrap_or_default();
        if tr.set_language(&settings.language).is_err() {
            tr.set_language("fr")?;
        }
        let font = Font::from_file(assets.join("fonts/Manrope.ttf"))?;
        let mut pong = Self {
            input: InputState::new(map),
            audio,
            tr,
            settings,
            ui: Ui::new(font),
            game: Game::new(true),
            screen: Screen::Main,
            items: Vec::new(),
            clock: FixedClock::from_hz(PONG_TICK_HZ)?,
            settings_path,
            assets: assets.to_path_buf(),
            quit: false,
            white: None,
            ball_texture: None,
            last_device: InputDevice::Keyboard,
            winner_left: true,
        };
        pong.settings.audio.apply(&mut pong.audio);
        for sound in ["bounce", "wall", "score", "ui_move", "ui_accept"] {
            pong.audio.preload(pong.sound(sound))?;
        }
        pong.audio.play_music(pong.sound("music_menu"))?;
        pong.build_screen(None);
        Ok(pong)
    }

    fn sound(&self, name: &str) -> PathBuf {
        self.assets.join("audio").join(format!("{name}.ogg"))
    }

    fn play(&mut self, bus: Bus, name: &str) {
        let path = self.sound(name);
        if let Err(err) = self.audio.play(bus, path) {
            eprintln!("[pong] {err}");
        }
    }

    /// Change la langue et reconstruit l'écran.
    ///
    /// # Errors
    /// Langue inconnue (le message liste les langues chargées).
    pub fn set_language(&mut self, language: &str) -> Result<()> {
        self.tr.set_language(language)?;
        let focus = self.focused_index();
        self.build_screen(focus);
        Ok(())
    }

    /// Écran affiché.
    #[must_use]
    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// Le joueur a choisi « Quitter ».
    #[must_use]
    pub fn wants_quit(&self) -> bool {
        self.quit
    }

    /// Libellés des boutons de l'écran courant (tests, captures).
    #[must_use]
    pub fn button_labels(&self) -> Vec<String> {
        self.items
            .iter()
            .filter_map(|(id, _)| self.ui.text_of(*id).map(str::to_owned))
            .collect()
    }

    /// Libellé du bouton qui a le focus.
    #[must_use]
    pub fn focused_label(&self) -> Option<String> {
        self.ui
            .focus()
            .and_then(|id| self.ui.text_of(id))
            .map(str::to_owned)
    }

    fn change_screen(&mut self, screen: Screen) {
        self.screen = screen;
        self.build_screen(None);
    }

    fn percent(volume: f32) -> String {
        format!("{} %", (volume * 100.0).round() as u32)
    }

    /// Reconstruit l'UI de l'écran courant (changement d'écran, de langue ou de valeur).
    fn build_screen(&mut self, keep_focus: Option<usize>) {
        self.ui.clear();
        self.items.clear();
        let root = self.ui.root();
        let tr = &self.tr;
        let title_style = TextStyle::new(96.0).color(se_ui::hex(0xf2782a, 1.0));
        let sub_style = TextStyle::new(26.0).color(se_ui::hex(0xb4b4bc, 1.0));
        let hint_style = TextStyle::new(22.0).color(se_ui::hex(0x9a9aa4, 1.0));
        let button = ButtonStyle::default();
        let gamepad = self.last_device == InputDevice::Gamepad;

        let mut items: Vec<(String, Item)> = Vec::new();
        let mut panel = None;
        match self.screen {
            Screen::Main => {
                let row = self.ui.panel(root, PanelStyle::row(24.0));
                self.ui.image(row, "test/smiley_16.png", Vec2::splat(64.0));
                self.ui.text(row, tr.t("menu.title"), title_style);
                self.ui.image(row, "test/smiley_16.png", Vec2::splat(64.0));
                self.ui.text(root, tr.t("menu.subtitle"), sub_style);
                items = vec![
                    (tr.t("menu.solo"), Item::Solo),
                    (tr.t("menu.duo"), Item::Duo),
                    (tr.t("menu.options"), Item::Options),
                    (tr.t("menu.quit"), Item::Quit),
                ];
            }
            Screen::Options { .. } => {
                let p = self.ui.panel(
                    root,
                    PanelStyle::column(16.0).with_background(PANEL_BG, 36.0),
                );
                self.ui.text(p, tr.t("options.title"), TextStyle::new(56.0));
                panel = Some(p);
                let a = &self.settings.audio;
                items = vec![
                    (
                        tr.t_args("options.music", &[("value", &Self::percent(a.music))]),
                        Item::Volume(Bus::Music),
                    ),
                    (
                        tr.t_args("options.effects", &[("value", &Self::percent(a.effects))]),
                        Item::Volume(Bus::Effects),
                    ),
                    (
                        tr.t_args("options.ui", &[("value", &Self::percent(a.ui))]),
                        Item::Volume(Bus::Ui),
                    ),
                    (
                        tr.t_args("options.language", &[("value", tr.language_name())]),
                        Item::Language,
                    ),
                    (tr.t("options.back"), Item::Back),
                ];
            }
            Screen::Paused => {
                let p = self.ui.panel(
                    root,
                    PanelStyle::column(16.0).with_background(PANEL_BG, 36.0),
                );
                self.ui.text(p, tr.t("pause.title"), TextStyle::new(56.0));
                panel = Some(p);
                items = vec![
                    (tr.t("pause.resume"), Item::Resume),
                    (tr.t("pause.options"), Item::Options),
                    (tr.t("pause.menu"), Item::MainMenu),
                ];
            }
            Screen::GameOver => {
                let p = self.ui.panel(
                    root,
                    PanelStyle::column(16.0).with_background(PANEL_BG, 36.0),
                );
                let player = if self.winner_left {
                    tr.t("player.left")
                } else if self.game.vs_cpu {
                    tr.t("player.cpu")
                } else {
                    tr.t("player.right")
                };
                self.ui.text(
                    p,
                    tr.t_args("over.winner", &[("player", &player)]),
                    TextStyle::new(56.0),
                );
                panel = Some(p);
                items = vec![
                    (tr.t("over.replay"), Item::Replay),
                    (tr.t("over.menu"), Item::MainMenu),
                ];
            }
            Screen::Playing => {
                // HUD : score en haut, aide en bas.
                let mut hud = PanelStyle::column(0.0);
                hud.layout.size = Size {
                    width: percent(1.0),
                    height: percent(1.0),
                };
                hud.layout.justify_content = JustifyContent::SPACE_BETWEEN;
                hud.layout.padding.top = length(24.0);
                hud.layout.padding.bottom = length(24.0);
                let hud = self.ui.panel(root, hud);
                self.ui.text(
                    hud,
                    format!("{}   {}", self.game.score.0, self.game.score.1),
                    TextStyle::new(72.0).color(se_ui::hex(0xffffff, 0.85)),
                );
                let key = if gamepad {
                    "hud.gamepad"
                } else {
                    "hud.keyboard"
                };
                self.ui.text(hud, tr.t(key), hint_style);
            }
        }
        let parent = panel.unwrap_or(root);
        for (label, item) in items {
            let id = self.ui.button(parent, label, button);
            self.items.push((id, item));
        }
        if self.screen != Screen::Playing {
            let key = if gamepad {
                "hint.gamepad"
            } else {
                "hint.keyboard"
            };
            self.ui.text(root, self.tr.t(key), hint_style);
        }
        let focus = keep_focus
            .and_then(|i| self.items.get(i))
            .or_else(|| self.items.first())
            .map(|(id, _)| *id);
        self.ui.set_focus(focus);
    }

    fn focused_index(&self) -> Option<usize> {
        let focus = self.ui.focus()?;
        self.items.iter().position(|(id, _)| *id == focus)
    }

    fn save_settings(&mut self) {
        self.settings.language = self.tr.language().to_owned();
        if let Some(path) = &self.settings_path
            && let Err(err) = self.settings.save(path)
        {
            eprintln!("[pong] réglages non enregistrés : {err:#}");
        }
    }

    /// Une image : lit les actions (après [`InputState::update`]), fait avancer la logique à pas fixe.
    ///
    /// `ui_size` est la taille virtuelle de l'UI ; `pointer` la souris en unités virtuelles.
    pub fn frame(&mut self, dt: f64, ui_size: Vec2, pointer: Option<Vec2>, click: bool) {
        if self.input.last_device() != self.last_device {
            self.last_device = self.input.last_device();
            let focus = self.focused_index();
            self.build_screen(focus);
        }
        if let Err(err) = self.ui.layout(ui_size.x, ui_size.y) {
            eprintln!("[pong] {err}");
        }
        match self.screen {
            Screen::Playing => self.frame_playing(dt),
            _ => self.frame_menu(pointer, click),
        }
    }

    fn frame_playing(&mut self, dt: f64) {
        if self.input.just_pressed("pause") {
            self.play(Bus::Ui, "ui_accept");
            self.change_screen(Screen::Paused);
            return;
        }
        let ticks = self
            .clock
            .accumulate(std::time::Duration::from_secs_f64(dt.max(0.0)));
        let left = self.input.axis("p1_down", "p1_up");
        let right = self.input.axis("p2_down", "p2_up");
        let mut events = Vec::new();
        let before = self.game.score;
        for _ in 0..ticks {
            self.game
                .step(self.clock.step().as_secs_f32(), left, right, &mut events);
        }
        for event in events {
            let name = match event {
                GameEvent::Paddle => "bounce",
                GameEvent::Wall => "wall",
                GameEvent::Score => "score",
            };
            self.play(Bus::Effects, name);
        }
        if let Some(left_won) = self.game.winner() {
            self.winner_left = left_won;
            self.change_screen(Screen::GameOver);
        } else if self.game.score != before {
            self.build_screen(None);
        }
    }

    fn frame_menu(&mut self, pointer: Option<Vec2>, click: bool) {
        let input = UiInput {
            up: self.input.just_pressed("ui_up"),
            down: self.input.just_pressed("ui_down"),
            left: self.input.just_pressed("ui_left"),
            right: self.input.just_pressed("ui_right"),
            accept: self.input.just_pressed("ui_accept"),
            back: self.input.just_pressed("ui_back"),
            pointer,
            click,
        };
        let response = self.ui.handle_input(&input);
        if response.focus_changed {
            self.play(Bus::Ui, "ui_move");
        }
        let focused = self.focused_index();
        let item = |id: Option<WidgetId>| {
            id.and_then(|id| self.items.iter().find(|(w, _)| *w == id).map(|(_, i)| *i))
        };
        if response.adjust != 0 {
            match item(self.ui.focus()) {
                Some(Item::Volume(bus)) => {
                    self.adjust_volume(bus, response.adjust as f32 * VOLUME_STEP);
                }
                Some(Item::Language) => self.tr.cycle_language(),
                _ => {}
            }
            self.save_settings();
            self.build_screen(focused);
            return;
        }
        if let Some(chosen) = item(response.activated) {
            self.play(Bus::Ui, "ui_accept");
            self.activate(chosen, focused);
        } else if response.back {
            self.play(Bus::Ui, "ui_accept");
            match self.screen {
                Screen::Options { from_pause: true } => self.change_screen(Screen::Paused),
                Screen::Options { from_pause: false } => self.change_screen(Screen::Main),
                Screen::Paused => self.change_screen(Screen::Playing),
                Screen::Main | Screen::Playing | Screen::GameOver => {}
            }
        }
    }

    fn adjust_volume(&mut self, bus: Bus, delta: f32) {
        let volume = ((self.settings.audio.volume(bus) + delta) * 10.0).round() / 10.0;
        self.settings.audio.set_volume(bus, volume);
        self.audio.set_volume(bus, self.settings.audio.volume(bus));
        // Retour sonore sur le bus réglé (sauf la musique, déjà audible).
        match bus {
            Bus::Effects => self.play(Bus::Effects, "bounce"),
            Bus::Ui => self.play(Bus::Ui, "ui_move"),
            Bus::Music => {}
        }
    }

    fn activate(&mut self, item: Item, focused: Option<usize>) {
        match item {
            Item::Solo | Item::Duo => {
                self.game = Game::new(item == Item::Solo);
                self.change_screen(Screen::Playing);
            }
            Item::Replay => {
                self.game = Game::new(self.game.vs_cpu);
                self.change_screen(Screen::Playing);
            }
            Item::Options => {
                let from_pause = self.screen == Screen::Paused;
                self.change_screen(Screen::Options { from_pause });
            }
            Item::Quit => self.quit = true,
            Item::Volume(bus) => {
                // Valider sur un volume : +10 %, puis retour à 0 après 100 %.
                let current = self.settings.audio.volume(bus);
                let delta = if current >= 0.999 { -1.0 } else { VOLUME_STEP };
                self.adjust_volume(bus, delta);
                self.save_settings();
                self.build_screen(focused);
            }
            Item::Language => {
                self.tr.cycle_language();
                self.save_settings();
                self.build_screen(focused);
            }
            Item::Back => {
                let from_pause = matches!(self.screen, Screen::Options { from_pause: true });
                self.change_screen(if from_pause {
                    Screen::Paused
                } else {
                    Screen::Main
                });
            }
            Item::Resume => self.change_screen(Screen::Playing),
            Item::MainMenu => {
                self.game = Game::new(true);
                self.change_screen(Screen::Main);
            }
        }
    }

    /// Caméra du terrain.
    #[must_use]
    pub fn camera() -> Camera2d {
        Camera2d::new(Vec2::ZERO, FIELD_HEIGHT)
    }

    /// Taille virtuelle de l'UI pour un écran (hauteur 720, largeur selon le format).
    #[must_use]
    pub fn ui_size(screen_size: (u32, u32)) -> Vec2 {
        let aspect = screen_size.0.max(1) as f32 / screen_size.1.max(1) as f32;
        Vec2::new(
            se_ui::DEFAULT_VIRTUAL_HEIGHT * aspect,
            se_ui::DEFAULT_VIRTUAL_HEIGHT,
        )
    }

    /// Sprites de l'image : terrain, raquettes, balle, puis UI par-dessus.
    ///
    /// # Errors
    /// Si une texture ne peut pas être créée.
    pub fn sprites(
        &mut self,
        loader: &mut dyn TextureLoader,
        ui_renderer: &mut UiRenderer,
        screen_size: (u32, u32),
    ) -> Result<Vec<Sprite>> {
        let white = match self.white {
            Some(id) => id,
            None => {
                let id = loader.load_texture(&ImageData::from_rgba(1, 1, vec![255; 4])?)?;
                self.white = Some(id);
                id
            }
        };
        let ball_texture = match self.ball_texture {
            Some(id) => id,
            None => {
                let image = ImageData::from_png_file(self.assets.join("test/smiley_16.png"))?;
                let id = loader.load_texture(&image)?;
                self.ball_texture = Some(id);
                id
            }
        };
        let rect = |pos: Vec2, size: Vec2, color: [f32; 4]| {
            let mut s = Sprite::new(white, pos, size);
            s.color = color;
            s.filter = Some(TextureFilter::Nearest);
            s
        };
        let mut sprites = Vec::new();
        // Ligne médiane en pointillés.
        for i in 0..12 {
            let y = -FIELD_HEIGHT * 0.5 + 0.375 + i as f32 * 0.75;
            sprites.push(rect(
                Vec2::new(0.0, y),
                Vec2::new(0.08, 0.4),
                se_ui::hex(0xffffff, 0.25),
            ));
        }
        let paddle = se_ui::hex(0xececf2, 1.0);
        sprites.push(rect(
            Vec2::new(-PADDLE_X, self.game.left_y),
            PADDLE_SIZE,
            paddle,
        ));
        sprites.push(rect(
            Vec2::new(PADDLE_X, self.game.right_y),
            PADDLE_SIZE,
            paddle,
        ));
        let mut ball = Sprite::new(ball_texture, self.game.ball, Vec2::splat(BALL_SIZE * 1.4));
        ball.filter = Some(TextureFilter::Nearest);
        sprites.push(ball);
        // Voile sombre derrière les menus.
        if self.screen != Screen::Playing {
            sprites.push(rect(
                Vec2::ZERO,
                Vec2::new(FIELD_HALF_WIDTH * 4.0, FIELD_HEIGHT * 2.0),
                se_ui::hex(0x0c0c0e, 0.6),
            ));
        }
        sprites.extend(ui_renderer.sprites(loader, &self.ui, &Self::camera(), screen_size)?);
        Ok(sprites)
    }
}
