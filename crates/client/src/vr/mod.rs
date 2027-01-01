//! Mode VR du client (phase 84) : `--vr` dans un vrai casque (OpenXR), `--vr-simulated`
//! dans une fenêtre, sans casque.
//!
//! Le casque donne le rythme. À chaque image : poses de la tête, des yeux et des mains →
//! [`se_xr::XrClient`] (confort, déplacement, manettes branchées sur les actions
//! `se_input`) → logique du jeu ([`VrHost`] : scène locale ou partie en réseau) → les deux
//! yeux avec le moteur 3D habituel → casque, et miroir dans une fenêtre du PC.
//!
//! ```text
//!   --vr                  joue dans le casque OpenXR actif (SteamVR, Meta Quest Link…)
//!   --vr-simulated        casque simulé : les deux yeux dans une fenêtre, au clavier
//!   --no-vr               à l'écran, même si le projet a `vr = true`
//!   --vr-no-mirror        pas de fenêtre miroir sur le PC
//!   --vr-screenshot F.png capture des deux yeux côte à côte en quittant
//! ```
//!
//! Casque simulé : ZQSD / WASD (position physique) = stick gauche, flèches = regard,
//! `T` tenu = viser une téléportation (relâcher pour partir), `C` / `V` = tourner par
//! crans, `E` / `F` = serrer la main droite / gauche, Maj = tendre les bras, Espace =
//! bouton A, `Échap` quitte.

pub mod avatars;
pub mod net;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use glam::{Quat, Vec2, Vec3};
use se_core::{ENGINE_NAME, Engine};
use se_ecs::entity::Entity;
use se_openxr::{OpenXrHeadset, XrStep};
use se_render::{EyeImage, GpuContext, ImageData, MirrorWindow, OffscreenRenderer};
use se_xr::{
    BUTTON_PRIMARY, Hand, SimulatedHeadset, XR_SETTINGS_FILE, XrClient, XrDevice, XrFrame, XrPose,
    XrRig, XrSettings, XrUpdate,
};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use crate::view3d::{self, SceneModels, StereoViews};
use avatars::{XrAvatars, teleport_marker};

/// Options VR, pour l'aide des deux modes du client.
pub const VR_OPTIONS: &str = "--vr, --vr-simulated, --no-vr, --vr-no-mirror, --vr-screenshot";

/// Images par œil du casque simulé.
const SIMULATED_EYE: (u32, u32) = (720, 800);
/// Rythme du casque simulé.
const SIMULATED_FRAME: Duration = Duration::from_micros(13_889);
/// Vitesse du regard simulé (rad/s).
const SIMULATED_LOOK: f32 = 1.6;
/// Attente maximale d'une fermeture propre de la session.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

/// Où jouer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VrMode {
    /// À l'écran, ou en VR si le projet le demande (`vr = true`) et qu'un casque répond.
    #[default]
    Auto,
    /// À l'écran.
    Off,
    /// Dans le casque de la machine ; sans casque, erreur claire.
    Headset,
    /// Casque simulé dans une fenêtre.
    Simulated,
}

/// Options `--vr…`.
#[derive(Debug, Clone, Default)]
pub struct VrOptions {
    /// Où jouer.
    pub mode: VrMode,
    /// Pas de fenêtre miroir.
    pub no_mirror: bool,
    /// Capture des deux yeux en quittant.
    pub screenshot: Option<PathBuf>,
}

