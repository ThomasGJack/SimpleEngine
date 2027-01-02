//! Phase 220 : capture d'écran en un clic, depuis la scène et pendant l'essai du jeu.
//!
//! À la taille de la vue, la capture est l'image affichée elle-même, relue telle quelle. En 1080p
//! ou en 4K, le même rendu dessine quelques images à cette taille pendant que la vue garde la
//! dernière ; la partie continue. La lecture des pixels n'attend jamais la carte graphique, et le
//! PNG s'écrit dans un autre fil.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use egui::{Key, KeyboardShortcut, Modifiers};
use se_mcp::{ToolContent, ToolReply};
use se_render::{GpuContext, ImageData, TextureCopy};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::state::{EditorState, PlayMode, Severity};
use crate::viewport::Viewport;

/// Dossier des captures, à côté du `.seproj` : hors des assets, donc hors du jeu exporté.
pub const SHOTS_DIR: &str = "captures";

/// Images dessinées à la taille demandée en 3D : l'anticrénelage et la lumière s'affinent d'une
/// image à l'autre.
const FRAMES: u32 = 16;

/// Pendant une partie, la vue ne reste pas figée plus longtemps.
const HOLD: Duration = Duration::from_millis(70);

/// Largeur de l'aperçu montré après la capture.
const THUMB: u32 = 480;

/// Largeur maximale de l'image rendue à une IA ; le fichier garde sa taille.
const REPLY: u32 = 1920;

/// Taille de l'image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ShotSize {
    /// Celle de la vue.
    #[default]
    #[serde(rename = "view")]
    View,
    /// 1920 × 1080.
    #[serde(rename = "1080p")]
    FullHd,
    /// 3840 × 2160.
    #[serde(rename = "4k")]
    UltraHd,
}

impl ShotSize {
    /// Choix proposés : taille, nom dans l'outil MCP, nom affiché.
    pub const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::View, "view", "La vue"),
        (Self::FullHd, "1080p", "1080p"),
        (Self::UltraHd, "4k", "4K"),
    ];

    /// Taille de ce nom.
    ///
    /// # Errors
    /// Nom inconnu ; le message donne ceux qui existent.
    pub fn parse(text: &str) -> Result<Self, String> {
        Self::ALL
            .iter()
            .find(|s| s.1.eq_ignore_ascii_case(text))
            .map(|s| s.0)
            .ok_or_else(|| {
                let known = Self::ALL.map(|s| s.1).join(", ");
                format!("taille « {text} » inconnue, valeurs possibles : {known}")
            })
    }

    fn pixels(self) -> Option<(u32, u32)> {
        match self {
            Self::View => None,
            Self::FullHd => Some((1920, 1080)),
            Self::UltraHd => Some((3840, 2160)),
        }
    }
}

/// Raccourci choisi par la personne, écrit « Ctrl+Maj+F12 ».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut(pub KeyboardShortcut);

impl Default for Shortcut {
    fn default() -> Self {
        Self(KeyboardShortcut::new(Modifiers::NONE, Key::F12))
    }
}

impl std::fmt::Display for Shortcut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let m = self.0.modifiers;
        for (on, name) in [
            (m.command || m.ctrl, "Ctrl+"),
            (m.shift, "Maj+"),
            (m.alt, "Alt+"),
        ] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(self.0.logical_key.name())
    }
}

/// Raccourcis des champs de texte et de la palette, absents de la liste affichée.
const ALSO_TAKEN: [(&str, &str); 7] = [
    ("Ctrl+C", "Copier"),
    ("Ctrl+V", "Coller"),
    ("Ctrl+X", "Couper"),
    ("Ctrl+Maj+P", "Palette de commandes"),
    ("Ctrl+Maj+Z", "Rétablir"),
    ("Ctrl+Maj+D", "Détacher le panneau"),
    ("Alt+F4", "Fermer la fenêtre"),
];

