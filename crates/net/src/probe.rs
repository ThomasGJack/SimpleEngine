//! Essai chiffré de la fluidité (phase 140) : un joueur témoin marche, un autre le regarde à
//! travers une mauvaise connexion simulée, image par image.
//!
//! L'essai tourne sur son propre fil, comme des joueurs sur leurs machines : le serveur ne
//! l'attend jamais. Un troisième joueur regarde avec la même connexion, mais avec un retard
//! fixe et sans mouvement prolongé, pour comparer.

use std::net::SocketAddr;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use glam::Vec3;
use serde::Serialize;

use crate::client::{ClientOptions, ClientState, NetClient};
use crate::interpolation::SmoothingSettings;
use crate::lag::LagSettings;
use crate::monitor::{NetHealth, NetSample};
use crate::movement::MoveInput;

/// Durée d'une image des joueurs témoins.
const FRAME: Duration = Duration::from_millis(16);
/// Temps donné aux joueurs témoins pour entrer et se voir.
const JOIN_TIMEOUT: Duration = Duration::from_secs(15);
/// Temps de mesure de la connexion avant de juger.
const WARM_UP: Duration = Duration::from_secs(4);
/// Vitesse apparente (part de la vitesse de marche) au-delà de laquelle l'image montre un saut.
const JUMP_SPEED: f32 = 1.7;
/// Vitesse apparente sous laquelle un marcheur paraît arrêté.
const STILL_SPEED: f32 = 0.2;
/// Images de suite à l'arrêt, alors que le joueur marche, à partir desquelles cela se voit.
const FREEZE_FRAMES: u32 = 3;

/// Réglages de l'essai.
#[derive(Debug, Clone)]
pub struct NetProbeSettings {
    /// Adresse du serveur.
    pub server: SocketAddr,
    /// Nom des joueurs témoins.
    pub name: String,
    /// Connexion simulée des spectateurs (dans chaque sens).
    pub lag: LagSettings,
    /// Durée de la mesure.
    pub duration: Duration,
    /// Jetons de connexion d'un serveur sécurisé (marcheur, spectateur, comparaison).
    pub connect_tokens: Option<[Vec<u8>; 3]>,
}

/// Ce qu'un spectateur a vu du marcheur.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SeenMotion {
    /// Images jugées (le marcheur avançait).
    pub frames: u32,
    /// Images où il a sauté.
    pub jumps: u32,
    /// Fois où il s'est figé en pleine marche.
    pub freezes: u32,
    /// Plus grande vitesse apparente, 1 = vitesse de marche.
    pub fastest: f32,
    /// Plus grand écart avec sa vraie position au même instant du serveur (m).
    pub worst_error_m: f32,
}

/// Résultat de l'essai.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NetProbeReport {
    /// Avec les réglages du serveur.
    pub seen: SeenMotion,
    /// Même connexion, retard fixe de 100 ms et arrêt net à chaque trou.
    pub without_smoothing: SeenMotion,
    /// Connexion mesurée par le spectateur.
    pub health: Option<NetHealth>,
    /// Ses 12 dernières secondes de mesures.
    #[serde(skip)]
    pub samples: Vec<NetSample>,
}

impl NetProbeReport {
    /// Critère de la phase 140 : le marcheur a été suivi, sans saut ni arrêt visible.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.seen.frames > 100 && self.seen.jumps == 0 && self.seen.freezes == 0
    }
}

/// Essai en cours.
#[derive(Debug)]
pub struct NetProbe {
    result: Receiver<Result<NetProbeReport, String>>,
}

impl NetProbe {
    /// Connecte les joueurs témoins, sur leur propre fil.
    ///
    /// # Errors
    /// Fil d'exécution impossible à créer.
    pub fn start(settings: NetProbeSettings) -> std::io::Result<Self> {
        let (tx, result) = channel();
        std::thread::Builder::new()
            .name("essai-reseau".to_owned())
            .spawn(move || {
                // Personne n'écoute plus : le serveur s'est arrêté.
                let _ = tx.send(run(&settings));
            })?;
        Ok(Self { result })
    }

    /// Résultat, dès qu'il est prêt ; n'attend jamais.
    pub fn poll(&self) -> Option<Result<NetProbeReport, String>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err("l'essai s'est arrêté sans résultat".to_owned()))
            }
        }
    }
}

/// Un spectateur et ce qu'il a vu.
struct Viewer {
    net: NetClient,
    last: Option<(Vec3, Vec3)>,
    still: u32,
    seen: SeenMotion,
}