impl VrOptions {
    /// Lit l'option `flag` si elle concerne la VR (`next` donne sa valeur).
    ///
    /// # Errors
    /// Valeur manquante.
    pub fn parse_flag(
        &mut self,
        flag: &str,
        next: &mut dyn FnMut() -> Option<String>,
    ) -> Result<bool> {
        match flag {
            "--vr" => self.mode = VrMode::Headset,
            "--vr-simulated" => self.mode = VrMode::Simulated,
            "--no-vr" => self.mode = VrMode::Off,
            "--vr-no-mirror" => self.no_mirror = true,
            "--vr-screenshot" => {
                self.screenshot = Some(
                    next()
                        .context("--vr-screenshot attend un fichier .png")?
                        .into(),
                );
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// Une image de jeu en VR.
pub struct VrFrame {
    /// Vues, mains et confort.
    pub update: XrUpdate,
    /// Position de l'avatar utilisée pour `update`.
    pub avatar: Vec3,
    /// Son propre avatar dans le monde (jamais dessiné devant ses yeux).
    pub entity: Option<Entity>,
}

/// Le jeu derrière le casque : une scène locale ou une partie en réseau.
pub trait VrHost {
    /// Avance le jeu de `dt` avec l'image `image` du casque (à passer à `xr`).
    ///
    /// # Errors
    /// Erreur du jeu : la session VR s'arrête.
    fn frame(&mut self, xr: &mut XrClient, image: &XrFrame, dt: Duration) -> Result<VrFrame>;

    /// Monde à dessiner.
    fn engine(&mut self) -> &mut Engine;

    /// Mains qui tiennent un objet (gauche, droite) : une vibration confirme chaque prise.
    fn holding(&mut self) -> [bool; 2] {
        [false; 2]
    }

    /// Cap du joueur au départ (rad, 0 = vers −Z).
    fn start_yaw(&self) -> f32 {
        0.0
    }

    /// `true` quand il faut quitter.
    fn finished(&self) -> bool;
}

/// Bilan d'une partie en VR.
#[derive(Debug, Clone, PartialEq)]
pub struct VrReport {
    /// Images affichées dans le casque.
    pub frames: u64,
    /// Durée (s).
    pub seconds: f64,
}

/// Réglages VR du jeu : `xr.toml` dans ses assets, sinon les réglages par défaut.
///
/// # Errors
/// Fichier présent mais invalide (le champ fautif est nommé).
pub fn load_settings(assets: &Path) -> Result<XrSettings> {
    let path = assets.join(XR_SETTINGS_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => XrSettings::from_toml(&text).with_context(|| format!("« {} »", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(XrSettings::default()),
        Err(e) => Err(e).with_context(|| format!("lecture de « {} »", path.display())),
    }
}

/// Casque ouvert, prêt à afficher un jeu.
pub struct VrDisplay {
    device: Device,
    settings: XrSettings,
    assets: PathBuf,
}

enum Device {
    Headset(Box<OpenXrHeadset>),
    Simulated(Box<SimulatedView>),
}

/// Casque simulé piloté au clavier.
struct SimulatedView {
    headset: SimulatedHeadset,
    gpu: GpuContext,
    eyes: [EyeImage; 2],
    keys: HashSet<KeyCode>,
    yaw: f32,
    pitch: f32,
    last: Instant,
}

impl SimulatedView {
    fn new() -> Result<Self> {
        let gpu = GpuContext::new_headless()?;
        let eyes = [
            EyeImage::new(&gpu, SIMULATED_EYE)?,
            EyeImage::new(&gpu, SIMULATED_EYE)?,
        ];
        Ok(Self {
            headset: SimulatedHeadset::standing(1.75),
            gpu,
            eyes,
            keys: HashSet::new(),
            yaw: 0.0,
            pitch: 0.0,
            last: Instant::now(),
        })
    }

    /// Attend le rythme du casque puis pose la tête et les mains d'après les touches tenues.
    fn begin_frame(&mut self) -> Result<XrStep> {
        std::thread::sleep(SIMULATED_FRAME.saturating_sub(self.last.elapsed()));
        let dt = self.last.elapsed().as_secs_f32().min(0.1);
        self.last = Instant::now();
        self.apply_keys(dt);
        Ok(XrStep::Render(self.headset.poll()?))
    }

    fn apply_keys(&mut self, dt: f32) {
        let held = |code: KeyCode| f32::from(u8::from(self.keys.contains(&code)));
        let axis = |plus: KeyCode, minus: KeyCode| held(plus) - held(minus);
        self.yaw += axis(KeyCode::ArrowLeft, KeyCode::ArrowRight) * SIMULATED_LOOK * dt;
        self.pitch = (self.pitch
            + axis(KeyCode::ArrowUp, KeyCode::ArrowDown) * SIMULATED_LOOK * dt)
            .clamp(-1.2, 1.2);
        let left_stick = Vec2::new(
            axis(KeyCode::KeyD, KeyCode::KeyA),
            axis(KeyCode::KeyW, KeyCode::KeyS),
        );
        let right_stick = Vec2::new(axis(KeyCode::KeyV, KeyCode::KeyC), held(KeyCode::KeyT));
        let grips = [held(KeyCode::KeyF), held(KeyCode::KeyE)];
        let reach = held(KeyCode::ShiftLeft).max(held(KeyCode::ShiftRight));
        let primary = self.keys.contains(&KeyCode::Space);

        let base = SimulatedHeadset::standing(1.75).frame;
        let body = Quat::from_rotation_y(self.yaw);
        let look = body * Quat::from_rotation_x(self.pitch);
        let frame = &mut self.headset.frame;
        frame.head = XrPose {
            position: base.head.position,
            orientation: look,
        };
        for (i, (hand, rest)) in frame
            .controllers
            .iter_mut()
            .zip(base.controllers)
            .enumerate()
        {
            // Bras tendus : les mains montent vers la ligne du regard.
            let offset = rest.pose.position.lerp(
                base.head.position + Vec3::new(rest.pose.position.x * 0.6, -0.12, -0.65),
                reach,
            );
            hand.pose = XrPose {
                position: body * offset,
                orientation: look,
            };
            hand.stick = [left_stick, right_stick][i];
            hand.grip = grips[i];
        }
        frame.controllers[Hand::Right.index()].buttons = if primary { BUTTON_PRIMARY } else { 0 };
    }
}

impl VrDisplay {
    /// Ouvre l'affichage demandé par `options` pour le jeu `app`, ou `None` pour jouer à
    /// l'écran. `project_vr` : le projet demande la VR (`vr = true`) ; sans casque, le jeu
    /// se lance alors à l'écran avec un message.
    ///
    /// # Errors
    /// `--vr` sans casque utilisable (le message dit quoi installer ou brancher), `xr.toml`
    /// invalide, pas de GPU.
    pub fn open(
        options: &VrOptions,
        project_vr: bool,
        app: &str,
        assets: &Path,
    ) -> Result<Option<Self>> {
        let wanted = match options.mode {
            VrMode::Off => false,
            VrMode::Auto => project_vr,
            VrMode::Headset | VrMode::Simulated => true,
        };
        if !wanted {
            return Ok(None);
        }
        let settings = load_settings(assets)?;
        let device = if options.mode == VrMode::Simulated {
            Device::Simulated(Box::new(SimulatedView::new()?))
        } else {
            match OpenXrHeadset::open(app, settings.resolution_scale) {
                Ok(headset) => Device::Headset(Box::new(headset)),
                Err(e) if options.mode == VrMode::Auto => {
                    eprintln!("{e} ; le jeu démarre à l'écran");
                    return Ok(None);
                }
                Err(e) => return Err(e.into()),
            }
        };
        let display = Self {
            device,
            settings,
            assets: assets.to_path_buf(),
        };
        eprintln!("VR : {}", display.describe());
        Ok(Some(display))
    }

    /// Casque, définition des images et GPU.
    #[must_use]
    pub fn describe(&self) -> String {
        match &self.device {
            Device::Headset(h) => format!(
                "{}, {}×{} par œil, espace de jeu « {} », GPU {}",
                h.name(),
                h.info().eye_size.0,
                h.info().eye_size.1,
                h.info().space,
                h.gpu().adapter_summary()
            ),
            Device::Simulated(s) => {
                format!("{}, GPU {}", s.headset.name(), s.gpu.adapter_summary())
            }
        }
    }

    /// Joue `host` dans le casque jusqu'à la fermeture.
    ///
    /// # Errors
    /// Casque perdu, erreur du jeu ou du rendu.
    pub fn run(self, options: &VrOptions, host: &mut dyn VrHost) -> Result<VrReport> {
        let mut stage = Stage::new(self, options, host)?;
        // Sans écran (ou sans miroir), le casque suffit : la boucle tourne sans fenêtre.
        let event_loop = if options.no_mirror {
            None
        } else {
            let libraries = se_starter::check_window_libraries().map_err(anyhow::Error::from);
            match libraries.and_then(|()| Ok(EventLoop::new()?)) {
                Ok(event_loop) => Some(event_loop),
                Err(e) => {
                    eprintln!("VR : pas de fenêtre miroir ({e})");
                    None
                }
            }
        };
        match event_loop {
            Some(event_loop) => {
                event_loop.set_control_flow(ControlFlow::Poll);
                let mut app = MirrorApp { stage, error: None };
                event_loop.run_app(&mut app)?;
                if let Some(e) = app.error {
                    return Err(e);
                }
                stage = app.stage;
            }
            None => while stage.step()? {},
        }
        stage.finish()
    }
}

/// Tout ce qu'il faut pour une image.
struct Stage<'a> {
    device: Device,
    renderer: OffscreenRenderer,
    models: SceneModels,
    avatars: XrAvatars,
    xr: XrClient,
    host: &'a mut dyn VrHost,
    window: Option<(Arc<Window>, MirrorWindow)>,
    screenshot: Option<PathBuf>,
    captured: bool,
    image: XrFrame,
    held: [bool; 2],
    started: Instant,
    last: Instant,
    frames: u64,
}

impl<'a> Stage<'a> {
    fn new(display: VrDisplay, options: &VrOptions, host: &'a mut dyn VrHost) -> Result<Self> {
        let gpu = match &display.device {
            Device::Headset(h) => h.gpu().clone(),
            Device::Simulated(s) => s.gpu.clone(),
        };
        let now = Instant::now();
        let mut xr = XrClient::new(display.settings);
        xr.playspace_yaw = host.start_yaw();
        Ok(Self {
            device: display.device,
            // La cible propre du moteur hors écran ne sert pas : les yeux ont leurs images.
            renderer: OffscreenRenderer::with_gpu(gpu, 16, 16)?,
            models: SceneModels::new(display.assets),
            avatars: XrAvatars::default(),
            xr,
            host,
            window: None,
            screenshot: options.screenshot.clone(),
            captured: false,
            image: XrFrame::default(),
            held: [false; 2],
            started: now,
            last: now,
            frames: 0,
        })
    }

    /// Une image. `false` : il faut quitter.
    fn step(&mut self) -> Result<bool> {
        if let Some(reason) = self.renderer.gpu().health.lost() {
            bail!("{reason} ; relancez le jeu");
        }
        let (image, visible) = match &mut self.device {
            Device::Headset(h) => match h.begin_frame()? {
                XrStep::Render(image) => (image, true),
                XrStep::Hidden => (self.image, false),
                XrStep::Exit => return Ok(false),
            },
            Device::Simulated(s) => match s.begin_frame()? {
                XrStep::Render(image) => (image, true),
                XrStep::Hidden | XrStep::Exit => return Ok(false),
            },
        };
        self.image = image;
        let now = Instant::now();
        let dt = (now - self.last).min(Duration::from_millis(250));
        self.last = now;
        let frame = self.host.frame(&mut self.xr, &image, dt)?;
        let held = self.host.holding();
        for hand in Hand::BOTH {
            if held[hand.index()] && !self.held[hand.index()] {
                match &mut self.device {
                    Device::Headset(h) => h.haptic(hand, 0.6, 0.06),
                    Device::Simulated(s) => s.headset.haptic(hand, 0.6, 0.06),
                }
            }
        }
        self.held = held;
        let done = self.host.finished();
        if visible {
            self.draw(&frame, dt.as_secs_f32(), done)?;
        }
        Ok(!done)
    }

    fn draw(&mut self, frame: &VrFrame, dt: f32, last: bool) -> Result<()> {
        let VrFrame {
            update,
            avatar,
            entity,
        } = frame;
        let in_world = |p: XrPose| XrPose {
            position: *avatar + p.position,
            ..p
        };
        let own = XrRig {
            head: in_world(update.rig.head),
            hands: update.rig.hands.map(in_world),
            grips: update.rig.grip.map(|g| g > se_xr::PRESS_THRESHOLD),
            tick: update.rig.tick,
        };
        let engine = self.host.engine();
        self.models.hidden = *entity;
        self.models.overlay = self
            .avatars
            .models(&mut engine.world, Some((*entity, &own)), dt);
        if let Some(at) = update.teleport_aim {
            self.models.overlay.extend(teleport_marker(at));
        }
        let images = match &mut self.device {
            Device::Headset(h) => h.acquire()?,
            Device::Simulated(s) => s.eyes.clone(),
        };
        let views = StereoViews {
            eyes: update.eyes,
            vignette: update.vignette,
        };
        view3d::draw_stereo(
            &mut self.renderer,
            &images,
            engine,
            &mut self.models,
            &views,
            dt,
        )?;
        let gpu = self.renderer.gpu();
        if last && let Some(path) = &self.screenshot {
            let [left, right] = [images[0].read(gpu)?, images[1].read(gpu)?];
            let png = side_by_side(&left, &right)?.to_png()?;
            std::fs::write(path, png)
                .with_context(|| format!("écriture de « {} » impossible", path.display()))?;
            self.captured = true;
        }
        if let Some((_, mirror)) = &mut self.window {
            mirror.show(gpu, &images)?;
        }
        if let Device::Headset(h) = &mut self.device {
            h.submit()?;
        }
        self.frames += 1;
        Ok(())
    }

    fn open_window(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let window = Arc::new(
            event_loop
                .create_window(
                    se_render::with_app_icon(Window::default_attributes())
                        .with_title(format!("{ENGINE_NAME} — VR"))
                        .with_inner_size(PhysicalSize::new(1152, 640))
                        .with_visible(false),
                )
                .context("création de la fenêtre miroir impossible")?,
        );
        window.set_visible(true);
        let mirror = MirrorWindow::new(self.renderer.gpu(), window.clone())?;
        self.window = Some((window, mirror));
        Ok(())
    }

    fn key(&mut self, code: KeyCode, pressed: bool) {
        if let Device::Simulated(s) = &mut self.device {
            if pressed {
                s.keys.insert(code);
            } else {
                s.keys.remove(&code);
            }
        }
    }

    /// Ferme proprement la session et rend le bilan.
    fn finish(mut self) -> Result<VrReport> {
        if let Device::Headset(h) = &mut self.device {
            h.request_exit();
            let start = Instant::now();
            // Une erreur ici ne change plus rien : la partie est finie.
            while start.elapsed() < CLOSE_TIMEOUT
                && h.begin_frame().is_ok_and(|s| s != XrStep::Exit)
            {}
        }
        if let Some(path) = &self.screenshot {
            if !self.captured {
                bail!(
                    "« {} » non écrit : le casque n'affichait rien au moment de quitter",
                    path.display()
                );
            }
            println!("capture des deux yeux : {}", path.display());
        }
        let report = VrReport {
            frames: self.frames,
            seconds: self.started.elapsed().as_secs_f64(),
        };
        println!(
            "VR : {} images en {:.1} s ({:.1} par seconde)",
            report.frames,
            report.seconds,
            report.frames as f64 / report.seconds.max(1e-6)
        );
        Ok(report)
    }
}

/// Les deux yeux dans une image, le gauche à gauche.
fn side_by_side(left: &ImageData, right: &ImageData) -> Result<ImageData> {
    let row = left.width() as usize * 4;
    let mut rgba = Vec::with_capacity(left.rgba().len() * 2);
    for (l, r) in left.rgba().chunks(row).zip(right.rgba().chunks(row)) {
        rgba.extend_from_slice(l);
        rgba.extend_from_slice(r);
    }
    Ok(ImageData::from_rgba(left.width() * 2, left.height(), rgba)?)
}

/// Fenêtre miroir : elle affiche les deux yeux et lit le clavier du PC.
struct MirrorApp<'a> {
    stage: Stage<'a>,
    error: Option<anyhow::Error>,
}

impl MirrorApp<'_> {
    fn fail(&mut self, event_loop: &ActiveEventLoop, e: anyhow::Error) {
        self.error = Some(e);
        event_loop.exit();
    }
}

impl ApplicationHandler for MirrorApp<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.stage.window.is_none()
            && let Err(e) = self.stage.open_window(event_loop)
        {
            // Le casque, lui, marche : on joue sans miroir. Le casque simulé en a besoin.
            if matches!(self.stage.device, Device::Simulated(_)) {
                self.fail(event_loop, e);
            } else {
                eprintln!("VR : pas de miroir ({e:#})");
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some((_, mirror)) = &mut self.stage.window {
                    mirror.resize(self.stage.renderer.gpu(), size.width, size.height);
                }
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state,
                        ..
                    },
                ..
            } => {
                if code == KeyCode::Escape {
                    event_loop.exit();
                } else {
                    self.stage.key(code, state == ElementState::Pressed);
                }
            }
            WindowEvent::Focused(false) => {
                if let Device::Simulated(s) = &mut self.stage.device {
                    s.keys.clear();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if event_loop.exiting() {
            return;
        }
        match self.stage.step() {
            Ok(true) => {}
            Ok(false) => event_loop.exit(),
            Err(e) => self.fail(event_loop, e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vr_flags_are_recognised_and_others_left_alone() {
        let mut options = VrOptions::default();
        let mut none = || None;
        assert!(options.parse_flag("--vr", &mut none).unwrap());
        assert_eq!(options.mode, VrMode::Headset);
        assert!(!options.parse_flag("--seconds", &mut none).unwrap());
        assert!(options.parse_flag("--vr-screenshot", &mut none).is_err());
        let mut file = || Some("yeux.png".to_owned());
        assert!(options.parse_flag("--vr-screenshot", &mut file).unwrap());
        assert_eq!(options.screenshot, Some("yeux.png".into()));
    }

    #[test]
    fn eyes_are_joined_left_first() {
        let left = ImageData::from_rgba(1, 2, vec![1; 8]).unwrap();
        let right = ImageData::from_rgba(1, 2, vec![2; 8]).unwrap();
        let both = side_by_side(&left, &right).unwrap();
        assert_eq!((both.width(), both.height()), (2, 2));
        assert_eq!(&both.rgba()[..8], &[1, 1, 1, 1, 2, 2, 2, 2]);
    }

    #[test]
    fn missing_settings_are_defaults_and_bad_ones_name_the_file() {
        let dir = std::env::temp_dir().join(format!("se_vr_settings_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load_settings(&dir).unwrap(), XrSettings::default());
        std::fs::write(dir.join("xr.toml"), "version = 1\nipd = 3.0\n").unwrap();
        let e = format!("{:#}", load_settings(&dir).unwrap_err());
        assert!(e.contains("xr.toml") && e.contains("ipd"), "{e}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
