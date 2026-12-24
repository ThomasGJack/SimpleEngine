//! Fluidité sur mauvaise connexion au serveur (phase 140) : outils MCP `net_smoothing` et
//! `net_probe`.

use std::time::Duration;

use se_mcp::{McpRequest, Permission, ToolContent, ToolDef, ToolHints};
use se_net::probe::{NetProbe, NetProbeReport, NetProbeSettings};
use se_net::{LagSettings, NetSample, SmoothingSettings};
use serde_json::{Map, Value, json};

use crate::GameServer;
use crate::actions::ProbeAnswer;

/// Nom des joueurs témoins de `net_probe`.
const PROBE_NAME: &str = "Essai du réseau";
/// Aller-retour couvert par le rembobinage des tirs, en plus du retard d'affichage (ms).
const REWIND_RTT_MS: f32 = 200.0;
/// Taille de l'image du graphique : une colonne de 4 pixels par mesure.
const GRAPH: (u32, u32) = (4 * se_net::monitor::HISTORY as u32, 160);
/// Retard en haut du graphique (ms).
const GRAPH_MS: f32 = 300.0;

type Out = Result<(Vec<ToolContent>, String), String>;

/// Essai en cours et réponse attendue par l'IA.
pub struct NetProbeRun {
    probe: NetProbe,
    request: McpRequest,
    lag: LagSettings,
}

/// Outils de ce module.
#[must_use]
pub fn tool_defs() -> Vec<ToolDef> {
    let ms = json!({ "type": "number", "minimum": 0, "maximum": SmoothingSettings::MAX_MS });
    vec![
        ToolDef {
            name: "net_smoothing",
            description: "Lit ou règle la fluidité des autres joueurs quand la connexion est mauvaise. Sans argument : réglages en vigueur. `min_delay_ms` : retard d'affichage sur une bonne connexion (défaut 100) ; `max_delay_ms` : retard maximal quand la gigue et les pertes augmentent (défaut 200, égal au minimum = retard fixe) ; `extend_ms` : durée pendant laquelle un mouvement est prolongé faute de nouvelles (défaut 250, 0 = jamais). Appliqué tout de suite à tous les joueurs ; `previous` donne les valeurs d'avant, à renvoyer pour annuler. Pour garder un réglage après un redémarrage : section [smoothing] du .seserver.",
            schema: json!({ "type": "object", "properties": {
                "min_delay_ms": ms, "max_delay_ms": ms, "extend_ms": ms
            } }),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "net_probe",
            description: "Mesure ce que voit un joueur sur une mauvaise connexion : un joueur témoin marche en carré au point d'apparition, un autre le regarde avec `loss_percent` % de pertes (défaut 5), une variation de ± `jitter_ms` (défaut 50) et une latence aller-retour de `latency_ms` (défaut 120), puis tous partent. Renvoie `seen` (sauts, arrêts, vitesse apparente la plus forte, écart maximal avec la vraie position), `without_smoothing` (même connexion sans adaptation, pour comparer), la santé de la connexion et son graphique en PNG (hauteur = retard d'affichage jusqu'à 300 ms, rouge = instantané manquant, jaune = mouvement prolongé). `passed` : aucun saut ni arrêt visible. Dure `seconds` (défaut 10) + 5 s et demande 3 places libres.",
            schema: json!({ "type": "object", "properties": {
                "loss_percent": { "type": "number", "minimum": 0, "maximum": 50 },
                "jitter_ms": { "type": "number", "minimum": 0, "maximum": 200 },
                "latency_ms": { "type": "number", "minimum": 0, "maximum": 600 },
                "seconds": { "type": "integer", "minimum": 2, "maximum": 60 }
            } }),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
    ]
}

/// Applique les réglages aux joueurs et au rembobinage des tirs : un tireur est jugé sur ce
/// qu'il a vu, retard d'affichage compris. Renvoie le nombre de joueurs prévenus.
///
/// # Errors
/// Réglage hors limites.
pub fn apply(game: &mut GameServer, settings: SmoothingSettings) -> Result<usize, String> {
    let told = game
        .net
        .set_smoothing(settings)
        .map_err(|e| e.to_string())?;
    game.combat.config.max_rewind_ms = max_rewind_ms(&settings);
    Ok(told)
}

/// Plafond de rembobinage des tirs avec ces réglages (ms).
#[must_use]
pub fn max_rewind_ms(settings: &SmoothingSettings) -> f32 {
    // L'historique garde une seconde.
    (REWIND_RTT_MS + settings.max_delay_ms).min(1000.0)
}

/// Exécute un outil de ce module ; `None` si `tool` n'en fait pas partie. `net_probe` répond
/// plus tard : voir [`start_probe`].
pub fn call(game: &mut GameServer, tool: &str, args: &Map<String, Value>) -> Option<Out> {
    match tool {
        "net_smoothing" => Some(set(game, args)),
        "net_probe" => Some(Err(
            "net_probe répond après l'essai : l'appeler par MCP".to_owned()
        )),
        _ => None,
    }
}

fn number(args: &Map<String, Value>, key: &str) -> Result<Option<f32>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_f64()
            .map(|n| Some(n as f32))
            .ok_or_else(|| format!("argument « {key} » invalide : nombre attendu, reçu {v}")),
    }
}

