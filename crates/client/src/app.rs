//! Client SimpleEngine (phase 2) : charge une scène et l'affiche, ou la fait tourner sans
//! fenêtre. Le binaire `client` appelle [`run`] ; l'application Android (paquet `se_android`)
//! appelle `run_android` (phase 147).
//!
//! ```text
//! cargo run -p client [-- <scene.sescene>] [options]
//!
//!   --headless        sans fenêtre ni GPU (serveur, tests, IA)
//!   --ticks N         s'arrête après N ticks logiques
//!   --fast            headless : enchaîne les ticks sans attendre le temps réel
//!   --tick-rate HZ    fréquence logique (défaut 20)
//!   --tick-cost MS    ajoute MS millisecondes à chaque tick (essai d'une logique lourde)
//!   --save FICHIER    sauvegarde la scène en sortant
//!   --demo-spin       fait tourner la scène (montre l'interpolation)
//!   --seconds N       ferme la fenêtre après N secondes
//!   --filter nearest|linear, --no-vsync, --window-size 1920x1080, --quality medium,
//!   --assets DOSSIER
//!   --fps-limit N     limite d'images par seconde (0 = aucune ; phase 97)
//!   --present MODE    vsync (défaut), fast (mailbox) ou immediate (phase 97)
//!   --latency N       images en attente d'affichage au plus, 1 à 3 (défaut 2 ; phase 97)
//!   --created-frames on|off   une image calculée entre deux vraies (défaut off)
//!   --scripts DOSSIER scripts Luau (défaut : <assets>/scripts s'il existe), rechargés à chaud
//!   --mcp             serveur MCP HTTP sur 127.0.0.1 (jeton dans la configuration)
//!   --mcp-config F    configuration MCP (défaut : .simpleengine/mcp.toml, créée au besoin)
//!   --mcp-port N      port MCP (remplace celui de la configuration)
//!   --mcp-stdio NOM   serveur MCP sur stdin/stdout, au nom du client NOM de la configuration
//!   --paused          démarre en pause (l'IA avance avec step)
//!   --connect IP:PORT mode multijoueur (voir `crate::net_game` pour ses options)
//!   --serve-assets A  publie le dossier d'assets en streaming sur A (ex. 127.0.0.1:7879) ;
//!                     l'outil MCP push_assets annonce les fichiers modifiés aux clients
//!   --asset-server U  télécharge les assets depuis le serveur U (ex. http://127.0.0.1:7879)
//!                     et les recharge à chaud quand ils changent
//!   --asset-cache D   cache des assets téléchargés (défaut : .simpleengine/asset_cache)
//!   --zones Z1,Z2     zones à télécharger en plus de « common » (« all » : toutes)
//!   --resources D     ressources façon FiveM (D/<nom>/<nom>.seres, server/, client/, shared/),
//!                     toutes démarrées, rechargées à chaud ; console sur l'entrée standard
//!                     (`restart <ressource>`, `list`, `stop`, `start`, `ensure`, `help`)
//!   --pak FICHIER     lance le jeu d'une archive .sepak (défaut : data.sepak à côté de l'exe)
//!   --project F       lance le jeu d'un fichier .seproj (développement)
//!   --position X,Y    coin haut gauche de la fenêtre ; --fullscreen : plein écran
//!   --achievement ID  débloque un succès au lancement (test de l'intégration Steam)
//!   --deck            simule un Steam Deck : profil 1280×800, manette d'abord (sur un vrai
//!                     Deck, détecté tout seul, la fenêtre passe en plein écran)
//! ```
//!
//! Sans scène ni option, un `data.sepak` placé à côté de l'exécutable est lancé : c'est la
//! version distribuée produite par `sebuild`. Les options MCP n'existent que dans le build de
//! développement (feature `mcp`).
//!
//! ```text
//! ```
//!
//! Touches d'une scène ouverte sans projet (un jeu, lui, garde tout son clavier sauf `Échap`) :
//! `F` nearest↔linear, flèches/ZQSD caméra, molette zoom, `V` vsync, `Échap` quitte,
//! `Ctrl+Z` annuler, `Ctrl+Y` / `Ctrl+Maj+Z` rétablir, `Espace` pause.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::auto_tune::AutoTuner;
use crate::capture::Capturer;
use crate::console::Console;
use crate::demo::spin_scene;
use crate::frame_blend::{Picture, Shown, View2dState};
use crate::frame_gap::FrameGap;
use crate::game::{GameSource, PlayerSettings, SETTINGS_FILE};
use crate::gpu_recovery::{GpuRecovery, GpuState};
use crate::loading::Turn;
use crate::mcp_runtime::McpRuntime;
use crate::render_thread::DisplayClock;
use crate::touch_view::Pointer;
use crate::view::{SceneTextures, collect_sprites, find_asset_root, load_image, sprite_bounds};
use crate::view3d::{self, SceneModels};
use crate::window_rest::WindowRest;
use anyhow::{Context, Result, bail};
use glam::Vec2;
use se_assets::{AssetEvent, AssetServer, AssetStreamer, StreamerConfig, SyncReport, ZoneSet};
use se_command::{CommandHistory, CommandSource, assign_ids};
use se_core::{DEFAULT_TICK_RATE, ENGINE_NAME, Engine, HeadlessOptions, run_headless};
#[cfg(feature = "mcp")]
use se_mcp::{McpConfig, McpLog, McpServer, RunState, TOKEN_PLACEHOLDER, client_config_hint};
use se_physics::{PhysicsConfig, add_physics_systems, register_physics_components};
use se_pixel::{AnimLibrary, animate_sprites, register_pixel_components};
use se_platform::{DeviceProfile, Platform, PlatformConfig, Startup};
use se_render::{Camera2d, FrameStatus, TextureFilter, WindowRenderer};
use se_resources::{ResourceManager, Side};
use se_script::{InputRequest, ScriptActions, ScriptHost, register_script_component, run_scripts};
use se_script_api::creator::PlayerData;
use winit::application::ApplicationHandler;
#[cfg(not(target_os = "wasi"))]
use winit::dpi::PhysicalSize;
use winit::event::{
    DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, MouseScrollDelta, Touch,
    WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
#[cfg(not(target_arch = "wasm32"))]
use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

#[path = "local_vr.rs"]
mod local_vr;
#[cfg(target_os = "wasi")]
#[path = "page.rs"]
mod page;
#[cfg(target_os = "wasi")]
pub use page::{PageEvent, run_page};

/// Intervalle de vérification des images modifiées sur le disque.
const TEXTURE_RELOAD_INTERVAL: Duration = Duration::from_millis(500);

const OPTIONS_LIST: &str = "--headless, --ticks, --fast, --tick-rate, --tick-cost, --save, \
                            --demo-spin, --seconds, --filter, --no-vsync, --window-size, --position, --fullscreen, --quality, --assets, --scripts, --mcp, \
                            --mcp-config, --mcp-port, --mcp-stdio, --paused, --serve-assets, \
                            --asset-server, --asset-cache, --zones, --resources, --pak, \
                            --project, --achievement, --ui, --mods, --no-mods, --fps-limit, \
                            --present, --latency, --created-frames, --profile, --depot, --modpack, --mods-update, --portal, --install, --workshop-publish, \
                            --vr, --vr-simulated, --no-vr, --vr-no-mirror, --vr-screenshot";

/// En mode MCP stdio, la sortie standard est réservée au protocole : messages sur stderr.
static STDOUT_RESERVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

macro_rules! say {
    ($($arg:tt)*) => {
        if STDOUT_RESERVED.load(std::sync::atomic::Ordering::Relaxed) {
            eprintln!($($arg)*);
        } else {
            println!($($arg)*);
        }
    };
}

struct Options {
    scene: PathBuf,
    assets: Option<PathBuf>,
    headless: bool,
    ticks: Option<u64>,
    fast: bool,
    tick_rate: f64,
    /// Millisecondes ajoutées à chaque tick (essai d'une logique lourde, phase 122).
    tick_cost: f64,
    save: Option<PathBuf>,
    demo_spin: bool,
    seconds: Option<f64>,
    filter: TextureFilter,
    vsync: bool,
    /// Taille de la fenêtre en pixels ; celle de l'appareil par défaut.
    window_size: Option<(u32, u32)>,
    /// Coin haut gauche de la fenêtre, en pixels de l'écran.
    position: Option<(i32, i32)>,
    /// Plein écran sans bordure.
    fullscreen: bool,
    /// Qualité imposée à la scène, pour comparer deux machines.
    quality: Option<se_ecs::RenderQuality>,
    /// Rythme des images (phase 97) : `--fps-limit`, `--present`, `--latency`.
    pacing: crate::pacing::PacingOptions,
    scripts: Option<PathBuf>,
    resources: Option<PathBuf>,
    mcp: bool,
    mcp_config: PathBuf,
    mcp_port: Option<u16>,
    mcp_stdio: Option<String>,
    paused: bool,
    serve_assets: Option<SocketAddr>,
    asset_server: Option<String>,
    asset_cache: PathBuf,
    zones: ZoneSet,
    filter_explicit: bool,
    scene_explicit: bool,
    pak: Option<PathBuf>,
    project: Option<PathBuf>,
    /// Phase 86 : dossier des mods (défaut : `mods/` à côté de l'exe).
    mods: Option<PathBuf>,
    /// Lance le jeu sans aucun mod.
    no_mods: bool,
    /// Phase 147 : dit si le système a détruit l'application en arrière-plan.
    closed: Option<std::rc::Rc<dyn Fn() -> bool>>,
    /// Phase 132 : gyroscope du téléphone.
    motion: Option<crate::game_io::MotionSource>,
    /// Phase 89 : profil de mods, dépôt, modpack (code court) et mise à jour.
    profile: Option<String>,
    depot: Option<PathBuf>,
    modpack: Option<String>,
    mods_update: bool,
    /// Phase 90 : portail de mods et mod à installer depuis lui.
    portal: Option<String>,
    install: Option<String>,
    /// Greffe : archive `.semod` à publier sur le Steam Workshop (puis quitter).
    workshop_publish: Option<PathBuf>,
    achievement: Option<String>,
    /// Phase 61 : simule un Steam Deck (`--deck`).
    deck: bool,
    /// Écran d'UI en jeu ouvert au démarrage (`assets/ui/<nom>.seui`).
    ui: Option<String>,
    /// Phase 84 : jouer dans un casque VR (`--vr…`).
    vr: crate::vr::VrOptions,
    /// Jeu résolu (archive ou projet) : titre, Steam, réglages du joueur.
    game: Option<GameSource>,
}

fn parse_number<T: std::str::FromStr>(flag: &str, value: Option<String>) -> Result<T> {
    let value = value.with_context(|| format!("{flag} attend un nombre"))?;
    value
        .parse()
        .map_err(|_| anyhow::anyhow!("{flag} : « {value} » n'est pas un nombre valide"))
}

impl Default for Options {
    fn default() -> Self {
        Self {
            scene: se_starter::engine_assets().join("scenes/sprites_1000.sescene"),
            assets: None,
            headless: false,
            ticks: None,
            fast: false,
            tick_rate: DEFAULT_TICK_RATE,
            tick_cost: 0.0,
            save: None,
            demo_spin: false,
            seconds: None,
            filter: TextureFilter::Nearest,
            vsync: true,
            window_size: None,
            position: None,
            fullscreen: false,
            quality: None,
            pacing: crate::pacing::PacingOptions::default(),
            scripts: None,
            resources: None,
            mcp: false,
            mcp_config: PathBuf::from(".simpleengine/mcp.toml"),
            mcp_port: None,
            mcp_stdio: None,
            paused: false,
            serve_assets: None,
            asset_server: None,
            asset_cache: PathBuf::from(".simpleengine/asset_cache"),
            zones: ZoneSet::default(),
            filter_explicit: false,
            scene_explicit: false,
            pak: None,
            project: None,
            mods: None,
            no_mods: false,
            closed: None,
            motion: None,
            profile: None,
            depot: None,
            modpack: None,
            mods_update: false,
            portal: None,
            install: None,
            workshop_publish: None,
            achievement: None,
            deck: false,
            ui: None,
            vr: crate::vr::VrOptions::default(),
            game: None,
        }
    }
}

impl Options {
    fn parse() -> Result<Self> {
        let mut options = Self::default();
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            if options.vr.parse_flag(&arg, &mut || args.next())? {
                continue;
            }
            match arg.as_str() {
                "--headless" => options.headless = true,
                "--ticks" => options.ticks = Some(parse_number("--ticks", args.next())?),
                "--fast" => options.fast = true,
                "--tick-rate" => options.tick_rate = parse_number("--tick-rate", args.next())?,
                "--tick-cost" => options.tick_cost = parse_number("--tick-cost", args.next())?,
                "--save" => {
                    options.save = Some(args.next().context("--save attend un fichier")?.into());
                }
                "--demo-spin" => options.demo_spin = true,
                "--seconds" => options.seconds = Some(parse_number("--seconds", args.next())?),
                "--filter" => {
                    options.filter = args
                        .next()
                        .context("--filter attend nearest ou linear")?
                        .parse()?;
                    options.filter_explicit = true;
                }
                "--no-vsync" => options.vsync = false,
                "--position" => {
                    let text = args.next().context("--position attend X,Y")?;
                    options.position = Some(crate::net_game::parse_position(&text)?);
                }
                "--fullscreen" => options.fullscreen = true,
                "--window-size" => {
                    let text = args.next().context("--window-size attend 1920x1080")?;
                    let size = text
                        .split_once('x')
                        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                        .filter(|(w, h)| (64..=8192).contains(w) && (64..=8192).contains(h));
                    options.window_size = Some(size.with_context(|| {
                        format!(
                            "--window-size : « {text} » illisible, attendu LARGEURxHAUTEUR de 64 à 8192, ex. 1920x1080"
                        )
                    })?);
                }
                "--quality" => {
                    let text = args.next().context("--quality attend un niveau")?;
                    options.quality =
                        Some(se_ecs::RenderQuality::parse(&text).with_context(|| {
                            format!(
                                "--quality : « {text} » inconnue ; niveaux : {}",
                                se_ecs::RenderQuality::NAMES
                            )
                        })?);
                }
                "--fps-limit" | "--present" | "--latency" | "--created-frames" => {
                    let value = args.next();
                    options
                        .pacing
                        .parse_flag(&arg, value.as_deref())
                        .map_err(anyhow::Error::msg)?;
                }
                "--assets" => {
                    options.assets =
                        Some(args.next().context("--assets attend un dossier")?.into());
                }
                "--scripts" => {
                    options.scripts =
                        Some(args.next().context("--scripts attend un dossier")?.into());
                }
                "--resources" => {
                    options.resources =
                        Some(args.next().context("--resources attend un dossier")?.into());
                }
                "--mcp" => options.mcp = true,
                "--mcp-config" => {
                    options.mcp_config = args
                        .next()
                        .context("--mcp-config attend un fichier")?
                        .into();
                }
                "--mcp-port" => options.mcp_port = Some(parse_number("--mcp-port", args.next())?),
                "--mcp-stdio" => {
                    options.mcp_stdio =
                        Some(args.next().context("--mcp-stdio attend un nom de client")?);
                    STDOUT_RESERVED.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                "--paused" => options.paused = true,
                "--serve-assets" => {
                    let value = args
                        .next()
                        .context("--serve-assets attend une adresse, ex. 127.0.0.1:7879")?;
                    options.serve_assets = Some(value.parse().map_err(|_| {
                        anyhow::anyhow!(
                            "--serve-assets : « {value} » n'est pas une adresse IP:port valide"
                        )
                    })?);
                }
                "--asset-server" => {
                    options.asset_server = Some(
                        args.next()
                            .context("--asset-server attend une URL, ex. http://127.0.0.1:7879")?,
                    );
                }
                "--asset-cache" => {
                    options.asset_cache = args
                        .next()
                        .context("--asset-cache attend un dossier")?
                        .into();
                }
                "--zones" => {
                    let value = args
                        .next()
                        .context("--zones attend une liste, ex. foret,ville")?;
                    options.zones = if value == "all" {
                        ZoneSet::All
                    } else {
                        ZoneSet::only(value.split(',').map(str::trim).filter(|z| !z.is_empty()))
                    };
                }
                "--pak" => {
                    options.pak = Some(args.next().context("--pak attend un fichier")?.into());
                }
                "--mods" => {
                    options.mods = Some(args.next().context("--mods attend un dossier")?.into());
                }
                "--no-mods" => options.no_mods = true,
                "--profile" => {
                    options.profile = Some(args.next().context("--profile attend un nom")?);
                }
                "--depot" => {
                    options.depot = Some(args.next().context("--depot attend un dossier")?.into());
                }
                "--modpack" => {
                    options.modpack = Some(args.next().context("--modpack attend un code court")?);
                }
                "--mods-update" => options.mods_update = true,
                "--portal" => {
                    options.portal = Some(args.next().context("--portal attend une URL")?);
                }
                "--install" => {
                    options.install = Some(args.next().context("--install attend un id de mod")?);
                }
                "--workshop-publish" => {
                    options.workshop_publish = Some(
                        args.next()
                            .context("--workshop-publish attend une archive .semod")?
                            .into(),
                    );
                }
                "--project" => {
                    options.project = Some(
                        args.next()
                            .context("--project attend un dossier ou un .seproj")?
                            .into(),
                    );
                }
                "--deck" => options.deck = true,
                "--achievement" => {
                    options.achievement =
                        Some(args.next().context("--achievement attend un identifiant")?);
                }
                "--ui" => {
                    options.ui = Some(args.next().context("--ui attend un nom d'écran, ex. hud")?);
                }
                other if other.starts_with("--") => {
                    bail!("option « {other} » inconnue ; options : {OPTIONS_LIST}")
                }
                path => {
                    options.scene = PathBuf::from(path);
                    options.scene_explicit = true;
                }
            }
        }
        options.resolve_game()?;
        Ok(options)
    }

    /// Archive ou projet : fixe la scène, les assets et le filtrage du jeu.
    fn resolve_game(&mut self) -> Result<()> {
        let game = if let Some(pak) = &self.pak {
            Some(GameSource::from_pak(pak)?)
        } else if let Some(project) = &self.project {
            GameSource::keep_prepared_assets();
            Some(GameSource::from_project(project)?)
        } else if !self.scene_explicit {
            GameSource::pak_next_to_exe()
                .map(|pak| GameSource::from_pak(&pak))
                .transpose()?
        } else {
            None
        };
        self.use_game(game)
    }

    fn use_game(&mut self, game: Option<GameSource>) -> Result<()> {
        if let Some(mut game) = game {
            // Phase 86 : mods posés sur le jeu (le .sepak reste intact).
            if !self.no_mods {
                // Phase 89 : un profil (ou un modpack, une mise à jour) choisit le dossier.
                if self.mods.is_none()
                    && (self.profile.is_some()
                        || self.modpack.is_some()
                        || self.mods_update
                        || self.install.is_some())
                {
                    let (dir, lines) = game.prepare_profile(
                        self.profile.as_deref(),
                        self.depot.as_deref(),
                        self.modpack.as_deref(),
                        self.mods_update,
                        self.portal.as_deref().zip(self.install.as_deref()),
                    )?;
                    for line in lines {
                        say!("{line}");
                    }
                    self.mods = Some(dir);
                }
                for line in game.apply_mods(self.mods.as_deref())? {
                    say!("{line}");
                }
            }
            if !self.scene_explicit {
                self.scene.clone_from(&game.scene);
            }
            if self.assets.is_none() {
                self.assets = Some(game.assets.clone());
            }
            // Phase 69 : ressources embarquées dans le jeu (`resources` du .seproj).
            if self.resources.is_none() && !game.project.resources.is_empty() {
                self.resources = Some(game.assets.join(se_build::RESOURCES_DIR));
            }
            if !self.filter_explicit {
                self.filter = game.project.filter.parse()?;
            }
            say!(
                "jeu « {} » {} : {}",
                game.project.name,
                game.project.game_version,
                game.origin
            );
            self.game = Some(game);
        }
        Ok(())
    }
}

/// Services de plateforme (Steam ou local) : ceux du jeu lancé, ou un mode local de
/// développement sans projet. Ressource du monde (scripts, MCP).
/// Renvoie `Err(())` si Steam relance le jeu (quitter tout de suite).
fn start_platform(options: &mut Options) -> Result<Platform, ()> {
    let config = options.game.as_ref().map_or_else(
        || PlatformConfig {
            game: "developpement".to_owned(),
            steam_app_id: None,
            require_steam: false,
            local_dir: None,
        },
        GameSource::platform_config,
    );
    let (mut platform, startup) = Platform::init(&config);
    say!("plateforme : {}", platform.status());
    if startup == Startup::RestartingThroughSteam {
        return Err(());
    }
    if options.deck && !platform.device().steam_deck {
        let mut device = platform.device().clone();
        device.steam_deck = true;
        device.reason = "option --deck (simulation)".to_owned();
        platform.set_device(device);
    }
    let profile = platform.profile();
    say!(
        "appareil : {} ({}) ; profil {} {}×{}, texte ≥ {}×, rendu « {} »",
        platform.device().os.name(),
        platform.device().reason,
        profile.name,
        profile.width,
        profile.height,
        profile.min_text_scale,
        profile.render_preset
    );
    // Un écran de téléphone va souvent à 120 Hz : inutile de vider la batterie pour autant.
    if platform.device().mobile
        && options.pacing.fps_limit == 0.0
        && let Some(cap) = profile.fps_cap
    {
        options.pacing.fps_limit = cap as f32;
    }
    if options.game.is_none() {
        return Ok(platform);
    }
    match platform.read_settings(SETTINGS_FILE) {
        Ok(Some(data)) => match PlayerSettings::from_bytes(&data) {
            Ok(settings) => {
                if !options.filter_explicit
                    && let Ok(filter) = settings.filter.parse()
                {
                    options.filter = filter;
                }
                options.vsync = settings.vsync;
                say!("réglages du joueur chargés ({SETTINGS_FILE})");
            }
            Err(e) => say!("réglages ignorés : {e:#}"),
        },
        Ok(None) => {}
        Err(e) => say!("réglages illisibles : {e}"),
    }
    // Greffe : objets du Steam Workshop (ou du Workshop local) installés dans le profil actif.
    if let Some(game) = &options.game
        && game.project.mods.enabled
    {
        sync_workshop(&platform, &game.project.executable_name());
    }
    if let Some(archive) = &options.workshop_publish {
        match publish_workshop(&platform, archive) {
            Ok(line) => say!("{line}"),
            Err(e) => say!("Workshop : {e:#}"),
        }
        return Err(());
    }
    if let Some(id) = &options.achievement {
        match platform.unlock_achievement(id) {
            Ok(true) => say!("succès « {id} » débloqué"),
            Ok(false) => say!("succès « {id} » déjà débloqué"),
            Err(e) => say!("succès « {id} » : {e}"),
        }
    }
    Ok(platform)
}

/// Greffe : installe dans le profil actif les mods signés du Steam Workshop (Workshop local
/// sans Steam). Les mods se chargent au démarrage : un nouveau mod compte au lancement suivant.
fn sync_workshop(platform: &Platform, exe: &str) {
    let items: Vec<(u64, PathBuf)> = platform
        .workshop_items()
        .into_iter()
        .map(|i| (i.id, i.folder))
        .collect();
    if items.is_empty() {
        return;
    }
    let profiles = se_mods::Profiles::new(&se_platform::paths::user_data_dir(exe));
    match profiles.active() {
        Ok(profile) => {
            let journal = profile.sync_workshop(&items);
            for line in &journal {
                say!("{line}");
            }
            if journal.iter().any(|l| l.ends_with("installé")) {
                say!("Workshop : nouveaux mods pris en compte au prochain lancement");
            }
        }
        Err(e) => say!("Workshop : profil de mods illisible : {e}"),
    }
}

/// Greffe : publie une archive `.semod` signée sur le Workshop (titre, description et tags
/// lus dans son manifeste).
fn publish_workshop(platform: &Platform, archive: &Path) -> Result<String> {
    let staging = std::env::temp_dir().join(format!("se_workshop_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let pkg = se_mods::ModPackage::open(archive, &staging.join("cache"))?;
    if !matches!(pkg.signature, se_mods::SignatureState::Signed(_)) {
        anyhow::bail!(
            "{} n'est pas signé : signer le mod (mod_publish ou sign_mod) avant de le publier",
            archive.display()
        );
    }
    let content = staging.join("contenu");
    std::fs::create_dir_all(&content)?;
    let name = archive.file_name().context("archive sans nom de fichier")?;
    std::fs::copy(archive, content.join(name))?;
    let m = &pkg.manifest;
    let meta = se_platform::WorkshopMeta {
        title: m.name.clone(),
        description: m.description.clone(),
        tags: m.tags.clone(),
        change_note: format!("{} {}", m.id, m.mod_version),
        ..se_platform::WorkshopMeta::default()
    };
    let id = platform.workshop_publish(&content, &meta, None)?;
    let _ = std::fs::remove_dir_all(&staging);
    Ok(format!(
        "Workshop{} : {} {} publié (objet {id})",
        if platform.workshop_is_steam() {
            ""
        } else {
            " local"
        },
        m.id,
        m.mod_version
    ))
}

/// Sauvegarde les réglages du joueur (Steam Cloud si actif).
fn save_player_settings(
    platform: Option<&Platform>,
    has_game: bool,
    filter: TextureFilter,
    vsync: bool,
) {
    let Some(platform) = platform.filter(|_| has_game) else {
        return;
    };
    let settings = PlayerSettings {
        version: 1,
        filter: filter.to_string(),
        vsync,
    };
    let result = settings
        .to_bytes()
        .and_then(|data| Ok(platform.write_settings(SETTINGS_FILE, &data)?));
    match result {
        Ok(()) => say!(
            "réglages du joueur sauvegardés ({})",
            if platform.is_steam() {
                "Steam Cloud + local"
            } else {
                "local"
            }
        ),
        Err(e) => say!("réglages non sauvegardés : {e:#}"),
    }
}

/// Moteur complet d'une partie, scène `scene` chargée, sans fenêtre : pour en dessiner une image.
#[cfg(feature = "mcp")]
pub(crate) fn engine_of_scene(scene: PathBuf, assets: PathBuf) -> Result<Engine> {
    build_engine(&Options {
        scene,
        assets: Some(assets),
        ..Options::default()
    })
}

/// Moteur complet pour un tournage image par image : `hz` ticks par seconde, comme le client lancé
/// avec `--assets`, `--scripts` et `--resources`.
///
/// # Errors
/// Scène illisible ou dossier absent.
pub fn film_engine(
    scene: PathBuf,
    assets: PathBuf,
    scripts: Option<PathBuf>,
    resources: Option<PathBuf>,
    hz: f64,
) -> Result<Engine> {
    build_engine(&Options {
        scene,
        assets: Some(assets),
        scripts,
        resources,
        tick_rate: hz,
        ..Options::default()
    })
}

fn build_engine(options: &Options) -> Result<Engine> {
    let mut engine = Engine::new(options.tick_rate)?;
    if options.tick_cost > 0.0 {
        let cost = Duration::from_secs_f64((options.tick_cost / 1000.0).min(1.0));
        engine.add_fixed_systems(move || std::thread::sleep(cost));
    }
    if options.demo_spin {
        engine.add_fixed_systems(spin_scene);
    }
    register_script_component(&mut engine.registry)?;
    register_physics_components(&mut engine.registry)?;
    se_physics::register_physics3d_components(&mut engine.registry)?;
    // Animation avancée (phase 31) : composants connus des scripts et des scènes.
    se_anim::register_anim_components(&mut engine.registry)?;
    // Pixel art : animations de spritesheets (.seanim relus à chaud).
    register_pixel_components(&mut engine.registry)?;
    // Personnages modulaires (phase 32) : composants, lip sync, aperçu GPU paresseux (MCP).
    se_character::install_character(&mut engine)?;
    crate::character_view::install_preview(&mut engine.world, asset_root(options));
    engine
        .world
        .insert_non_send(crate::cloth_view::ClothSystem::new(asset_root(options)));
    se_audio::register_audio_components(&mut engine.registry)?;
    // Phase 84 : objets à prendre à la main.
    se_xr::register_xr_components(&mut engine.registry)?;
    // Phase 141 : objets à ramasser, armes et corps touchables.
    se_action::register_action_components(&mut engine.registry)?;
    // Phase 28 : PNJ (navigation), villes et végétation.
    se_nav::install_nav(&mut engine)?;
    // Phase 136 : physique, caméra, interface, navigation et réseau dans les scripts.
    se_script_api::install(&mut engine)?;
    se_populate::register_populate_components(&mut engine.registry)?;
    // Phase 69 : mini IA (cerveaux, mini vies, dialogues) avant l'hôte de scripts. Les
    // cerveaux sont relatifs aux ressources, les modèles de dialogue aux assets.
    let brain_root = options
        .resources
        .clone()
        .unwrap_or_else(|| asset_root(options).join("resources"));
    se_brain::install_brains(&mut engine, brain_root)?;
    se_brain::living::install_living(&mut engine)?;
    se_brain::talk::ecs::install_talk_engine(&mut engine, &asset_root(options))?;
    // Matériaux réels (phase 152) : `material.*` et les `.semat` du projet.
    if let Err(e) = se_script::install_matter(&mut engine.world, &asset_root(options)) {
        say!("matériaux du projet : {e}");
    }
    se_terrain::register_terrain_components(&mut engine.registry)?;
    // Phase 177 : connus avant l'hôte de scripts, pour `world.query("CreatureBody")`.
    se_creature::register_creature_components(&mut engine.registry)?;
    engine
        .world
        .insert_resource(AnimLibrary::new(asset_root(options)));
    // Phase 63 : profileur (outils MCP profile_start, get_profile, gpu_timings…).
    engine
        .world
        .insert_resource(se_debug::ProfilerHandle::default());
    engine.add_fixed_systems(animate_sprites);
    // Gameplay prêt à l'emploi (phases 48+) : définitions lues dans les ressources.
    let data_root = options
        .resources
        .clone()
        .unwrap_or_else(|| asset_root(options).join("resources"));
    for e in se_gameplay::install(&mut engine, se_gameplay::GameplayConfig::new(data_root))? {
        say!("données de gameplay : {e}");
    }
    if let Some(dir) = &options.resources {
        // Ressources : l'hôte a leur dossier pour racine.
        se_core::register_asset_root(asset_root(options));
        let mut manager = ResourceManager::scan(dir.clone(), Side::Local)?;
        let mut host = ScriptHost::new(dir.clone(), engine.registry.clone())?;
        // Les scripts du projet hors ressources tournent aussi, comme dans l'éditeur.
        let loose = options
            .scripts
            .clone()
            .unwrap_or_else(|| asset_root(options).join("scripts"));
        if loose.is_dir() {
            host.set_loose_folder(loose);
        }
        host.watch()?;
        manager.install_filter(&mut host);
        for report in manager.start_all(&mut host) {
            say!("{}", report.summary("démarrée"));
        }
        for info in manager.list() {
            if let Some(e) = info.error {
                say!("ressource « {} » : {e}", info.name);
            }
        }
        say!(
            "ressources : « {} » ({} démarrée(s), rechargement à chaud actif)",
            dir.display(),
            manager.started().len()
        );
        engine.world.insert_non_send(host);
        engine.world.insert_non_send(manager);
        se_script::add_session_hooks(&mut engine.world);
        engine.add_fixed_systems(run_scripts);
    } else {
        se_core::register_asset_root(asset_root(options));
        let scripts = options
            .scripts
            .clone()
            .or_else(|| Some(asset_root(options).join("scripts")).filter(|d| d.is_dir()));
        if let Some(dir) = scripts {
            let mut host = ScriptHost::new(dir.clone(), engine.registry.clone())?;
            host.watch()?;
            say!(
                "scripts : « {} » (rechargement à chaud actif)",
                dir.display()
            );
            engine.world.insert_non_send(host);
            se_script::add_session_hooks(&mut engine.world);
            engine.add_fixed_systems(run_scripts);
        }
    }
    // Phase 87 : scripts Luau des mods, après ceux du jeu.
    if let Some(game) = &options.game {
        for line in game.start_mod_scripts(&mut engine)? {
            say!("{line}");
        }
    }
    // Terrain solide (phase 114), avant la physique du même tick.
    se_terrain::install_terrain_solids(&mut engine, asset_root(options))?;
    // Après les scripts : la physique voit leurs déplacements dans le même tick.
    add_physics_systems(&mut engine, PhysicsConfig::default());
    se_liquid::install_liquids(&mut engine);
    // Ici l'image compte : les liquides versés coulent en entier, aussi finement que la qualité
    // le permet (`drops_view`).
    engine
        .world
        .insert_resource(se_liquid::LiquidDetail::default());
    se_gas::install_gas(&mut engine);
    // Phase 179 : scènes des essais de référence.
    se_trials::install(&mut engine);
    se_wind::install_wind(&mut engine);
    se_space::install_space(&mut engine)?;
    se_heat::install_heat(&mut engine);
    se_electric::install_electricity(&mut engine);
    se_destruction::register_destruction_components(&mut engine.registry)?;
    // Phase 119 : la casse et les corps mous entourent le pas de physique.
    se_destruction::install_physics_with_destruction(
        &mut engine,
        se_physics::Physics3dConfig::default(),
    );
    // Phase 205 : cordes, câbles, chaînes et ponts suspendus, autour du même pas.
    se_rope::install_ropes(&mut engine);
    // Phase 206 : rouille, poussière, boue et rayures, d'après ce que les objets vivent.
    se_wear::install_wear(&mut engine);
    // Phase 177 : créatures qui marchent, pilotées pendant le pas de physique.
    se_creature::install_creatures(&mut engine, asset_root(options))?;
    // Phase 209 : machines, avant les cordes et la physique qu'elles entraînent.
    se_machine::install_machines(&mut engine);
    crate::machine_view::install(&mut engine);
    // Phase 201 : mains qui saisissent, juste avant le pas de physique.
    se_hands::install_hands(
        &mut engine,
        se_hands::BuiltinShapes(se_render::builtin_shape),
    )?;
    // Animation avancée après la physique : IK des pieds sur le sol de ce tick.
    se_anim::install_anim(&mut engine, asset_root(options), true)?;
    engine
        .world
        .insert_resource(se_anim::GroundProvider(se_physics::ground_height_3d));
    // Phase 171 : jeux de voiture (circuit, pilotes, règles).
    se_race::install(&mut engine)?;
    // Caméra du joueur, si la scène porte un `PlayerCamera`.
    se_camera::install(&mut engine);
    // Phase 125 : déplacement porté par les clips arrêté par les murs, coups qui blessent.
    engine
        .world
        .insert_resource(se_anim::RootMotionRule(se_physics::stop_at_walls));
    se_combat::install_melee(&mut engine)?;
    se_script::share_registry(&mut engine.world, &engine.registry);
    // Un projet neuf se construit par MCP : sa scène de départ n'existe pas encore.
    let to_build = (options.mcp || options.mcp_stdio.is_some())
        && options.game.is_some()
        && !options.scene.exists();
    let count = if to_build {
        say!(
            "scène de départ « {} » absente : la partie commence vide, save_scene (`path`) l'écrit",
            options.scene.display()
        );
        0
    } else {
        engine.load_scene(&options.scene)?
    };
    if let Some(quality) = options.quality {
        force_quality(&mut engine.world, quality);
    }
    assign_ids(&mut engine.world, &engine.registry);
    se_script_api::start_scenes(
        &mut engine.world,
        &engine.registry,
        &asset_root(options),
        Some(&options.scene),
        None,
    );
    say!(
        "{ENGINE_NAME} {} — scène « {} » chargée : {count} entités, logique à {} Hz",
        se_core::ENGINE_VERSION,
        options.scene.display(),
        options.tick_rate
    );
    Ok(engine)
}

/// Impose `quality` aux réglages de rendu de la scène, ou lui en donne.
fn force_quality(world: &mut se_ecs::world::World, quality: se_ecs::RenderQuality) {
    let mut settings = world.query::<&mut se_ecs::RenderSettings>();
    let mut found = false;
    for mut settings in settings.iter_mut(world) {
        settings.quality = Some(quality);
        found = true;
    }
    if !found {
        world.spawn(se_ecs::RenderSettings {
            quality: Some(quality),
            ..se_ecs::RenderSettings::default()
        });
    }
}

/// Temps GPU de la dernière image 3D, passe par passe.
fn gpu_report(world: &se_ecs::world::World) -> Option<String> {
    let profile = &world.get_resource::<se_ecs::RenderInfo>()?.profile;
    let passes: Vec<String> = profile
        .get("passes")?
        .as_array()?
        .iter()
        .filter_map(|pass| Some((pass.get("name")?.as_str()?, pass.get("ms")?.as_f64()?)))
        .filter(|(_, ms)| *ms >= 0.05)
        .map(|(name, ms)| format!("{name} {ms:.2}"))
        .collect();
    let total = profile.get("gpu_ms")?.as_f64()?;
    (total > 0.0).then(|| {
        format!(
            "GPU, dernière image : {total:.2} ms ({})",
            passes.join(", ")
        )
    })
}

fn asset_root(options: &Options) -> PathBuf {
    options
        .assets
        .clone()
        .unwrap_or_else(|| find_asset_root(&options.scene))
}

/// Démarre le serveur de streaming d'assets si demandé (`--serve-assets`).
fn start_asset_server(options: &Options) -> Result<Option<AssetServer>> {
    let Some(bind) = options.serve_assets else {
        return Ok(None);
    };
    let server = AssetServer::start(asset_root(options), bind)?;
    say!(
        "assets : streaming de « {} » sur {} ({} fichiers, révision {})",
        server.root().display(),
        server.url(),
        server.manifest().files.len(),
        server.manifest().revision
    );
    Ok(Some(server))
}

/// Démarre le streaming depuis `--asset-server`.
fn open_streamer(options: &Options) -> Result<Option<AssetStreamer>> {
    let Some(url) = &options.asset_server else {
        return Ok(None);
    };
    let mut config = StreamerConfig::new(url.clone(), options.asset_cache.clone());
    config.zones = options.zones.clone();
    let streamer = AssetStreamer::start(config)?;
    say!("assets : téléchargement initial depuis {url}…");
    Ok(Some(streamer))
}

/// Comme [`open_streamer`], et attend la première synchronisation : sans fenêtre, il n'y a pas
/// d'écran de chargement.
fn start_streamer(options: &Options) -> Result<Option<(AssetStreamer, SyncReport)>> {
    let Some(streamer) = open_streamer(options)? else {
        return Ok(None);
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        match streamer.next_timeout(Duration::from_millis(200)) {
            Some(AssetEvent::Synced(report)) => {
                say!("{}", describe_sync(&report));
                return Ok(Some((streamer, report)));
            }
            Some(AssetEvent::Error(e)) => say!("assets : {e} (nouvel essai)"),
            Some(AssetEvent::Progress(_)) | None => {}
        }
    }
    let url = options.asset_server.as_deref().unwrap_or_default();
    bail!("serveur d'assets « {url} » injoignable depuis 60 s : vérifiez --asset-server")
}

fn describe_sync(report: &SyncReport) -> String {
    format!(
        "assets : révision {} — {} téléchargé(s) ({} octets), {} retiré(s), {} purgé(s) du cache",
        report.revision,
        report.downloaded.len(),
        report.bytes,
        report.removed.len(),
        report.purged.len()
    )
}

/// Démarre le serveur MCP si demandé (`--mcp` ou `--mcp-stdio`). Il reprend le serveur
/// d'assets (outil `push_assets`).
fn start_mcp(
    options: &Options,
    with_capture: bool,
    asset_server: &mut Option<AssetServer>,
) -> Result<Option<McpRuntime>> {
    if !options.mcp && options.mcp_stdio.is_none() {
        return Ok(None);
    }
    #[cfg(not(feature = "mcp"))]
    {
        let _ = (with_capture, asset_server);
        bail!(
            "ce runtime est compilé sans MCP (build de distribution) ; utiliser `cargo run -p client`"
        );
    }
    #[cfg(feature = "mcp")]
    start_mcp_server(options, with_capture, asset_server)
}

/// Démarre vraiment le serveur MCP (build de développement).
#[cfg(feature = "mcp")]
fn start_mcp_server(
    options: &Options,
    with_capture: bool,
    asset_server: &mut Option<AssetServer>,
) -> Result<Option<McpRuntime>> {
    let config = McpConfig::load_or_create_on(&options.mcp_config, options.mcp_port)?;
    let server = match &options.mcp_stdio {
        Some(client) => McpServer::start_stdio(config.clone(), client),
        None => McpServer::start_http(config.clone()),
    }
    .map_err(anyhow::Error::msg)?;
    if let Some(url) = server.url() {
        say!(
            "MCP : {url} (configuration : « {} »)",
            options.mcp_config.display()
        );
        if let Some(client) = config.clients.first() {
            // Jamais le jeton en clair : la console peut finir dans des journaux.
            say!(
                "MCP : pour Claude Code → {} ({TOKEN_PLACEHOLDER} : jeton du client « {} » dans « {} »)",
                client_config_hint("claude-code", &url).trim(),
                client.name,
                options.mcp_config.display()
            );
        }
    } else {
        say!(
            "MCP : stdio, client « {} »",
            options.mcp_stdio.as_deref().unwrap_or_default()
        );
    }
    let assets_root = asset_root(options);
    Ok(Some(McpRuntime {
        server,
        history: CommandHistory::default(),
        run: RunState {
            paused: options.paused,
        },
        log: McpLog::default(),
        capturer: with_capture.then(|| Capturer::new(assets_root.clone(), options.filter)),
        assets_root,
        asset_server: asset_server.take(),
        waiting: Vec::new(),
    }))
}

fn save_if_asked(engine: &mut Engine, save: Option<&Path>) -> Result<()> {
    if let Some(path) = save {
        engine.save_scene(path)?;
        say!("scène sauvegardée dans « {} »", path.display());
    }
    Ok(())
}

/// Console sur l'entrée standard si des ressources sont chargées (et que stdin n'est pas
/// réservé au MCP stdio).
fn start_console(options: &Options) -> Option<Console> {
    (options.resources.is_some() && options.mcp_stdio.is_none()).then(|| {
        say!("console : tapez « help » (ex. « restart <ressource> »)");
        Console::spawn()
    })
}

fn pump_console(console: Option<&Console>, engine: &mut Engine) {
    if let Some(console) = console {
        for line in console.pump(engine) {
            say!("{line}");
        }
    }
}

/// Sans fenêtre, sans MCP, avec ressources : boucle temps réel qui lit la console.
fn run_headless_console(options: &Options, mut engine: Engine, console: &Console) -> Result<()> {
    let mut last = Instant::now();
    let mut log_seq = 0;
    loop {
        pump_console(Some(console), &mut engine);
        let now = Instant::now();
        let elapsed = (now - last).min(Duration::from_millis(250));
        last = now;
        if options.fast {
            engine.tick();
        } else {
            engine.advance(elapsed);
        }
        print_script_logs(&mut engine, &mut log_seq);
        if options.ticks.is_some_and(|max| engine.tick_count() >= max) {
            break;
        }
        if !options.fast {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    save_if_asked(&mut engine, options.save.as_deref())?;
    say!("headless : {} ticks, arrêt propre", engine.tick_count());
    Ok(())
}

/// Sans fenêtre, avec MCP : boucle temps réel qui traite les appels de l'IA.
fn run_headless_mcp(
    options: &Options,
    mut engine: Engine,
    mut mcp: McpRuntime,
    streamer: Option<&AssetStreamer>,
) -> Result<()> {
    let mut last = Instant::now();
    let mut log_seq = 0;
    let console = start_console(options);
    let mut player = open_player_data(options, &mut engine);
    let mut tuner = AutoTuner::new(&mut engine.world, &mcp.assets_root);
    if options.game.is_some()
        && let Some(error) =
            crate::auto_tune::set_dir(&mut engine.world, &player_dir(options), true)
    {
        say!("{error}");
    }
    loop {
        mcp.pump(&mut engine);
        tuner.step(&mut engine, None);
        pump_console(console.as_ref(), &mut engine);
        while let Some(event) = streamer.and_then(AssetStreamer::try_next) {
            match event {
                AssetEvent::Synced(report) => {
                    say!("{}", describe_sync(&report));
                    if let Some(capturer) = &mut mcp.capturer
                        && let Err(e) = capturer.apply_sync(&report)
                    {
                        say!("assets : {e}");
                    }
                }
                AssetEvent::Error(e) => say!("assets : {e}"),
                AssetEvent::Progress(_) => {}
            }
        }
        let now = Instant::now();
        let elapsed = (now - last).min(Duration::from_millis(250));
        last = now;
        if !mcp.run.paused && !tuner.running() {
            engine.advance(elapsed);
        }
        let assets = mcp.assets_root.clone();
        let size = crate::game_ui::ui_size((1280, 720));
        for line in player.headless_ui(&mut engine.world, &engine.registry, &assets) {
            say!("{line}");
        }
        for line in
            crate::race_view::headless_ui(&mut engine.world, &engine.registry, &assets, size)
        {
            say!("{line}");
        }
        print_script_logs(&mut engine, &mut log_seq);
        if options.ticks.is_some_and(|max| engine.tick_count() >= max) {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    if let Err(e) = crate::player_data::close(&mut engine.world) {
        say!("données du joueur : {e}");
    }
    save_if_asked(&mut engine, options.save.as_deref())?;
    say!("headless MCP : {} ticks, arrêt propre", engine.tick_count());
    Ok(())
}

fn run_without_window(options: &mut Options) -> Result<()> {
    let Ok(platform) = start_platform(options) else {
        return Ok(());
    };
    let options = &*options;
    let mut engine = build_engine(options)?;
    engine.world.insert_resource(platform);
    let mut asset_server = start_asset_server(options)?;
    let streamer = start_streamer(options)?;
    if let Some(mut mcp) = start_mcp(options, true, &mut asset_server)? {
        if let (Some(capturer), Some((_, report))) = (&mut mcp.capturer, &streamer) {
            capturer.apply_sync(report).map_err(anyhow::Error::msg)?;
        }
        return run_headless_mcp(options, engine, mcp, streamer.as_ref().map(|(s, _)| s));
    }
    // Sans fenêtre, les scripts trouvent quand même les touches et les textes du jeu.
    for message in crate::game_io::GameIo::load(&mut engine.world, &asset_root(options)).messages {
        say!("{message}");
    }
    if let Some(console) = start_console(options) {
        return run_headless_console(options, engine, &console);
    }
    if options.ticks.is_none() {
        say!("headless sans limite de ticks : Ctrl+C pour arrêter");
    }
    let report = run_headless(
        &mut engine,
        HeadlessOptions {
            max_ticks: options.ticks,
            fast: options.fast,
        },
    );
    print_script_logs(&mut engine, &mut 0);
    save_if_asked(&mut engine, options.save.as_deref())?;
    let seconds = report.elapsed.as_secs_f64();
    say!(
        "headless : {} ticks en {seconds:.2} s ({:.1} ticks/s), arrêt propre",
        report.ticks,
        report.ticks as f64 / seconds.max(1e-9)
    );
    Ok(())
}

/// Dossier du joueur : parties enregistrées, réglages, durées de chargement.
fn player_dir(options: &Options) -> PathBuf {
    let name = options.game.as_ref().map_or_else(
        || "simpleengine-essai".to_owned(),
        |g| g.project.executable_name(),
    );
    se_platform::paths::user_data_dir(&name)
}

/// Phase 164 : parties enregistrées, et lien avec le créateur si le jeu en a un.
fn open_player_data(options: &Options, engine: &mut Engine) -> crate::player_data::PlayerScreens {
    let project = options.game.as_ref().map(|g| &g.project);
    let level = options
        .scene
        .file_stem()
        .map_or(String::new(), |s| s.to_string_lossy().into_owned());
    let dir = player_dir(options);
    let (screens, messages) = crate::player_data::open(&mut engine.world, project, &dir, &level);
    for message in messages {
        say!("données du joueur : {message}");
    }
    screens
}

struct App {
    options: Options,
    engine: Engine,
    textures: SceneTextures,
    models: SceneModels,
    /// Phase 25 : rendu 2D éclairé (lumières, tilemaps, parallax, météo, pixel art).
    lit2d: Option<(se_render2d::Renderer2d, crate::view2d::Scene2d)>,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    #[cfg(target_os = "wasi")]
    page: page::Page,
    /// Reprise après une perte du GPU (phase 120).
    gpu: GpuRecovery,
    /// Boîte noire du jeu lancé avec MCP (phase 228), et durée des images pas encore relevées.
    feed: crate::blackbox::Feed,
    shown_ms: Vec<f64>,
    /// Écran de chargement (phase 180) ; il prépare aussi le moteur 3D sur un autre fil.
    loading: crate::loading::LoadingScreen,
    /// Lancement du programme, pour dire en combien de temps vient la première image.
    launched: Instant,
    /// Partie en ligne à ouvrir dans cette fenêtre quand le jeu en solo s'arrête (téléphone).
    online: Option<Box<crate::net_game::NetSession>>,
    /// Recherche ou lancement du serveur, sur un autre fil : un téléphone sans réseau peut y
    /// passer longtemps, et Android ferme un jeu qui ne répond plus.
    online_menu: crate::online_menu::OnlineMenu,
    /// Phase 122 : dernière image montrée, redessinée pendant un tick long.
    shown: Option<Shown>,
    clock: DisplayClock,
    /// Durée des ticks de cette image.
    ticked: Option<Duration>,
    last_drawn: Instant,
    /// Fin de la dernière image montrée : `last_drawn` en est le début, et l'attente de l'écran
    /// entre les deux ne doit pas compter deux fois dans les durées d'images.
    last_shown: Instant,
    /// Temps entre deux rafraîchissements de l'écran.
    refresh: Duration,
    camera: Camera2d,
    camera_fitted: bool,
    /// Phase 43 : textes `UiLabel` par-dessus la scène.
    hud: crate::hud::Hud,
    /// Phase 147 : commandes tactiles par-dessus le jeu.
    touch_overlay: crate::touch_view::TouchOverlay,
    /// Phase 147 : compteur d'images par seconde (`show_fps` du projet).
    fps_overlay: crate::fps_view::FpsOverlay,
    /// Phase 147 : ce que le joueur tape, au-dessus du clavier d'un téléphone.
    typing_strip: crate::phone_keyboard::TypingStrip,
    last_frame: Instant,
    /// Rythme des images (phase 97) : présentation, limiteur, statistiques de cadence.
    pacing: crate::pacing::Pacing,
    started: Instant,
    fps_window: Instant,
    fps_frames: u32,
    fps: f64,
    total_frames: u64,
    sprite_count: usize,
    log_seq: u64,
    console: Option<Console>,
    mcp: Option<McpRuntime>,
    /// Luxmètre des scripts (phase 186), ouvert à la première demande.
    meter: Option<Capturer>,
    /// Phase 175 : réglage automatique par la mesure.
    tuner: AutoTuner,
    /// Streaming d'assets depuis un serveur (`--asset-server`).
    streamer: Option<AssetStreamer>,
    /// Serveur d'assets quand le MCP est éteint (sinon il est dans `mcp`).
    _asset_server: Option<AssetServer>,
    /// Historique des raccourcis clavier quand le MCP est éteint.
    local_history: CommandHistory,
    paused: bool,
    last_reload_check: Instant,
    modifiers: ModifiersState,
    /// Phase 164 : accord du joueur et parties enregistrées.
    player: crate::player_data::PlayerScreens,
    /// Actions, audio et traductions des scripts (phase 7).
    game_io: crate::game_io::GameIo,
    window_choice: crate::player_options::WindowChoice,
    /// UI en jeu (écrans `.seui`, phase 56).
    game_ui: Option<crate::game_ui::GameUi>,
    /// Aide des touches à la première partie.
    screens: crate::play_screens::PlayScreens,
    /// Lecteur d'écran du système (phase 165).
    reader: Option<crate::reader::ScreenReader>,
    ime: crate::text_entry::ImeWindow,
    /// Greffe : navigateur de mods en jeu (ouvert par l'action « mods »).
    mod_browser: Option<crate::mod_browser::ModBrowser>,
    /// Phase 131 : souris cachée et gardée dans la fenêtre.
    mouse_captured: bool,
    /// Phase 147 : le téléphone affiche une autre application.
    background: bool,
    frame_gap: FrameGap,
    /// Fenêtre réduite ou cachée : la partie continue, sans dessin.
    rest: WindowRest,
    /// Le joueur a repris sa souris avec Échap (un clic la rend au jeu).
    mouse_freed: bool,
    cursor: Option<Vec2>,
    cursor_moved: bool,
    click: bool,
    /// Phase 135 : boutons cliqués depuis la dernière image, pour `on_click`.
    script_clicks: Vec<&'static str>,
    error: Option<anyhow::Error>,
}

/// Affiche les nouveaux messages des scripts (erreurs avec fichier et ligne).
fn print_script_logs(engine: &mut Engine, seq: &mut u64) {
    if let Some(mut library) = engine.world.get_resource_mut::<AnimLibrary>() {
        for message in library.take_messages() {
            say!("{message}");
        }
    }
    for fault in engine.take_new_faults() {
        say!("{fault}");
    }
    let mut errors = Vec::new();
    if let Some(host) = engine.world.get_non_send::<ScriptHost>() {
        for log in host.logs.since(*seq) {
            say!("{log}");
            *seq = log.seq;
            if log.level == se_script::LogLevel::Error {
                let line = log.line.map_or(String::new(), |l| format!(":{l}"));
                errors.push(format!("{}{line} : {}", log.file, log.message));
            }
        }
    }
    // Phase 164 : elles partent avec les plantages, si le joueur est d'accord.
    for error in errors {
        crate::player_data::script_error(&mut engine.world, &error);
    }
}

/// Attente entre deux réveils d'un jeu en arrière-plan.
pub(crate) const BACKGROUND_NAP: Duration = Duration::from_millis(250);
/// Écran sans fréquence connue : 60 Hz.
const DEFAULT_REFRESH: Duration = Duration::from_micros(16_667);
const NO_WINDOW: &str = "fenêtre pas encore ouverte";

/// Vue 2D d'un joueur et sa caméra.
type View2d = (crate::split_view::ActiveView, Camera2d);

/// Cache la souris et la garde dans `window` (`true`), ou la rend.
///
/// # Errors
/// Le système refuse de garder la souris ; elle est quand même cachée.
pub fn grab_mouse(window: &Window, wanted: bool) -> Result<(), winit::error::ExternalError> {
    window.set_cursor_visible(!wanted);
    if !wanted {
        return window.set_cursor_grab(CursorGrabMode::None);
    }
    // Selon le système, un seul des deux modes existe ; sans aucun, la visée marche encore,
    // mais la souris peut sortir de la fenêtre.
    window
        .set_cursor_grab(CursorGrabMode::Locked)
        .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
}

impl App {
    /// Sur le tas, et jamais recopiée dans la fonction qui lance le jeu : elle prendrait la moitié
    /// de la pile du fil principal, qui ne fait que 1 Mo sous Windows.
    #[inline(never)]
    fn new(
        mut options: Options,
        mut engine: Engine,
        mcp: Option<McpRuntime>,
        (streamer, synced): (Option<AssetStreamer>, Option<SyncReport>),
        asset_server: Option<AssetServer>,
    ) -> Result<Box<Self>> {
        let paused = options.paused;
        let asset_root = options
            .assets
            .clone()
            .unwrap_or_else(|| find_asset_root(&options.scene));
        let now = Instant::now();
        let tuner = AutoTuner::new(&mut engine.world, &asset_root);
        let mut game_io = crate::game_io::GameIo::load(&mut engine.world, &asset_root);
        game_io.motion = options.motion.take();
        game_io.touch.phone =
            (engine.world.get_resource::<Platform>()).is_some_and(|p| p.device().mobile);
        let mut user_dir = None;
        if let Some(game) = &options.game {
            let dir = se_platform::paths::user_data_dir(&game.project.executable_name());
            game_io.messages.clear();
            game_io.set_user_dir(&mut engine.world, dir.clone());
            user_dir = Some(dir);
        }
        let screens = crate::play_screens::PlayScreens::new(user_dir.as_deref(), true);
        for message in game_io.messages.drain(..) {
            say!("{message}");
        }
        let (mut game_ui, mut ui_messages) =
            crate::game_ui::GameUi::load(&mut engine.world, &asset_root, options.ui.as_deref());
        if let Some(game) = &options.game {
            let dir = se_platform::paths::user_data_dir(&game.project.executable_name());
            // Phase 215 : un jeu en ligne a l'écran « Jouer entre amis » ; il s'y ouvre s'il n'a
            // pas de menu à lui.
            if let Some(online) = &game.project.multiplayer {
                if game_ui.is_none() {
                    let (ui, more) = crate::game_ui::GameUi::attach(&mut engine.world, &asset_root);
                    game_ui = ui;
                    ui_messages.extend(more);
                }
                let first = online.friends && options.ui.is_none();
                let exe = std::env::current_exe().ok();
                let beside = exe.as_deref().and_then(Path::parent);
                let server = crate::net_game::server_address(beside, &online.address)
                    .map(|address| crate::online_menu::has_server(&address))
                    .unwrap_or_else(|e| {
                        ui_messages.push(format!("{e:#}"));
                        false
                    });
                let added = crate::friends::add_home(&mut engine.world, first, server);
                ui_messages.extend(added);
            }
            ui_messages.extend(crate::menu_memory::open(&mut engine.world, &dir));
            crate::online_menu::OnlineMenu::show_address(&mut engine.world, Some(game));
        }
        let player = open_player_data(&options, &mut engine);
        if player.must_ask(&engine.world) {
            if game_ui.is_none() {
                let (ui, messages) = crate::game_ui::GameUi::attach(&mut engine.world, &asset_root);
                game_ui = ui;
                ui_messages.extend(messages);
            }
            if let Err(e) = player.ask(&mut engine.world) {
                ui_messages.push(format!("données du joueur : {e:#}"));
            }
        }
        for message in ui_messages {
            say!("{message}");
        }
        let mut textures = SceneTextures::new(asset_root.clone());
        let mut mcp = mcp;
        if let Some(report) = synced {
            // Aucune texture chargée : seule la résolution vers le cache change.
            let mut none = |_, _: &Path| Ok::<(), std::io::Error>(());
            let _ = textures.apply_sync(&report, &mut none);
            if let Some(capturer) = mcp.as_mut().and_then(|m| m.capturer.as_mut()) {
                let _ = capturer.apply_sync(&report);
            }
        }
        let name = options
            .game
            .as_ref()
            .map_or_else(|| ENGINE_NAME.to_owned(), |g| g.project.name.clone());
        let limited = options.seconds.is_some() || options.ticks.is_some();
        let loading = crate::loading::LoadingScreen::new(
            &engine.world,
            &asset_root,
            &name,
            Some(&player_dir(&options)),
        )?
        .automatic(limited);
        let show_fps = options
            .game
            .as_ref()
            .is_some_and(|g| g.project.mobile.show_fps)
            && engine
                .world
                .get_resource::<Platform>()
                .is_some_and(|p| p.device().mobile);
        let console = start_console(&options);
        let pacing = options.pacing;
        if mcp.is_some() {
            let recorder = se_debug::BlackBox::default();
            recorder.start(Some(se_debug::blackbox::folder_of(&asset_root)));
            engine.world.insert_resource(recorder);
        }
        Ok(Box::new(Self {
            game_io,
            window_choice: crate::player_options::WindowChoice::default(),
            game_ui,
            screens,
            player,
            ime: crate::text_entry::ImeWindow::default(),
            mouse_captured: false,
            background: false,
            frame_gap: FrameGap::new(),
            rest: WindowRest::default(),
            mouse_freed: false,
            cursor: None,
            cursor_moved: false,
            click: false,
            script_clicks: Vec::new(),
            options,
            meter: None,
            tuner,
            engine,
            textures,
            models: SceneModels::beside_game(asset_root.clone()),
            lit2d: None,
            hud: crate::hud::Hud::new(asset_root.clone()),
            touch_overlay: crate::touch_view::TouchOverlay::new(asset_root.clone()),
            typing_strip: crate::phone_keyboard::TypingStrip::new(asset_root.clone()),
            fps_overlay: crate::fps_view::FpsOverlay::new(asset_root.clone(), show_fps),
            window: None,
            renderer: None,
            #[cfg(target_os = "wasi")]
            page: page::Page::default(),
            gpu: GpuRecovery::default(),
            feed: crate::blackbox::Feed::default(),
            shown_ms: Vec::new(),
            loading,
            launched: now,
            online: None,
            online_menu: crate::online_menu::OnlineMenu::default(),
            shown: None,
            clock: DisplayClock::default(),
            ticked: None,
            last_drawn: now,
            last_shown: now,
            refresh: DEFAULT_REFRESH,
            camera: Camera2d::default(),
            camera_fitted: false,
            last_frame: now,
            pacing: crate::pacing::Pacing::new(pacing),
            started: now,
            fps_window: now,
            fps_frames: 0,
            fps: 0.0,
            total_frames: 0,
            sprite_count: 0,
            last_reload_check: now,
            log_seq: 0,
            console,
            paused,
            mcp,
            streamer,
            _asset_server: asset_server,
            local_history: CommandHistory::default(),
            modifiers: ModifiersState::default(),
            error: None,
            mod_browser: None,
            reader: None,
        }))
    }

    /// Ouvre l'écran de chargement du lancement. `download` : attend les fichiers du serveur
    /// d'assets.
    fn start_loading(&mut self, download: bool) {
        let scene = self.options.scene.file_name().map(|n| n.to_string_lossy());
        let server = self.options.asset_server.clone().filter(|_| download);
        self.loading
            .launch(&mut self.engine, &scene.unwrap_or_default(), server);
    }

    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        // Le premier son ne doit pas figer le jeu le temps que le système ouvre la carte.
        se_audio::AudioEngine::prepare();
        let title = self.options.game.as_ref().map_or_else(
            || format!("{ENGINE_NAME} — client"),
            |g| g.project.name.clone(),
        );
        // Phase 61 : taille du profil de l'appareil (1280×800 sur Steam Deck, plein écran sur
        // un vrai Deck ; `--deck` simule le profil dans une fenêtre).
        let (profile, real_deck) = self
            .engine
            .world
            .get_resource::<Platform>()
            .map_or((DeviceProfile::desktop(), false), |p| {
                (p.profile(), p.device().steam_deck && !self.options.deck)
            });
        // Dans une page, la feuille de style donne sa taille au jeu.
        #[cfg(target_os = "wasi")]
        let mut attributes = page::window(title);
        #[cfg(not(target_os = "wasi"))]
        let mut attributes = se_render::with_app_icon(Window::default_attributes())
            .with_title(title)
            .with_inner_size(self.options.window_size.map_or_else(
                || PhysicalSize::new(profile.width, profile.height),
                |(width, height)| PhysicalSize::new(width, height),
            ))
            .with_visible(false);
        if let Some((x, y)) = self.options.position {
            attributes = attributes.with_position(winit::dpi::PhysicalPosition::new(x, y));
        }
        if (real_deck && profile.fullscreen) || self.options.fullscreen {
            attributes = attributes.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .context("création de la fenêtre impossible")?,
        );
        self.reader = Some(crate::reader::ScreenReader::attach(event_loop, &window));
        #[cfg(target_os = "wasi")]
        self.page.open(window);
        #[cfg(not(target_os = "wasi"))]
        {
            let renderer = WindowRenderer::new(window.clone())?;
            self.show_window(window, renderer);
        }
        Ok(())
    }

    fn show_window(&mut self, window: Arc<Window>, mut renderer: WindowRenderer) {
        // Montrée une fois la carte graphique ouverte (plus d'une seconde parfois) : jusque-là,
        // elle resterait blanche et ne répondrait pas.
        window.set_visible(true);
        renderer.set_vsync(self.options.vsync);
        renderer
            .sprites_mut()
            .set_default_filter(self.options.filter);
        say!("GPU : {}", renderer.gpu().adapter_summary());
        if let Some(link) = self
            .engine
            .world
            .get_resource_mut::<PlayerData>()
            .as_mut()
            .and_then(|p| p.link.as_mut())
        {
            let (w, h) = renderer.size();
            link.set_machine(&renderer.gpu().adapter_summary(), [w, h]);
        }
        self.window = Some(window);
        self.renderer = Some(renderer);
        self.blackbox_gpu(false);
        self.update_refresh();
        let now = Instant::now();
        self.started = now;
        self.last_frame = now;
        self.fps_window = now;
    }

    /// Phase 147 : une autre application passe devant. Le système reprend la fenêtre et peut
    /// arrêter le jeu sans prévenir : il se fige, et les réglages sont gardés tout de suite.
    fn go_to_background(&mut self) {
        self.background = true;
        self.shown = None;
        if let Some(renderer) = &mut self.renderer {
            renderer.suspend();
        }
        self.game_io.release_all(&mut self.engine.world);
        crate::keys::release_all(&mut self.engine.world);
        self.game_io.set_suspended(true);
        self.save_settings();
        say!("jeu en arrière-plan");
    }

    fn come_back(&mut self) -> Result<()> {
        self.background = false;
        if let Some(renderer) = &mut self.renderer {
            renderer.resume()?;
        }
        self.game_io.set_suspended(false);
        // Le temps passé ailleurs ne compte pas.
        self.last_frame = Instant::now();
        self.last_drawn = self.last_frame;
        self.last_shown = self.last_frame;
        self.loading.come_back();
        self.clock = DisplayClock::default();
        self.fps_window = self.last_frame;
        self.fps_frames = 0;
        say!("jeu de retour à l'écran");
        Ok(())
    }

    fn save_settings(&self) {
        let filter = self
            .renderer
            .as_ref()
            .map_or(self.options.filter, |r| r.sprites().default_filter());
        save_player_settings(
            self.engine.world.get_resource::<Platform>(),
            self.options.game.is_some(),
            filter,
            self.options.vsync,
        );
    }

    /// Rafraîchissement de l'écran où se trouve la fenêtre.
    fn update_refresh(&mut self) {
        self.refresh = self
            .window
            .as_ref()
            .and_then(|w| w.current_monitor())
            .and_then(|m| m.refresh_rate_millihertz())
            .filter(|hz| *hz >= 20_000)
            .map_or(DEFAULT_REFRESH, |hz| {
                Duration::from_secs_f64(1000.0 / f64::from(hz))
            });
        crate::detail_budget::set_screen(&mut self.engine.world, self.refresh);
    }

    fn update_title(&self) {
        if self.options.game.is_some() {
            return; // jeu distribué : titre fixe (nom du jeu)
        }
        if let (Some(window), Some(renderer)) = (&self.window, &self.renderer) {
            window.set_title(&format!(
                "{ENGINE_NAME} — {} | {} sprites | {:.0} FPS | tick {} | filtrage : {}",
                self.options
                    .scene
                    .file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default(),
                self.sprite_count,
                self.fps,
                self.engine.tick_count(),
                renderer.sprites().default_filter(),
            ));
        }
    }

    fn undo_redo(&mut self, redo: bool) {
        let history = match &mut self.mcp {
            Some(mcp) => &mut mcp.history,
            None => &mut self.local_history,
        };
        let engine = &mut self.engine;
        let result = if redo {
            history.redo(&mut engine.world, &engine.registry, CommandSource::Editor)
        } else {
            history.undo(&mut engine.world, &engine.registry, CommandSource::Editor)
        };
        match result {
            Ok(out) => say!(
                "{} : {}",
                if redo { "rétabli" } else { "annulé" },
                out.summary
            ),
            Err(e) => say!("{e}"),
        }
    }

    fn on_key(&mut self, event_loop: &ActiveEventLoop, key: &Key) {
        // Un jeu garde toutes ses touches : les raccourcis de développement (pause, caméra
        // libre, zoom, annuler…) ne servent qu'à une scène ouverte sans projet.
        if self.options.game.is_some() {
            if matches!(key, Key::Named(NamedKey::Escape)) {
                event_loop.exit();
            }
            return;
        }
        let step = self.camera.view_height * 0.05;
        if self.modifiers.control_key()
            && let Key::Character(c) = key
        {
            match c.to_lowercase().as_str() {
                "z" if self.modifiers.shift_key() => self.undo_redo(true),
                "z" => self.undo_redo(false),
                "y" => self.undo_redo(true),
                _ => {}
            }
            return;
        }
        match key {
            Key::Named(NamedKey::Space) => {
                self.paused = !self.paused;
                if let Some(mcp) = &mut self.mcp {
                    mcp.run.paused = self.paused;
                }
                say!("{}", if self.paused { "pause" } else { "lecture" });
            }
            Key::Named(NamedKey::Escape) => event_loop.exit(),
            Key::Named(NamedKey::ArrowLeft) => self.camera.position.x -= step,
            Key::Named(NamedKey::ArrowRight) => self.camera.position.x += step,
            Key::Named(NamedKey::ArrowUp) => self.camera.position.y += step,
            Key::Named(NamedKey::ArrowDown) => self.camera.position.y -= step,
            Key::Character(c) => match c.to_lowercase().as_str() {
                "f" => {
                    if let Some(renderer) = &mut self.renderer {
                        let next = renderer.sprites().default_filter().toggled();
                        renderer.sprites_mut().set_default_filter(next);
                        say!("filtrage : {next}");
                    }
                    self.update_title();
                }
                "v" => {
                    self.options.vsync = !self.options.vsync;
                    if let Some(renderer) = &mut self.renderer {
                        renderer.set_vsync(self.options.vsync);
                    }
                }
                "a" | "q" => self.camera.position.x -= step,
                "d" => self.camera.position.x += step,
                "w" | "z" => self.camera.position.y += step,
                "s" => self.camera.position.y -= step,
                "+" | "=" => self.zoom(0.9),
                "-" => self.zoom(1.0 / 0.9),
                _ => {}
            },
            _ => {}
        }
    }

    fn move_cursor(&mut self, at: Vec2) {
        self.cursor = Some(at);
        self.cursor_moved = true;
    }

    fn mouse_button(&mut self, button: MouseButton, state: ElementState) {
        if state == ElementState::Pressed {
            if self.mouse_freed {
                // Ce clic rend la souris au jeu, il ne tire pas.
                self.mouse_freed = false;
                return;
            }
            match button {
                MouseButton::Left => {
                    self.click = true;
                    self.script_clicks.push("left");
                }
                MouseButton::Right => self.script_clicks.push("right"),
                MouseButton::Middle => self.script_clicks.push("middle"),
                _ => {}
            }
            // Un clic dans un menu ouvert n'est pas un tir.
            let size = self.renderer.as_ref().map(WindowRenderer::size);
            if crate::game_ui::GameUi::takes_click(&self.engine.world, self.cursor, size) {
                return;
            }
        }
        self.game_io.handle_mouse_button(button, state);
    }

    /// Phase 147 : un doigt tient une commande tactile, sinon il sert de souris.
    fn on_touch(&mut self, touch: &Touch) {
        if touch.phase == winit::event::TouchPhase::Ended {
            self.ime.touched();
        }
        let Some(size) = self.renderer.as_ref().map(WindowRenderer::size) else {
            return;
        };
        let at = Vec2::new(touch.location.x as f32, touch.location.y as f32);
        let menu_open = crate::game_ui::GameUi::takes_input(&self.engine.world);
        let pointer = self
            .game_io
            .touch
            .handle(touch.id, touch.phase, at, size, menu_open);
        match pointer {
            Some(Pointer::Down(at)) => {
                self.move_cursor(at);
                self.mouse_button(MouseButton::Left, ElementState::Pressed);
            }
            Some(Pointer::Move(at)) => self.move_cursor(at),
            Some(Pointer::Up(at)) => {
                self.move_cursor(at);
                self.mouse_button(MouseButton::Left, ElementState::Released);
            }
            None => {}
        }
    }

    /// Phase 131 : cache la souris et la garde dans la fenêtre quand le jeu vise avec elle.
    fn update_mouse_capture(&mut self) {
        let wanted = !self.mouse_freed
            && !self.paused
            && !crate::game_ui::GameUi::takes_input(&self.engine.world)
            && self.game_io.wants_mouse_capture(&self.engine.world);
        let Some(window) = self
            .window
            .as_ref()
            .filter(|w| wanted != self.mouse_captured && (!wanted || w.has_focus()))
        else {
            return;
        };
        if let Err(e) = grab_mouse(window, wanted) {
            say!("souris : {e}");
        }
        self.mouse_captured = wanted;
    }

    /// Interface par-dessus la scène (textes `UiLabel`, écrans `.seui`), à l'échelle de l'écran.
    fn interface_sprites(&mut self, camera: &Camera2d) -> Result<Vec<se_render::Sprite>> {
        let Some(renderer) = &mut self.renderer else {
            return Ok(Vec::new());
        };
        let size = renderer.size();
        let labels = crate::hud::visible_labels(&mut self.engine);
        if let (Some(reader), Some(window)) = (&mut self.reader, &self.window) {
            reader.frame(&mut self.engine.world, &labels, None, window);
        }
        self.hud.sync(&self.engine.world);
        let mut sprites = self.hud.sprites(&labels, renderer, camera, size)?;
        if let Some(ui) = &mut self.game_ui {
            sprites.extend(ui.sprites(&self.engine.world, renderer, camera, size)?);
        }
        if !crate::game_ui::GameUi::takes_input(&self.engine.world)
            || self.game_io.touch.is_editing()
        {
            let touch = &mut self.game_io.touch;
            touch.avoid(&sprites, camera, size);
            let shapes = (touch.shapes(size), touch.opacity());
            sprites.extend(self.touch_overlay.sprites(shapes, renderer, camera, size)?);
        }
        let covered = self.ime.covered();
        if covered > 0.0 {
            let line = crate::game_ui::GameUi::typed_line(&self.engine.world);
            let line = line.as_ref();
            sprites.extend((self.typing_strip).sprites(line, covered, renderer, camera, size)?);
        }
        let gpu = renderer.gpu().adapter_name();
        let quality = self
            .engine
            .world
            .get_resource::<se_ecs::RenderInfo>()
            .and_then(|info| info.effective.get("quality"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        sprites.extend(
            self.fps_overlay
                .sprites((&gpu, quality), renderer, camera, size)?,
        );
        sprites.extend(
            self.loading
                .sprites(&self.engine.world, renderer, camera, size)?,
        );
        Ok(sprites)
    }

    fn zoom(&mut self, factor: f32) {
        self.camera.view_height = (self.camera.view_height * factor).clamp(0.5, 1000.0);
    }

    /// Image d'une scène 2D avancée (phase 25) avec `se_render2d`.
    fn render_lit_2d(&mut self, alpha: f32, views: &[View2d]) -> Result<(FrameStatus, Picture)> {
        let renderer = self.renderer.as_mut().context(NO_WINDOW)?;
        let filter = self.options.filter;
        let root = self.textures.asset_root().to_path_buf();
        let (r2d, scene) = self.lit2d.get_or_insert_with(|| {
            let mut r2d = se_render2d::Renderer2d::new(renderer.gpu(), renderer.format());
            r2d.set_default_filter(filter);
            (r2d, crate::view2d::Scene2d::new(root))
        });
        let now = Instant::now();
        if now.duration_since(self.last_reload_check) >= TEXTURE_RELOAD_INTERVAL {
            self.last_reload_check = now;
            scene.reload_changed(r2d, renderer.gpu());
        }
        r2d.color_matrix = crate::accessibility::color_matrix(&self.engine.world);
        renderer.sprites_mut().color_matrix = r2d.color_matrix;
        let time = crate::view2d::scene_time(&self.engine);
        let script_view = se_script_api::camera::view_2d(&mut self.engine.world, alpha);
        let content = scene.collect(
            &mut self.engine.world,
            &self.engine.registry,
            alpha,
            time,
            r2d,
            renderer.gpu(),
        )?;
        if !views.is_empty() {
            // Phase 131 : une vue par joueur.
            self.sprite_count = 0;
            let rects: Vec<_> = views.iter().map(|(v, _)| v.rect).collect();
            let status = renderer.render_split(&rects, &mut |target| {
                content.draw_view(r2d, &views[target.index].1, target)
            })?;
            let now = View2dState {
                content,
                camera: self.camera,
                views: views.to_vec(),
            };
            return Ok((status, Picture::Lit { now, next: None }));
        }
        let (w, h) = renderer.size();
        let aspect = w.max(1) as f32 / h.max(1) as f32;
        if !self.camera_fitted {
            self.camera = crate::view2d::default_view(content.bounds(), aspect);
            self.camera_fitted = true;
        }
        if let Some((center, height)) = script_view {
            self.camera = Camera2d::new(center, height);
        }
        let sprites = content.sprites(&self.camera, aspect);
        self.sprite_count = sprites.len();
        let frame = content.frame(&self.camera, &sprites, [0.05, 0.05, 0.08, 1.0]);
        let status = renderer.render_custom(&mut |gpu, encoder, view, size| {
            r2d.draw(gpu, encoder, view, size, &frame)
        })?;
        let now = View2dState {
            content,
            camera: self.camera,
            views: Vec::new(),
        };
        Ok((status, Picture::Lit { now, next: None }))
    }

    fn render_sprites(&mut self, alpha: f32, views: &[View2d]) -> Result<(FrameStatus, Picture)> {
        let renderer = self.renderer.as_mut().context(NO_WINDOW)?;
        while let Some(event) = self.streamer.as_ref().and_then(AssetStreamer::try_next) {
            match event {
                AssetEvent::Synced(report) => {
                    let mut reload = |id, path: &Path| renderer.replace_png_file(id, path);
                    match self.textures.apply_sync(&report, &mut reload) {
                        Ok(n) => say!("{} ; {n} texture(s) rechargée(s)", describe_sync(&report)),
                        Err(e) => say!("{} ; {e:#}", describe_sync(&report)),
                    }
                    if let Some(capturer) = self.mcp.as_mut().and_then(|m| m.capturer.as_mut())
                        && let Err(e) = capturer.apply_sync(&report)
                    {
                        say!("assets : {e}");
                    }
                }
                AssetEvent::Error(e) => say!("assets : {e}"),
                AssetEvent::Progress(_) => {}
            }
        }
        // Rechargement à chaud des images (spritesheets exportées par l'éditeur pixel art ou
        // le MCP, PNG remplacés à la main) : vérifié deux fois par seconde.
        let now = Instant::now();
        if now.duration_since(self.last_reload_check) >= TEXTURE_RELOAD_INTERVAL {
            self.last_reload_check = now;
            let reloaded = self.textures.reload_changed(&mut |id, path: &Path| {
                let img = load_image(path)?;
                renderer.replace_texture(id, &img)?;
                Ok::<_, se_render::RenderError>((img.width(), img.height()))
            });
            for (image, result) in reloaded {
                match result {
                    Ok(()) => say!("image « {image} » rechargée à chaud"),
                    Err(e) => say!("{e}"),
                }
            }
        }
        let mut load = |path: &Path| {
            let img = load_image(path)?;
            let size = (img.width(), img.height());
            renderer.load_texture(&img).map(|id| (id, size))
        };
        let mut sprites =
            collect_sprites(&mut self.engine.world, alpha, &mut self.textures, &mut load)?;
        self.sprite_count = sprites.len();
        // Phase 64 : filtre daltonisme du joueur ou du projet.
        renderer.sprites_mut().color_matrix =
            crate::accessibility::color_matrix(&self.engine.world);
        if !views.is_empty() {
            // Phase 131 : une vue par joueur.
            let rects: Vec<_> = views.iter().map(|(v, _)| v.rect).collect();
            let status = renderer.render_split(&rects, &mut |target| {
                crate::split_view::draw_sprites(&views[target.index].1, &sprites, target)
            })?;
            let now = View2dState {
                content: sprites,
                camera: self.camera,
                views: views.to_vec(),
            };
            let picture = Picture::Sprites {
                now,
                ui: Vec::new(),
                next: None,
            };
            return Ok((status, picture));
        }
        if !self.camera_fitted {
            let (w, h) = renderer.size();
            let aspect = w.max(1) as f32 / h.max(1) as f32;
            self.camera = crate::view2d::default_view(sprite_bounds(&sprites), aspect);
            self.camera_fitted = true;
        }
        if let Some((center, height)) =
            se_script_api::camera::view_2d(&mut self.engine.world, alpha)
        {
            self.camera = Camera2d::new(center, height);
        }
        let camera = self.camera;
        let ui = self.interface_sprites(&camera)?;
        let scene_sprites = sprites.len();
        sprites.extend_from_slice(&ui);
        let renderer = self.renderer.as_mut().context(NO_WINDOW)?;
        let status = renderer.render(&camera, &sprites)?;
        sprites.truncate(scene_sprites);
        let now = View2dState {
            content: sprites,
            camera,
            views: Vec::new(),
        };
        let next = None;
        Ok((status, Picture::Sprites { now, ui, next }))
    }

    /// Phase 122 : avance la logique ; si un tick est prévu et que la fenêtre a déjà une
    /// image, le rendu continue sur son propre fil jusqu'à la fin du tick.
    fn advance_game(
        &mut self,
        now: Instant,
        elapsed: Duration,
        profiler: &se_debug::ProfilerHandle,
    ) {
        let step = self.engine.step();
        let position = self.engine.tick_count() as f64 - 1.0 + f64::from(self.engine.alpha());
        let speed = f64::from(se_core::GameSpeed::of(&self.engine.world));
        let after = position + speed * elapsed.as_secs_f64() / step.as_secs_f64();
        let goal = self.engine.tick_count() as f64;
        let ready =
            self.shown.is_some() && !self.paused && after >= goal && self.pacing.render_thread();
        // La mesure veut la carte graphique pour elle seule.
        let ready = ready && !self.tuner.called(&self.engine.world);
        self.ticked = None;
        if !ready {
            self.game_logic(elapsed, profiler);
            if self.pacing.render_thread() {
                self.note_ticks(Duration::ZERO, step);
            } else {
                self.clock = DisplayClock::default();
            }
            return;
        }
        let started = Instant::now();
        // Ticks longs : lire maintenant l'état du tick déjà calculé, vers lequel avancer
        // pendant le suivant. Ticks courts : aucune image intermédiaire n'est attendue.
        if !self.clock.lag().is_zero() {
            // Elles tournent vers ce que la souris a déjà fait, même pas encore lu par la logique.
            self.game_io.sample_look(&mut self.engine.world);
            (self.game_io).show_look(&mut self.engine.world, Duration::ZERO, 1.0);
            if let Err(e) = self.aim_at_tick(goal) {
                say!("[rendu] images intermédiaires : {e:#}");
            }
        }
        let extraction = started.elapsed();
        let (Some(renderer), Some(shown)) = (self.renderer.take(), self.shown.take()) else {
            self.game_logic(elapsed, profiler);
            return;
        };
        let lit = self.lit2d.take();
        let clock = self.clock;
        let gap = self.pacing.interval(self.refresh);
        let last = self.last_drawn;
        let beside = crate::render_thread::run_beside(
            last + gap,
            gap,
            (renderer, shown, lit, last),
            || self.game_logic(elapsed, profiler),
            move |(renderer, shown, lit, last), at| {
                let position = clock.shown(after, at.duration_since(now), step, speed);
                let dt = at.duration_since(*last).as_secs_f32();
                let lit = lit.as_mut().map(|(r2d, _)| r2d);
                let status = shown.draw(renderer, lit, position, dt);
                let drawn = matches!(status, Ok(FrameStatus::Presented));
                if drawn {
                    *last = at;
                }
                drawn
            },
        );
        let images = beside.shown;
        let Some((renderer, shown, lit, last)) = beside.state else {
            return;
        };
        self.renderer = Some(renderer);
        self.shown = Some(shown);
        self.lit2d = lit;
        self.last_drawn = last;
        self.note_ticks(extraction, step);
        for at in &images {
            self.count_image(*at);
        }
        if let Some(at) = images.last() {
            self.models.image_shown(*at);
        }
        self.total_frames += images.len() as u64;
        self.fps_frames += images.len() as u32;
        self.pacing
            .shown_during_tick(&images, last, self.clock.lag());
    }

    /// Une image a fini d'être montrée à `at` : sa durée va aux statistiques et au compteur.
    fn count_image(&mut self, at: Instant) {
        let seconds = at.saturating_duration_since(self.last_shown).as_secs_f32();
        self.last_shown = at;
        if self.mcp.is_some() {
            self.shown_ms.push(f64::from(seconds) * 1000.0);
        }
        crate::player_data::image_shown(&mut self.engine.world, seconds);
        self.fps_overlay.image_shown(seconds);
    }

    /// Règle le retard d'affichage sur la durée des ticks ; l'image qui suit demande encore
    /// une extraction.
    fn note_ticks(&mut self, extraction: Duration, step: Duration) {
        if let Some(ticked) = self.ticked {
            self.clock.ticked(ticked + extraction * 2, step);
        }
    }

    /// Lit l'état du tick déjà calculé (alpha = 1) pour les images intermédiaires.
    fn aim_at_tick(&mut self, goal: f64) -> Result<()> {
        let (Some(shown), Some(renderer)) = (&mut self.shown, &mut self.renderer) else {
            return Ok(());
        };
        if shown.at >= goal {
            return Ok(());
        }
        let world = &mut self.engine.world;
        let registry = &self.engine.registry;
        let (camera, views) = match &shown.picture {
            Picture::Scene3d(_) => (Camera2d::default(), Vec::new()),
            Picture::Sprites { now, .. } => (now.camera, crate::split_view::views_2d(world, 1.0)),
            Picture::Lit { now, .. } => (now.camera, crate::split_view::views_2d(world, 1.0)),
        };
        let camera = se_script_api::camera::view_2d(world, 1.0)
            .map_or(camera, |(center, height)| Camera2d::new(center, height));
        match &mut shown.picture {
            Picture::Scene3d(frame) => {
                frame.aim_at_tick(renderer, world, registry, &mut self.models)?;
            }
            Picture::Sprites { next, .. } => {
                let mut load = |path: &Path| {
                    let img = load_image(path)?;
                    let size = (img.width(), img.height());
                    renderer.load_texture(&img).map(|id| (id, size))
                };
                let content = collect_sprites(world, 1.0, &mut self.textures, &mut load)?;
                *next = Some(View2dState {
                    content,
                    camera,
                    views,
                });
            }
            Picture::Lit { now, next } => {
                let Some((r2d, scene)) = &mut self.lit2d else {
                    return Ok(());
                };
                let time = now.content.time;
                let content = scene.collect(world, registry, 1.0, time, r2d, renderer.gpu())?;
                *next = Some(View2dState {
                    content,
                    camera,
                    views,
                });
            }
        }
        shown.goal = Some(goal);
        Ok(())
    }

    /// UI en jeu : entrées, liaisons ECS, actions (« quit » ferme le client).
    /// Renvoie `true` si elle a réagi (le clic est pour elle, pas pour le monde).
    fn frame_ui(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let assets = self.game_io.assets().to_path_buf();
        let world = &mut self.engine.world;
        for message in crate::race_view::ensure_ui(&mut self.game_ui, world, &assets) {
            say!("{message}");
        }
        let (Some(ui), Some(renderer)) = (&mut self.game_ui, &self.renderer) else {
            return false;
        };
        let pointer = self.cursor.filter(|_| self.cursor_moved || self.click);
        ui.use_touch(&self.game_io.take_touched());
        let events = ui.frame(
            &mut self.engine.world,
            &self.engine.registry,
            renderer.size(),
            pointer,
            self.click,
        );
        self.cursor_moved = false;
        self.click = false;
        for message in ui.messages.drain(..) {
            say!("{message}");
        }
        for error in crate::race_view::after_ui(&mut self.engine.world, &events) {
            say!("jeu de voiture : {error}");
        }
        self.screens.follow(&mut self.engine.world, &events);
        // Le menu du jeu a eu le temps de s'ouvrir : l'aide attend que la partie commence.
        if self.engine.tick_count() > 20 {
            self.screens.first_help(&mut self.engine.world);
        }
        for message in self.screens.messages.drain(..) {
            say!("{message}");
        }
        for line in self
            .player
            .frame(&mut self.engine.world, &self.engine.registry, &events)
        {
            say!("{line}");
        }
        if events
            .iter()
            .any(|e| matches!(e, se_ui::FlowEvent::Action { action, .. } if action == "quit"))
        {
            event_loop.exit();
        }
        // Phase 171 : le menu héberge ou rejoint une partie en ligne, dans une nouvelle fenêtre ;
        // un téléphone n'en a qu'une, la partie en ligne la reprend.
        if let Some(ready) = self.online_menu.frame(
            &mut self.engine.world,
            &events,
            self.options.game.as_ref(),
            self.options.project.as_deref(),
        ) {
            let opened = if crate::warmup::like_a_phone() {
                self.options
                    .game
                    .as_ref()
                    .context("jeu introuvable")
                    .and_then(|game| crate::net_game::phone_options(game, ready.args))
                    .and_then(crate::net_game::NetSession::behind_screen)
                    .map(|session| {
                        self.online = Some(Box::new(session));
                        // Le clavier du téléphone resterait ouvert devant la partie.
                        if let Some(window) = self.window.as_deref() {
                            self.ime.close(window);
                        }
                    })
            } else {
                let window = self.window.as_deref();
                let window = window.map(crate::net_game::window_args);
                ready.open_window(window.unwrap_or_default()).map(drop)
            };
            match opened {
                Ok(()) => event_loop.exit(),
                Err(e) => {
                    let line = format!("Partie en ligne impossible : {e:#}");
                    crate::online_menu::status(&mut self.engine.world, &line);
                }
            }
        }
        for e in &events {
            // Écran des touches : l'action « rebind:sauter » attend la nouvelle touche.
            if let se_ui::FlowEvent::Action { action, .. } = e
                && let Some(mut actions) = self.engine.world.get_resource_mut::<ScriptActions>()
            {
                if action == "rebind_reset" {
                    actions.request(InputRequest::ResetBindings);
                } else if let Some(name) = action.strip_prefix("rebind:") {
                    if actions.contains(name) {
                        actions.request(InputRequest::Rebind {
                            action: name.to_owned(),
                            player: 1,
                        });
                    } else {
                        say!(
                            "UI : action « {name} » inconnue d'input.toml ; actions : {}",
                            actions.known().collect::<Vec<_>>().join(", ")
                        );
                    }
                }
            }
            if let se_ui::FlowEvent::Action { action, .. } = e
                && let Err(err) = self.mod_browser_action(action)
            {
                say!("navigateur de mods : {err:#}");
            }
        }
        !events.is_empty() || crate::game_ui::GameUi::takes_input(&self.engine.world)
    }

    /// Phase 135 : transmet aux scripts (`on_click`) les clics que l'interface n'a pas pris.
    fn click_world(&mut self, taken_by_ui: bool) {
        let clicks = std::mem::take(&mut self.script_clicks);
        let (Some(cursor), Some(renderer), false) = (self.cursor, &self.renderer, taken_by_ui)
        else {
            return;
        };
        let (w, h) = renderer.size();
        let size = Vec2::new(w as f32, h as f32);
        // Souris gardée par le jeu (visée) : on clique sur ce qui est au centre de l'écran.
        let cursor = if self.mouse_captured {
            size * 0.5
        } else {
            cursor
        };
        let world = &mut self.engine.world;
        for button in clicks {
            if let Some(target) =
                crate::pick::pick(world, &self.engine.registry, &self.camera, cursor, size)
            {
                crate::pick::send_click(world, target, button);
            }
        }
    }

    /// Greffe : l'action « mods » ouvre le navigateur, les actions « mods.* » le pilotent.
    fn mod_browser_action(&mut self, action: &str) -> Result<()> {
        use crate::mod_browser::{BrowserSource, ModBrowser, OPEN_ACTION};
        if action == OPEN_ACTION {
            let game = self
                .options
                .game
                .as_ref()
                .context("pas de jeu chargé (--project ou --pak)")?;
            if !game.project.mods.enabled {
                anyhow::bail!("ce jeu n'accepte pas de mods ([mods] enabled = false)");
            }
            let source = match (&self.options.portal, &self.options.depot) {
                (Some(url), _) => BrowserSource::Portal(url.clone()),
                (None, Some(dir)) => BrowserSource::Depot(dir.clone()),
                (None, None) => {
                    anyhow::bail!(
                        "aucune source de mods : lancer avec --portal URL ou --depot DOSSIER"
                    )
                }
            };
            let profiles = se_mods::Profiles::new(&se_platform::paths::user_data_dir(
                &game.project.executable_name(),
            ));
            let game_id = game.project.mods.game_id.clone().unwrap_or_default();
            let browser = ModBrowser::new(source, profiles.active()?, &game_id)?;
            if let Some(mut flow) = self.engine.world.get_non_send_mut::<se_ui::UiFlow>() {
                browser.open(&mut flow)?;
            }
            self.mod_browser = Some(browser);
        } else if let Some(browser) = &mut self.mod_browser
            && let Some(mut flow) = self.engine.world.get_non_send_mut::<se_ui::UiFlow>()
            && browser.apply(&mut flow, action)?
            && !browser.status.is_empty()
        {
            say!("mods : {}", browser.status);
        }
        Ok(())
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let now = Instant::now();
        // Une image très longue (fenêtre déplacée…) ne doit pas déclencher un rattrapage énorme.
        let elapsed = (now - self.last_frame).min(Duration::from_millis(250));
        self.last_frame = now;
        let profiler = self.profiler();
        profiler.begin_frame();
        let result = self.redraw_frame(event_loop, (now, elapsed), &profiler);
        profiler.end_frame();
        self.feed_blackbox(&profiler);
        result
    }

    /// Relève l'image qui vient de finir, si une IA peut lire le jeu.
    fn feed_blackbox(&mut self, profiler: &se_debug::ProfilerHandle) {
        if self.mcp.is_none() {
            return;
        }
        if self.at_rest() {
            if let Some(recorder) = self.engine.world.get_resource::<se_debug::BlackBox>() {
                recorder.hidden();
            }
            self.shown_ms.clear();
            return;
        }
        let renderer = self.renderer.as_ref();
        let seen = crate::blackbox::Seen {
            scene: Some(&self.options.scene),
            paused: self.paused,
            images: Some(&self.shown_ms),
            waited_ms: renderer.map_or(0.0, |r| f64::from(r.surface_wait_ms())),
            three: renderer.and_then(WindowRenderer::loaded_3d),
            audio: self.game_io.audio(),
            size: renderer.map(WindowRenderer::size),
            ..crate::blackbox::Seen::new(se_debug::blackbox::Activity::Game)
        };
        self.feed.frame(&mut self.engine.world, profiler, &seen);
        self.shown_ms.clear();
    }

    /// Donne la carte graphique à la boîte noire, ou la reprend avant de la recréer.
    fn blackbox_gpu(&self, lost: bool) {
        let recorder = self.engine.world.get_resource::<se_debug::BlackBox>();
        if let (Some(recorder), Some(renderer)) = (recorder, &self.renderer) {
            if lost {
                recorder.forget_gpu();
            } else {
                crate::blackbox::watch_gpu(recorder, renderer.gpu());
            }
        }
    }

    /// MCP, plateforme, logique à pas fixe, console : tout ce qui ne dépend pas de l'écran
    /// (commun à la fenêtre et au casque).
    fn game_logic(&mut self, elapsed: Duration, profiler: &se_debug::ProfilerHandle) {
        if let Some(mcp) = &mut self.mcp {
            let _s = profiler.scope("mcp");
            mcp.pump(&mut self.engine);
            self.paused = mcp.run.paused;
        }
        let size = self.renderer.as_ref().map(WindowRenderer::size);
        self.tuner.step(&mut self.engine, size);
        if let Some(platform) = self.engine.world.get_resource::<Platform>() {
            platform.run_callbacks();
            for event in platform.steam_events() {
                say!("Steam : {event}");
            }
        }
        if !self.paused && !self.tuner.running() {
            let _s = profiler.scope("logique");
            self.game_io.before_ticks(&mut self.engine.world, elapsed);
            self.game_io.sample_look(&mut self.engine.world);
            let screen = self.renderer.as_ref().map(WindowRenderer::size);
            // Souris gardée par le jeu : on vise le centre de l'écran.
            let cursor = if self.mouse_captured {
                screen.map(|(w, h)| Vec2::new(w as f32, h as f32) * 0.5)
            } else {
                self.cursor
            };
            crate::pick::aim(&mut self.engine.world, &self.camera, cursor, screen);
            let time = se_access::game_time(&self.engine.world, elapsed);
            let started = Instant::now();
            if self.engine.advance(time) > 0 {
                self.ticked = Some(started.elapsed());
                se_camera::live::settle(&mut self.engine.world);
            }
            self.game_io.after_ticks(&mut self.engine.world);
        }
        if se_ecs::LightMeter::waiting(&self.engine.world) {
            let (assets, filter) = (&self.models.asset_root, self.options.filter);
            (self.meter)
                .get_or_insert_with(|| Capturer::new(assets.clone(), filter))
                .measure_light(&mut self.engine);
        }
        // Même en pause : c'est là que le joueur règle ses options.
        self.game_io.apply_volumes(&self.engine.world);
        if let (Some(window), Some(renderer)) = (&self.window, &mut self.renderer) {
            let mut filter = renderer.sprites().default_filter();
            self.window_choice.apply(
                &mut self.engine.world,
                window,
                &mut self.options.vsync,
                &mut filter,
            );
            renderer.sprites_mut().set_default_filter(filter);
            if let Some((r2d, _)) = &mut self.lit2d {
                r2d.set_default_filter(filter);
            }
        }
        for message in self.game_io.messages.drain(..) {
            say!("{message}");
        }
        pump_console(self.console.as_ref(), &mut self.engine);
    }

    fn profiler(&mut self) -> se_debug::ProfilerHandle {
        self.engine
            .world
            .get_resource_or_insert_with(se_debug::ProfilerHandle::default)
            .clone()
    }

    /// Logique d'une image du casque (phase 84).
    fn logic(&mut self, elapsed: Duration) {
        let profiler = self.profiler();
        self.game_logic(elapsed, &profiler);
        print_script_logs(&mut self.engine, &mut self.log_seq);
    }

    /// `true` quand `--seconds` ou `--ticks` est atteint.
    fn time_is_up(&self) -> bool {
        self.options
            .seconds
            .is_some_and(|limit| self.started.elapsed().as_secs_f64() >= limit)
            || self
                .options
                .ticks
                .is_some_and(|max| self.engine.tick_count() >= max)
    }

    fn redraw_frame(
        &mut self,
        event_loop: &ActiveEventLoop,
        (now, elapsed): (Instant, Duration),
        profiler: &se_debug::ProfilerHandle,
    ) -> Result<()> {
        if self.loading.covering() && self.load(event_loop, elapsed, profiler)? {
            return Ok(());
        }
        if let Some(renderer) = &self.renderer
            && !self.loading.covering()
        {
            let size = renderer.size();
            (self.tuner).refresh_if_old(&mut self.engine.world, renderer.gpu(), size);
        }
        self.advance_game(now, elapsed, profiler);
        self.frame_gap.step_done("logique", Instant::now());
        self.loading.watch(&mut self.engine);
        if self.loading.covering() {
            self.hide_game();
            print_script_logs(&mut self.engine, &mut self.log_seq);
            return Ok(());
        }
        let taken = self.frame_ui(event_loop);
        self.click_world(taken);
        self.update_mouse_capture();
        print_script_logs(&mut self.engine, &mut self.log_seq);

        if !self.gpu_ready()? {
            return Ok(());
        }
        if self.at_rest() {
            self.shown = None;
            if self.time_is_up() {
                event_loop.exit();
            }
            return Ok(());
        }
        let drawn = self.draw_window(event_loop, now, profiler);
        self.frame_gap.step_done("dessin", Instant::now());
        if drawn.is_err() && GpuRecovery::explains_failure(self.renderer.as_ref()) {
            return Ok(());
        }
        drawn
    }

    /// Un tour de boucle : la partie avance, puis l'image est dessinée si elle se voit.
    fn turn(&mut self, event_loop: &ActiveEventLoop) {
        self.frame_gap.frame_started(Instant::now());
        if let Err(err) = self.redraw(event_loop) {
            self.error = Some(err);
            event_loop.exit();
        }
        self.frame_gap.frame_done(Instant::now());
    }

    /// Personne ne voit la fenêtre. Un chargement et le réglage automatique vont jusqu'au bout.
    fn at_rest(&self) -> bool {
        self.rest.resting() && !self.loading.covering() && !self.tuner.running()
    }

    /// Fenêtre réduite ou cachée : joue un tour sans dessin quand il est temps. `false` si la
    /// fenêtre se voit.
    fn rest_turn(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let now = Instant::now();
        if self.background {
            return false;
        }
        if let Some(window) = &self.window {
            self.rest.update(window, now);
        }
        if !self.at_rest() {
            if self.rest.woke() {
                // Le temps passé sans dessin ne compte pas dans les images par seconde.
                self.last_drawn = now;
                self.last_shown = now;
                self.clock = DisplayClock::default();
                self.fps_window = now;
                self.fps_frames = 0;
            }
            return false;
        }
        if self.rest.due(now) {
            self.turn(event_loop);
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.rest.wake_at(now)));
        true
    }

    /// Vérifie la carte graphique ; `false` tant qu'elle redémarre.
    fn gpu_ready(&mut self) -> Result<bool> {
        // GPU perdu (pilote réinitialisé, carte débranchée) : le rendu est recréé et le jeu
        // continue (phase 120).
        if (self.renderer.as_ref()).is_some_and(|r| r.gpu().health.lost().is_some()) {
            self.blackbox_gpu(true);
        }
        match self.gpu.check(&mut self.renderer, &mut self.engine.world)? {
            GpuState::Ready => {}
            GpuState::Restored => {
                self.blackbox_gpu(false);
                self.shown = None;
                self.textures.gpu_lost();
                self.models.gpu_lost();
                self.lit2d = None;
                self.hud.gpu_lost();
                self.touch_overlay.gpu_lost();
                self.fps_overlay.gpu_lost();
                self.typing_strip.gpu_lost();
                self.loading.gpu_lost();
                if let Some(ui) = &mut self.game_ui {
                    ui.gpu_lost();
                }
            }
            GpuState::Waiting => {
                self.shown = None;
                // La logique continue ; rien à montrer, on laisse le pilote redémarrer.
                std::thread::sleep(Duration::from_millis(5));
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Écran de chargement : prépare la scène sur d'autres fils et le dit au joueur. `true` tant
    /// que la partie attend.
    fn load(
        &mut self,
        event_loop: &ActiveEventLoop,
        elapsed: Duration,
        profiler: &se_debug::ProfilerHandle,
    ) -> Result<bool> {
        if !self.gpu_ready()? {
            return Ok(true);
        }
        match self.loading.time_behind(&self.engine, elapsed) {
            Some(time) if !self.paused => {
                self.shown = None;
                self.game_logic(time, profiler);
            }
            _ => {
                let failed = crate::loading::LoadingScreen::failed(&self.engine.world);
                if let Some(mcp) = &mut self.mcp {
                    mcp.pump_loading(&mut self.engine, failed);
                }
            }
        }
        let Some(renderer) = &mut self.renderer else {
            return Ok(true);
        };
        let turn = self.loading.frame(crate::loading::Stage {
            engine: &mut self.engine,
            renderer,
            models: &mut self.models,
            textures: &mut self.textures,
            lit2d: &mut self.lit2d,
            streamer: self.streamer.as_ref(),
            reader: self.reader.as_mut().zip(self.window.as_deref()),
            paused: self.paused,
        });
        let turn = match turn {
            Err(_) if GpuRecovery::explains_failure(self.renderer.as_ref()) => return Ok(true),
            turn => turn?,
        };
        if self.loading.needs_audio() || !self.loading.sounds.is_empty() {
            if let Some(audio) = self.game_io.open_audio(&self.engine.world) {
                self.loading.play_music(audio);
            } else {
                self.loading.sounds.clear();
            }
        }
        if let Some(capturer) = self.mcp.as_mut().and_then(|m| m.capturer.as_mut()) {
            for report in self.loading.synced.drain(..) {
                if let Err(e) = capturer.apply_sync(&report) {
                    say!("assets : {e}");
                }
            }
        }
        for message in self.loading.messages.drain(..) {
            say!("{message}");
        }
        print_script_logs(&mut self.engine, &mut self.log_seq);
        match turn {
            Turn::Wait | Turn::Reconnect => {
                // Personne ne répondra à un échec pendant un essai borné.
                if crate::loading::LoadingScreen::failed(&self.engine.world) && self.time_is_up() {
                    event_loop.exit();
                }
                return Ok(true);
            }
            Turn::Menu => se_script_api::return_to_first_scene(&mut self.engine.world),
            Turn::Play => {}
        }
        // Le temps du chargement ne compte pas pour la partie.
        self.last_frame = Instant::now();
        self.last_drawn = self.last_frame;
        self.last_shown = self.last_frame;
        self.click = false;
        self.script_clicks.clear();
        Ok(false)
    }

    /// L'écran de chargement passe devant : le jeu lâche ce que tenait le joueur.
    fn hide_game(&mut self) {
        self.shown = None;
        self.camera_fitted = false;
        self.game_io.release_all(&mut self.engine.world);
        crate::keys::release_all(&mut self.engine.world);
        if let Some(ui) = &mut self.game_ui {
            ui.release_all();
        }
    }

    fn draw_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        now: Instant,
        profiler: &se_debug::ProfilerHandle,
    ) -> Result<()> {
        if self.renderer.is_none() {
            return Ok(());
        }
        // Position montrée entre les deux derniers ticks (phase 122 : en retard sur la logique
        // quand les ticks sont longs, pour garder un mouvement régulier).
        let tick = self.engine.tick_count() as f64;
        let position = tick - 1.0 + f64::from(self.engine.alpha());
        let speed = f64::from(se_core::GameSpeed::of(&self.engine.world));
        let position = match &self.shown {
            Some(shown) if self.paused && shown.at > tick - 1.0 && shown.at <= tick => shown.at,
            _ if self.paused => position,
            _ => self
                .clock
                .shown(position, now.elapsed(), self.engine.step(), speed)
                .clamp(tick - 1.0, tick),
        };
        let alpha = (position - (tick - 1.0)) as f32;
        let drawn_at = Instant::now();
        let dt = drawn_at.duration_since(self.last_drawn).as_secs_f32();
        let render_scope = profiler.scope("rendu");
        let is_3d = view3d::has_3d(&mut self.engine.world);
        if is_3d {
            (self.game_io).show_look(&mut self.engine.world, self.clock.lag(), alpha);
        }
        let views = if is_3d {
            Vec::new()
        } else {
            crate::split_view::views_2d(&mut self.engine.world, alpha)
        };
        // L'interface est posée par-dessus la 3D, la 2D éclairée et les vues des joueurs ; ailleurs, elle fait
        // partie des sprites de la scène.
        let mut overlay = None;
        if is_3d || !views.is_empty() || crate::view2d::has_advanced_2d(&mut self.engine.world) {
            let camera = Camera2d::new(Vec2::ZERO, se_ui::DEFAULT_VIRTUAL_HEIGHT);
            let sprites = self.interface_sprites(&camera)?;
            if let Some(renderer) = &mut self.renderer
                && !sprites.is_empty()
            {
                overlay = Some((camera, sprites.clone()));
                renderer.set_overlay(camera, sprites);
            }
        }
        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        let (status, picture) = if is_3d {
            // L'image d'avant a fini de servir : sa liste de modèles passe à la suivante.
            if let Some(shown) = self.shown.take() {
                shown.recycle(&mut self.models);
            }
            let (status, frame) = view3d::render_window_kept(
                renderer,
                &mut self.engine.world,
                &self.engine.registry,
                alpha,
                &mut self.models,
                dt,
            )?;
            self.sprite_count = frame.object_count();
            (status, Picture::Scene3d(Box::new(frame)))
        } else if crate::view2d::has_advanced_2d(&mut self.engine.world) {
            self.render_lit_2d(alpha, &views)?
        } else {
            self.render_sprites(alpha, &views)?
        };
        self.last_drawn = drawn_at;
        self.shown = Some(Shown {
            picture,
            at: position,
            goal: None,
            overlay,
        });
        drop(render_scope);
        if let Some(renderer) = &mut self.renderer {
            profiler.record_gpu(renderer.gpu_frame_ms());
            // Phase 97 : présentation, statistiques de cadence et limiteur de FPS.
            self.pacing.after_frame(
                renderer,
                &mut self.engine.world,
                status == FrameStatus::Presented,
                self.options.vsync,
            );
        }
        if status == FrameStatus::Presented {
            self.gpu.frame_shown(&mut self.engine.world);
            self.count_image(Instant::now());
            self.total_frames += 1;
            if self.total_frames == 1 {
                say!(
                    "première image {:.1} s après le lancement",
                    self.launched.elapsed().as_secs_f32()
                );
            }
            self.fps_frames += 1;
            let window = self.fps_window.elapsed();
            if window >= Duration::from_secs(1) {
                self.fps = f64::from(self.fps_frames) / window.as_secs_f64();
                self.fps_frames = 0;
                self.fps_window = Instant::now();
                say!(
                    "{:.1} FPS{} — tick {}",
                    self.fps,
                    self.pacing.created_note(self.fps),
                    self.engine.tick_count()
                );
                if is_3d
                    && let Some(renderer) = &mut self.renderer
                    && let Ok(three) = renderer.renderer_3d()
                    && let Some(cost) = self.fps_overlay.cost(three.profile())
                {
                    say!("{cost}");
                }
                self.update_title();
                self.update_refresh();
            }
        }
        if self.time_is_up() {
            event_loop.exit();
        }
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let result = if self.window.is_some() {
            self.come_back()
        } else {
            self.init(event_loop)
        };
        if let Err(err) = result {
            self.error = Some(err);
            event_loop.exit();
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.go_to_background();
    }

    #[cfg(target_os = "wasi")]
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.leave_page();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        self.rest.event(&event);
        if let (Some(reader), Some(window)) = (&mut self.reader, &self.window) {
            reader.window_event(window, &event);
        }
        if self.loading.covering() && self.loading.window_event(&event) {
            let leaves = matches!(&event, WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && back_as_escape(event.clone()).logical_key == Key::Named(NamedKey::Escape));
            if leaves {
                event_loop.exit();
            }
            return;
        }
        // Phase 175 : Échap arrête le réglage automatique, et rien d'autre.
        if self.tuner.running()
            && let WindowEvent::KeyboardInput { event, .. } = &event
            && event.state == ElementState::Pressed
            && back_as_escape(event.clone()).logical_key == Key::Named(NamedKey::Escape)
        {
            if let Some(mut tune) = self.engine.world.get_resource_mut::<se_ecs::AutoTune>() {
                tune.stop = true;
            }
            return;
        }
        if self.game_ui.is_some()
            && crate::game_ui::GameUi::handle_text_event(&mut self.engine.world, &event)
        {
            return;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Focused(true) => {
                crate::player_options::set_background(&mut self.engine.world, false);
            }
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size.width, size.height);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let event = back_as_escape(event);
                if event.state == ElementState::Pressed && !event.repeat {
                    match event.logical_key {
                        Key::Named(NamedKey::F9) => {
                            se_physics::CollisionView::toggle(&mut self.engine.world);
                        }
                        Key::Named(NamedKey::F4) => {
                            se_vehicle::WheelView::toggle(&mut self.engine.world);
                        }
                        _ => {}
                    }
                }
                self.game_io.handle_key_event(&event);
                crate::key_labels::learn(&mut self.engine.world, &event);
                if let Some(ui) = &mut self.game_ui {
                    ui.handle_key_event(&event);
                    // Un écran ouvert garde Échap (retour) et la navigation pour lui.
                    let world = &mut self.engine.world;
                    let kept = match event.logical_key {
                        Key::Named(NamedKey::Escape) => crate::game_ui::GameUi::is_open(world),
                        Key::Named(
                            NamedKey::ArrowUp
                            | NamedKey::ArrowDown
                            | NamedKey::ArrowLeft
                            | NamedKey::ArrowRight
                            | NamedKey::Space,
                        ) => crate::game_ui::GameUi::takes_input(world),
                        _ => false,
                    };
                    if kept {
                        // Tenue avant l'ouverture du menu, la touche doit être relâchée au jeu.
                        if event.state == ElementState::Released {
                            crate::keys::apply_event(world, &event);
                        }
                        return;
                    }
                }
                // Une touche du jeu ne pilote pas la fenêtre (pause, caméra, filtrage).
                let used_by_game = self.game_io.uses_key(&event);
                crate::keys::apply_event(&mut self.engine.world, &event);
                let KeyEvent {
                    logical_key, state, ..
                } = event;
                let pressed = state == ElementState::Pressed;
                if pressed
                    && !used_by_game
                    && logical_key == Key::Named(NamedKey::Escape)
                    && self.mouse_captured
                {
                    // Premier Échap : rend la souris ; le suivant quitte.
                    self.mouse_freed = true;
                } else if pressed && (!used_by_game || self.modifiers.control_key()) {
                    self.on_key(event_loop, &logical_key);
                }
            }
            WindowEvent::Focused(false) => {
                crate::player_options::set_background(&mut self.engine.world, true);
                crate::keys::release_all(&mut self.engine.world);
                self.game_io.release_all(&mut self.engine.world);
                if let Some(ui) = &mut self.game_ui {
                    ui.release_all();
                }
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.move_cursor(Vec2::new(position.x as f32, position.y as f32));
            }
            WindowEvent::MouseInput { state, button, .. } => self.mouse_button(button, state),
            WindowEvent::Touch(touch) => self.on_touch(&touch),
            WindowEvent::MouseWheel { delta, .. } if self.game_io.uses_wheel() => {
                self.game_io.handle_scroll(delta);
            }
            WindowEvent::MouseWheel { delta, .. } if self.options.game.is_none() => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                self.zoom(0.9_f32.powf(lines));
            }
            WindowEvent::RedrawRequested if !self.at_rest() => self.turn(event_loop),
            _ => {}
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        // Mouvement brut : la visée continue même quand le curseur est bloqué.
        if let DeviceEvent::MouseMotion { delta: (x, y) } = event
            && !self.paused
            && self.window.as_ref().is_some_and(|w| w.has_focus())
        {
            self.game_io.move_mouse(x as f32, y as f32);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "wasi")]
        if let Err(e) = self.page_turn() {
            self.error = Some(e);
            event_loop.exit();
        }
        if self.background && self.options.closed.as_ref().is_some_and(|closed| closed()) {
            event_loop.exit();
        }
        if self.rest_turn(event_loop) {
            return;
        }
        let pause = self.frame_gap.wait_until(Instant::now());
        // En arrière-plan, rien à dessiner : ne pas user la batterie.
        #[cfg(target_os = "wasi")]
        let nap = if self.page_reads() {
            Duration::from_millis(1)
        } else {
            BACKGROUND_NAP
        };
        #[cfg(not(target_os = "wasi"))]
        let nap = BACKGROUND_NAP;
        event_loop.set_control_flow(
            if self.background || (cfg!(target_os = "wasi") && pause.is_none()) {
                // Dans une page, le navigateur réveille le jeu à chaque image : tourner entre deux lui
                // prendrait le temps de préparer la suivante.
                ControlFlow::WaitUntil(Instant::now() + nap)
            } else {
                pause.map_or(ControlFlow::Poll, ControlFlow::WaitUntil)
            },
        );
        if let Some(window) = self
            .window
            .as_ref()
            .filter(|_| !self.background && pause.is_none())
        {
            let line = crate::game_ui::GameUi::typed_line(&self.engine.world);
            if let Some(edit) = self.ime.update(window, line.as_ref()) {
                crate::game_ui::GameUi::edit_line(&mut self.engine.world, &edit);
            }
            // Attendre l'écran ici, pas une fois l'image calculée : les gestes faits pendant
            // l'attente arrivent avant la demande de dessin et sont dans l'image.
            #[cfg(not(target_arch = "wasm32"))]
            if crate::game_io::live_look()
                && let Some(renderer) = &mut self.renderer
            {
                renderer.wait_surface();
            }
            window.request_redraw();
        }
    }
}

/// Le fil du jeu et ceux qui l'aident passent avant les chargements.
pub(crate) fn play_first() {
    se_threads::game();
    #[cfg(not(target_arch = "wasm32"))]
    se_core::start_workers();
}

/// Le bouton « Retour » d'un téléphone fait ce que fait Échap : fermer un menu, ou le jeu.
pub(crate) fn back_as_escape(mut event: KeyEvent) -> KeyEvent {
    if event.logical_key == Key::Named(NamedKey::BrowserBack) {
        event.logical_key = Key::Named(NamedKey::Escape);
        event.physical_key = PhysicalKey::Code(KeyCode::Escape);
    }
    event
}

#[cfg(not(target_arch = "wasm32"))]
fn run_with_window(
    mut options: Options,
    open_event_loop: impl FnOnce() -> Result<EventLoop<()>>,
) -> Result<()> {
    let launched = Instant::now();
    let Ok(platform) = start_platform(&mut options) else {
        return Ok(());
    };
    let project = options.game.as_ref().map(|g| &g.project);
    let display = crate::vr::VrDisplay::open(
        &options.vr,
        project.is_some_and(|p| p.vr),
        project.map_or(ENGINE_NAME, |p| &p.name),
        &asset_root(&options),
    )?;
    let mut engine = build_engine(&options)?;
    engine.world.insert_resource(platform);
    let mut asset_server = start_asset_server(&options)?;
    let mcp = start_mcp(&options, true, &mut asset_server)?;
    if let Some(display) = display {
        let vr = options.vr.clone();
        // Le casque montre le jeu dès sa première image : ses fichiers sont attendus avant.
        let streamer = start_streamer(&options)?.unzip();
        let app = App::new(options, engine, mcp, streamer, asset_server)?;
        let mut host = local_vr::LocalVr::new(app);
        display.run(&vr, &mut host)?;
        let mut app = host.close();
        return save_if_asked(&mut app.engine, app.options.save.as_deref());
    }
    let streamer = open_streamer(&options)?;
    let mut event_loop = open_event_loop()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(options, engine, mcp, (streamer, None), asset_server)?;
    app.launched = launched;
    app.start_loading(app.streamer.is_some());
    play_first();
    event_loop.run_app_on_demand(&mut *app)?;
    if let Some(window) = &app.window {
        // Un shader en cours ne s'interrompt pas : le pilote le finit, parfois en plusieurs
        // secondes, sans garder une fenêtre figée devant le joueur.
        window.set_visible(false);
    }
    if let Err(e) = crate::player_data::close(&mut app.engine.world) {
        say!("données du joueur : {e}");
    }
    if let Some(err) = app.error.take() {
        return Err(err);
    }
    let save = app.options.save.clone();
    save_if_asked(&mut app.engine, save.as_deref())?;
    app.save_settings();
    let seconds = app.started.elapsed().as_secs_f64();
    say!(
        "bilan : {} images en {seconds:.1} s, moyenne {:.1} FPS, {} ticks, {} {}, {} textures, {} modèles 3D",
        app.total_frames,
        app.total_frames as f64 / seconds.max(1e-6),
        app.engine.tick_count(),
        app.sprite_count,
        if app.models.is_empty() {
            "sprites"
        } else {
            "objets 3D"
        },
        app.textures.len(),
        app.models.len()
    );
    say!("{}", app.pacing.report());
    if let Some(gpu) = gpu_report(&app.engine.world) {
        say!("{gpu}");
    }
    if let Some(session) = app.online.take() {
        let closed = app.options.closed.clone();
        // La fenêtre et la carte graphique sont rendues avant que la partie en ligne les prenne.
        drop(app);
        return crate::net_game::run_session(*session, &mut event_loop, closed, true);
    }
    if cfg!(target_os = "android") {
        // Android attend la fin du jeu, et rendre la carte graphique attend les images et les
        // shaders en cours : plusieurs secondes sur un téléphone lent. Le système reprend tout
        // avec le processus, qui s'arrête juste après.
        std::mem::forget(app);
    }
    Ok(())
}

/// Point d'entrée du binaire `client` : lit les options de la ligne de commande.
///
/// # Errors
/// Options invalides, projet ou scène illisible, GPU inutilisable.
pub fn run() -> Result<()> {
    // Phase 63 : toute panique laisse un rapport .secrash (outils MCP list_crashes/read_crash).
    se_debug::crash::install(
        "client",
        se_core::ENGINE_VERSION,
        &se_debug::crash::default_dir("client"),
    );
    // Mode multijoueur (phase 8) : options et boucle propres, voir `crate::net_game`.
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Jeu en ligne distribué (phase 65) : `multijoueur.toml` à côté de l'exécutable.
    let double_clicked = args.is_empty();
    let launch = if double_clicked {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            .map_or(Ok(None), |dir| crate::net_game::launch_args(&dir))
    } else {
        Ok(args.iter().any(|a| a == "--connect").then_some(args))
    };
    let result = match launch {
        Ok(Some(args)) => crate::net_game::run(args),
        Ok(None) => run_local(),
        Err(err) => Err(err),
    };
    if result.is_ok() {
        crate::game::finish_mods();
    }
    if let Err(err) = &result {
        // Sans console (version distribuée), l'erreur reste lisible dans un fichier.
        let exe = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "game".to_owned());
        let dir = se_platform::paths::user_data_dir(&exe);
        if std::fs::create_dir_all(&dir).is_ok() {
            let _ = std::fs::write(dir.join("last_error.txt"), format!("{err:#}\n"));
        }
        if double_clicked {
            se_debug::dialog::fatal(&exe, &format!("{err:#}"));
        }
    }
    result
}

fn run_local() -> Result<()> {
    let mut options = Options::parse()?;
    if options.headless {
        return run_without_window(&mut options);
    }
    #[cfg(target_arch = "wasm32")]
    bail!("une page web lance son jeu par `run_page`");
    #[cfg(not(target_arch = "wasm32"))]
    {
        run_with_window(options, || {
            se_starter::check_window_libraries()?;
            EventLoop::new().context("création de la boucle d'événements impossible")
        })
    }
}

/// Phase 147 : lance le jeu d'une application Android. L'archive `data.sepak` et son empreinte
/// (`data.hash`) sont dans les assets de l'APK ; les réglages et le cache vont dans le dossier
/// privé de l'application.
///
/// # Errors
/// APK incomplet, stockage plein, projet invalide ou GPU inutilisable.
#[cfg(target_os = "android")]
pub fn run_android(
    android: winit::platform::android::activity::AndroidApp,
    motion: crate::game_io::MotionSource,
    closed: impl Fn() -> bool + 'static,
) -> Result<()> {
    use std::io::Read;

    use winit::platform::android::EventLoopBuilderExtAndroid;
    use winit::platform::android::activity::WindowManagerFlags;

    let data = android
        .internal_data_path()
        .context("Android n'a pas donné de dossier à l'application")?;
    se_platform::paths::set_base_dir(data);
    se_debug::crash::install(
        "client",
        se_core::ENGINE_VERSION,
        &se_debug::crash::default_dir("client"),
    );
    android.set_window_flags(
        WindowManagerFlags::FULLSCREEN | WindowManagerFlags::KEEP_SCREEN_ON,
        WindowManagerFlags::empty(),
    );
    let assets = android.asset_manager();
    let mut hash = String::new();
    assets
        .open(c"data.hash")
        .context("« data.hash » absent de l'APK : refaire le build avec sebuild")?
        .read_to_string(&mut hash)?;
    let game = GameSource::from_app(hash.trim(), |to| {
        let mut pak = assets
            .open(c"data.sepak")
            .context("« data.sepak » absent de l'APK : refaire le build avec sebuild")?;
        let mut file = std::fs::File::create(to)
            .with_context(|| format!("écriture de « {} » impossible", to.display()))?;
        std::io::copy(&mut pak, &mut file).context("copie des données du jeu impossible")?;
        Ok(())
    })?;
    let open_event_loop = || {
        EventLoop::builder()
            .with_android_app(android)
            .build()
            .context("création de la boucle d'événements impossible")
    };
    let closed: std::rc::Rc<dyn Fn() -> bool> = std::rc::Rc::new(closed);
    let multiplayer = game.project.multiplayer.as_ref();
    if multiplayer.is_some_and(|m| !m.opens_alone()) {
        let session = crate::net_game::NetSession::behind_screen(crate::net_game::phone_options(
            &game,
            crate::net_game::online_args(Some(&game), None)?,
        )?)?;
        return crate::net_game::run_session(session, &mut open_event_loop()?, Some(closed), false);
    }
    let mut options = Options {
        no_mods: true,
        closed: Some(closed),
        motion: Some(motion),
        ..Options::default()
    };
    options.use_game(Some(game))?;
    run_with_window(options, open_event_loop)
}
