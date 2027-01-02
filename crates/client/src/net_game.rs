//! Mode multijoueur du client (phase 8) : `client --connect IP:PORT`.
//!
//! Le monde affiché est un **miroir** des entités répliquées par le serveur : le client ne
//! fait tourner aucune logique de jeu, il envoie ses entrées, prédit son propre déplacement
//! et interpole les autres (voir `se_net::client`).
//!
//! ```text
//! cargo run -p client -- --connect 127.0.0.1:5000 [options]
//!
//!   --name NOM            nom du joueur (défaut : Joueur)
//!   --latency-ms N        latence simulée ajoutée dans chaque sens
//!   --jitter-ms N         gigue simulée (±)
//!   --loss P              pertes simulées (0 à 1)
//!   --interp-ms N         retard d'affichage fixe des autres joueurs (défaut : adapté à la connexion)
//!   --net-graph           affiche le graphique réseau (touche F8 en jeu)
//!   (en jeu)              F9 : formes de collision par-dessus les modèles
//!   --bot carre|pilote|voiture|aucun  déplacement automatique ; « pilote » : l'IA conduit la
//!                         voiture ; « voiture » : marche tout droit, monte avec F, roule
//!                         du joueur dans un jeu de voiture (démo, tests)
//!   --protocol-version N  annonce une autre version de protocole (test du refus)
//!   --token JETON         reprend une session existante
//!   --password MOT        mot de passe du serveur (`[lobby] password`)
//!   --connect-token HEX   jeton de connexion du mode sécurisé (outil admin_connect_token)
//!   --seconds N           quitte après N secondes
//!   --headless            sans fenêtre
//!   --screenshot F.png    capture PNG (hors écran) en quittant
//!   --view-height M       hauteur visible de la caméra (défaut 14 m)
//!   --mods-url URL        mods du serveur à télécharger par hash avant de rejoindre (phase 88)
//!   --quality Q           rendu 3D de la ville : auto, low, medium, high, ultra
//!   --size LxH            taille de la fenêtre et des captures (défaut 960x540)
//!   --position X,Y        coin haut gauche de la fenêtre, en pixels de l'écran
//!   --fullscreen          plein écran sans bordure
//!   --car NOM, --color C  voiture et couleur demandées dans un jeu de voiture (couleur : nom,
//!                         #rrggbb ou « origine »)
//!   --hosted              ce joueur héberge : le serveur s'arrête quand sa fenêtre se ferme
//!                         (ajouté par le menu, voir [`crate::online_menu`])
//! --invite CODE           rejoint la partie d'un ami (code ou lien, phase 215)
//! --open-invite           ouvre la partie hébergée aux amis dès l'arrivée
//! --hide-address          ne passe que par le relais : adresse jamais donnée
//!   --project F.seproj    jeu en cours de création : ses images et son filtre (sinon data.sepak à côté de l'exécutable)
//!   --assets DOSSIER, --filter nearest|linear, --no-vsync
//!   --resource-cache D    cache des scripts client reçus du serveur
//!                         (défaut : .simpleengine/resource_cache/<nom> ; dossier du joueur pour
//!                         un jeu exporté)
//! ```
//!
//! Phase 11 : le serveur envoie les scripts `client/` + `shared/` de ses ressources ; le
//! client les exécute sur son monde miroir et les recharge à chaud (`restart <ressource>`
//! côté serveur) sans se déconnecter.
//!
//! Phase 65 : si le serveur est une ville vivante (`se_living_city`), le client en calcule le
//! décor lui-même (voir [`crate::city_view`]). `--quality` choisit le préréglage de rendu.
//!
//! Phase 171 : si le serveur tient un jeu de voiture, le client construit la route chez lui et
//! affiche le compteur, les résultats et la caméra du jeu (voir [`crate::race_net`]).
//!
//! Touches : ZQSD / WASD (position physique) ou flèches pour se déplacer, `E` ouvre ou ferme la
//! porte à portée, ramasse ou prend l'objet (ou donne celui qu'on porte à une main VR tendue ;
//! dans une ville, `A` et `E` tournent la caméra), clic gauche pour tirer si le joueur a une
//! arme, `Échap` quitte. Gestes et tirs se voient à l'image suivante (phase 141).
//!
//! Phase 122 : quand la réception et la prédiction prennent trop longtemps, l'image continue sur
//! son propre fil (voir [`crate::render_thread`]). `--logic-cost MS` simule une logique lourde.
//!
//! Phase 84 : les options `--vr…` ([`crate::vr`]) jouent la même partie dans un casque.

use std::collections::HashSet;
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use glam::{DVec3, Vec2, Vec3};
use se_core::{ENGINE_NAME, Engine};
use se_ecs::Animator;
use se_ecs::entity::Entity;
use se_loading::{Failure, FailureKind, steps};
use se_net::{ClientOptions, ClientState, LagSettings, MoveInput, NetClient, PROTOCOL_VERSION};
use se_render::ScreenshotRequest;
use se_render::{Camera2d, FrameStatus, Sprite, TextureFilter, WindowRenderer};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{
    DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, StartCause, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
#[cfg(not(target_arch = "wasm32"))]
use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
use winit::window::{Window, WindowId};

use se_resources::{ClientResources, ResourceBundle};
use se_script::{ScriptHost, register_script_component};

use crate::admin_panel::AdminPanel;
use crate::app::{BACKGROUND_NAP, back_as_escape};
use crate::capture::Capturer;
use crate::chat_overlay::ChatOverlay;
use crate::city_view::CityView;
use crate::frame_blend::{Picture, Shown, View2dState};
use crate::frame_gap::FrameGap;
use crate::friends::Friends;
use crate::game_io::{GameIo, USER_TOUCH_FILE};
use crate::game_ui::GameUi;
use crate::gpu_recovery::{GpuRecovery, GpuState};
use crate::hud::Hud;
use crate::loading::{LoadingScreen, Online, Stage, Turn};
use crate::mods_fetch::{FetchState, ModsFetch};
use crate::name_tags::NameTags;
use crate::net_camera::{self, NetCamera};
use crate::net_graph::NetGraph;
use crate::net_input::{NetTouch, player_input};
use crate::net_pad::NetPad;
use crate::phone_keyboard::TypingStrip;
use crate::play_screens::{self, PlayScreens};
use crate::player_data::{self, PlayerScreens};
use crate::race_net::{Leave, RaceView};
use crate::render_thread::{DisplayClock, run_beside};
use crate::text_entry::{Entry, ImeWindow, TypedLine};
use crate::touch_view::{Pointer, TouchInput, TouchOverlay};
use crate::update_screen::UpdateScreen;
use crate::view::{SceneTextures, collect_sprites};
use crate::view3d::{self, SceneModels};
use crate::voice_talk::{RADIO_KEY, TALK_KEY, TalkInput, TalkMode, VOICE_MODE_SETTING, VoiceTalk};
use crate::vr::VrDisplay;
use crate::vr::net::NetVr;
use crate::window_rest::WindowRest;

const NET_OPTIONS: &str = "--connect, --name, --project, --latency-ms, --jitter-ms, --loss, --interp-ms, --net-graph, \
                           --bot, --protocol-version, --token, --password, --connect-token, --seconds, \
                           --headless, \
                           --screenshot, --assets, --filter, --no-vsync, --resource-cache, \
                           --view-height, --admin-token, --mods-url, --quality, --size, \
                           --position, --title, --fullscreen, --logic-cost, --vr, --vr-simulated, --no-vr, --vr-no-mirror, \
                           --vr-screenshot, --car, --color, --hosted, --invite, --open-invite, \
                           --hide-address";

/// Mods des serveurs, gardés d'une partie à l'autre.
const MODS_CACHE: &str = ".simpleengine/mods_cache";

/// Phase 164 : dans le chat, rouvre l'écran de l'accord ; jamais envoyé au serveur.
const PRIVACY_COMMAND: &str = "/vieprivee";

/// Hauteur visible de la caméra qui suit le joueur (m).
const VIEW_HEIGHT: f32 = 14.0;

/// Déplacement automatique.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotPattern {
    /// Aucun : clavier.
    None,
    /// Carré de 1 s par côté.
    Square,
    /// L'IA conduit la voiture du joueur (jeu de voiture).
    Pilot,
    /// Marche tout droit 7 s, appuie sur F près d'une voiture garée, puis roule.
    EnterCar,
}

impl BotPattern {
    /// Entrée à l'instant `t` (s).
    #[must_use]
    pub fn input(self, t: f32) -> MoveInput {
        match self {
            Self::None | Self::Pilot => MoveInput::default(),
            Self::EnterCar => match t {
                t if t < 7.0 => MoveInput::new(0, 1),
                t if t < 7.3 => MoveInput::default(),
                t if t < 7.6 => MoveInput {
                    buttons: se_vehicle::controls::BUTTON_USE,
                    ..MoveInput::default()
                },
                t if (11.0..12.5).contains(&t) => MoveInput::new(1, 1),
                _ => MoveInput::new(0, 1),
            },
            Self::Square => match (t as u32) % 4 {
                0 => MoveInput::new(1, 0),
                1 => MoveInput::new(0, 1),
                2 => MoveInput::new(-1, 0),
                _ => MoveInput::new(0, -1),
            },
        }
    }
}

/// Options du mode multijoueur.
#[derive(Debug, Clone)]
pub struct NetOptions {
    /// Serveur.
    pub server: SocketAddr,
    /// Nom du joueur.
    pub name: String,
    /// Perturbations simulées.
    pub lag: LagSettings,
    /// Fluidité des autres joueurs (`None` : réglages du serveur).
    pub smoothing: Option<se_net::SmoothingSettings>,
    /// Graphique réseau affiché dès le départ (phase 140).
    pub net_graph: bool,
    /// Déplacement automatique.
    pub bot: BotPattern,
    /// Version de protocole annoncée.
    pub protocol_version: u32,
    /// Jeton de session à reprendre.
    pub token: Option<String>,
    /// Mot de passe du serveur, s'il en demande un.
    pub password: Option<String>,
    /// Jeton de connexion du mode sécurisé (octets, lus en hexadécimal).
    pub connect_token: Option<Vec<u8>>,
    /// Durée maximale.
    pub seconds: Option<f64>,
    /// Sans fenêtre.
    pub headless: bool,
    /// Capture finale.
    pub screenshot: Option<PathBuf>,
    /// Dossier des assets.
    pub assets: PathBuf,
    /// Projet du jeu : dit à qui vont les données que le joueur accepte d'envoyer (phase 164).
    pub project: Option<se_build::ProjectFile>,
    /// Filtrage par défaut.
    pub filter: TextureFilter,
    /// Titre de la fenêtre (`None` : nom du moteur et état de la connexion).
    pub title: Option<String>,
    /// Synchronisation verticale.
    pub vsync: bool,
    /// Cache des scripts reçus (`None` : voir `scripts_cache`).
    pub resource_cache: Option<PathBuf>,
    /// Hauteur visible de la caméra (m).
    pub view_height: f32,
    /// Préréglage de rendu d'une ville vivante (`None` : celui du moteur).
    pub quality: Option<se_ecs::RenderQuality>,
    /// Taille de la fenêtre et des captures (pixels).
    pub size: (u32, u32),
    /// Coin haut gauche de la fenêtre (`None` : choisi par le système).
    pub position: Option<(i32, i32)>,
    /// Plein écran sans bordure.
    pub fullscreen: bool,
    /// Durée ajoutée à la logique de chaque image (essai d'une logique lourde, phase 122).
    pub logic_cost: Duration,
    /// Jeton d'administrateur (panneau d'admin en jeu, F10) ; défaut : `SE_ADMIN_TOKEN`.
    pub admin_token: Option<String>,
    /// Phase 88 : URL des mods du serveur (`mods_url` du navigateur de serveurs) ; les mods
    /// sont téléchargés par hash avant de rejoindre.
    pub mods_url: Option<String>,
    /// Mods téléchargés, annoncés dans `hello`.
    pub mods: Vec<se_net::HelloMod>,
    /// Phase 84 : jouer dans un casque VR (`--vr…`).
    pub vr: crate::vr::VrOptions,
    /// Fichier `.seproj` de `--project`, pour revenir au menu du jeu.
    pub project_file: Option<PathBuf>,
    /// Voiture et couleur demandées au serveur d'un jeu de voiture.
    pub car: se_race::garage::CarChoice,
    /// Ce joueur héberge la partie : l'entrée standard tient la laisse du serveur.
    pub hosted: bool,
    /// Phase 215 : code ou lien d'un ami, au lieu d'une adresse.
    pub invite: Option<se_invite::Invitation>,
    /// Ouvre la partie aux amis dès l'arrivée.
    pub open_invite: bool,
    /// Passe toujours par le relais : l'adresse de ce joueur n'est donnée à personne.
    pub hide_address: bool,
    /// Dossier du joueur (absent : celui du système).
    pub user_dir: Option<PathBuf>,
    /// Programme `server` (absent : cherché à côté du jeu).
    pub server_program: Option<PathBuf>,
}

/// Fichier posé à côté de l'exécutable d'un jeu en ligne distribué : lancé sans option, le
/// client rejoint directement ce serveur (phase 65).
pub const LAUNCH_FILE: &str = "multijoueur.toml";

/// Contenu de [`LAUNCH_FILE`].
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchFile {
    /// Version du format (1).
    version: u32,
    /// Serveur (`nom.de.domaine:port`).
    connect: String,
    /// Titre de la fenêtre : le nom du jeu.
    #[serde(default)]
    title: Option<String>,
    /// Nom du joueur (défaut : « Visiteur » et un numéro).
    #[serde(default)]
    name: Option<String>,
    /// Préréglage de rendu.
    #[serde(default)]
    quality: Option<String>,
    /// Taille de la fenêtre (défaut `1280x720`).
    #[serde(default)]
    size: Option<String>,
    /// Plein écran sans bordure.
    #[serde(default)]
    fullscreen: bool,
    /// Phase 171 : le jeu s'ouvre en solo, son menu rejoint le serveur (action `online`).
    #[serde(default)]
    menu: bool,
}

/// Options lues dans `dir/multijoueur.toml` pour rejoindre le serveur au lancement ; `None`
/// si le fichier n'existe pas ou si c'est le menu du jeu qui propose la partie en ligne.
///
/// # Errors
/// Fichier illisible ou d'une autre version.
pub fn launch_args(dir: &Path) -> Result<Option<Vec<String>>> {
    Ok(read_launch_file(dir)?.and_then(|(args, menu)| (!menu).then_some(args)))
}

/// Options pour rejoindre le serveur depuis le menu du jeu (action d'écran `online`) :
/// `multijoueur.toml` à côté de l'exécutable, sinon la section `[multiplayer]` du projet
/// ouvert.
///
/// # Errors
/// Fichier illisible, ou jeu sans adresse de serveur.
pub fn online_args(
    game: Option<&crate::game::GameSource>,
    project: Option<&Path>,
) -> Result<Vec<String>> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    if let Some(dir) = beside
        && let Some((args, _)) = read_launch_file(&dir)?
    {
        return Ok(args);
    }
    let game = game.context("partie en ligne : lancer le jeu avec --project ou le jeu compilé")?;
    let settings = game.project.multiplayer.as_ref().with_context(|| {
        format!(
            "« {} » n'a pas de section [multiplayer] dans son .seproj",
            game.project.name
        )
    })?;
    let mut args = [
        "--connect",
        &settings.address,
        "--name",
        &visitor_name(),
        "--title",
        &game.project.name,
        "--assets",
        &game.assets.to_string_lossy(),
    ]
    .map(str::to_owned)
    .to_vec();
    if let Some(project) = project {
        args.extend([
            "--project".to_owned(),
            project.to_string_lossy().into_owned(),
        ]);
    }
    Ok(args)
}

/// Adresse du serveur du jeu : celle de `multijoueur.toml` dans `dir`, que l'on change sans
/// recompiler, sinon `default`, celle du projet.
///
/// # Errors
/// Fichier illisible ou d'une autre version.
pub fn server_address(dir: Option<&Path>, default: &str) -> Result<String> {
    let args = match dir {
        Some(dir) => read_launch_file(dir)?.map(|(args, _)| args),
        None => None,
    };
    Ok(args
        .and_then(|args| {
            let at = args.iter().position(|a| a == "--connect")?;
            args.into_iter().nth(at + 1)
        })
        .unwrap_or_else(|| default.to_owned()))
}

/// Options qui rouvrent la partie en ligne là où le joueur avait mis la fenêtre du jeu solo.
pub(crate) fn window_args(window: &Window) -> Vec<String> {
    let size = window.inner_size();
    let mut args = Vec::new();
    if window.fullscreen().is_some() {
        args.push("--fullscreen".to_owned());
    } else if size.width >= 64 && size.height >= 64 {
        args.extend([
            "--size".to_owned(),
            format!("{}x{}", size.width, size.height),
        ]);
        // Wayland ne dit pas où est la fenêtre : le système la place alors lui-même.
        if let Ok(at) = window.outer_position() {
            args.extend(["--position".to_owned(), format!("{},{}", at.x, at.y)]);
        }
    }
    args
}

/// Dossier des scripts reçus : celui du joueur pour un jeu exporté, celui du projet sinon.
fn scripts_cache(player: Option<PathBuf>, name: &str) -> PathBuf {
    let safe: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    player
        .unwrap_or_else(|| PathBuf::from(".simpleengine"))
        .join("resource_cache")
        .join(safe)
}

/// Options de la partie en ligne d'un jeu qui la joue dans sa propre fenêtre (téléphone) :
/// celles de [`online_args`], et un cache dans le dossier du jeu.
///
/// # Errors
/// Jeu sans section `[multiplayer]`, ou adresse introuvable.
pub fn phone_options(game: &crate::game::GameSource, args: Vec<String>) -> Result<NetOptions> {
    let mut options = NetOptions::parse(args)?;
    let user = se_platform::paths::user_data_dir(&game.project.executable_name());
    options.resource_cache = Some(user.join("resource_cache"));
    options.project = Some(game.project.clone());
    Ok(options)
}