fn set(game: &mut GameServer, args: &Map<String, Value>) -> Out {
    let previous = game.net.config().smoothing;
    let mut settings = previous;
    for (key, field) in [
        ("min_delay_ms", &mut settings.min_delay_ms),
        ("max_delay_ms", &mut settings.max_delay_ms),
        ("extend_ms", &mut settings.extend_ms),
    ] {
        if let Some(value) = number(args, key)? {
            *field = value;
        }
    }
    let told = if settings == previous {
        0
    } else {
        apply(game, settings)?
    };
    let summary = format!(
        "retard de {} à {} ms, mouvement prolongé {} ms",
        settings.min_delay_ms, settings.max_delay_ms, settings.extend_ms
    );
    let value = json!({
        "settings": settings,
        "previous": previous,
        "players_told": told,
        "max_rewind_ms": game.combat.config.max_rewind_ms,
    });
    Ok((vec![ToolContent::Json(value)], summary))
}

/// Lance l'essai demandé par `request` ; la réponse part quand il est fini. `Some` : refusé
/// tout de suite.
pub(crate) fn start_probe(game: &mut GameServer, request: McpRequest) -> Option<ProbeAnswer> {
    let started = settings(game, &request.args).and_then(|s| {
        let lag = s.lag;
        NetProbe::start(s)
            .map(|probe| (probe, lag))
            .map_err(|e| format!("essai impossible à lancer : {e}"))
    });
    match started {
        Ok((probe, lag)) => {
            game.net_probe = Some(NetProbeRun {
                probe,
                request,
                lag,
            });
            None
        }
        Err(e) => Some(ProbeAnswer {
            request,
            result: Err(e),
        }),
    }
}

fn settings(game: &GameServer, args: &Map<String, Value>) -> Result<NetProbeSettings, String> {
    if game.net_probe.is_some() {
        return Err("un essai est déjà en cours : attendre son résultat".to_owned());
    }
    let value = |key: &str, default: f32, max: f32| {
        let n = number(args, key)?.unwrap_or(default);
        if (0.0..=max).contains(&n) {
            Ok(n)
        } else {
            Err(format!("« {key} » = {n} : entre 0 et {max} attendu"))
        }
    };
    let loss = value("loss_percent", 5.0, 50.0)?;
    let jitter = value("jitter_ms", 50.0, 200.0)?;
    let latency = value("latency_ms", 120.0, 600.0)?;
    let seconds = value("seconds", 10.0, 60.0)?.max(2.0);
    let connect_tokens = if game.net.is_secure() {
        // Les vrais joueurs tirent leur identifiant au hasard ; ceux-ci sont réservés.
        let token = |n: u64| {
            game.net
                .issue_connect_token(u64::MAX - 1400 - n)
                .map_err(|e| e.to_string())
        };
        Some([token(0)?, token(1)?, token(2)?])
    } else {
        None
    };
    Ok(NetProbeSettings {
        server: crate::actions::probe_address(game)?,
        name: PROBE_NAME.to_owned(),
        lag: LagSettings {
            latency: Duration::from_secs_f32(latency / 2000.0),
            jitter: Duration::from_secs_f32(jitter / 1000.0),
            loss: loss / 100.0,
        },
        duration: Duration::from_secs_f32(seconds),
        connect_tokens,
    })
}

/// `Some` : l'essai en cours vient de finir.
pub(crate) fn advance_probe(game: &mut GameServer) -> Option<ProbeAnswer> {
    let result = game.net_probe.as_ref()?.probe.poll()?;
    let run = game.net_probe.take()?;
    Some(ProbeAnswer {
        request: run.request,
        result: result.and_then(|report| describe(&report, &run.lag)),
    })
}

fn describe(report: &NetProbeReport, lag: &LagSettings) -> Out {
    let summary = format!(
        "{} : {} sauts et {} arrêts sur {} images (sans adaptation : {} et {})",
        if report.passed() {
            "fluide"
        } else {
            "saccadé"
        },
        report.seen.jumps,
        report.seen.freezes,
        report.seen.frames,
        report.without_smoothing.jumps,
        report.without_smoothing.freezes,
    );
    let value = json!({
        "passed": report.passed(),
        "connection": {
            "latency_ms": (lag.latency.as_secs_f32() * 2000.0).round(),
            "jitter_ms": (lag.jitter.as_secs_f32() * 1000.0).round(),
            "loss_percent": (lag.loss * 1000.0).round() / 10.0,
        },
        "seen": report.seen,
        "without_smoothing": report.without_smoothing,
        "health": report.health,
    });
    Ok((
        vec![
            ToolContent::Json(value),
            ToolContent::Png(graph(&report.samples)?),
        ],
        summary,
    ))
}

/// Même graphique que celui du joueur (F8), en PNG.
fn graph(samples: &[NetSample]) -> Result<Vec<u8>, String> {
    let (width, height) = GRAPH;
    let mut image = image::RgbaImage::from_pixel(width, height, image::Rgba([20, 20, 24, 255]));
    let first = se_net::monitor::HISTORY.saturating_sub(samples.len()) as u32;
    for (i, sample) in (0..).zip(samples) {
        let color = if sample.missing > 0 {
            [229, 72, 77, 255]
        } else if sample.extended > 0 {
            [245, 197, 66, 255]
        } else {
            [95, 191, 127, 255]
        };
        let bar = (sample.delay_ms / GRAPH_MS).clamp(0.01, 1.0) * height as f32;
        for y in height.saturating_sub(bar as u32)..height {
            for x in 0..3 {
                let x = (first + i) * 4 + x;
                if x < width {
                    image.put_pixel(x, y, image::Rgba(color));
                }
            }
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| format!("graphique impossible à écrire : {e}"))?;
    Ok(out.into_inner())
}