impl Shortcut {
    /// Raccourci de ces touches.
    ///
    /// # Errors
    /// Touche qui sert à écrire ou à jouer, ou raccourci déjà pris (le message dit par quoi).
    pub fn new(modifiers: Modifiers, key: Key) -> Result<Self, String> {
        let name = key.name();
        let function = name
            .strip_prefix('F')
            .is_some_and(|n| n.parse::<u8>().is_ok());
        let letter = name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric();
        let command = modifiers.command || modifiers.ctrl;
        if !(function || letter && (command || modifiers.alt)) {
            return Err(
                "choisis F1 à F20, ou une lettre ou un chiffre avec Ctrl ou Alt".to_owned(),
            );
        }
        let chosen = Self(KeyboardShortcut::new(
            Modifiers {
                alt: modifiers.alt,
                shift: modifiers.shift,
                command,
                ..Modifiers::NONE
            },
            key,
        ));
        let text = chosen.to_string();
        let panel = command
            && !modifiers.shift
            && !modifiers.alt
            && name.len() == 1
            && ('1'..='8').contains(&char::from(name.as_bytes()[0]));
        let taken = crate::palette::SHORTCUTS
            .iter()
            .filter(|s| s.1 != crate::palette::SHOT)
            .map(|s| (s.0, s.1))
            .chain(ALSO_TAKEN)
            .find(|(keys, _)| *keys == text)
            .map(|(_, what)| what)
            .or(panel.then_some("Afficher un panneau"));
        match taken {
            Some(what) => Err(format!("{text} sert déjà : {what}")),
            None => Ok(chosen),
        }
    }

    /// Lit « Ctrl+Maj+F12 ».
    ///
    /// # Errors
    /// Touche inconnue ou refusée par [`Self::new`].
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut modifiers = Modifiers::NONE;
        let mut key = None;
        for part in text.split('+').map(str::trim) {
            match part {
                "Ctrl" => modifiers.command = true,
                "Maj" => modifiers.shift = true,
                "Alt" => modifiers.alt = true,
                name => key = Key::from_name(name),
            }
        }
        let key = key.ok_or_else(|| format!("raccourci « {text} » illisible, exemple : F12"))?;
        Self::new(modifiers, key)
    }

    /// Ces touches sont exactement celles du raccourci.
    #[must_use]
    pub fn is(&self, modifiers: Modifiers, key: Key) -> bool {
        let m = self.0.modifiers;
        self.0.logical_key == key
            && m.command == (modifiers.command || modifiers.ctrl)
            && m.shift == modifiers.shift
            && m.alt == modifiers.alt
    }
}

impl Serialize for Shortcut {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Shortcut {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Un raccourci devenu illisible ne fait pas perdre les autres préférences.
        let text = String::deserialize(deserializer)?;
        Ok(Self::parse(&text).unwrap_or_default())
    }
}

/// Image demandée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Wanted {
    /// Taille.
    pub size: ShotSize,
    /// Toute la fenêtre de l'éditeur, à sa taille.
    pub with_editor: bool,
    /// Calculer tous les pixels même si une partie lourde se fige un instant.
    pub all_pixels: bool,
}

impl From<ShotSize> for Wanted {
    fn from(size: ShotSize) -> Self {
        Self {
            size,
            ..Self::default()
        }
    }
}

/// Réglages des captures, gardés dans les préférences de la personne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ShotPrefs {
    /// Taille de l'image.
    pub size: ShotSize,
    /// Garder la grille, les poignées et les panneaux : toute la fenêtre de l'éditeur.
    pub with_editor: bool,
    /// Calculer tous les pixels même si une partie lourde se fige un instant.
    pub all_pixels: bool,
    /// Raccourci.
    pub shortcut: Shortcut,
}