/// Position `X,Y` d'une fenêtre.
pub(crate) fn parse_position(text: &str) -> Result<(i32, i32)> {
    text.split_once(',')
        .and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))
        .with_context(|| format!("--position : « {text} » invalide (ex. 40,60)"))
}

/// Temps entre deux relevés d'images par seconde dans la console.
const FPS_EVERY: Duration = Duration::from_secs(5);
/// Une image plus longue (chargement) ne compte pas davantage dans la durée habituelle.
const LONGEST_PERIOD: Duration = Duration::from_millis(50);

/// Nom d'un joueur qui n'en a pas choisi.
fn visitor_name() -> String {
    let number = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_micros() % 9000 + 1000);
    format!("Visiteur {number}")
}

fn read_launch_file(dir: &Path) -> Result<Option<(Vec<String>, bool)>> {
    let path = dir.join(LAUNCH_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("lecture de « {} » impossible", path.display()))?;
    let file: LaunchFile =
        toml::from_str(&text).with_context(|| format!("« {} » invalide", path.display()))?;
    if file.version != 1 {
        bail!(
            "« {} » : version {} inconnue (attendu : 1)",
            path.display(),
            file.version
        );
    }
    let name = file.name.unwrap_or_else(visitor_name);
    let mut args = vec![
        "--connect".to_owned(),
        file.connect,
        "--name".to_owned(),
        name,
    ];
    for (flag, value) in [
        ("--title", file.title),
        ("--quality", file.quality),
        // Même fenêtre que le jeu en solo.
        ("--size", file.size.or_else(|| Some("1280x720".to_owned()))),
    ] {
        if let Some(value) = value {
            args.extend([flag.to_owned(), value]);
        }
    }
    if file.fullscreen {
        args.push("--fullscreen".to_owned());
    }
    Ok(Some((args, file.menu)))
}

/// Projet du jeu compilé posé à côté de l'exécutable.
fn default_project() -> Option<se_build::ProjectFile> {
    let pak = crate::game::GameSource::pak_next_to_exe()?;
    // Une archive illisible est déjà signalée par la recherche des assets.
    crate::game::GameSource::from_pak(&pak)
        .ok()
        .map(|game| game.project)
}

/// Dossier d'assets par défaut : `assets/` à côté de l'exécutable (jeu distribué), sinon
/// l'archive `data.sepak` du jeu compilé (phase 108), sinon celui du dépôt.
fn default_assets() -> PathBuf {
    let pak = || {
        let pak = crate::game::GameSource::pak_next_to_exe()?;
        match crate::game::GameSource::from_pak(&pak) {
            Ok(game) => Some(game.assets),
            Err(e) => {
                eprintln!("« {} » illisible : {e:#}", pak.display());
                None
            }
        }
    };
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("assets")))
        .filter(|dir| dir.is_dir())
        .or_else(pak)
        .unwrap_or_else(se_starter::engine_assets)
}

fn value(flag: &str, v: Option<String>) -> Result<String> {
    v.with_context(|| format!("{flag} attend une valeur"))
}

fn number<T: std::str::FromStr>(flag: &str, v: Option<String>) -> Result<T> {
    let v = value(flag, v)?;
    v.parse()
        .map_err(|_| anyhow::anyhow!("{flag} : « {v} » n'est pas un nombre valide"))
}

impl NetOptions {
    /// Lit les arguments (sans le nom du programme).
    ///
    /// # Errors
    /// Option inconnue ou valeur invalide (message avec la liste des options).
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self> {
        let mut assets: Option<PathBuf> = None;
        let mut filter = None;
        let mut server = None;
        let mut options = Self {
            server: SocketAddr::from(([127, 0, 0, 1], 5000)),
            name: "Joueur".into(),
            lag: LagSettings::default(),
            smoothing: None,
            net_graph: false,
            bot: BotPattern::None,
            protocol_version: PROTOCOL_VERSION,
            token: None,
            password: None,
            connect_token: None,
            seconds: None,
            headless: false,
            screenshot: None,
            assets: default_assets(),
            project: default_project(),
            filter: TextureFilter::Nearest,
            title: None,
            vsync: true,
            resource_cache: None,
            view_height: VIEW_HEIGHT,
            quality: None,
            size: (960, 540),
            position: None,
            fullscreen: false,
            logic_cost: Duration::ZERO,
            admin_token: std::env::var("SE_ADMIN_TOKEN").ok(),
            mods_url: None,
            mods: Vec::new(),
            vr: crate::vr::VrOptions::default(),
            project_file: None,
            car: se_race::garage::CarChoice::default(),
            hosted: false,
            invite: None,
            open_invite: false,
            hide_address: false,
            user_dir: None,
            server_program: None,
        };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if options.vr.parse_flag(&arg, &mut || args.next())? {
                continue;
            }
            match arg.as_str() {
                "--connect" => {
                    let text = value("--connect", args.next())?;
                    let addr = text
                        .to_socket_addrs()
                        .with_context(|| {
                            format!("--connect : adresse « {text} » invalide (ex. 127.0.0.1:5000)")
                        })?
                        .next()
                        .with_context(|| {
                            format!("--connect : « {text} » ne correspond à aucune adresse")
                        })?;
                    server = Some(addr);
                }
                "--name" => options.name = value("--name", args.next())?,
                "--latency-ms" => {
                    options.lag.latency =
                        Duration::from_millis(number("--latency-ms", args.next())?);
                }
                "--jitter-ms" => {
                    options.lag.jitter = Duration::from_millis(number("--jitter-ms", args.next())?);
                }
                "--loss" => options.lag.loss = number("--loss", args.next())?,
                "--interp-ms" => {
                    let settings =
                        se_net::SmoothingSettings::fixed(number("--interp-ms", args.next())?);
                    settings
                        .check()
                        .map_err(|e| anyhow::anyhow!("--interp-ms : {e}"))?;
                    options.smoothing = Some(settings);
                }
                "--net-graph" => options.net_graph = true,
                "--bot" => {
                    options.bot = match value("--bot", args.next())?.as_str() {
                        "carre" | "square" => BotPattern::Square,
                        "pilote" | "pilot" => BotPattern::Pilot,
                        "voiture" | "car" => BotPattern::EnterCar,
                        "aucun" | "none" => BotPattern::None,
                        other => {
                            bail!(
                                "--bot : « {other} » inconnu ; valeurs : carre, pilote, voiture, aucun"
                            )
                        }
                    };
                }
                "--protocol-version" => {
                    options.protocol_version = number("--protocol-version", args.next())?;
                }
                "--token" => options.token = Some(value("--token", args.next())?),
                "--password" => options.password = Some(value("--password", args.next())?),
                "--connect-token" => {
                    let hex = value("--connect-token", args.next())?;
                    let bytes: Option<Vec<u8>> = (0..hex.len())
                        .step_by(2)
                        .map(|i| {
                            hex.get(i..i + 2)
                                .and_then(|b| u8::from_str_radix(b, 16).ok())
                        })
                        .collect();
                    options.connect_token = Some(bytes.filter(|b| !b.is_empty()).context(
                        "--connect-token attend le jeton en hexadécimal (champ « token » de admin_connect_token)",
                    )?);
                }
                "--seconds" => options.seconds = Some(number("--seconds", args.next())?),
                "--headless" => options.headless = true,
                "--screenshot" => {
                    options.screenshot = Some(value("--screenshot", args.next())?.into());
                }
                "--assets" => assets = Some(value("--assets", args.next())?.into()),
                "--filter" => filter = Some(value("--filter", args.next())?.parse()?),
                "--title" => options.title = Some(value("--title", args.next())?),
                "--no-vsync" => options.vsync = false,
                "--resource-cache" => {
                    options.resource_cache = Some(value("--resource-cache", args.next())?.into());
                }
                "--view-height" => options.view_height = number("--view-height", args.next())?,
                "--size" => {
                    let text = value("--size", args.next())?;
                    options.size = text
                        .split_once('x')
                        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                        .filter(|(w, h)| (64..=16_384).contains(w) && (64..=16_384).contains(h))
                        .with_context(|| format!("--size : « {text} » invalide (ex. 1920x1080)"))?;
                }
                "--position" => {
                    let text = value("--position", args.next())?;
                    options.position = Some(parse_position(&text)?);
                }
                "--project" => {
                    let path = PathBuf::from(value("--project", args.next())?);
                    let path = crate::game::project_file(&path)?;
                    let project =
                        se_build::ProjectFile::load(&path).map_err(anyhow::Error::from)?;
                    let dir = path.parent().unwrap_or(std::path::Path::new("."));
                    options.assets = project.assets_dir(dir);
                    options.filter = project.filter.parse()?;
                    options.project = Some(project);
                    options.project_file = Some(path);
                }
                "--car" => options.car.car = value("--car", args.next())?,
                "--color" => options.car.color = value("--color", args.next())?,
                "--hosted" => options.hosted = true,
                "--invite" => {
                    options.invite = Some(value("--invite", args.next())?.parse()?);
                }
                "--open-invite" => options.open_invite = true,
                "--hide-address" => options.hide_address = true,
                "--fullscreen" => options.fullscreen = true,
                "--logic-cost" => {
                    let ms: f64 = number("--logic-cost", args.next())?;
                    options.logic_cost = Duration::from_secs_f64((ms / 1000.0).clamp(0.0, 1.0));
                }
                "--quality" => {
                    let text = value("--quality", args.next())?;
                    options.quality =
                        Some(se_ecs::RenderQuality::parse(&text).with_context(|| {
                            format!(
                                "--quality : « {text} » inconnu ; valeurs : {}",
                                se_ecs::RenderQuality::NAMES
                            )
                        })?);
                }
                "--admin-token" => options.admin_token = Some(value("--admin-token", args.next())?),
                "--mods-url" => options.mods_url = Some(value("--mods-url", args.next())?),
                other => bail!(
                    "option « {other} » inconnue en mode multijoueur ; options : {NET_OPTIONS}"
                ),
            }
        }
        if options.invite.is_some() {
            // L'invitation tient l'adresse, sur cet ordinateur.
            server.get_or_insert(options.server);
        }
        options.server = server.context("--connect IP:PORT est obligatoire en mode multijoueur")?;
        // Un choix explicite passe avant les images et le filtre du projet.
        options.assets = assets.unwrap_or(options.assets);
        options.filter = filter.unwrap_or(options.filter);
        Ok(options)
    }

    fn client_options(&self) -> ClientOptions {
        let mut options = ClientOptions::new(self.server, self.name.clone());
        options.lag = self.lag;
        options.smoothing = self.smoothing;
        options.protocol_version = self.protocol_version;
        options.session_token = self.token.clone();
        options.password = self.password.clone();
        options.mods.clone_from(&self.mods);
        options.connect_token = self.connect_token.clone();
        options
    }

    /// Phase 215 : de quoi ouvrir la partie à des amis, ou la reprendre.
    fn friends_setup(&self) -> crate::friends::FriendsSetup {
        let game = self.project.clone().map(|project| crate::game::GameSource {
            scene: self.assets.join(&project.start_scene),
            project,
            assets: self.assets.clone(),
            origin: String::new(),
            mods: None,
        });
        crate::friends::FriendsSetup {
            user_dir: (self.user_dir.clone())
                .unwrap_or_else(|| crate::friends::user_dir(game.as_ref())),
            game,
            name: self.name.clone(),
            server: self.server_program.clone(),
            hide_address: self.hide_address,
        }
    }

    /// Phase 88 : télécharge les mods du serveur (`--mods-url`) dans `cache` et les
    /// annonce au handshake. Renvoie les lignes à afficher.
    ///
    /// # Errors
    /// Liste illisible, téléchargement impossible, empreinte ou signature fausse.
    pub fn download_server_mods(&mut self, cache: &std::path::Path) -> Result<Vec<String>> {
        let Some(url) = &self.mods_url else {
            return Ok(Vec::new());
        };
        let url = &public_mods_url(url, self.server);
        let (mods, lines) = crate::mods_fetch::fetch(url, cache, &mut |_, _| ())?;
        self.mods = mods;
        Ok(lines)
    }
}

/// Un script a ouvert un écran, ou la scène porte un écran posé dans le monde.
fn has_screens(world: &mut se_ecs::world::World) -> bool {
    world
        .get_non_send::<se_ui::UiFlow>()
        .is_some_and(|flow| flow.current().is_some())
        || world
            .query::<&se_ecs::WorldPanel>()
            .iter(world)
            .next()
            .is_some()
}

/// Écran ouvert, rempli ou fermé par un script du serveur.
fn obey_screen_order(world: &mut se_ecs::world::World, order: &serde_json::Value) {
    let done = match world.get_non_send_mut::<se_ui::UiFlow>() {
        Some(mut flow) => se_ui::orders::obey(&mut flow, order).unwrap_or(Ok(())),
        None => Err("ce jeu n'a pas d'écran (dossier assets/ui)".to_owned()),
    };
    if let Err(e) = done {
        eprintln!("écran demandé par le serveur : {e}");
    }
}

/// Scripts client des ressources du serveur (phase 11).
pub struct NetScripts {
    /// Ressources reçues (cache local).
    pub resources: ClientResources,
    /// Hôte des scripts `client/` + `shared/`, exécutés sur le monde miroir.
    pub host: ScriptHost,
    accumulator: Duration,
    /// Dernier message du journal déjà montré.
    shown_log: u64,
}

impl NetScripts {
    fn new(cache: PathBuf, engine: &Engine) -> Result<Self> {
        let resources = ClientResources::new(&cache)?;
        let mut host = ScriptHost::new(cache, engine.registry.clone())?;
        resources.install_filter(&mut host);
        Ok(Self {
            resources,
            host,
            accumulator: Duration::ZERO,
            shown_log: 0,
        })
    }

    /// Applique les paquets reçus puis fait tourner les scripts à pas fixe (20 Hz).
    fn frame(&mut self, net: &mut NetClient, world: &mut se_ecs::world::World, dt: Duration) {
        for value in net.drain_resources() {
            let result = serde_json::from_value::<ResourceBundle>(value)
                .map_err(|e| format!("paquet de ressource illisible : {e}"))
                .and_then(|bundle| {
                    self.resources
                        .apply(&bundle, &mut self.host)
                        .map_err(|e| e.to_string())
                });
            match result {
                Ok(report) if report.reloaded.is_empty() && !report.unloaded.is_empty() => {
                    println!("ressource « {} » arrêtée par le serveur", report.resource);
                }
                Ok(report) => println!("{}", report.summary("reçue")),
                Err(e) => eprintln!("ressources : {e}"),
            }
        }
        // Phase 136 : messages des scripts du serveur, pour net.on.
        for payload in net.drain_extensions_of(se_script_api::net::SCRIPT_MESSAGE_KIND) {
            if se_ui::orders::is_order(&payload) {
                obey_screen_order(world, &payload);
            } else if let Err(e) = se_script_api::receive(world, &payload, None) {
                eprintln!("message du serveur ignoré : {e}");
            }
        }
        let step = Duration::from_secs_f64(1.0 / se_core::DEFAULT_TICK_RATE);
        self.accumulator += dt;
        let mut ticks = 0;
        while self.accumulator >= step && ticks < 5 {
            self.accumulator -= step;
            se_script_api::ui::report_pending(world);
            self.host.run_tick(world, step.as_secs_f32());
            se_script_api::camera_step(world, step.as_secs_f32());
            se_script_api::cine_step(world, step.as_secs_f32());
            se_script_api::ui::subtitles_step(world, step.as_secs_f32());
            ticks += 1;
        }
        if let Some(mut outbox) = world.get_resource_mut::<se_script_api::NetOutbox>() {
            for message in outbox.0.drain(..) {
                net.send_extension(se_script_api::net::SCRIPT_MESSAGE_KIND, message.payload);
            }
        }
        if ticks == 5 {
            self.accumulator = Duration::ZERO;
        }
        self.tell(net, world);
    }

    /// Messages des scripts dans la console du joueur ; les erreurs partent aussi au serveur, où
    /// le créateur les lit (`get_logs`).
    fn tell(&mut self, net: &mut NetClient, world: &mut se_ecs::world::World) {
        for log in self.host.logs.since(self.shown_log) {
            self.shown_log = log.seq;
            println!("{log}");
            if log.level != se_script::LogLevel::Error {
                continue;
            }
            net.send_extension(
                se_script_api::net::SCRIPT_ERROR_KIND,
                serde_json::json!({ "file": log.file, "line": log.line, "message": log.message }),
            );
            let line = log.line.map_or(String::new(), |l| format!(":{l}"));
            let error = format!("{}{line} : {}", log.file, log.message);
            player_data::script_error(world, &error);
        }
    }
}