impl Viewer {
    fn new(net: NetClient) -> Self {
        Self {
            net,
            last: None,
            still: 0,
            seen: SeenMotion::default(),
        }
    }

    /// Compare l'image courante à la précédente.
    fn judge(&mut self, walker: &NetClient, id: u32, speed: f32, dt: f32) {
        let now = self.net.render_tick().and_then(|tick| {
            let shown = self.net.display_pose(id)?.point();
            Some((shown, walker.received_pose(id, tick)?.point()))
        });
        let Some((shown, truth)) = now else {
            self.last = None;
            return;
        };
        let Some((last_shown, last_truth)) = self.last.replace((shown, truth)) else {
            return;
        };
        let step = (speed * dt).max(1e-4);
        let apparent = shown.distance(last_shown) / step;
        let walked = truth.distance(last_truth) / step;
        self.seen.fastest = self.seen.fastest.max(apparent);
        self.seen.worst_error_m = self.seen.worst_error_m.max(shown.distance(truth));
        if apparent > JUMP_SPEED {
            self.seen.jumps += 1;
        }
        if walked < 0.5 {
            self.still = 0;
            return;
        }
        self.seen.frames += 1;
        self.still = if apparent < STILL_SPEED {
            self.still + 1
        } else {
            0
        };
        if self.still == FREEZE_FRAMES {
            self.seen.freezes += 1;
        }
    }
}

/// Marche en carré : une seconde par côté.
fn square(seconds: f32) -> MoveInput {
    match (seconds as u32) % 4 {
        0 => MoveInput::new(1, 0),
        1 => MoveInput::new(0, 1),
        2 => MoveInput::new(-1, 0),
        _ => MoveInput::new(0, -1),
    }
}

fn run(settings: &NetProbeSettings) -> Result<NetProbeReport, String> {
    let connect = |index: usize, role: &str| {
        let mut options = ClientOptions::new(settings.server, format!("{} {role}", settings.name));
        options.reconnect_for = Duration::ZERO;
        options.connect_token = settings.connect_tokens.as_ref().map(|t| t[index].clone());
        if index > 0 {
            options.lag = settings.lag;
        }
        if index == 2 {
            options.smoothing = Some(SmoothingSettings {
                extend_ms: 0.0,
                ..SmoothingSettings::fixed(100.0)
            });
        }
        NetClient::connect(options).map_err(|e| e.to_string())
    };
    let mut walker = connect(0, "(marcheur)")?;
    let mut viewers = [
        Viewer::new(connect(1, "(spectateur)")?),
        Viewer::new(connect(2, "(comparaison)")?),
    ];
    let start = Instant::now();
    let mut last = start;
    let mut walking_since: Option<Instant> = None;
    loop {
        std::thread::sleep((last + FRAME).saturating_duration_since(Instant::now()));
        let now = Instant::now();
        let dt = now - last;
        last = now;
        let input = walking_since.map_or(MoveInput::default(), |since| {
            square((now - since).as_secs_f32())
        });
        walker.update(dt, input);
        for viewer in &mut viewers {
            viewer.net.update(dt, MoveInput::default());
        }
        for net in [&walker, &viewers[0].net, &viewers[1].net] {
            if let ClientState::Rejected(m) | ClientState::Disconnected(m) = net.state() {
                return Err(format!("le serveur a refusé un joueur témoin : {m}"));
            }
        }
        let id = walker.player().filter(|id| {
            walker.entities().contains_key(id)
                && viewers.iter().all(|v| v.net.entities().contains_key(id))
        });
        let Some(id) = id else {
            if now - start > JOIN_TIMEOUT {
                return Err(format!(
                    "les joueurs témoins ne se voient pas après {} s : serveur trop lent, ou \
                     point d'apparition trop dispersé",
                    JOIN_TIMEOUT.as_secs()
                ));
            }
            continue;
        };
        let walked = now - *walking_since.get_or_insert(now);
        if walked < WARM_UP {
            continue;
        }
        let speed = walker.player_speed();
        for viewer in &mut viewers {
            viewer.judge(&walker, id, speed, dt.as_secs_f32());
        }
        if walked >= WARM_UP + settings.duration {
            break;
        }
    }
    let health = viewers[0].net.health();
    let samples = viewers[0].net.monitor().samples().iter().copied().collect();
    let [seen, without_smoothing] = viewers.map(|mut v| {
        v.net.disconnect();
        v.seen
    });
    if seen.frames == 0 {
        return Err("le marcheur témoin n'a pas pu avancer : point d'apparition bloqué".to_owned());
    }
    Ok(NetProbeReport {
        seen,
        without_smoothing,
        health,
        samples,
    })
}