/// Capture enregistrée.
#[derive(Debug, Clone)]
pub struct Taken {
    /// Fichier.
    pub path: PathBuf,
    /// Taille en pixels.
    pub size: (u32, u32),
    /// Aperçu.
    pub thumb: Arc<egui::ColorImage>,
    /// Temps pendant lequel la vue a gardé la même image, carte graphique comprise.
    pub held: Duration,
    /// Part de la largeur calculée avant l'agrandissement (1 : tous les pixels).
    pub scale: f32,
}

pub(crate) type Reply = Box<dyn FnOnce(ToolReply) + Send>;

struct Order {
    wanted: Wanted,
    folder: PathBuf,
    /// Nom du fichier, sans extension : l'heure de la demande.
    name: String,
    reply: Option<Reply>,
    /// Toute la fenêtre : une image est passée depuis la demande, le menu qui l'a faite est fermé.
    settled: bool,
}

/// Capture à une autre taille que la vue, en train de s'affiner.
struct Growing {
    order: Order,
    target: wgpu::Texture,
    frames: u32,
    since: Instant,
    scale: f32,
}

struct Reading {
    order: Order,
    copy: TextureCopy,
    held: Duration,
    scale: f32,
}

/// Fin d'une capture : le résultat, et l'IA qui l'attend avec l'image à lui rendre.
type Finished = (Result<Taken, String>, Option<(Reply, Vec<u8>)>);

/// Captures demandées, en cours et faites.
pub struct Shots {
    waiting: VecDeque<Order>,
    growing: Option<Growing>,
    reading: Vec<Reading>,
    sender: Sender<Finished>,
    finished: Receiver<Finished>,
    writing: usize,
    /// Dernière capture enregistrée.
    pub last: Option<Taken>,
    /// Captures enregistrées depuis l'ouverture du projet.
    pub count: u64,
}

impl Default for Shots {
    fn default() -> Self {
        let (sender, finished) = channel();
        Self {
            waiting: VecDeque::new(),
            growing: None,
            reading: Vec::new(),
            sender,
            finished,
            writing: 0,
            last: None,
            count: 0,
        }
    }
}

impl Shots {
    /// Une capture n'est pas encore sur le disque.
    #[must_use]
    pub fn busy(&self) -> bool {
        !self.waiting.is_empty()
            || self.growing.is_some()
            || !self.reading.is_empty()
            || self.writing > 0
    }

    /// Une grande image se calcule : la vue garde la dernière.
    #[must_use]
    pub fn holds_view(&self) -> bool {
        self.growing.is_some()
    }

    /// Une capture de toute la fenêtre attend la prochaine image de l'interface.
    #[must_use]
    pub fn wants_window(&self) -> bool {
        self.waiting
            .front()
            .is_some_and(|o| o.wanted.with_editor && o.settled)
    }

    fn read(
        &mut self,
        gpu: &GpuContext,
        texture: &wgpu::Texture,
        order: Order,
        (held, scale): (Duration, f32),
    ) {
        let copy = TextureCopy::start(gpu, texture);
        self.reading.push(Reading {
            order,
            copy,
            held,
            scale,
        });
    }

    /// Donne l'image de toute la fenêtre à la capture qui l'attend. `texture` : 8 bits par
    /// couleur, avec `COPY_SRC`.
    pub fn window_drawn(&mut self, gpu: &GpuContext, texture: &wgpu::Texture) {
        if self.wants_window()
            && let Some(order) = self.waiting.pop_front()
        {
            self.read(gpu, texture, order, (Duration::ZERO, 1.0));
        }
    }

    /// Le rendu a été perdu : ce qui était en cours recommence sur la nouvelle carte graphique.
    pub fn gpu_lost(&mut self) {
        for reading in self.reading.drain(..).rev() {
            self.waiting.push_front(reading.order);
        }
        if let Some(growing) = self.growing.take() {
            self.waiting.push_front(growing.order);
        }
    }