/// Session de jeu en réseau : client + monde miroir pour le rendu.
pub struct NetSession {
    /// Client réseau.
    pub net: NetClient,
    /// Monde miroir (jamais « tické » par la logique de jeu ; seuls les scripts client y
    /// écrivent leurs entités locales).
    pub engine: Engine,
    /// Scripts client reçus du serveur.
    pub scripts: NetScripts,
    options: NetOptions,
    started: Instant,
    last_state: ClientState,
    wind: crate::wind_sound::WindVoices,
    last_notice: Option<(bool, u32)>,
    /// Phase 36 : chat reçu (journal, bulles) et voix mixée.
    pub chat: ChatOverlay,
    /// Micro du joueur : sa voix vers le serveur.
    pub voice: VoiceTalk,
    /// Caméra 3D locale qui suit le joueur (monde 3D seulement).
    camera3d: Option<Entity>,
    /// Véhicule conduit (phase 30) : prédiction et réconciliation lissée, habillage des
    /// véhicules distants.
    pub vehicles: se_vehicle::VehicleClient,
    /// Phase 119 : morceaux et corps mous du serveur.
    destruction: se_destruction::DestructionReceiver,
    /// Phase 161 : lacs, cuves et eau qui coule du serveur.
    water: se_liquid::stream::FlowReceiver,
    /// Sables, neiges et boues (phase 176).
    loose: se_grains::stream::GroundReceiver,
    /// Ville vivante (phase 65) : décor, caméra, achats.
    pub city: CityView,
    /// Jeu de voiture (phase 171) : route, écrans, caméra.
    pub race: RaceView,
    /// Caméra du joueur (`PlayerCamera`), hors ville et hors course.
    pub view: NetCamera,
    /// L'image va à un écran, pas à un casque : la caméra du joueur sert.
    on_screen: bool,
    /// Phase 141 : portes, objets et tirs affichés avant la réponse du serveur.
    pub actions: se_action::ActionClient,
    /// Obstacles prêtés à la prédiction du joueur (phase 115).
    walk: se_walk::ClientCharacters,
    /// Phase 130 : chocs, frottements et pas envoyés par le serveur.
    world_sounds: se_audio::contact::WorldSoundFeed,
    spatial: se_audio::SpatialAudio,
    /// Problèmes de son déjà écrits.
    audio_warnings: std::collections::BTreeSet<String>,
    /// Phase 164 : accord du joueur, dans une fenêtre seulement.
    pub player: Option<PlayerScreens>,
    /// Joueurs de la partie, même loin.
    pub roster: se_net::roster::Roster,
    /// Phase 215 : amis invités, ou hôte rejoint par un code.
    pub friends: Friends,
    /// Mods du serveur encore attendus : la connexion ne part qu'après.
    fetching: Option<ModsFetch>,
}

/// Position de la caméra 3D par rapport au joueur (m) : derrière (+Z) et au-dessus.
pub const FOLLOW_OFFSET: Vec3 = Vec3::new(0.0, 7.0, 11.0);
/// La même, à bord d'un vaisseau.
const ABOARD_OFFSET: Vec3 = Vec3::new(0.0, 1.75, 1.5);

impl NetSession {
    /// Connexion au serveur.
    ///
    /// # Errors
    /// Socket impossible à ouvrir.
    pub fn new(mut options: NetOptions) -> Result<Self> {
        for line in options.download_server_mods(Path::new(MODS_CACHE))? {
            println!("{line}");
        }
        Self::connect(options)
    }

    /// Ligne que le joueur est en train d'écrire : chat, ou champ d'un écran.
    fn typed_line(&self) -> Option<TypedLine> {
        (self.chat.typed_line()).or_else(|| GameUi::typed_line(&self.engine.world))
    }

    /// Pour une fenêtre : les mods du serveur se téléchargent derrière l'écran de chargement, et
    /// la connexion part quand ils sont là.
    ///
    /// # Errors
    /// Comme [`Self::new`].
    pub fn behind_screen(options: NetOptions) -> Result<Self> {
        let mut session = Self::connect(options)?;
        session.fetch_mods()?;
        Ok(session)
    }

    fn fetch_mods(&mut self) -> Result<()> {
        if let Some(url) = &self.options.mods_url {
            let url = public_mods_url(url, self.options.server);
            self.fetching = Some(ModsFetch::start(url, Path::new(MODS_CACHE))?);
        }
        Ok(())
    }

    /// Les mods du serveur sont encore attendus. Quand ils arrivent, la connexion part.
    fn waits_for_mods(&mut self) -> bool {
        let Some(fetch) = &mut self.fetching else {
            return false;
        };
        let Some((mods, lines)) = fetch.poll() else {
            return true;
        };
        for line in lines {
            println!("{line}");
        }
        self.fetching = None;
        self.options.mods = mods;
        if let Err(e) = self.reconnect() {
            eprintln!("connexion au serveur : {e:#}");
        }
        false
    }

    fn connect(mut options: NetOptions) -> Result<Self> {
        let setup = options.friends_setup();
        let friends = match options.invite {
            Some(invitation) => {
                let friends = Friends::join(setup, invitation)?;
                options.server = friends.address();
                options.token = options.token.or_else(|| friends.known_token());
                friends
            }
            None => Friends::new(setup, options.server, options.hosted),
        };
        let mut net = NetClient::connect(options.client_options())?;
        let walk = se_walk::ClientCharacters::new();
        net.set_walker(walk.walker());
        println!(
            "{ENGINE_NAME} — connexion à {} en tant que « {} » (protocole {}{})",
            options.server,
            options.name,
            options.protocol_version,
            if options.lag.is_none() {
                String::new()
            } else {
                format!(
                    ", latence simulée {} ms ±{} ms, pertes {:.0} %",
                    options.lag.latency.as_millis(),
                    options.lag.jitter.as_millis(),
                    options.lag.loss * 100.0
                )
            }
        );
        let mut engine = Engine::new(se_core::DEFAULT_TICK_RATE)?;
        register_script_component(&mut engine.registry)?;
        // Phase 31 : composants d'animation répliqués (interactions, émotes, graphes).
        se_anim::register_anim_components(&mut engine.registry)?;
        engine
            .world
            .insert_resource(se_anim::AnimAssets::new(options.assets.clone()));
        se_vehicle::register_vehicle_components(&mut engine.registry)?;
        // Phase 114 : obstacles et terrain du serveur, dans un monde physique miroir.
        se_physics::register_physics3d_components(&mut engine.registry)?;
        se_physics::register_physics_components(&mut engine.registry)?;
        se_destruction::register_destruction_components(&mut engine.registry)?;
        se_detail::install_detail(&mut engine);
        se_terrain::register_terrain_components(&mut engine.registry)?;
        engine
            .world
            .insert_resource(se_terrain::TerrainSolids::new(options.assets.clone()));
        engine
            .world
            .insert_resource(se_physics::Physics3d::default());
        se_space::register_space_components(&mut engine.registry)?;
        // Pieds et corps qui tombent : le sol reçu du serveur, pas un plan à hauteur du modèle.
        engine
            .world
            .insert_resource(se_anim::GroundProvider(se_physics::ground_height_3d));
        // Phase 158 : le même vent que le serveur, sans pousser les objets reçus.
        engine.world.insert_resource(se_wind::WindConfig {
            trust_marks: true,
            ..se_wind::WindConfig::default()
        });
        se_script_api::install_world(&mut engine.world, &mut engine.registry)?;
        engine.world.insert_resource(se_script_api::NetRole::Client);
        engine
            .world
            .insert_resource(se_liquid::LiquidDetail::default());
        se_script_api::start_cinematics(&mut engine.world, &engine.registry, &options.assets);
        // Phase 84 : mains des joueurs VR et objets tenus.
        se_xr::register_xr_components(&mut engine.registry)?;
        // Phase 171 : jeu de voiture construit ici d'après les réglages du serveur.
        se_race::state::register_race_components(&mut engine.registry)?;
        se_audio::register_audio_components(&mut engine.registry)?;
        // Personnages modulaires, tissus et sprites animés posés dans la scène du serveur.
        se_character::register_character_components(&mut engine.registry)?;
        engine
            .world
            .insert_non_send(crate::cloth_view::ClothSystem::new(options.assets.clone()));
        se_pixel::register_pixel_components(&mut engine.registry)?;
        engine
            .world
            .insert_resource(se_pixel::AnimLibrary::new(options.assets.clone()));
        // Phase 141 : portes, objets et armes, pour prédire les gestes du joueur.
        se_action::register_action_components(&mut engine.registry)?;
        let cache = options.resource_cache.clone().unwrap_or_else(|| {
            // Un jeu exporté n'écrit rien dans son propre dossier : il peut être en lecture seule
            // (« Program Files »), et l'on doit pouvoir le donner tel quel.
            let player = crate::game::GameSource::pak_next_to_exe()
                .is_some()
                .then(|| options.friends_setup().user_dir);
            scripts_cache(player, &options.name)
        });
        let scripts = NetScripts::new(cache, &engine)?;
        if let Some(error) = crate::accessibility::load(&mut engine.world, &options.assets) {
            eprintln!("{error}");
        }
        // Écrans du projet, pour les scripts client (`ui.open`).
        let (_, messages) = crate::game_ui::insert_flow(&mut engine.world, &options.assets, None);
        for message in messages {
            println!("{message}");
        }
        for message in crate::friends::add_pause(&mut engine.world) {
            println!("{message}");
        }
        let chat = ChatOverlay::new(options.assets.clone());
        let city = CityView::new(options.assets.clone(), options.quality);
        let mut race = RaceView::new(options.assets.clone(), options.quality);
        race.choice.clone_from(&options.car);
        Ok(Self {
            chat,
            voice: VoiceTalk::default(),
            city,
            race,
            view: NetCamera::default(),
            on_screen: false,
            walk,
            world_sounds: se_audio::contact::WorldSoundFeed::default(),
            spatial: se_audio::SpatialAudio::new(),
            audio_warnings: std::collections::BTreeSet::new(),
            player: None,
            roster: se_net::roster::Roster::default(),
            fetching: None,
            friends,
            net,
            engine,
            scripts,
            options,
            started: Instant::now(),
            last_state: ClientState::Connecting,
            wind: crate::wind_sound::WindVoices::default(),
            last_notice: None,
            camera3d: None,
            vehicles: se_vehicle::VehicleClient::new(),
            destruction: se_destruction::DestructionReceiver::default(),
            water: se_liquid::stream::FlowReceiver::default(),
            loose: se_grains::stream::GroundReceiver::default(),
            actions: se_action::ActionClient::new(),
        })
    }

    /// Phase 164 : ouvre l'accord du joueur de ce PC, le même qu'en solo. `true` : la question
    /// n'a jamais été posée, l'écran doit s'ouvrir. Rien pour un robot ni un jeu sans projet.
    pub fn open_player(&mut self, user_dir: &Path) -> bool {
        let Some(project) = &self.options.project else {
            return false;
        };
        if self.options.bot != BotPattern::None {
            return false;
        }
        let world = &mut self.engine.world;
        let (player, messages) = player_data::open_online(world, project, user_dir);
        for message in messages {
            println!("données du joueur : {message}");
        }
        let ask = player.must_ask(world);
        self.player = Some(player);
        ask
    }

    /// Relit les choix faits au menu (voiture, couleur, options) et garde les suivants dans
    /// `user_dir`. `--car` et `--color` passent avant.
    pub fn open_choices(&mut self, user_dir: &Path) {
        let world = &mut self.engine.world;
        if let Some(line) = crate::menu_memory::open(world, user_dir) {
            println!("{line}");
        }
        if self.race.choice.is_empty() {
            self.race.choice = se_race::ui::chosen(world);
        }
        if self.options.hosted {
            crate::online_menu::show_lan(world, self.options.server.port());
        }
    }

    /// Où en est l'entrée sur le serveur, pour l'écran de chargement.
    pub(crate) fn arrival(&self) -> Online {
        let address = self.options.server.to_string();
        match self.fetching.as_ref().map(ModsFetch::state) {
            Some(FetchState::Running(bytes)) => return Online::Downloading(*bytes),
            Some(FetchState::Failed { cut, detail }) => {
                return Online::Failed(Failure {
                    step: steps::DOWNLOAD.to_owned(),
                    kind: if *cut {
                        FailureKind::Cut
                    } else {
                        FailureKind::Unreachable { address }
                    },
                    detail: detail.clone(),
                    can_continue: false,
                    can_menu: self.has_menu(),
                });
            }
            None => {}
        }
        let failed = |kind, detail: &str| {
            Online::Failed(Failure {
                step: steps::CONNECT.to_owned(),
                kind,
                detail: detail.to_owned(),
                can_continue: false,
                can_menu: self.has_menu(),
            })
        };
        if let Some(reason) = self.friends.failure() {
            return failed(FailureKind::Other, &reason);
        }
        match self.net.state() {
            // Une réponse tardive reste acceptée : la connexion continue derrière le message.
            ClientState::Connecting if self.net.connect_attempts() < SILENT_ATTEMPTS => {
                Online::Connecting
            }
            ClientState::Connecting => failed(
                FailureKind::Unreachable { address },
                &format!("{} tentatives sans réponse", self.net.connect_attempts()),
            ),
            ClientState::Rejected(message) => failed(FailureKind::Other, message),
            ClientState::Reconnecting(reason) => failed(FailureKind::Cut, reason),
            ClientState::Disconnected(reason) if self.net.player().is_none() => {
                failed(FailureKind::Unreachable { address }, reason)
            }
            ClientState::Disconnected(reason) => failed(FailureKind::Cut, reason),
            ClientState::Connected if self.net.display_tick().is_none() || self.race.building() => {
                Online::Receiving
            }
            ClientState::Connected => Online::Here,
        }
    }

    /// Nouvelle connexion au même serveur : le joueur a demandé « Réessayer ».
    fn reconnect(&mut self) -> Result<()> {
        if let Some(fetch) = &mut self.fetching {
            return fetch.again(false);
        }
        self.net.disconnect();
        self.net = NetClient::connect(self.options.client_options())?;
        self.net.set_walker(self.walk.walker());
        self.last_state = ClientState::Connecting;
        Ok(())
    }

    /// Le jeu a un menu en solo où revenir.
    fn has_menu(&self) -> bool {
        self.options
            .project
            .as_ref()
            .and_then(|p| p.multiplayer.as_ref())
            .is_some_and(se_build::MultiplayerSettings::opens_alone)
    }

    /// Suit les écrans de l'accord du joueur.
    pub fn follow_player(&mut self, events: &[se_ui::FlowEvent]) {
        let Some(player) = &mut self.player else {
            return;
        };
        let world = &mut self.engine.world;
        for line in player.frame(world, &self.engine.registry, events) {
            println!("{line}");
        }
    }

    /// Une image : réseau + miroir. `keys` = entrée clavier (ignorée en mode bot).
    pub fn frame(&mut self, dt: Duration, keys: MoveInput) {
        let input = match self.options.bot {
            BotPattern::None => keys,
            BotPattern::Pilot => {
                self.race
                    .autopilot(&self.net, &self.vehicles, &mut self.engine.world, dt)
            }
            bot => bot.input(self.started.elapsed().as_secs_f32()),
        };
        self.on_screen = true;
        let mut input = self.race.input(self.city.input(input));
        // À pied, « avancer » va où regarde la caméra ; un robot suit les axes du monde.
        if self.options.bot == BotPattern::None
            && let Some(yaw) = self.view.heading()
        {
            input = input.facing(yaw);
        }
        self.advance(dt, input);
    }

    /// Heure du jeu en ligne : celle du tick affiché. Aucun tick ne tourne ici, or les effets
    /// (feu, fumée, particules, débris) vivent à cette heure, et ceux qui apparaissent la notent.
    fn keep_time(&mut self) {
        let Some(tick) = self.net.display_tick() else {
            return;
        };
        let (rate, world) = (self.net.tick_rate(), &mut self.engine.world);
        world.insert_resource(se_core::Tick(tick.max(0.0) as u64));
        world.insert_resource(se_core::FixedStep((1.0 / rate) as f32));
        world.insert_resource(crate::flag_view::DisplayClock(tick / rate));
        world.insert_resource(se_ecs::ShownTick(tick));
        // La voiture conduite est montrée en avance sur les autres.
        let own = self
            .net
            .control()
            .and_then(|c| self.net.mirror_entity(c.state.net_id))
            .zip(self.net.predicted_tick());
        match own {
            Some((entity, now)) => world.insert_resource(crate::damage_view::OwnCar {
                entity,
                ahead: ((now - tick) / rate).max(0.0),
            }),
            None => {
                world.remove_resource::<crate::damage_view::OwnCar>();
            }
        }
    }