    /// Lance l'écriture des images arrivées en mémoire.
    fn collect(&mut self, gpu: &GpuContext) {
        let mut waiting = Vec::new();
        for reading in std::mem::take(&mut self.reading) {
            match reading.copy.is_ready(gpu) {
                Ok(false) => waiting.push(reading),
                Ok(true) => self.write(reading),
                Err(e) => fail(&self.sender, reading.order, &e.to_string()),
            }
        }
        self.reading.append(&mut waiting);
    }

    fn write(&mut self, reading: Reading) {
        let sender = self.sender.clone();
        let Reading {
            order,
            copy,
            held,
            scale,
        } = reading;
        self.writing += 1;
        let job = move || {
            let Order {
                folder,
                name,
                mut reply,
                ..
            } = order;
            let result = store(copy, &folder, &name, (held, scale), reply.is_some());
            let finished = match result {
                Ok((taken, png)) => (Ok(taken), reply.take().map(|r| (r, png))),
                Err(e) => (Err(e), reply.take().map(|r| (r, Vec::new()))),
            };
            let _ = sender.send(finished);
        };
        let thread = std::thread::Builder::new().name("se-capture".to_owned());
        if let Err(e) = thread.spawn(job) {
            // La demande est partie avec le fil : l'IA voit son appel fermé.
            let _ = self.sender.send((
                Err(format!("fil d'écriture impossible à créer : {e}")),
                None,
            ));
        }
    }
}

fn fail(sender: &Sender<Finished>, order: Order, reason: &str) {
    let reply = order.reply.map(|r| (r, Vec::new()));
    let _ = sender.send((Err(reason.to_owned()), reply));
}

/// Écrit le PNG et prépare l'aperçu ; `answer` : aussi l'image à rendre à l'IA.
fn store(
    copy: TextureCopy,
    folder: &Path,
    name: &str,
    (held, scale): (Duration, f32),
    answer: bool,
) -> Result<(Taken, Vec<u8>), String> {
    /// Deux captures de la même seconde ne prennent pas le même nom.
    static NAMES: Mutex<()> = Mutex::new(());
    let image = copy.into_image().map_err(|e| e.to_string())?;
    let size = (image.width(), image.height());
    // La fenêtre ignore la transparence ; une visionneuse montrerait des trous.
    let mut rgba = image.rgba().to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    let image = ImageData::from_rgba(size.0, size.1, rgba).map_err(|e| e.to_string())?;
    let png = image.to_png().map_err(|e| e.to_string())?;
    let path = {
        let _names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
        let failed = |e: std::io::Error| format!("« {} » : {e}", folder.display());
        std::fs::create_dir_all(folder).map_err(failed)?;
        let path = free_name(folder, name);
        se_core::write_atomic(&path, &png).map_err(failed)?;
        path
    };
    let view = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(size.0, size.1, image.rgba())
        .ok_or("image incomplète")?;
    let reduced = |width: u32| {
        let height = (u64::from(size.1) * u64::from(width) / u64::from(size.0)).max(1);
        image::imageops::thumbnail(&view, width, u32::try_from(height).unwrap_or(1))
    };
    let thumb = reduced(THUMB.min(size.0));
    let thumb = egui::ColorImage::from_rgba_unmultiplied(
        [thumb.width() as usize, thumb.height() as usize],
        thumb.as_raw(),
    );
    let sent = if !answer {
        Vec::new()
    } else if size.0 <= REPLY {
        png
    } else {
        let small = reduced(REPLY);
        ImageData::from_rgba(small.width(), small.height(), small.into_raw())
            .and_then(|i| i.to_png())
            .map_err(|e| e.to_string())?
    };
    let taken = Taken {
        path,
        size,
        thumb: Arc::new(thumb),
        held,
        scale,
    };
    Ok((taken, sent))
}