    /// Une image avec une entrée déjà dans les axes du monde (casque VR : la direction vient
    /// du regard, pas de la caméra de rue).
    pub fn advance(&mut self, dt: Duration, input: MoveInput) {
        if self.waits_for_mods() {
            return;
        }
        // Phase 115 : la prédiction du joueur se heurte aux obstacles du monde miroir.
        self.walk
            .lend(&mut self.engine.world, self.net.mirror_entities());
        self.friends.step(&mut self.net);
        self.options.server = self.friends.address();
        for line in self.friends.messages.drain(..) {
            println!("{line}");
        }
        self.net.update(dt, input);
        self.walk.take_back(&mut self.engine.world);
        let own = self.own_vehicle().map(|(e, _)| e);
        se_vehicle::foresee_horn(&mut self.engine.world, own, input.horn);
        for message in self.net.drain_extensions_of(se_net::roster::ROSTER_KIND) {
            if let Err(e) = self.roster.receive(message) {
                eprintln!("liste des joueurs ignorée : {e}");
            }
        }
        if let Err(e) = self.city.receive(&mut self.net, &mut self.engine) {
            eprintln!("ville : {e:#}");
        }
        if let Err(e) = self.race.receive(&mut self.net, &mut self.engine) {
            eprintln!("jeu de voiture : {e:#}");
        }
        // Même monde physique que le serveur (phase 114) : décor, terrain, obstacles reçus.
        if self.race.building() {
            self.vehicles.pause();
        } else {
            let ground = self.vehicles.ground(&self.net, &self.engine.world);
            self.vehicles.update(&self.net, &ground, dt.as_secs_f32());
        }
        self.keep_time();
        self.net
            .sync_world(&mut self.engine.world, &self.engine.registry);
        // Phase 170 : vaisseaux sur leur trajectoire exacte, avec leurs pièces.
        if let Some(tick) = self.net.display_tick() {
            se_space::view::follow_tracks(&mut self.engine.world, tick);
            self.engine
                .world
                .insert_resource(crate::space_view::ShownTick(tick));
            crate::machine_view::turn_carried(&mut self.engine.world);
        }
        self.vehicles
            .sync_world(&self.net, &mut self.engine.world, dt.as_secs_f32());
        crate::player_hud::online(
            &mut self.engine.world,
            &self.net,
            &self.vehicles,
            &self.roster,
        );
        se_vehicle::wake::update(&mut self.engine.world, dt.as_secs_f32());
        self.destruction
            .update(&mut self.net, &mut self.engine.world, dt.as_secs_f32());
        if let Some(tick) = self.net.display_tick() {
            let now = tick / self.net.tick_rate();
            self.engine
                .world
                .insert_resource(se_liquid::WaterClock(now));
        }
        self.water
            .update(&mut self.net, &mut self.engine.world, dt.as_secs_f32());
        // Phase 141 : gestes en cours, par-dessus l'état du serveur et avant le miroir physique.
        let me = self.net.player().and_then(|id| self.net.mirror_entity(id));
        self.actions.hands =
            me.is_some_and(|me| se_anim::hand_place(&self.engine.world, me, true).is_some());
        self.actions
            .apply(&mut self.net, &mut self.engine.world, dt.as_secs_f32());
        for refusal in self.actions.drain_refusals() {
            let reason = refusal.reason.unwrap_or_default();
            eprintln!("{} : refusé, {reason}", refusal.action.name());
        }
        se_terrain::terrain_solids_system(&mut self.engine.world);
        self.loose.update(&mut self.net, &mut self.engine.world);
        se_walk::ClientCharacters::mirror(&mut self.engine.world);
        se_wind::refresh_field(&mut self.engine.world);
        self.scripts
            .frame(&mut self.net, &mut self.engine.world, dt);
        se_pixel::animate_sprites_by(&mut self.engine.world, dt.as_secs_f32());
        self.chat.receive(&mut self.net, dt.as_secs_f64());
        for message in self
            .net
            .drain_extensions_of(se_audio::contact::WORLD_SOUND_KIND)
        {
            if let Err(e) = self.world_sounds.receive(message) {
                eprintln!("message du serveur ignoré : {e}");
            }
        }
        self.world_sounds.release(
            &mut self.engine.world,
            self.net.display_tick(),
            dt.as_secs_f32(),
        );
        self.update_3d(dt);
        let notice = self
            .net
            .update_notice()
            .map(|n| (n.restarting, n.seconds_left().ceil() as u32));
        if notice != self.last_notice {
            if let Some(n) = self.net.update_notice() {
                println!("{}", n.text());
            }
            self.last_notice = notice;
        }
        if self.net.state() != &self.last_state {
            self.last_state = self.net.state().clone();
            match &self.last_state {
                // Le jeton de session n'est jamais affiché : il suffit pour prendre la place du
                // joueur, et une console se copie ou se filme.
                ClientState::Connected => println!(
                    "connecté : entité {}{}",
                    self.net.player().unwrap_or_default(),
                    if self.net.reconnects() > 0 {
                        format!(" (reconnexion n° {})", self.net.reconnects())
                    } else {
                        String::new()
                    }
                ),
                ClientState::Rejected(message) => eprintln!("REFUS DU SERVEUR : {message}"),
                ClientState::Disconnected(reason) => eprintln!("{reason}"),
                ClientState::Reconnecting(reason) => {
                    eprintln!("{reason} — reconnexion automatique…");
                }
                ClientState::Connecting => {}
            }
        }
    }

    /// Véhicule conduit par ce joueur, et son état prédit.
    fn own_vehicle(&self) -> Option<(se_ecs::entity::Entity, se_vehicle::VehicleState)> {
        let state = self.vehicles.predicted_state()?;
        let own = self.net.control()?.state.net_id;
        Some((self.net.mirror_entity(own)?, state))
    }

    /// Joue la voix reçue et les sons du monde (`audio` est créé au premier son).
    pub fn play_audio(&mut self, audio: &mut Option<se_audio::AudioEngine>, dt: Duration) {
        let voice = self.chat.voice_samples(dt.as_secs_f64());
        let own = self.own_vehicle();
        let world = &mut self.engine.world;
        se_vehicle::update_vehicle_sounds(world, dt.as_secs_f32(), own);
        let spatial = crate::game_io::has_spatial_audio(world) || self.spatial.has_voices();
        if audio.is_none() {
            if voice.is_empty() && !spatial {
                return;
            }
            *audio = se_audio::AudioEngine::new_or_silent().ok();
        }
        let Some(audio) = audio else {
            return;
        };
        if !voice.is_empty() {
            // Carte son saturée : le bloc de voix est perdu, le suivant repart.
            let _ = audio.stream_pcm(se_audio::Bus::Voice, &voice, se_voice::SAMPLE_RATE);
        }
        let step = dt.as_secs_f32().min(0.25);
        let warnings = if spatial {
            let assets = &self.options.assets;
            self.spatial.sync(world, audio, assets, step).warnings
        } else {
            // Mixage et musique demandés par un script, dans une scène sans source sonore.
            self.spatial.sync_mix(world, audio, step)
        };
        for warning in warnings {
            if self.audio_warnings.insert(warning.clone()) {
                eprintln!("son : {warning}");
            }
        }
    }

    /// Envoie la voix du joueur tant qu'il le demande, selon son réglage audio.
    pub fn talk(&mut self, input: TalkInput, dt: Duration) {
        let flow = self.engine.world.get_non_send::<se_ui::UiFlow>();
        self.voice.mode = match flow.and_then(|flow| flow.stored(VOICE_MODE_SETTING)) {
            Some(se_ui::UiValue::Text(text)) => TalkMode::from_setting(text),
            _ => TalkMode::default(),
        };
        self.voice.frame(&mut self.net, input, dt.as_secs_f32());
    }

    /// Fait entendre le vent du lieu (phase 158 ; `audio` est créé au premier souffle).
    pub fn play_wind(&mut self, audio: &mut Option<se_audio::AudioEngine>) {
        if !self.wind.listen(&mut self.engine.world) {
            return;
        }
        if audio.is_none() {
            *audio = se_audio::AudioEngine::new_or_silent().ok();
        }
        if let Some(audio) = audio {
            // Carte son saturée : le vent réessaie à l'image suivante.
            let _ = self.wind.play(audio);
        }
    }

    /// Monde 3D : le temps des animations avance localement (le serveur n'envoie que le clip)
    /// et une caméra locale suit le joueur.
    fn update_3d(&mut self, dt: Duration) {
        // Animation avancée : horloge des interactions = tick serveur affiché.
        se_anim::advance_local(
            &mut self.engine.world,
            dt.as_secs_f32(),
            self.net.display_tick(),
        );
        // Phase 79 : Allure du joueur local prédit (même recherche que le serveur).
        if let (Some(id), Some(now)) = (self.net.player(), self.net.predicted_tick())
            && let (Some(entity), Some(pose)) =
                (self.net.mirror_entity(id), self.net.display_pose(id))
        {
            let p = pose.transform.translation;
            se_anim::predict_local(
                &mut self.engine.world,
                entity,
                Vec3::new(p.x, pose.height, -p.y),
                pose.transform.rotation.to_degrees(),
                now,
            );
        }
        let world = &mut self.engine.world;
        let mut animators = world.query::<&mut Animator>();
        for mut animator in animators.iter_mut(world) {
            animator.time += dt.as_secs_f32() * animator.speed;
        }
        // Phase 141 : la pose jugée par le serveur est celle qu'on voit.
        se_action::sync_clips(&self.net, world);
        let Some(player) = self.player_position_exact() else {
            return;
        };
        let vehicle_yaw = self
            .vehicles
            .display_transform(&self.net)
            .map(|t| t.rotation.y.to_radians());
        let server_time = self
            .net
            .display_tick()
            .map(|t| t / se_core::DEFAULT_TICK_RATE);
        let id = self.net.player();
        let body = (
            id.and_then(|id| self.net.mirror_entity(id)),
            vehicle_yaw.or_else(|| {
                let pose = self.net.display_pose(id?)?;
                Some(pose.transform.rotation)
            }),
        );
        let in_city =
            self.city
                .update(&mut self.engine, dt, server_time, player, vehicle_yaw, body);
        let world = &mut self.engine.world;
        let seen = net_camera::subject(&self.net, &self.vehicles, world);
        let car = seen.and_then(|s| s.0);
        let look = self.view.take_look();
        self.view.leave();
        let driving = seen.filter(|_| self.vehicles.vehicle().is_some());
        let in_race = self.race.update(world, dt, driving, look);
        let in_race = in_race.map(|pose| (pose, self.race.camera().clone()));
        // Phase 136 : un script client a pris la caméra en main (camera.place, camera.follow).
        let scripted = se_script_api::camera::is_scripted(world);
        // À bord d'un vaisseau, la caméra reste entre les parois.
        let aboard = se_space::cabin::bay_around(player).is_some();
        let pose = if in_city.is_some() || scripted || aboard {
            None
        } else if in_race.is_some() || self.race.active() || !self.on_screen {
            in_race
        } else {
            self.view.update(world, dt, seen, look)
        };
        let shown = pose.as_ref().map(|(pose, _)| pose);
        self.view.stage(world, shown, body.0, car);
        if scripted {
            return;
        }
        let (transform, camera) = in_city
            .or_else(|| pose.map(|(pose, settings)| pose.components(&settings)))
            .unwrap_or_else(|| {
                if aboard {
                    net_camera::fixed(player, ABOARD_OFFSET, Vec3::Y * 1.3, 0.05)
                } else {
                    net_camera::fixed(
                        player,
                        FOLLOW_OFFSET,
                        Vec3::Y,
                        se_ecs::Camera3d::default().near,
                    )
                }
            });
        match self.camera3d.and_then(|e| world.get_entity_mut(e).ok()) {
            Some(mut entity) => {
                entity.insert((transform, camera));
            }
            None => self.camera3d = Some(world.spawn((transform, camera)).id()),
        }
    }

    /// Effet immédiat d'une touche qui s'enfonce (les touches tenues vont dans l'entrée de
    /// déplacement, voir [`crate::net_input::move_input`]).
    pub fn key_pressed(&mut self, code: KeyCode) {
        match code {
            KeyCode::KeyQ => self.city.turn(1),
            KeyCode::KeyE if self.city.decor().is_some() => self.city.turn(-1),
            // Au volant, E est le palonnier ; à pied, il agit sur ce qui est à portée : porte,
            // objet à ramasser ou à prendre, objet porté à lâcher. L'effet se voit tout de
            // suite, le serveur décide.
            KeyCode::KeyE if self.vehicles.vehicle().is_none() => {
                self.actions.interact(&mut self.net, &mut self.engine.world);
            }
            // V change toujours de vue ; à bord d'un véhicule, C est déjà une commande (phares,
            // volets).
            KeyCode::KeyV => self.view.next_view(),
            KeyCode::KeyC if self.vehicles.vehicle().is_none() => self.view.next_view(),
            // Au volant, H klaxonne.
            KeyCode::KeyH if self.vehicles.vehicle().is_none() => self.city.toggle_help(),
            KeyCode::F9 => se_physics::CollisionView::toggle(&mut self.engine.world),
            KeyCode::F4 => se_vehicle::WheelView::toggle(&mut self.engine.world),
            KeyCode::KeyM => crate::city_view::toggle_map(&mut self.engine.world),
            KeyCode::Digit1 => self.city.buy(&mut self.net, 0),
            KeyCode::Digit2 => self.city.buy(&mut self.net, 1),
            KeyCode::Digit3 => self.city.buy(&mut self.net, 2),
            _ => {}
        }
    }

    /// Phase 141 : tire vers le pixel `cursor` d'une image de `size` pixels. Sans effet si le
    /// joueur n'a pas d'arme ou si elle n'est pas prête.
    pub fn shoot_at(&mut self, cursor: Vec2, size: Vec2, camera: &Camera2d) {
        let world = &mut self.engine.world;
        let Some(weapon) = self.actions.weapon(&self.net, world) else {
            return;
        };
        let aim = if let Some((eye, dir)) = crate::pick::camera_ray(world, cursor, size) {
            // La caméra est derrière le joueur : elle voit plus loin que l'arme ne porte.
            let range = weapon.range + FOLLOW_OFFSET.length();
            se_action::aim_point(&self.net, world, eye, dir, range)
        } else {
            let p = camera.screen_to_world(cursor, size);
            Some(Vec3::new(p.x, 0.0, -p.y))
        };
        if let Some(aim) = aim {
            // Arme pas encore prête : le bouton reste tenu, le tir part à la bonne image.
            let _ = self.actions.fire(&mut self.net, world, aim);
        }
    }

    /// Phase 169 : instruments de l'aéronef piloté par ce joueur.
    #[must_use]
    pub fn flight_labels(&self) -> Vec<se_ecs::UiLabel> {
        let own = self
            .vehicles
            .vehicle()
            .and_then(|id| self.net.mirror_entity(id));
        let ground = se_vehicle::WorldGround::new(&self.engine.world, own);
        self.vehicles.instrument_labels(&ground)
    }

    /// Phase 170 : vaisseau spatial que ce joueur pilote, d'après le serveur.
    #[must_use]
    pub fn piloted_ship(&self) -> Option<se_ecs::entity::Entity> {
        let ship = self.net.mirror_entity(self.net.control()?.state.net_id)?;
        self.engine.world.get::<se_space::Spaceship>(ship)?;
        Some(ship)
    }

    /// Ce que la touche F ferait ici avec un vaisseau spatial.
    pub(crate) fn ship_key(&mut self) -> Option<&'static str> {
        use se_space::helm::Use;
        let at = self.player_position_exact()?;
        let piloting = self.piloted_ship();
        let what = se_space::helm::use_key(&mut self.engine.world, piloting, at)?;
        Some(match what {
            Use::Board(_) => "Embarquer",
            Use::Take(_) => "Piloter",
            Use::Release(_) => "Quitter",
            Use::Leave(_) => "Débarquer",
        })
    }

    /// Phase 170 : aide du pilote et des passagers d'un vaisseau, en haut à gauche.
    #[must_use]
    pub fn ship_labels(&mut self) -> Vec<se_ecs::UiLabel> {
        let Some(key) = self.ship_key() else {
            return Vec::new();
        };
        let text = if self.piloted_ship().is_some() {
            "Espace : avancer   X : reculer   ZQSD, A, E : tourner   C : larguer un étage\n\
             O : orbite automatique   G : se poser tout seul   F : quitter les commandes"
                .to_owned()
        } else {
            format!("F : {}", key.to_lowercase())
        };
        vec![se_ecs::UiLabel {
            position: [40.0, 40.0],
            size: 20.0,
            role: "vaisseau".to_owned(),
            ..se_ecs::UiLabel::new(text)
        }]
    }

    /// Phase 141 : inventaire, munitions et marque de touche, en bas et au centre de l'écran.
    #[must_use]
    pub fn action_labels(&self) -> Vec<se_ecs::UiLabel> {
        let mut labels = Vec::new();
        let mut label = |role: &str, text: String, position: [f32; 2], size: f32| {
            labels.push(se_ecs::UiLabel {
                position,
                size,
                role: role.to_owned(),
                ..se_ecs::UiLabel::new(text)
            });
        };
        if let Some(weapon) = self.actions.weapon(&self.net, &self.engine.world) {
            label(
                "munitions",
                format!("{} balles", weapon.ammo),
                [40.0, 640.0],
                24.0,
            );
        }
        if let Some(shot) = self.actions.shots().next_back()
            && self.actions.hit_mark()
            && let Some(event) = &shot.event
        {
            let part = event.part.map_or("touché", se_net::BodyPart::label);
            label(
                "touche",
                format!("{part} −{:.0}", event.damage),
                [40.0, 600.0],
                28.0,
            );
        }
        if let Some(inventory) = self.actions.inventory() {
            let items: Vec<String> = inventory
                .totals()
                .iter()
                .map(|(item, count)| format!("{count} {item}"))
                .collect();
            if !items.is_empty() {
                label("inventaire", items.join(", "), [40.0, 676.0], 20.0);
            }
        }
        labels
    }

    /// Position 3D affichée du joueur local (`None` en 2D ou avant le premier instantané).
    #[must_use]
    pub fn player_position_3d(&self) -> Option<Vec3> {
        self.player_position_exact().map(|p| p.as_vec3())
    }

    /// Comme [`Self::player_position_3d`], sans arrondi loin du centre du monde.
    #[must_use]
    pub fn player_position_exact(&self) -> Option<DVec3> {
        // Au volant : la caméra suit le véhicule prédit.
        if let Some(shown) = self.vehicles.display_transform(&self.net) {
            return Some(shown.position());
        }
        let id = self.net.player()?;
        let remote = self.net.entities().get(&id)?;
        if !remote.components.contains_key(se_net::TRANSFORM3D) {
            return None;
        }
        Some(self.net.display_pose(id)?.feet())
    }

    /// `true` quand il faut quitter (durée écoulée).
    #[must_use]
    pub fn finished(&self) -> bool {
        self.options
            .seconds
            .is_some_and(|s| self.started.elapsed().as_secs_f64() >= s)
    }

    /// Position affichée du joueur local.
    #[must_use]
    pub fn player_position(&self) -> Option<Vec2> {
        let id = self.net.player()?;
        Some(self.net.display_transform(id)?.translation)
    }

    /// Titre de la fenêtre : celui du jeu (`--title`), avec l'état tant que la connexion n'est
    /// pas établie ; sans titre, le nom du moteur et les mesures du réseau.
    fn window_title(&self) -> String {
        match &self.options.title {
            Some(title) if matches!(self.net.state(), ClientState::Connected) => title.clone(),
            Some(title) => format!("{title} — {}", self.status()),
            None => format!("{ENGINE_NAME} — {}", self.status()),
        }
    }

    /// Texte d'état (titre de fenêtre, console).
    #[must_use]
    pub fn status(&self) -> String {
        if let Some(notice) = self.net.update_notice() {
            return notice.text();
        }
        // Pause, reprise chez un ami : l'adresse locale ne dirait rien au joueur.
        if self.options.invite.is_some() && !matches!(self.net.state(), ClientState::Connected) {
            return self.friends.status();
        }
        match self.net.state() {
            ClientState::Connecting => format!("connexion à {}…", self.options.server),
            ClientState::Connected => {
                let stats = self.net.stats();
                format!(
                    "{} | {} entités | RTT {:.0} ms | corrections {}",
                    self.options.name,
                    self.net.entities().len(),
                    self.net.rtt() * 1000.0,
                    stats.corrections
                )
            }
            ClientState::Rejected(message) => format!("REFUSÉ : {message}"),
            ClientState::Reconnecting(_) => {
                format!("connexion perdue — reconnexion à {}…", self.options.server)
            }
            ClientState::Disconnected(reason) => reason.clone(),
        }
    }

    /// Capture PNG centrée sur le joueur.
    ///
    /// # Errors
    /// Pas de GPU, image introuvable.
    pub fn screenshot(&mut self, path: &Path) -> Result<()> {
        let mut capturer = Capturer::new(self.options.assets.clone(), self.options.filter);
        // Phase 84 : les joueurs VR se voient aussi sur la capture.
        capturer.set_overlay(crate::vr::avatars::XrAvatars::default().models(
            &mut self.engine.world,
            None,
            0.0,
        ));
        let mut names = NameTags::new(self.options.assets.clone());
        let center = self.player_position().unwrap_or_default();
        let camera = Camera2d::new(center, self.options.view_height);
        names.update(
            &mut self.engine.world,
            &self.net,
            &self.roster,
            self.options.size,
            &camera,
            true,
        );
        capturer.set_names(names);
        crate::game_ui::apply_bindings(&mut self.engine.world, &self.engine.registry);
        let request = ScreenshotRequest {
            width: self.options.size.0,
            height: self.options.size.1,
            center: self.player_position().map(|p| p.to_array()),
            view_height: Some(self.options.view_height),
            eye: None,
            look_at: None,
        };
        let png = capturer
            .capture(&mut self.engine, &request)
            .map_err(anyhow::Error::msg)?;
        std::fs::write(path, png)
            .with_context(|| format!("écriture de « {} » impossible", path.display()))?;
        println!("capture : {}", path.display());
        Ok(())
    }

    fn exit_status(&self) -> Result<()> {
        match self.net.state() {
            ClientState::Rejected(message) => bail!("connexion refusée : {message}"),
            ClientState::Connecting => bail!(
                "serveur {} injoignable (aucune réponse) ; vérifie l'adresse, le port et que le serveur tourne",
                self.options.server
            ),
            _ => Ok(()),
        }
    }
}

/// Point d'entrée du mode multijoueur.
///
/// # Errors
/// Options invalides, refus du serveur, serveur injoignable, erreur de rendu.
pub fn run(args: Vec<String>) -> Result<()> {
    let options = NetOptions::parse(args)?;
    let name = format!("SimpleEngine — {}", options.name);
    if let Some(display) = VrDisplay::open(&options.vr, false, &name, &options.assets)? {
        return run_vr(options, display);
    }
    if options.headless {
        run_headless(options)
    } else {
        run_window(options)
    }
}

fn run_vr(options: NetOptions, display: VrDisplay) -> Result<()> {
    let vr = options.vr.clone();
    let screenshot = options.screenshot.clone();
    let mut host = NetVr::new(NetSession::new(options)?);
    display.run(&vr, &mut host)?;
    if let Some(path) = &screenshot {
        host.session.screenshot(path)?;
    }
    host.session.exit_status()
}

fn run_headless(options: NetOptions) -> Result<()> {
    let screenshot = options.screenshot.clone();
    let mut session = NetSession::new(options)?;
    let mut last = Instant::now();
    let mut report = Instant::now();
    let mut logic_times = Vec::new();
    loop {
        std::thread::sleep(Duration::from_millis(8));
        let now = Instant::now();
        session.frame(now - last, MoveInput::default());
        if session.options.seconds.is_some() {
            logic_times.push(now.elapsed().as_secs_f32());
        }
        last = now;
        if report.elapsed() >= Duration::from_secs(2) {
            println!("{}", session.status());
            report = Instant::now();
        }
        if matches!(session.net.state(), ClientState::Rejected(_)) || session.finished() {
            break;
        }
        if session.options.seconds.is_none()
            && matches!(session.net.state(), ClientState::Disconnected(_))
        {
            break;
        }
    }
    if let Some(report) = logic_report(&logic_times) {
        println!("{report}");
    }
    if let Some(path) = &screenshot {
        session.screenshot(path)?;
    }
    session.exit_status()
}

/// Tentatives sans réponse après lesquelles le serveur est dit injoignable.
const SILENT_ATTEMPTS: u32 = 3;

struct NetApp {
    session: NetSession,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    /// Reprise après une perte du GPU (phase 120).
    gpu: GpuRecovery,
    textures: SceneTextures,
    /// Rendu 2D avancé (tuiles, lumières, météo), créé quand la scène en a besoin.
    lit2d: Option<(se_render2d::Renderer2d, crate::view2d::Scene2d)>,
    models: SceneModels,
    update_screen: UpdateScreen,
    audio: Option<se_audio::AudioEngine>,
    /// Volumes de l'écran d'options déjà donnés à `audio`.
    volumes: Option<crate::player_options::Volumes>,
    window_choice: crate::player_options::WindowChoice,
    /// Phase 84 : joueurs VR à l'écran, messages « use » envoyés.
    xr_avatars: crate::vr::avatars::XrAvatars,
    ime: ImeWindow,
    /// Phase 147 : ce que le joueur tape, au-dessus du clavier d'un téléphone.
    typing_strip: TypingStrip,
    /// Bouton de tir tenu, et curseur (pixels) ; phase 141.
    trigger: bool,
    admin_panel: AdminPanel,
    net_graph: NetGraph,
    /// Noms au-dessus des autres joueurs.
    names: NameTags,
    /// Liste des joueurs, pause et aide des touches.
    screens: PlayScreens,
    /// Dernier périphérique utilisé : manette ou clavier.
    on_pad: bool,
    hud: Hud,
    camera: Camera2d,
    pressed: HashSet<KeyCode>,
    /// Actions d'`input.toml`, traductions et sons demandés par les scripts du joueur.
    io: Option<GameIo>,
    /// Écrans du jeu : course, ville, panneaux posés dans la scène, accord du joueur.
    game_ui: Option<GameUi>,
    /// Lecteur d'écran du système (phase 165).
    reader: Option<crate::reader::ScreenReader>,
    /// Les écrans n'ont pas pu être chargés : dit une fois.
    ui_failed: Option<()>,
    /// Phase 132 : doigts et commandes à l'écran.
    touch: NetTouch,
    /// Manette, hors des jeux de voiture.
    pad: NetPad,
    touch_overlay: TouchOverlay,
    /// Textes et écrans du jeu à l'image d'avant : les boutons se posent à côté.
    game_display: Vec<Sprite>,
    /// Dossier des choix du joueur (touches, réglages tactiles).
    user_dir: Option<PathBuf>,
    race_held: (bool, bool),
    mouse_captured: bool,
    cursor: Option<Vec2>,
    cursor_moved: bool,
    click: bool,
    last_frame: Instant,
    /// Phase 122 : dernière image montrée, redessinée pendant une logique longue ; retard
    /// d'affichage ; origine des positions (secondes) ; début et position de la dernière image.
    shown: Option<Shown>,
    clock: DisplayClock,
    /// Durée du tour précédent, s'il était long.
    heavy: Duration,
    /// Durée habituelle entre deux images montrées (moyenne glissante).
    image_period: Duration,
    epoch: Instant,
    last_drawn: Instant,
    drawn_at: f64,
    refresh: Duration,
    last_title: Instant,
    /// Rythme des images (phase 97).
    pacing: crate::pacing::Pacing,
    /// Durées des images (s) quand la partie est bornée par `--seconds` : bilan en sortie.
    frame_times: Vec<f32>,
    /// Durée de la logique de chaque tour, pour le même bilan.
    logic_times: Vec<f32>,
    last_image: Option<Instant>,
    error: Option<anyhow::Error>,
    /// Phase 147 : première image 3D préparée sans bloquer la fenêtre, jeu caché par une autre
    /// application, et application détruite par le système.
    loading: LoadingScreen,
    background: bool,
    frame_gap: FrameGap,
    /// Fenêtre réduite ou cachée : la partie et la connexion continuent, sans dessin.
    rest: WindowRest,
    closed: Option<Rc<dyn Fn() -> bool>>,
    /// Images montrées depuis le dernier relevé de la console.
    fps: (Instant, u32),
    /// La partie suit le jeu en solo, dans la même fenêtre.
    follows_solo: bool,
    /// Le joueur revient au menu depuis l'écran de chargement.
    quit: bool,
}

/// Bilan de fluidité d'une partie `--seconds N` : moyenne et 1 % d'images les plus lentes,
/// sans la première moitié (chargement de la ville et des shaders).
fn frame_report(times: &[f32]) -> Option<String> {
    let mut times = times[times.len() / 2..].to_vec();
    if times.is_empty() {
        return None;
    }
    let mean = times.iter().sum::<f32>() / times.len() as f32;
    times.sort_by(f32::total_cmp);
    let slow = times[(times.len() * 99 / 100).min(times.len() - 1)];
    Some(format!(
        "images : {} mesurées, {:.1} FPS en moyenne, 1 % les plus lentes à {:.1} ms",
        times.len(),
        1.0 / mean.max(1e-6),
        slow * 1000.0
    ))
}

/// Temps processeur de la logique (réseau, prédiction, scripts), préparation de l'image non
/// comprise : comparé à la durée des images, il dit si le jeu attend le processeur ou la carte
/// graphique.
fn logic_report(times: &[f32]) -> Option<String> {
    let mut times = times[times.len() / 2..].to_vec();
    if times.is_empty() {
        return None;
    }
    let mean = times.iter().sum::<f32>() / times.len() as f32;
    times.sort_by(f32::total_cmp);
    let slow = times[(times.len() * 99 / 100).min(times.len() - 1)];
    Some(format!(
        "logique : {} tours, {:.1} ms en moyenne, 1 % les plus longs à {:.1} ms",
        times.len(),
        mean * 1000.0,
        slow * 1000.0
    ))
}

/// Durée d'un tour dont la logique est longue, zéro sinon. Elle est longue quand elle prend plus
/// de la moitié du temps d'une image (`image`) : avec une carte graphique lente, dessiner à côté
/// d'une logique courte n'ajouterait aucune image, seulement du retard.
fn heavy_turn(spent: Duration, turn: Duration, image: Duration) -> Duration {
    if spent < image / 2 {
        Duration::ZERO
    } else {
        spent.max(turn)
    }
}

/// Position montrée à l'instant `at` (secondes depuis `epoch`). La logique qui a commencé à `t`
/// n'est prête qu'un tour plus tard, et sert pendant le tour suivant : deux tours de retard.
fn display_position(epoch: Instant, at: Instant, lag: Duration) -> f64 {
    at.saturating_duration_since(epoch + lag * 2).as_secs_f64()
}

impl NetApp {
    /// Doigts qui comptent en ce moment : ceux du jeu de voiture, ou ceux de la partie.
    fn touch(&mut self) -> &mut TouchInput {
        match &mut self.io {
            Some(io) if self.session.race.active() => &mut io.touch,
            _ => &mut self.touch.input,
        }
    }

    /// Phase 132 : un doigt tient une commande de l'écran, sinon il sert de souris.
    fn on_touch(&mut self, touch: &winit::event::Touch) {
        if touch.phase == winit::event::TouchPhase::Ended {
            self.ime.touched();
        }
        let Some(size) = self.renderer.as_ref().map(WindowRenderer::size) else {
            return;
        };
        let at = Vec2::new(touch.location.x as f32, touch.location.y as f32);
        let menu_open = self.screen_open() || self.map_open() || self.race_menu();
        match self
            .touch()
            .handle(touch.id, touch.phase, at, size, menu_open)
        {
            Some(Pointer::Down(at)) => {
                self.move_cursor(at);
                self.left_button(true);
            }
            Some(Pointer::Move(at)) => self.move_cursor(at),
            Some(Pointer::Up(at)) => {
                self.move_cursor(at);
                self.left_button(false);
            }
            None => {}
        }
    }

    /// Liste des joueurs tenue, pause et aide des touches, puis touches écrites à l'écran.
    fn play_screens(&mut self, racing: bool) {
        let typing = self.session.chat.typing();
        let select = self.pad.holds("select") && self.session.city.decor().is_none();
        let held = !typing && (self.pressed.contains(&KeyCode::Tab) || select);
        let start = !racing && !typing && self.pad.just_pressed("start");
        self.on_pad |= self.pad.used();
        let playing = self.session.net.state() == &ClientState::Connected
            && self.session.player_position().is_some();
        let world = &mut self.session.engine.world;
        self.screens.hold_players(world, held);
        if playing {
            if racing {
                self.screens.hide_hud(world);
            } else if self.session.city.decor().is_none() {
                self.screens.show_hud(world);
            }
            // Après l'affichage du jeu, qui reste dessous, et avant l'aide, qui attend son tour.
            if std::mem::take(&mut self.session.options.open_invite) {
                self.session.friends.act(world, "invite");
            }
            self.screens.first_help(world);
        }
        if start && !self.map_open() && !play_screens::help_open(&self.session.engine.world) {
            self.screens.open_pause(&mut self.session.engine.world);
        }
        if !racing {
            let device = if self.on_pad {
                se_input::InputDevice::Gamepad
            } else {
                se_input::InputDevice::Keyboard
            };
            self.screens
                .publish_keys(&mut self.session.engine.world, device);
        }
        for message in self.screens.messages.drain(..) {
            println!("{message}");
        }
    }

    /// Une touche du jeu s'enfonce au clavier.
    fn press(&mut self, code: KeyCode) {
        if !self.pressed.insert(code) {
            return;
        }
        match code {
            KeyCode::F8 => self.net_graph.toggle(),
            KeyCode::F6 => {
                let session = &mut self.session;
                session.friends.act(&mut session.engine.world, "invite");
            }
            _ => self.session.key_pressed(code),
        }
    }

    fn move_cursor(&mut self, at: Vec2) {
        self.cursor = Some(at);
        self.cursor_moved = true;
    }

    fn mouse_button(&mut self, button: MouseButton, state: ElementState) {
        let pressed = state == ElementState::Pressed;
        // Un clic dans un menu ouvert ou sur un bouton de l'affichage n'est pas un tir.
        let size = self.renderer.as_ref().map(WindowRenderer::size);
        let for_screen =
            pressed && GameUi::takes_click(&self.session.engine.world, self.cursor, size);
        if !for_screen && let Some(io) = &mut self.io {
            io.handle_mouse_button(button, state);
        }
        if button == MouseButton::Left {
            self.left_button(pressed);
        }
    }

    fn left_button(&mut self, pressed: bool) {
        self.trigger = pressed;
        self.click |= pressed;
    }

    /// Commandes tactiles à dessiner, sauf sous un menu.
    fn touch_sprites(&mut self, camera: &Camera2d, size: (u32, u32)) -> Result<Vec<Sprite>> {
        if self.screen_open() || self.map_open() || self.race_menu() {
            return Ok(Vec::new());
        }
        let display = std::mem::take(&mut self.game_display);
        let touch = self.touch();
        touch.avoid(&display, camera, size);
        let shapes = (touch.shapes(size), touch.opacity());
        let Some(renderer) = &mut self.renderer else {
            return Ok(Vec::new());
        };
        self.touch_overlay.sprites(shapes, renderer, camera, size)
    }

    /// Clavier, souris et manettes → actions d'`input.toml`, que les scripts du joueur lisent
    /// (`input.pressed`) et le jeu de voiture aussi.
    fn read_actions(&mut self, dt: Duration) {
        let world = &mut self.session.engine.world;
        let io = self.io.get_or_insert_with(|| {
            let mut io = GameIo::load(world, &self.session.options.assets);
            if let Some(dir) = &self.user_dir {
                io.set_user_dir(world, dir.clone());
            }
            io
        });
        io.before_ticks(world, dt);
        for message in io.messages.drain(..) {
            println!("{message}");
        }
    }

    /// Phase 171 : commandes du jeu de voiture (`input.toml` : clavier et manette) ; `keys`
    /// reste utilisé si le jeu n'en a pas.
    fn race_input(&mut self, keys: MoveInput, dt: Duration) -> MoveInput {
        let world = &self.session.engine.world;
        let Some(actions) = world
            .get_resource::<se_script::ScriptActions>()
            .filter(|a| a.contains("race_throttle"))
        else {
            return keys;
        };
        let held = |name: &str| i8::from(actions.pressed(name));
        let buttons = if held("race_handbrake") > 0 {
            se_vehicle::controls::BUTTON_HANDBRAKE
        } else {
            0
        };
        let input = MoveInput::new(
            held("race_right") - held("race_left"),
            held("race_throttle") - held("race_brake"),
        )
        .with_buttons(buttons)
        .with_horn(held("race_horn") > 0);
        let value = |name: &str| actions.value(name);
        let look = (
            value("camera_look_right") - value("camera_look_left"),
            value("camera_look_up") - value("camera_look_down"),
        );
        self.session
            .view
            .move_stick(look.0, look.1, dt.as_secs_f32());
        let now = (held("race_respawn") > 0, held("race_camera") > 0);
        let before = std::mem::replace(&mut self.race_held, now);
        if now.0 && !before.0 {
            self.session.race.respawn(&mut self.session.net);
        }
        if now.1 && !before.1 {
            self.session.race.next_camera();
        }
        input
    }

    /// Pose la question de l'accord, ou la rouvre (`/vieprivee` dans le chat).
    fn ask_player(&mut self) {
        let world = &mut self.session.engine.world;
        let Some(player) = &self.session.player else {
            println!("vie privée : ce jeu n'envoie rien à son créateur");
            return;
        };
        if self.game_ui.is_none() {
            let (ui, messages) = GameUi::attach(world, &self.session.options.assets);
            self.game_ui = ui;
            for message in messages {
                println!("{message}");
            }
        }
        if let Err(e) = player.ask(world) {
            println!("données du joueur : {e:#}");
        }
    }