/// Premier nom libre : `NOM.png`, `NOM_2.png`…
fn free_name(folder: &Path, name: &str) -> PathBuf {
    let first = folder.join(format!("{name}.png"));
    if !first.exists() {
        return first;
    }
    (2_u32..)
        .map(|n| folder.join(format!("{name}_{n}.png")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Heure de l'ordinateur, pour le nom du fichier : `2026-12-26_21-23-47`.
fn local_stamp() -> String {
    jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%d_%H-%M-%S")
        .to_string()
}

impl EditorState {
    /// Dossier des captures du projet ouvert.
    #[must_use]
    pub fn shots_dir(&self) -> PathBuf {
        let project = self.project.as_ref();
        if let Some(project) = project
            && matches!(project.settings.assets.as_str(), "" | "." | "./")
        {
            // Tout le projet part dans le jeu exporté, sauf les dossiers cachés.
            return project.dir.join(".simpleengine").join(SHOTS_DIR);
        }
        project
            .map(|p| p.dir.as_path())
            .or_else(|| self.assets_root.parent())
            .unwrap_or(&self.assets_root)
            .join(SHOTS_DIR)
    }

    /// Prend une capture à la prochaine image. Le résultat va dans [`Shots::last`].
    pub fn take_shot(&mut self, wanted: impl Into<Wanted>) {
        self.order_shot(wanted.into(), None);
    }

    pub(crate) fn order_shot(&mut self, wanted: Wanted, reply: Option<Reply>) {
        self.order_shot_in(self.shots_dir(), wanted, reply);
    }

    /// Comme [`Self::order_shot`], dans un autre dossier que celui des captures.
    pub(crate) fn order_shot_in(&mut self, folder: PathBuf, wanted: Wanted, reply: Option<Reply>) {
        let order = Order {
            wanted,
            folder,
            name: local_stamp(),
            reply,
            settled: false,
        };
        self.shots.waiting.push_back(order);
    }

    /// Captures terminées : message, ou réponse à l'IA qui les a demandées.
    pub(crate) fn collect_shots(&mut self) {
        while let Ok((result, reply)) = self.shots.finished.try_recv() {
            self.shots.writing = self.shots.writing.saturating_sub(1);
            let answer = match &result {
                Ok(taken) => Ok(json!({
                    "file": taken.path.display().to_string(),
                    "width": taken.size.0,
                    "height": taken.size.1,
                    "view_held_ms": taken.held.as_millis() as u64,
                    "render_scale": taken.scale,
                })),
                Err(e) => Err(format!("capture impossible : {e}")),
            };
            match result {
                Ok(taken) => {
                    let path = taken.path.display();
                    self.say(Severity::Info, format!("capture enregistrée : {path}"));
                    self.shots.last = Some(taken);
                    self.shots.count += 1;
                }
                Err(e) => self.say(Severity::Error, format!("capture impossible : {e}")),
            }
            if let Some((reply, png)) = reply {
                reply(
                    answer.map(|text| {
                        vec![ToolContent::Text(text.to_string()), ToolContent::Png(png)]
                    }),
                );
            }
        }
    }
}

/// Échelle de rendu d'une grande image pendant une partie, pour que deux images tiennent dans
/// [`HOLD`]. `ms` : temps GPU d'une image de la vue ; `more` : fois plus de pixels que la vue.
fn scale_for(ms: f64, more: f64) -> f32 {
    /// Part d'une image qui ne dépend pas de sa taille (ombres, lumière de la scène).
    const FIXED: f64 = 0.3;
    let each = HOLD.as_secs_f64() * 1000.0 / 2.0;
    let pixels = (each / ms.max(0.01) - FIXED) / ((1.0 - FIXED) * more.max(1.0));
    // Une image 4K part au moins d'une image 720p.
    pixels.clamp(1.0 / 9.0, 1.0).sqrt() as f32
}

/// Dessine la vue à `size` pixels et avance les captures demandées : la boucle de la fenêtre et
/// l'éditeur sans fenêtre passent tous deux par ici.
///
/// # Errors
/// Message du rendu de la vue.
pub fn render_view(
    viewport: &mut Viewport,
    gpu: &GpuContext,
    egui_renderer: &mut egui_wgpu::Renderer,
    state: &mut EditorState,
    size: (u32, u32),
) -> Result<(), String> {
    viewport.sort = state.sort_view.take();
    let drawn = render_views(viewport, gpu, egui_renderer, state, size);
    state.sort_view = viewport.sort.take();
    drawn
}

/// La scène seule, ou la scène puis le jeu quand il a sa propre vue.
fn render_views(
    viewport: &mut Viewport,
    gpu: &GpuContext,
    egui_renderer: &mut egui_wgpu::Renderer,
    state: &mut EditorState,
    size: (u32, u32),
) -> Result<(), String> {
    if state.game_apart().is_none() {
        if state.play_place() == crate::play_place::PlayPlace::Here {
            viewport.drop_game(egui_renderer);
        } else {
            viewport.rest_game(egui_renderer);
        }
        return render_one(viewport, gpu, egui_renderer, state, size, false);
    }
    // La scène d'abord : les mesures gardées dans le monde (qualité effective, finesse des
    // liquides) sont celles de la dernière vue dessinée, le jeu.
    let chase = viewport.chase.take();
    let mut drawn = Ok(());
    if viewport.scene_due() {
        state.quality_of(false);
        drawn = viewport.render(gpu, egui_renderer, &mut state.engine, size, false, None);
    }
    state.quality_of(true);
    let mut game = match viewport.game.take() {
        Some(game) => game,
        None => {
            let mut game = Viewport::new(gpu, &state.assets_root);
            if viewport.is_beside() {
                game = game.beside_window();
            }
            let mut game = Box::new(game);
            game.set_clear_color(viewport.clear_color());
            game
        }
    };
    game.chase = chase;
    let scaled = |pixels: u32| ((pixels as f32 * viewport.game_scale) as u32).max(1);
    let size = (
        scaled(viewport.game_pixels.0),
        scaled(viewport.game_pixels.1),
    );
    let played = render_one(&mut game, gpu, egui_renderer, state, size, true);
    viewport.chase = chase;
    viewport.game = Some(game);
    drawn.and(played)
}

/// `apart` : la vue ne montre que le jeu, même en pause.
fn render_one(
    viewport: &mut Viewport,
    gpu: &GpuContext,
    egui_renderer: &mut egui_wgpu::Renderer,
    state: &mut EditorState,
    size: (u32, u32),
    apart: bool,
) -> Result<(), String> {
    let playing = apart || state.mode() == PlayMode::Playing;
    state.shots.collect(gpu);
    // Une capture montre toute la scène : elle attend les modèles encore en route.
    let ready = viewport.coming().is_none();
    if let Some(order) = state.shots.waiting.front_mut() {
        order.settled = ready;
    }
    if ready
        && state.shots.growing.is_none()
        && let Some(order) = state.shots.waiting.pop_front_if(|o| {
            !o.wanted.with_editor && o.wanted.size.pixels().is_some_and(|wanted| wanted != size)
        })
        && let Some((width, height)) = order.wanted.size.pixels()
    {
        let more = f64::from(width) * f64::from(height)
            / (f64::from(size.0.max(1)) * f64::from(size.1.max(1)));
        let scale = match viewport.image_cost_ms() {
            Some(ms) if playing && viewport.is_3d && !order.wanted.all_pixels => {
                scale_for(ms, more)
            }
            _ => 1.0,
        };
        state.shots.growing = Some(Growing {
            order,
            target: Viewport::target_texture(gpu, (width, height)),
            frames: 0,
            since: Instant::now(),
            scale,
        });
    }
    if let Some(mut growing) = state.shots.growing.take() {
        let ui = state.game.ui.as_mut();
        let start = Instant::now();
        viewport.cap_scale((growing.scale < 1.0).then_some(growing.scale));
        let drawn = viewport.render_to(gpu, &mut state.engine, &growing.target, playing, ui);
        viewport.cap_scale(None);
        if let Err(e) = drawn {
            fail(&state.shots.sender, growing.order, &e);
            return Ok(());
        }
        // Sans attendre, plusieurs grandes images s'empileraient avant la prochaine vue.
        if playing {
            gpu.device
                .poll(wgpu::PollType::wait_indefinitely())
                .map_err(|e| e.to_string())?;
        }
        if viewport.coming().is_some() {
            growing.since = Instant::now();
            state.shots.growing = Some(growing);
            return Ok(());
        }
        growing.frames += 1;
        let held = growing.since.elapsed();
        let enough = !viewport.is_3d
            || growing.frames >= FRAMES
            || playing && growing.frames >= 2 && held + start.elapsed() > HOLD;
        if enough {
            state
                .shots
                .read(gpu, &growing.target, growing.order, (held, growing.scale));
        } else {
            state.shots.growing = Some(growing);
        }
        return Ok(());
    }
    let ui = state.game.ui.as_mut();
    viewport.render(gpu, egui_renderer, &mut state.engine, size, playing, ui)?;
    if viewport.coming().is_some() {
        if let Some(order) = state.shots.waiting.front_mut() {
            order.settled = false;
        }
        return Ok(());
    }
    while let Some(order) = state.shots.waiting.pop_front_if(|o| {
        !o.wanted.with_editor && o.wanted.size.pixels().is_none_or(|wanted| wanted == size)
    }) {
        if let Some(texture) = viewport.texture() {
            state.shots.read(gpu, texture, order, (Duration::ZERO, 1.0));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_shortcut_is_read_back_and_never_steals_another() {
        assert_eq!(Shortcut::default().to_string(), "F12");
        for text in ["F12", "Ctrl+Maj+F12", "Alt+P", "Ctrl+J", "Maj+F10"] {
            assert_eq!(Shortcut::parse(text).unwrap().to_string(), text);
        }
        for (text, why) in [
            ("F5", "Jouer"),
            ("Maj+F5", "Arrêter"),
            ("Ctrl+S", "Enregistrer"),
            ("Ctrl+3", "panneau"),
            ("Ctrl+C", "Copier"),
            ("P", "Ctrl ou Alt"),
            ("Space", "Ctrl ou Alt"),
            ("Ctrl+", "illisible"),
        ] {
            let error = Shortcut::parse(text).unwrap_err();
            assert!(error.contains(why), "{text} : {error}");
        }
        let chosen = Shortcut::parse("Ctrl+J").unwrap();
        assert!(chosen.is(Modifiers::CTRL, Key::J));
        assert!(!chosen.is(Modifiers::NONE, Key::J));
        assert!(!chosen.is(Modifiers::CTRL | Modifiers::SHIFT, Key::J));
        let kept: Shortcut = serde_json::from_str("\"n'importe quoi\"").unwrap();
        assert_eq!(kept, Shortcut::default());
    }

    #[test]
    fn a_heavy_game_draws_fewer_pixels_during_play() {
        // Un petit jeu garde tous ses pixels ; une scène lourde, non, sans tomber trop bas.
        assert_eq!(scale_for(1.0, 17.0), 1.0);
        let heavy = scale_for(12.0, 17.0);
        assert!((0.35..0.6).contains(&heavy), "{heavy}");
        assert!(scale_for(17.0, 17.0) < heavy);
        assert!((scale_for(500.0, 17.0) - 1.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn two_shots_in_one_second_have_two_names() {
        let dir = std::env::temp_dir().join(format!("se_shot_noms_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.png", "a_2.png", "a_3.png"] {
            let path = free_name(&dir, "a");
            assert_eq!(path, dir.join(name));
            std::fs::write(path, "").unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