    /// Un écran est ouvert hors d'un jeu de voiture : il prend le clavier.
    /// La minimap, la carte de la ville et un simple affichage (score, jauges) laissent marcher.
    fn screen_open(&self) -> bool {
        use crate::city_view::{HUD_SCREEN, MAP_SCREEN};
        self.game_ui.is_some()
            && self
                .session
                .engine
                .world
                .get_non_send::<se_ui::UiFlow>()
                .filter(|flow| flow.takes_input())
                .and_then(|flow| flow.current())
                .is_some_and(|screen| screen != HUD_SCREEN && screen != MAP_SCREEN)
    }

    /// Un écran à boutons du jeu de voiture est ouvert : Entrée valide au lieu d'ouvrir le chat.
    fn race_menu(&self) -> bool {
        self.game_ui.is_some()
            && self.session.race.active()
            && self
                .session
                .engine
                .world
                .get_non_send::<se_ui::UiFlow>()
                .and_then(|flow| flow.current())
                .is_some_and(|screen| screen != "course_hud")
    }

    /// Phase 171 : écrans et sons du jeu de voiture. Rend ce que le joueur demande s'il quitte.
    fn race_frame(&mut self, size: (u32, u32)) -> Option<Leave> {
        let session = &mut self.session;
        let world = &mut session.engine.world;
        let assets = session.options.assets.clone();
        for message in crate::race_view::ensure_ui(&mut self.game_ui, world, &assets) {
            println!("{message}");
        }
        if let Some(io) = &mut self.io {
            io.after_ticks(world);
        }
        let ui = self.game_ui.as_mut()?;
        if let Some(io) = &mut self.io {
            ui.use_touch(&io.take_touched());
        }
        let pointer = self.cursor.filter(|_| self.cursor_moved || self.click);
        let events = ui.frame(world, &session.engine.registry, size, pointer, self.click);
        self.cursor_moved = false;
        self.click = false;
        for message in ui.messages.drain(..) {
            println!("{message}");
        }
        self.screens.follow(world, &events);
        let quit = session.race.on_ui(world, &events);
        session.follow_player(&events);
        session.friends.screens(&mut session.engine.world, &events);
        quit
    }

    /// Phase 144 : écrans d'un jeu en ligne. Une ville a sa minimap et sa carte ; les écrans
    /// posés dans la scène d'un autre jeu répondent aussi. Rend ce que le joueur demande s'il
    /// quitte.
    fn game_frame(&mut self, size: (u32, u32)) -> Option<Leave> {
        let session = &mut self.session;
        let world = &mut session.engine.world;
        let assets = &session.options.assets;
        let city = session.city.decor().is_some();
        // L'écran de l'accord du joueur a pu s'ouvrir avant l'arrivée de la ville.
        let bare = city
            && world
                .get_non_send::<se_ui::UiFlow>()
                .is_some_and(|flow| flow.doc(crate::city_view::HUD_SCREEN).is_err());
        if self.game_ui.is_none() || bare {
            if city {
                match GameUi::with_screens(world, assets, &crate::city_view::SCREENS) {
                    Ok((mut ui, messages)) => {
                        ui.messages.extend(messages);
                        if let Some(mut flow) = world.get_non_send_mut::<se_ui::UiFlow>() {
                            let open = flow.stack();
                            let shown = flow
                                .reset(crate::city_view::HUD_SCREEN)
                                .and_then(|()| open.iter().try_for_each(|name| flow.open(name)));
                            if let Err(e) = shown {
                                ui.messages.push(e.to_string());
                            }
                        }
                        self.game_ui = Some(ui);
                    }
                    Err(e) => {
                        if self.ui_failed.replace(()).is_none() {
                            eprintln!("écrans de la ville : {e:#}");
                        }
                    }
                }
            } else if self.ui_failed.is_none()
                && (has_screens(world) || play_screens::present(world))
            {
                let (loaded, messages) = GameUi::attach(world, assets);
                for message in messages {
                    if self.ui_failed.is_none() {
                        println!("{message}");
                    }
                }
                if loaded.is_none() {
                    self.ui_failed = Some(());
                }
                self.game_ui = loaded;
            }
        }
        let ui = self.game_ui.as_mut()?;
        let player = session.net.player();
        if let Some(player) = player.and_then(|id| session.net.mirror_entity(id)) {
            world.insert_resource(crate::game_ui::LocalPlayer(player));
        }
        if let Some(io) = &mut self.io {
            ui.use_touch(&io.take_touched());
        }
        let pointer = self.cursor.filter(|_| self.cursor_moved || self.click);
        let events = ui.frame(world, &session.engine.registry, size, pointer, self.click);
        self.cursor_moved = false;
        self.click = false;
        for message in ui.messages.drain(..) {
            println!("{message}");
        }
        self.screens.follow(world, &events);
        session.follow_player(&events);
        session.friends.screens(&mut session.engine.world, &events);
        for message in se_ui::orders::report(&events) {
            let kind = se_script_api::net::SCRIPT_MESSAGE_KIND;
            session.net.send_extension(kind, message);
        }
        events.iter().find_map(|e| match e {
            se_ui::FlowEvent::Action { action, .. } => match action.as_str() {
                "quit" => Some(Leave::Quit),
                "menu" => Some(Leave::Menu),
                _ => None,
            },
            _ => None,
        })
    }

    /// Le joueur s'en va : son menu se rouvre s'il l'a demandé et si le jeu en a un.
    fn leave(&mut self, how: Leave) {
        if how == Leave::Quit || !self.session.has_menu() || crate::warmup::like_a_phone() {
            return;
        }
        let window = self.window.as_deref().map(window_args);
        let project = self.session.options.project_file.as_deref();
        if let Err(e) = crate::online_menu::reopen_menu(project, window.unwrap_or_default()) {
            eprintln!("retour au menu : {e:#}");
        }
    }

    /// La carte de la ville est ouverte : Échap la ferme au lieu de quitter.
    fn map_open(&self) -> bool {
        self.session
            .engine
            .world
            .get_non_send::<se_ui::UiFlow>()
            .is_some_and(|f| f.current() == Some(crate::city_view::MAP_SCREEN))
    }

    /// Bouton gauche tenu : tire vers le viseur, si le joueur a une arme (`Weapon`).
    fn shoot(&mut self, size: (u32, u32)) {
        if self.session.vehicles.vehicle().is_some() {
            return;
        }
        let size = Vec2::new(size.0 as f32, size.1 as f32);
        let (mouse, pad) = if self.session.view.active() {
            // La caméra suit le regard : on vise le milieu de l'image.
            let middle = Some(size / 2.0);
            (
                middle.filter(|_| self.trigger),
                middle.filter(|_| self.pad.fires_at(size).is_some()),
            )
        } else {
            (
                self.cursor.filter(|_| self.trigger),
                self.pad.fires_at(size),
            )
        };
        if let Some(cursor) = mouse.or(pad) {
            self.session.shoot_at(cursor, size, &self.camera);
        }
    }

    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        // Le premier son ne doit pas figer le jeu le temps que le système ouvre la carte.
        se_audio::AudioEngine::prepare();
        let mut attributes = se_render::with_app_icon(Window::default_attributes())
            .with_title(self.session.window_title())
            .with_inner_size(PhysicalSize::new(
                self.session.options.size.0,
                self.session.options.size.1,
            ))
            .with_fullscreen(
                self.session
                    .options
                    .fullscreen
                    .then_some(winit::window::Fullscreen::Borderless(None)),
            )
            .with_visible(false);
        if let Some((x, y)) = self.session.options.position {
            attributes = attributes.with_position(winit::dpi::PhysicalPosition::new(x, y));
        }
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .context("création de la fenêtre impossible")?,
        );
        self.reader = Some(crate::reader::ScreenReader::attach(event_loop, &window));
        let mut renderer = WindowRenderer::new(window.clone())?;
        // Montrée une fois la carte graphique ouverte (plus d'une seconde parfois) : jusque-là,
        // elle resterait blanche et ne répondrait pas.
        window.set_visible(true);
        renderer.set_vsync(self.session.options.vsync);
        renderer
            .sprites_mut()
            .set_default_filter(self.session.options.filter);
        self.refresh = window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz())
            .filter(|hz| *hz >= 20_000)
            .map_or(self.refresh, |hz| {
                Duration::from_secs_f64(1000.0 / f64::from(hz))
            });
        crate::detail_budget::set_screen(&mut self.session.engine.world, self.refresh);
        if let Some(link) = self
            .session
            .engine
            .world
            .get_resource_mut::<se_script_api::creator::PlayerData>()
            .as_mut()
            .and_then(|p| p.link.as_mut())
        {
            let (w, h) = renderer.size();
            link.set_machine(&renderer.gpu().adapter_summary(), [w, h]);
        }
        self.window = Some(window);
        self.renderer = Some(renderer);
        self.last_frame = Instant::now();
        Ok(())
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let now = Instant::now();
        let dt = (now - self.last_frame).min(Duration::from_millis(250));
        self.last_frame = now;
        if self.advance(now, dt) {
            event_loop.exit();
        }
        self.frame_gap.step_done("logique", Instant::now());
        // GPU perdu : la partie et la connexion continuent, le rendu est recréé (phase 120).
        match self
            .gpu
            .check(&mut self.renderer, &mut self.session.engine.world)?
        {
            GpuState::Ready => {}
            GpuState::Restored => {
                self.shown = None;
                self.lit2d = None;
                self.textures.gpu_lost();
                self.models.gpu_lost();
                self.hud.gpu_lost();
                self.touch_overlay.gpu_lost();
                self.loading.gpu_lost();
                self.admin_panel.gpu_lost();
                self.net_graph.gpu_lost();
                self.names.gpu_lost();
                self.typing_strip.gpu_lost();
                self.update_screen.gpu_lost();
                self.session.chat.gpu_lost();
                if let Some(ui) = &mut self.game_ui {
                    ui.gpu_lost();
                }
            }
            GpuState::Waiting => {
                self.shown = None;
                std::thread::sleep(Duration::from_millis(5));
                if self.session.finished() {
                    event_loop.exit();
                }
                return Ok(());
            }
        }
        if !self.loading.covering() {
            self.loading.watch(&mut self.session.engine);
        }
        if self.loading.covering() && self.load()? {
            if self.session.finished() || self.quit {
                event_loop.exit();
            }
            return Ok(());
        }
        if self.at_rest() {
            self.shown = None;
            if self.session.finished() {
                event_loop.exit();
            }
            return Ok(());
        }
        let drawn = self.draw_window(event_loop, now, dt);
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

    /// Personne ne voit la fenêtre. Un chargement va jusqu'au bout.
    fn at_rest(&self) -> bool {
        self.rest.resting() && !self.loading.covering()
    }

    /// Fenêtre réduite ou cachée : joue un tour sans dessin quand il est temps, pour que le
    /// serveur garde le joueur. `false` si la fenêtre se voit.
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
                self.clock = DisplayClock::default();
                self.fps = (now, 0);
            }
            return false;
        }
        if self.rest.due(now) {
            self.turn(event_loop);
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.rest.wake_at(now)));
        true
    }

    /// Écran de chargement : connexion, monde du serveur, puis la scène préparée sur d'autres
    /// fils. `true` tant qu'il cache le jeu ; la connexion vit pendant ce temps.
    fn load(&mut self) -> Result<bool> {
        self.shown = None;
        self.pressed.clear();
        if self.loading.is_joining() {
            let arrival = self.session.arrival();
            self.loading.online(&mut self.session.engine.world, arrival);
        }
        let Some(renderer) = &mut self.renderer else {
            return Ok(true);
        };
        let turn = self.loading.frame(Stage {
            engine: &mut self.session.engine,
            renderer,
            models: &mut self.models,
            textures: &mut self.textures,
            lit2d: &mut self.lit2d,
            streamer: None,
            reader: self.reader.as_mut().zip(self.window.as_deref()),
            paused: false,
        });
        let turn = match turn {
            Err(_) if GpuRecovery::explains_failure(self.renderer.as_ref()) => return Ok(true),
            turn => turn?,
        };
        if self.loading.needs_audio() || !self.loading.sounds.is_empty() {
            if self.audio.is_none() {
                self.audio = se_audio::AudioEngine::new_or_silent().ok();
                self.volumes = None;
            }
            match &mut self.audio {
                Some(audio) => self.loading.play_music(audio),
                None => self.loading.sounds.clear(),
            }
        }
        for message in self.loading.messages.drain(..) {
            println!("{message}");
        }
        match turn {
            Turn::Wait => return Ok(true),
            Turn::Reconnect => {
                self.session.reconnect()?;
                return Ok(true);
            }
            Turn::Menu => {
                self.leave(Leave::Menu);
                self.quit = true;
                return Ok(true);
            }
            Turn::Play => {}
        }
        self.last_frame = Instant::now();
        self.last_drawn = self.last_frame;
        self.click = false;
        Ok(false)
    }

    /// La souris sert à regarder : ni écran, ni chat, ni carte, ni jeu de voiture.
    fn looks_with_mouse(&self) -> bool {
        self.session.view.active()
            && !self.background
            && !self.session.chat.typing()
            && !self.screen_open()
            && !self.map_open()
    }

    /// Cache la souris et la garde dans la fenêtre tant qu'elle sert à regarder.
    fn capture_mouse(&mut self) {
        let wanted = self.looks_with_mouse();
        let Some(window) = self
            .window
            .as_ref()
            .filter(|w| wanted != self.mouse_captured && (!wanted || w.has_focus()))
        else {
            return;
        };
        if let Err(e) = crate::app::grab_mouse(window, wanted) {
            println!("souris : {e}");
        }
        self.mouse_captured = wanted;
    }

    /// Relâche tout ce que le joueur tenait.
    fn release_all(&mut self) {
        self.pressed.clear();
        crate::keys::release_all(&mut self.session.engine.world);
        self.touch.input.release_all();
        self.pad.release_all();
        self.trigger = false;
        if let Some(io) = &mut self.io {
            io.release_all(&mut self.session.engine.world);
        }
        if let Some(ui) = &mut self.game_ui {
            ui.release_all();
        }
    }

    /// Phase 147 : une autre application passe devant, le système reprend la fenêtre. Le serveur
    /// garde la place du joueur ; au retour, la connexion reprend d'elle-même.
    fn go_to_background(&mut self) {
        self.background = true;
        self.shown = None;
        self.release_all();
        self.session.voice.close();
        self.suspend_audio(true);
        if let Some(renderer) = &mut self.renderer {
            renderer.suspend();
        }
        println!("jeu en arrière-plan");
    }

    fn suspend_audio(&mut self, suspended: bool) {
        if let Some(audio) = &mut self.audio {
            audio.set_suspended(suspended);
        }
        if let Some(io) = &mut self.io {
            io.set_suspended(suspended);
        }
    }

    fn come_back(&mut self) -> Result<()> {
        self.background = false;
        if let Some(renderer) = &mut self.renderer {
            renderer.resume()?;
        }
        self.suspend_audio(false);
        self.last_frame = Instant::now();
        self.last_drawn = self.last_frame;
        self.loading.come_back();
        self.clock = DisplayClock::default();
        println!("jeu de retour à l'écran");
        Ok(())
    }

    /// Phase 122 : logique d'une image (réseau, prédiction, scripts). Quand elle est longue, le
    /// rendu avance pendant ce temps sur un autre fil, entre les deux derniers états reçus :
    /// l'affichage a donc deux tours de retard. Renvoie `true` si le joueur quitte.
    fn advance(&mut self, now: Instant, dt: Duration) -> bool {
        let Some(size) = self.renderer.as_ref().map(WindowRenderer::size) else {
            return self.logic((1, 1), dt);
        };
        let lag = self.clock.lag();
        let gap = self.pacing.interval(self.refresh);
        if lag.is_zero() || !self.pacing.render_thread() || self.shown.is_none() {
            let quit = self.logic(size, dt);
            self.note_logic(now.elapsed(), Duration::ZERO, gap);
            return quit;
        }
        let (Some(renderer), Some(shown)) = (self.renderer.take(), self.shown.take()) else {
            return self.logic(size, dt);
        };
        let epoch = self.epoch;
        let (last, drawn_at) = (self.last_drawn, self.drawn_at);
        let lit2d = self.lit2d.take();
        // La logique seule : l'attente de la dernière image dessinée à côté n'en fait pas partie,
        // sinon une carte graphique lente ferait passer la logique pour longue, sans fin.
        let beside = run_beside(
            last + gap,
            gap,
            (renderer, shown, lit2d, last, drawn_at),
            || {
                let started = Instant::now();
                (self.logic(size, dt), started.elapsed())
            },
            move |(renderer, shown, lit2d, last, drawn_at), at| {
                let position = display_position(epoch, at, lag).max(*drawn_at);
                if !shown.moves(*drawn_at, position) {
                    return false;
                }
                let dt = at.duration_since(*last).as_secs_f32();
                let lit = lit2d.as_mut().map(|(r2d, _)| r2d);
                let status = shown.draw(renderer, lit, position, dt);
                let drawn = matches!(status, Ok(FrameStatus::Presented));
                if drawn {
                    (*last, *drawn_at) = (at, position);
                }
                drawn
            },
        );
        let (quit, spent) = beside.result;
        let images = beside.shown;
        let Some((renderer, shown, lit2d, last, drawn_at)) = beside.state else {
            return quit;
        };
        self.renderer = Some(renderer);
        self.lit2d = lit2d;
        self.shown = Some(shown);
        for at in &images {
            self.count_image(*at);
        }
        (self.last_drawn, self.drawn_at) = (last, drawn_at);
        if let Some(at) = images.last() {
            self.models.image_shown(*at);
        }
        self.pacing.shown_during_tick(&images, last, lag * 2);
        self.note_logic(spent, dt, gap);
        quit
    }

    /// Règle le retard d'affichage : aucun tant que la logique laisse le temps de dessiner.
    /// `turn` : durée du tour précédent, préparation de l'image comprise (zéro : inconnue).
    fn note_logic(&mut self, spent: Duration, turn: Duration, gap: Duration) {
        if self.session.options.seconds.is_some() {
            self.logic_times.push(spent.as_secs_f32());
        }
        if !self.pacing.render_thread() {
            self.clock = DisplayClock::default();
            return;
        }
        let heavy = heavy_turn(spent, turn, gap.max(self.image_period));
        // Un tour long isolé (chargement) ne compte pas : il en faut deux de suite.
        let steady = heavy.min(std::mem::replace(&mut self.heavy, heavy));
        self.clock.ticked(steady, Duration::from_millis(250));
    }

    /// Durée depuis l'image précédente, pour le bilan de `--seconds` et les statistiques.
    fn count_image(&mut self, at: Instant) {
        let last = self.last_image.replace(at).unwrap_or(at);
        let period = at.saturating_duration_since(last);
        let seconds = period.as_secs_f32();
        self.image_period = (self.image_period * 7 + period.min(LONGEST_PERIOD)) / 8;
        self.fps.1 += 1;
        player_data::image_shown(&mut self.session.engine.world, seconds);
        if self.session.options.seconds.is_some() {
            self.frame_times.push(seconds);
        }
    }

    /// Entrées, réseau, prédiction et caméra d'une image. Renvoie `true` si le joueur quitte.
    fn logic(&mut self, size: (u32, u32), dt: Duration) -> bool {
        let racing = self.session.race.active();
        let screen = !racing && self.screen_open();
        let pad_plays = !racing && !screen && !self.session.chat.typing();
        self.pad
            .play(&mut self.session, pad_plays, dt.as_secs_f32());
        let world = &mut self.session.engine.world;
        crate::pick::aim(world, &self.camera, self.cursor, Some(size));
        // Pendant la saisie du chat, tout est relâché : rien à lire.
        if !self.session.chat.typing() {
            self.read_actions(dt);
        }
        self.play_screens(racing);
        let keys = if self.session.chat.typing() || screen {
            MoveInput::default()
        } else {
            if racing {
                // Les doigts tiennent les commandes du jeu de voiture.
                self.touch.input.release_all();
            }
            self.touch
                .play(&mut self.session, &mut self.pressed, dt.as_secs_f32());
            let held: HashSet<KeyCode> = self.pressed.union(self.pad.held()).copied().collect();
            player_input(&self.session, &held)
        };
        let keys = if racing && !self.session.chat.typing() {
            self.race_input(keys, dt)
        } else {
            keys
        };
        if !racing && !screen {
            self.shoot(size);
        }
        self.session.frame(dt, keys);
        self.talk(racing, screen, dt);
        let left = if racing {
            self.race_frame(size)
        } else {
            self.game_frame(size)
        };
        self.session.follow_player(&[]);
        self.session.play_audio(&mut self.audio, dt);
        self.session.play_wind(&mut self.audio);
        if !racing && let Some(io) = &mut self.io {
            io.play_scripts(&mut self.session.engine.world, &mut self.audio);
        }
        if let Some(audio) = &mut self.audio {
            let world = &self.session.engine.world;
            crate::player_options::apply_volumes(world, audio, &mut self.volumes);
        }
        if let (Some(window), Some(renderer)) = (&self.window, &mut self.renderer) {
            let mut filter = renderer.sprites().default_filter();
            self.window_choice.apply(
                &mut self.session.engine.world,
                window,
                &mut self.session.options.vsync,
                &mut filter,
            );
            renderer.sprites_mut().set_default_filter(filter);
            if let Some((r2d, _)) = &mut self.lit2d {
                r2d.set_default_filter(filter);
            }
        }
        if let Some(position) = self.session.player_position() {
            self.camera = Camera2d::new(position, self.session.options.view_height);
        }
        if let Some((center, height)) =
            se_script_api::camera::view_2d(&mut self.session.engine.world, 1.0)
        {
            self.camera = Camera2d::new(center, height);
        }
        let cost = self.session.options.logic_cost;
        if !cost.is_zero() {
            std::thread::sleep(cost);
        }
        if let Some(how) = left {
            self.leave(how);
        }
        left.is_some()
    }

    /// Touches du micro. Le stick gauche garde son rôle dans un jeu de voiture.
    fn talk(&mut self, racing: bool, screen: bool, dt: Duration) {
        let free = !self.session.chat.typing() && !screen;
        let held = |code| free && self.pressed.contains(&code);
        let input = TalkInput {
            talk: held(TALK_KEY) || (free && !racing && self.pad.talks()),
            radio: held(RADIO_KEY),
        };
        self.session.talk(input, dt);
    }

    /// Prépare l'image de l'état reçu à `now`, puis la dessine, ou la laisse au fil de rendu
    /// quand la logique est longue.
    fn draw_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        now: Instant,
        dt: Duration,
    ) -> Result<()> {
        let Some(size) = self.renderer.as_ref().map(WindowRenderer::size) else {
            return Ok(());
        };
        let camera = if view3d::has_3d(&mut self.session.engine.world) {
            Camera2d::new(Vec2::ZERO, VIEW_HEIGHT)
        } else {
            self.camera
        };
        let touch = self.touch_sprites(&camera, size)?;
        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        crate::hud::listen(&mut self.session.engine.world, dt.as_secs_f32());
        let world = &self.session.engine.world;
        self.hud.sync(world);
        let access = crate::accessibility::current(world);
        self.admin_panel.set_accessibility(&access);
        self.update_screen.set_accessibility(&access);
        self.session.chat.set_accessibility(&access);
        self.names.set_accessibility(&access);
        let mut labels = self.session.city.labels(self.session.player_position_3d());
        labels.extend(self.session.action_labels());
        labels.extend(self.session.flight_labels());
        labels.extend(self.session.ship_labels());
        if self.session.net.state() != &ClientState::Connected {
            // Connexion en cours, refusée ou perdue : dit à l'écran, pas seulement au titre.
            labels.push(se_ecs::UiLabel {
                position: [40.0, 320.0],
                role: "connexion".to_owned(),
                ..se_ecs::UiLabel::new(self.session.status())
            });
        }
        if let Some(text) = self.session.voice.status() {
            labels.push(se_ecs::UiLabel {
                position: [40.0, 280.0],
                role: "micro".to_owned(),
                ..se_ecs::UiLabel::new(text)
            });
        }
        let mut labels = crate::split_view::place_labels(labels, &[]);
        // Phase 108 : textes du jeu répliqués par le serveur (scores, consignes).
        labels.extend(crate::hud::visible_labels(&mut self.session.engine));
        if let (Some(reader), Some(window)) = (&mut self.reader, &self.window) {
            let chat = self.session.chat.log().back();
            reader.frame(&mut self.session.engine.world, &labels, chat, window);
        }
        if view3d::has_3d(&mut self.session.engine.world) {
            // Phase 84 : mains et casque des joueurs VR.
            self.models.overlay =
                self.xr_avatars
                    .models(&mut self.session.engine.world, None, dt.as_secs_f32());
            // Interface par-dessus la 3D : aide et commerces, chat, admin, mise à jour.
            let session = &mut self.session;
            self.names.update(
                &mut session.engine.world,
                &session.net,
                &session.roster,
                size,
                &camera,
                self.screens.names(),
            );
            let mut sprites = self.names.sprites(renderer, &camera, size)?;
            let mut display = self.hud.sprites(&labels, renderer, &camera, size)?;
            sprites.extend_from_slice(&display);
            sprites.extend(touch);
            if let Some(ui) = &mut self.game_ui {
                let screens = ui.sprites(&session.engine.world, renderer, &camera, size)?;
                sprites.extend_from_slice(&screens);
                display.extend(screens);
            }
            self.game_display = display;
            let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
            let bubble = |id: u32| self.names.bubble_at(id, &camera, aspect);
            sprites.extend(session.chat.sprites(renderer, &camera, size, &bubble)?);
            sprites.extend(self.net_graph.sprites(
                session.net.monitor(),
                renderer,
                &camera,
                size,
            )?);
            sprites.extend(
                self.admin_panel
                    .sprites(&session.net, renderer, &camera, size)?,
            );
            sprites.extend(self.update_screen.sprites(
                session.net.update_notice(),
                renderer,
                &camera,
                size,
            )?);
            let line = session.typed_line();
            sprites.extend(self.typing_strip.sprites(
                line.as_ref(),
                self.ime.covered(),
                renderer,
                &camera,
                size,
            )?);
            let world = &session.engine.world;
            sprites.extend(self.loading.sprites(world, renderer, &camera, size)?);
            // La liste de modèles de l'image d'avant resert ; en logique longue, cette image est
            // encore à l'écran et n'en prête qu'une copie.
            if self.clock.lag().is_zero() {
                if let Some(shown) = self.shown.take() {
                    shown.recycle(&mut self.models);
                }
            } else if let Some(shown) = &self.shown {
                shown.lend_copy(&mut self.models);
            }
            let frame = view3d::extract_window(
                renderer,
                &mut self.session.engine.world,
                &self.session.engine.registry,
                1.0,
                &mut self.models,
                dt.as_secs_f32(),
            )?;
            let picture = Picture::Scene3d(Box::new(frame));
            self.show(picture, Some((camera, sprites)), now)?;
            self.finish_frame(event_loop);
            return Ok(());
        }
        renderer.sprites_mut().color_matrix =
            crate::accessibility::color_matrix(&self.session.engine.world);
        self.names.update(
            &mut self.session.engine.world,
            &self.session.net,
            &self.session.roster,
            size,
            &self.camera,
            self.screens.names(),
        );
        let mut sprites = self.names.sprites(renderer, &self.camera, size)?;
        let mut display = self.hud.sprites(&labels, renderer, &self.camera, size)?;
        sprites.extend_from_slice(&display);
        sprites.extend(touch);
        sprites.extend(self.net_graph.sprites(
            self.session.net.monitor(),
            renderer,
            &self.camera,
            size,
        )?);
        if let Some(ui) = &mut self.game_ui {
            let world = &self.session.engine.world;
            let screens = ui.sprites(world, renderer, &self.camera, size)?;
            sprites.extend_from_slice(&screens);
            display.extend(screens);
        }
        self.game_display = display;
        sprites.extend(self.admin_panel.sprites(
            &self.session.net,
            renderer,
            &self.camera,
            size,
        )?);
        sprites.extend(self.update_screen.sprites(
            self.session.net.update_notice(),
            renderer,
            &self.camera,
            size,
        )?);
        let net = &self.session.net;
        // La bulle se pose au-dessus du nom ; la sienne, au-dessus de soi.
        let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
        let position_of = |id: u32| {
            self.names
                .bubble_at(id, &self.camera, aspect)
                .or_else(|| net.display_transform(id).map(|t| t.translation))
        };
        sprites.extend(
            self.session
                .chat
                .sprites(renderer, &self.camera, size, &position_of)?,
        );
        let line = self.session.typed_line();
        sprites.extend(self.typing_strip.sprites(
            line.as_ref(),
            self.ime.covered(),
            renderer,
            &self.camera,
            size,
        )?);
        let world = &self.session.engine.world;
        sprites.extend(self.loading.sprites(world, renderer, &self.camera, size)?);
        if crate::view2d::has_advanced_2d(&mut self.session.engine.world) {
            let content = self.collect_lit_2d()?;
            let picture = Picture::Lit {
                now: View2dState {
                    content,
                    camera: self.camera,
                    views: Vec::new(),
                },
                next: None,
            };
            // La scène est éclairée ; l'interface, posée par-dessus, ne l'est pas.
            self.show(picture, Some((self.camera, sprites)), now)?;
            self.finish_frame(event_loop);
            return Ok(());
        }
        let mut load = |path: &Path| {
            let img = crate::view::load_image(path)?;
            let size = (img.width(), img.height());
            renderer.load_texture(&img).map(|id| (id, size))
        };
        let content = collect_sprites(
            &mut self.session.engine.world,
            1.0,
            &mut self.textures,
            &mut load,
        )?;
        let picture = Picture::Sprites {
            now: View2dState {
                content,
                camera: self.camera,
                views: Vec::new(),
            },
            ui: sprites,
            next: None,
        };
        self.show(picture, None, now)?;
        self.finish_frame(event_loop);
        Ok(())
    }

    /// Relève une scène 2D avancée (tuiles, lumières, météo), comme en solo.
    fn collect_lit_2d(&mut self) -> Result<crate::view2d::World2d> {
        let renderer = self.renderer.as_ref().context("fenêtre fermée")?;
        let options = &self.session.options;
        let (r2d, scene) = self.lit2d.get_or_insert_with(|| {
            let mut r2d = se_render2d::Renderer2d::new(renderer.gpu(), renderer.format());
            r2d.set_default_filter(options.filter);
            (r2d, crate::view2d::Scene2d::new(options.assets.clone()))
        });
        // L'heure du serveur : la même pluie chez tous les joueurs.
        let net = &self.session.net;
        let time = net.display_tick().unwrap_or_default() / net.tick_rate();
        let engine = &mut self.session.engine;
        let (world, registry) = (&mut engine.world, &engine.registry);
        scene.collect(world, registry, 1.0, time, r2d, renderer.gpu())
    }

    /// Montre le nouvel état `picture`, reçu à `now`. Logique courte : dessiné tout de suite,
    /// sans retard. Logique longue : l'affichage y va depuis l'image précédente ; dessinée ici
    /// seulement si le fil de rendu n'a pas pu le faire.
    fn show(
        &mut self,
        picture: Picture,
        overlay: Option<(Camera2d, Vec<Sprite>)>,
        now: Instant,
    ) -> Result<()> {
        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        let goal = now.saturating_duration_since(self.epoch).as_secs_f64();
        let at = Instant::now();
        let lag = self.clock.lag();
        let position = match &mut self.shown {
            Some(shown) if !lag.is_zero() => {
                let old = shown.advance(picture, overlay, self.drawn_at, goal);
                if let Picture::Scene3d(old) = old {
                    old.recycle(&mut self.models);
                }
                if at < self.last_drawn + self.pacing.interval(self.refresh) {
                    // Le fil de rendu s'en charge à l'heure de l'image suivante.
                    self.pacing.refresh(
                        renderer,
                        &mut self.session.engine.world,
                        false,
                        self.session.options.vsync,
                    );
                    return Ok(());
                }
                display_position(self.epoch, at, lag).max(self.drawn_at)
            }
            shown => {
                *shown = Some(Shown {
                    picture,
                    at: goal,
                    goal: None,
                    overlay,
                });
                goal
            }
        };
        let Some(shown) = &mut self.shown else {
            return Ok(());
        };
        let dt = at.saturating_duration_since(self.last_drawn).as_secs_f32();
        let lit = self.lit2d.as_mut().map(|(r2d, _)| r2d);
        shown.draw(renderer, lit, position, dt)?;
        (self.last_drawn, self.drawn_at) = (at, position);
        if let Picture::Scene3d(_) = &shown.picture {
            view3d::publish_window(renderer, &mut self.session.engine.world, &self.models)?;
        }
        self.gpu.frame_shown(&mut self.session.engine.world);
        self.pacing.after_frame(
            renderer,
            &mut self.session.engine.world,
            true,
            self.session.options.vsync,
        );
        self.count_image(at);
        Ok(())
    }

    fn finish_frame(&mut self, event_loop: &ActiveEventLoop) {
        if self.last_title.elapsed() >= Duration::from_millis(250) {
            if let Some(window) = &self.window {
                window.set_title(&self.session.window_title());
            }
            self.last_title = Instant::now();
        }
        // Les images comptées sont celles montrées, y compris pendant la logique (`count_image`).
        let (since, images) = &self.fps;
        let window = since.elapsed();
        if window >= FPS_EVERY {
            println!(
                "{:.1} FPS{} — tick {} — {}",
                f64::from(*images) / window.as_secs_f64(),
                (self.pacing).created_note(f64::from(*images) / window.as_secs_f64()),
                self.session.engine.tick_count(),
                self.session.status()
            );
            self.fps = (Instant::now(), 0);
        }
        if self.session.finished() {
            event_loop.exit();
        }
    }
}

impl ApplicationHandler for NetApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let result = if self.window.is_none() {
            self.init(event_loop)
        } else if self.background {
            self.come_back()
        } else {
            Ok(())
        };
        if let Err(err) = result {
            self.error = Some(err);
            event_loop.exit();
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.go_to_background();
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        // La fenêtre d'un téléphone est déjà là quand la partie en ligne suit le jeu en solo :
        // winit n'annonce pas son retour.
        if cause == StartCause::Init && self.follows_solo {
            self.resumed(event_loop);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        self.rest.event(&event);
        let event = match event {
            WindowEvent::KeyboardInput {
                device_id,
                event,
                is_synthetic,
            } => WindowEvent::KeyboardInput {
                device_id,
                event: back_as_escape(event),
                is_synthetic,
            },
            other => other,
        };
        if let (Some(reader), Some(window)) = (&mut self.reader, &self.window) {
            reader.window_event(window, &event);
        }
        if self.loading.covering() && self.loading.window_event(&event) {
            if let WindowEvent::KeyboardInput { event, .. } = &event
                && event.state == ElementState::Pressed
                && event.logical_key
                    == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape)
            {
                event_loop.exit();
            }
            return;
        }
        // Phase 171 : le jeu de voiture a ses propres commandes et écrans.
        if self.session.chat.typing() {
            // Phase 143 : clavier et IME (japonais, chinois…) écrivent dans la ligne de chat.
            match crate::text_entry::translate(&event, self.session.chat.composing()) {
                Entry::Edit(edit) => {
                    self.session.chat.edit(&edit);
                    return;
                }
                Entry::Taken => return,
                Entry::Other => {}
            }
        } else if self.game_ui.is_some()
            && crate::game_ui::GameUi::handle_text_event(&mut self.session.engine.world, &event)
        {
            return;
        }
        if let WindowEvent::KeyboardInput { event, .. } = &event
            && !self.session.chat.typing()
        {
            crate::key_labels::learn(&mut self.session.engine.world, event);
            // `input.key_down` des scripts du joueur ; un écran ouvert garde les appuis.
            let menu = self.screen_open();
            if event.state == ElementState::Released || !menu {
                crate::keys::apply_event(&mut self.session.engine.world, event);
            }
            self.on_pad = false;
            if let Some(io) = &mut self.io
                && (event.state == ElementState::Released || !menu || self.session.race.active())
            {
                io.handle_key_event(event);
            }
            if let Some(ui) = &mut self.game_ui {
                ui.handle_key_event(event);
            }
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Focused(true) => {
                crate::player_options::set_background(&mut self.session.engine.world, false);
            }
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size.width, size.height);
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
            } if self.session.chat.typing()
                || (code == KeyCode::Enter
                    && !self.race_menu()
                    && !self.screen_open()
                    && !self.map_open()) =>
            {
                // Phase 36 : saisie du chat (Entrée ouvre / envoie, Échap annule).
                if state == ElementState::Pressed {
                    match code {
                        KeyCode::Enter | KeyCode::NumpadEnter => {
                            if self.session.chat.typing() {
                                match self.session.chat.submit() {
                                    Some(line) if line == PRIVACY_COMMAND => self.ask_player(),
                                    Some(line) => {
                                        self.session.net.send_chat(&line);
                                    }
                                    None => {}
                                }
                            } else {
                                self.pressed.clear();
                                let world = &mut self.session.engine.world;
                                crate::keys::release_all(world);
                                if let Some(io) = &mut self.io {
                                    io.release_all(world);
                                }
                                self.session.chat.start_typing();
                            }
                        }
                        KeyCode::Escape => self.session.chat.cancel_typing(),
                        _ => {}
                    }
                }
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        logical_key,
                        state,
                        ..
                    },
                ..
            } => match state {
                // Les écrans du jeu de voiture s'occupent d'Échap (pause, quitter).
                ElementState::Pressed
                    if code == KeyCode::Escape
                        && self.game_ui.is_some()
                        && (self.session.race.active()
                            || self.screen_open()
                            || play_screens::help_open(&self.session.engine.world)
                            || self.map_open()) => {}
                // Le menu de pause du jeu, s'il en a un ; sinon Échap quitte.
                ElementState::Pressed if code == KeyCode::Escape => {
                    let world = &mut self.session.engine.world;
                    if self.session.race.active() || !self.screens.open_pause(world) {
                        event_loop.exit();
                    }
                }
                ElementState::Pressed => {
                    let code = crate::keys::game_key(code, &logical_key);
                    if !self.admin_panel.key(code, &mut self.session.net) {
                        self.press(code);
                    }
                }
                ElementState::Released => {
                    let code = crate::keys::game_key(code, &logical_key);
                    self.pressed.remove(&code);
                }
            },
            WindowEvent::CursorMoved { position, .. } => {
                self.move_cursor(Vec2::new(position.x as f32, position.y as f32));
            }
            WindowEvent::MouseInput { state, button, .. } => self.mouse_button(button, state),
            WindowEvent::MouseWheel { delta, .. } if !self.screen_open() => {
                if let Some(io) = &mut self.io {
                    io.handle_scroll(delta);
                }
            }
            WindowEvent::Touch(touch) => self.on_touch(&touch),
            WindowEvent::Focused(false) => {
                crate::player_options::set_background(&mut self.session.engine.world, true);
                self.release_all();
            }
            WindowEvent::RedrawRequested if !self.at_rest() => self.turn(event_loop),
            _ => {}
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        // Mouvement brut : le regard continue même quand le curseur est bloqué.
        let DeviceEvent::MouseMotion { delta: (x, y) } = event else {
            return;
        };
        if self.mouse_captured {
            self.session.view.move_mouse(x as f32, y as f32);
        }
        if self.window.as_ref().is_some_and(|w| w.has_focus())
            && let Some(io) = &mut self.io
        {
            io.move_mouse(x as f32, y as f32);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.capture_mouse();
        if self.background && self.closed.as_ref().is_some_and(|closed| closed()) {
            event_loop.exit();
        }
        if self.rest_turn(event_loop) {
            return;
        }
        let pause = self.frame_gap.wait_until(Instant::now());
        event_loop.set_control_flow(if self.background {
            ControlFlow::WaitUntil(Instant::now() + BACKGROUND_NAP)
        } else {
            pause.map_or(ControlFlow::Poll, ControlFlow::WaitUntil)
        });
        if let Some(window) = self
            .window
            .as_ref()
            .filter(|_| !self.background && pause.is_none())
        {
            let line = self.session.typed_line();
            if let Some(edit) = self.ime.update(window, line.as_ref()) {
                if self.session.chat.typing() {
                    self.session.chat.edit(&edit);
                } else {
                    GameUi::edit_line(&mut self.session.engine.world, &edit);
                }
            }
            // Voir la fenêtre du jeu en solo : les gestes faits pendant l'attente de l'écran
            // comptent dans l'image.
            if crate::game_io::live_look()
                && let Some(renderer) = &mut self.renderer
            {
                renderer.wait_surface();
            }
            window.request_redraw();
        }
    }
}

fn run_window(options: NetOptions) -> Result<()> {
    se_starter::check_window_libraries()?;
    let session = NetSession::behind_screen(options)?;
    let mut event_loop =
        EventLoop::new().context("création de la boucle d'événements impossible")?;
    run_session(session, &mut event_loop, None, false)
}

/// Joue la partie en ligne `session` dans une fenêtre, jusqu'à ce que le joueur quitte.
/// `closed` : le système a détruit l'application en arrière-plan (téléphone). `follows_solo` :
/// la boucle vient de servir au jeu en solo.
///
/// # Errors
/// Fenêtre ou GPU inutilisable, serveur qui refuse le joueur.
pub fn run_session(
    mut session: NetSession,
    event_loop: &mut EventLoop<()>,
    closed: Option<Rc<dyn Fn() -> bool>>,
    follows_solo: bool,
) -> Result<()> {
    let options = &session.options;
    let assets = options.assets.clone();
    let screenshot = options.screenshot.clone();
    let admin_token = options.admin_token.clone();
    let net_graph = options.net_graph;
    let user_dir = options
        .project
        .as_ref()
        .map(|p| se_platform::paths::user_data_dir(&p.executable_name()));
    let multiplayer = options
        .project
        .as_ref()
        .and_then(|p| p.multiplayer.as_ref());
    let screens = PlayScreens::new(user_dir.as_deref(), multiplayer.is_none_or(|m| m.names))
        .with_keys(&assets, user_dir.as_deref());
    let mut pad = NetPad::new()?;
    pad.open();
    let (mut touch, problems) = NetTouch::load(&assets);
    for problem in problems {
        println!("commandes tactiles : {problem}");
    }
    let chosen = user_dir.as_ref().map(|dir| dir.join(USER_TOUCH_FILE));
    if let Some(path) = chosen.filter(|p| p.is_file()) {
        match se_input::TouchSettings::load(&path) {
            Ok(settings) => touch.input.choose(Some(settings)),
            Err(e) => println!("réglages tactiles du joueur ignorés : {e}"),
        }
    }
    let title = session
        .options
        .title
        .clone()
        .or_else(|| session.options.project.as_ref().map(|p| p.name.clone()))
        .unwrap_or_else(|| ENGINE_NAME.to_owned());
    // Un robot, un essai borné ou une capture n'ont personne devant l'écran.
    let limited = session.options.seconds.is_some() || session.options.bot != BotPattern::None;
    let durations = user_dir
        .clone()
        .unwrap_or_else(|| se_platform::paths::user_data_dir("simpleengine-essai"));
    let mut loading = LoadingScreen::new(&session.engine.world, &assets, &title, Some(&durations))?
        .automatic(limited);
    let address = session.options.server.to_string();
    loading.join(&mut session.engine, &address, session.fetching.is_some());
    event_loop.set_control_flow(ControlFlow::Poll);
    let now = Instant::now();
    let mut app = NetApp {
        session,
        window: None,
        renderer: None,
        gpu: GpuRecovery::default(),
        update_screen: UpdateScreen::new(assets.clone()),
        audio: None,
        volumes: None,
        window_choice: crate::player_options::WindowChoice::default(),
        xr_avatars: crate::vr::avatars::XrAvatars::default(),
        ime: ImeWindow::default(),
        typing_strip: TypingStrip::new(assets.clone()),
        trigger: false,
        net_graph: NetGraph::new(assets.clone(), net_graph),
        names: NameTags::new(assets.clone()),
        screens,
        on_pad: false,
        admin_panel: AdminPanel::new(assets.clone(), admin_token),
        hud: Hud::new(assets.clone()),
        textures: SceneTextures::new(assets.clone()),
        lit2d: None,
        models: SceneModels::beside_game(assets.clone()),
        camera: Camera2d::new(Vec2::ZERO, VIEW_HEIGHT),
        pressed: HashSet::new(),
        io: None,
        game_ui: None,
        reader: None,
        ui_failed: None,
        touch,
        pad,
        touch_overlay: TouchOverlay::new(assets),
        game_display: Vec::new(),
        user_dir,
        race_held: (false, false),
        mouse_captured: false,
        cursor: None,
        cursor_moved: false,
        click: false,
        last_frame: now,
        shown: None,
        clock: DisplayClock::default(),
        heavy: Duration::ZERO,
        image_period: Duration::ZERO,
        epoch: now,
        last_drawn: now,
        drawn_at: 0.0,
        refresh: Duration::from_micros(16_667),
        last_title: now,
        pacing: crate::pacing::Pacing::new(crate::pacing::PacingOptions::default()),
        frame_times: Vec::new(),
        logic_times: Vec::new(),
        last_image: None,
        error: None,
        loading,
        background: false,
        frame_gap: FrameGap::new(),
        rest: WindowRest::default(),
        closed,
        fps: (Instant::now(), 0),
        follows_solo,
        quit: false,
    };
    let user_dir = app.user_dir.clone();
    if let Some(dir) = &user_dir {
        app.session.open_choices(dir);
        let world = &mut app.session.engine.world;
        for error in crate::player_options::set_user_dir(world, dir)
            .into_iter()
            .chain(crate::accessibility::set_user_dir(
                world,
                &app.session.options.assets,
                dir,
            ))
            .chain(crate::auto_tune::set_dir(world, dir, true))
        {
            println!("{error}");
        }
    }
    if user_dir.is_some_and(|dir| app.session.open_player(&dir)) {
        app.ask_player();
    }
    crate::app::play_first();
    #[cfg(not(target_arch = "wasm32"))]
    let played = event_loop.run_app_on_demand(&mut app);
    // Une page qui joue en ligne est celle de `se_web`.
    #[cfg(target_arch = "wasm32")]
    let played: Result<()> = {
        let _ = event_loop;
        Err(anyhow::anyhow!(
            "ce jeu se joue en ligne : il lui faut un serveur"
        ))
    };
    if let Some(window) = &app.window {
        // L'hôte transmet sa partie : quelques secondes, fenêtre déjà fermée.
        window.set_visible(false);
    }
    app.session.friends.leave();
    played?;
    if let Err(e) = player_data::close(&mut app.session.engine.world) {
        println!("données du joueur : {e}");
    }
    if let Some(err) = app.error.take() {
        return Err(err);
    }
    if app.session.options.seconds.is_some()
        && let Some(report) = frame_report(&app.frame_times)
    {
        println!("{report}");
        if let Some(report) = logic_report(&app.logic_times) {
            println!("{report}");
        }
        println!("{}", app.pacing.report());
    }
    if let Some(path) = &screenshot {
        app.session.screenshot(path)?;
    }
    let status = app.session.exit_status();
    if cfg!(target_os = "android") {
        // Même raison qu'en solo : ne rien attendre. Le serveur, lui, est prévenu.
        app.session.net.disconnect();
        std::mem::forget(app);
    }
    status
}

/// Un serveur qui écoute sur toutes les interfaces annonce `http://0.0.0.0:port` (ou
/// `[::]`) : on remplace alors l'hôte par l'adresse à laquelle le client se connecte.
#[must_use]
pub fn public_mods_url(url: &str, server: SocketAddr) -> String {
    for any in ["0.0.0.0", "[::]"] {
        if let Some(rest) = url.strip_prefix(&format!("http://{any}")) {
            let host = match server.ip() {
                std::net::IpAddr::V4(ip) => ip.to_string(),
                std::net::IpAddr::V6(ip) => format!("[{ip}]"),
            };
            return format!("http://{host}{rest}");
        }
    }
    url.to_owned()
}

#[cfg(test)]
mod launch_tests {
    use super::{LAUNCH_FILE, NetOptions, launch_args, scripts_cache, server_address};

    /// Carte graphique lente (13 ms par image) et logique de 3 ms sur un écran à 165 Hz : pas de
    /// retard d'affichage. Le même temps de logique avec des images de 5 ms en demande un.
    #[test]
    fn a_slow_graphics_card_is_not_a_long_logic() {
        use super::heavy_turn;
        use std::time::Duration;

        let ms = Duration::from_millis;
        assert_eq!(heavy_turn(ms(3), ms(26), ms(13)), Duration::ZERO);
        assert_eq!(heavy_turn(ms(3), ms(6), ms(5)), ms(6));
        assert_eq!(heavy_turn(ms(45), ms(48), ms(17)), ms(48));
    }

    /// Tours de 45 ms, image toutes les 16,7 ms : ce qu'on montre est toujours entre les deux
    /// derniers états prêts, et avance à la vitesse du temps réel.
    #[test]
    fn a_long_logic_shows_what_is_already_received() {
        use super::display_position;
        use std::time::{Duration, Instant};

        let epoch = Instant::now();
        let turn = Duration::from_millis(45);
        let mut last = None;
        for image in 12..400u32 {
            let t = Duration::from_micros(16_667) * image;
            // Le tour en cours a commencé à `start` ; l'état prêt est celui du tour d'avant.
            let start = turn * (t.as_micros() / turn.as_micros()) as u32;
            let ready = (start - turn).as_secs_f64();
            let shown = display_position(epoch, epoch + t, turn);
            assert!(shown <= ready + 1e-9 && shown >= ready - turn.as_secs_f64() - 1e-9);
            if let Some(last) = last.replace(shown) {
                assert!((shown - last - 0.016_667).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn a_project_online_shows_its_own_images() {
        let dir = std::env::temp_dir().join(format!("se_net_projet_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("jeu.seproj");
        std::fs::write(
            &file,
            "name = \"Jeu\"\nversion = 1\nstart_scene = \"scenes/a.sescene\"\nfilter = \"nearest\"\n",
        )
        .unwrap();
        let parse = |more: &[&str]| {
            let mut args = vec!["--connect", "127.0.0.1:5000", "--project"];
            args.push(file.to_str().unwrap());
            args.extend(more);
            NetOptions::parse(args.into_iter().map(str::to_owned)).unwrap()
        };
        let options = parse(&[]);
        assert_eq!(options.assets, dir.join("assets"));
        let folder = [
            "--connect",
            "127.0.0.1:5000",
            "--project",
            dir.to_str().unwrap(),
        ];
        let folder = NetOptions::parse(folder.map(str::to_owned)).unwrap();
        assert_eq!(folder.assets, options.assets, "le dossier suffit");
        assert_eq!(options.filter, "nearest".parse().unwrap());
        assert_eq!(
            parse(&["--assets", "ailleurs"]).assets,
            std::path::Path::new("ailleurs")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_distributed_game_keeps_received_scripts_with_the_player() {
        let player = std::path::PathBuf::from("joueur");
        let dir = scripts_cache(Some(player.clone()), "Zoé 1");
        assert_eq!(dir, player.join("resource_cache").join("Zo__1"));
        assert!(scripts_cache(None, "a").starts_with(".simpleengine"));
    }

    #[test]
    fn a_distributed_game_joins_its_server() {
        let dir = std::env::temp_dir().join(format!("se_launch_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(launch_args(&dir).unwrap().is_none());
        let write = |text: &str| std::fs::write(dir.join(LAUNCH_FILE), text).unwrap();
        write(
            "version = 1\nconnect = \"127.0.0.1:5000\"\nsize = \"1280x720\"\nquality = \"auto\"\n",
        );
        let options = NetOptions::parse(launch_args(&dir).unwrap().unwrap()).unwrap();
        assert_eq!(options.server, "127.0.0.1:5000".parse().unwrap());
        assert_eq!(options.size, (1280, 720));
        assert!(options.name.starts_with("Visiteur "), "{}", options.name);
        // Sans taille écrite : la même fenêtre que le jeu en solo.
        write("version = 1\nconnect = \"127.0.0.1:5000\"\n");
        let options = NetOptions::parse(launch_args(&dir).unwrap().unwrap()).unwrap();
        assert_eq!(options.size, (1280, 720));
        // Entre amis : le jeu s'ouvre seul, et l'adresse changée après la compilation compte.
        write("version = 1\nconnect = \"192.168.1.20:5000\"\nmenu = true\n");
        assert!(launch_args(&dir).unwrap().is_none());
        let found = server_address(Some(&dir), "127.0.0.1:5000").unwrap();
        assert_eq!(found, "192.168.1.20:5000");
        assert_eq!(server_address(None, "a.fr:5000").unwrap(), "a.fr:5000");
        write("version = 2\nconnect = \"x\"\n");
        assert!(
            launch_args(&dir)
                .unwrap_err()
                .to_string()
                .contains("version 2")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod mods_url_tests {
    use super::public_mods_url;

    #[test]
    fn unspecified_host_takes_the_server_address() {
        let server = "217.182.175.155:5000".parse().unwrap();
        assert_eq!(
            public_mods_url("http://0.0.0.0:5000", server),
            "http://217.182.175.155:5000"
        );
        assert_eq!(
            public_mods_url("http://[::]:5000/x", server),
            "http://217.182.175.155:5000/x"
        );
        assert_eq!(
            public_mods_url("http://exemple.fr:5000", server),
            "http://exemple.fr:5000"
        );
    }
}
