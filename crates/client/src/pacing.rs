//! Phase 97 — Tamis : rythme des images dans la fenêtre.
//!
//! Après chaque image : applique le mode de présentation et la latence voulus, compte
//! l'image dans les statistiques de cadence, les publie dans [`RenderInfo`] (outil MCP
//! `get_render_profile`, champ `cadence`), puis attend l'échéance du limiteur de FPS.
//!
//! Priorité des réglages : composant `AdvancedRendering` de la scène (outil MCP
//! `set_frame_pacing`), puis options de la ligne de commande (`--fps-limit`, `--present`,
//! `--latency`), puis réglage synchro verticale du joueur.

use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use se_ecs::{AdvancedRendering, PresentMode, RenderInfo};
use se_render::{FrameLimiter, FrameStats, PresentChoice, WindowRenderer};

/// Intervalle de publication des statistiques dans le monde.
const PUBLISH_EVERY: Duration = Duration::from_millis(500);

/// Réglages de la ligne de commande.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PacingOptions {
    /// Limite de FPS (0 = aucune).
    pub fps_limit: f32,
    /// Mode de présentation imposé.
    pub present: Option<PresentChoice>,
    /// Latence maximale (images en attente).
    pub latency: Option<u32>,
}

impl PacingOptions {
    /// Lit une option de la ligne de commande ; `Ok(false)` si `flag` n'en est pas une.
    ///
    /// # Errors
    /// Valeur manquante ou invalide, avec les valeurs possibles.
    pub fn parse_flag(&mut self, flag: &str, value: Option<&str>) -> Result<bool, String> {
        let need = || value.ok_or_else(|| format!("« {flag} » attend une valeur"));
        match flag {
            "--fps-limit" => {
                let v = need()?;
                self.fps_limit = v
                    .parse::<f32>()
                    .ok()
                    .filter(|f| *f == 0.0 || (10.0..=1000.0).contains(f))
                    .ok_or_else(|| format!("« --fps-limit {v} » : 0 ou 10 à 1000 attendu"))?;
            }
            "--present" => {
                let v = need()?;
                self.present = Some(PresentChoice::parse(v).ok_or_else(|| {
                    format!("« --present {v} » inconnu, modes existants : vsync, fast, immediate")
                })?);
            }
            "--latency" => {
                let v = need()?;
                self.latency = Some(
                    v.parse::<u32>()
                        .ok()
                        .filter(|n| (1..=3).contains(n))
                        .ok_or_else(|| format!("« --latency {v} » : 1, 2 ou 3 attendu"))?,
                );
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// Réglages effectifs d'une image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PacingTarget {
    /// Mode de présentation demandé.
    pub present: PresentChoice,
    /// Images en attente au plus.
    pub latency: u32,
    /// Limite de FPS (0 = aucune).
    pub fps_limit: f32,
}

/// Réglages effectifs : scène, puis ligne de commande, puis synchro du joueur.
#[must_use]
pub fn resolve(
    quality: Option<&AdvancedRendering>,
    options: &PacingOptions,
    vsync: bool,
) -> PacingTarget {
    let player = if vsync {
        PresentChoice::Vsync
    } else {
        PresentChoice::Immediate
    };
    let present = quality
        .and_then(|q| q.present)
        .map(|p| match p {
            PresentMode::Vsync => PresentChoice::Vsync,
            PresentMode::Fast => PresentChoice::Fast,
            PresentMode::Immediate => PresentChoice::Immediate,
        })
        .or(options.present)
        .unwrap_or(player);
    let latency = match quality {
        Some(q) if q.frame_latency != 2 => q.frame_latency,
        _ => options.latency.unwrap_or(2),
    };
    let fps_limit = match quality {
        Some(q) if q.fps_limit > 0.0 => q.fps_limit,
        _ => options.fps_limit,
    };
    PacingTarget {
        present,
        latency,
        fps_limit,
    }
}

/// Rythme des images d'une fenêtre.
pub struct Pacing {
    options: PacingOptions,
    limiter: FrameLimiter,
    stats: FrameStats,
    last_target: Option<PacingTarget>,
    published: Option<Instant>,
    /// Phase 122 : images dessinées pendant un tick, et retard d'affichage.
    during_ticks: u64,
    lag: Duration,
    render_thread: bool,
    /// Shaders compilés en pleine partie.
    late_pipelines: u32,
}

impl Pacing {
    /// Rythme avec les options de la ligne de commande.
    #[must_use]
    pub fn new(options: PacingOptions) -> Self {
        Self {
            options,
            limiter: FrameLimiter::new(options.fps_limit),
            stats: FrameStats::default(),
            last_target: None,
            published: None,
            during_ticks: 0,
            lag: Duration::ZERO,
            render_thread: true,
            late_pipelines: 0,
        }
    }

    /// Phase 122 : images montrées pendant un tick depuis le lancement.
    #[must_use]
    pub fn during_ticks(&self) -> u64 {
        self.during_ticks
    }

    /// Statistiques de cadence.
    #[must_use]
    pub fn stats(&self) -> &FrameStats {
        &self.stats
    }

    /// Phase 122 : `false` si la scène ou `SE_RENDER_THREAD=off` garde tout sur un fil.
    #[must_use]
    pub fn render_thread(&self) -> bool {
        self.render_thread
    }

    /// Phase 122 : images montrées pendant un tick, et retard d'affichage en cours.
    ///
    /// `started` : début de la dernière image ; avec une limite de FPS, la suivante attend son
    /// tour.
    pub fn shown_during_tick(&mut self, images: &[Instant], started: Instant, lag: Duration) {
        for at in images {
            self.stats.tick(*at);
        }
        self.during_ticks += images.len() as u64;
        self.lag = lag;
        if !images.is_empty() {
            self.limiter.wait_after(started);
        }
    }

    /// Bilan de la cadence en une ligne.
    #[must_use]
    pub fn report(&self) -> String {
        let cadence = self.stats.summary();
        format!(
            "cadence : médiane {:.1} ms, 99e centile {:.1} ms, pire {:.1} ms, {} saccades ; {} images montrées pendant la logique, retard d'affichage {:.0} ms ; {} shaders compilés en cours de partie",
            cadence.p50_ms,
            cadence.p99_ms,
            cadence.max_ms,
            cadence.stutters,
            self.during_ticks,
            self.lag.as_secs_f64() * 1000.0,
            self.late_pipelines
        )
    }

    /// Temps à laisser entre deux débuts d'image pour un écran rafraîchi toutes les `refresh` :
    /// la période du limiteur, ou un peu moins que l'écran (la présentation attend l'écran).
    #[must_use]
    pub fn interval(&self, refresh: Duration) -> Duration {
        match self.last_target {
            Some(t) if t.fps_limit > 0.0 => {
                Duration::from_secs_f32(1.0 / t.fps_limit).max(refresh * 3 / 4)
            }
            _ => refresh * 3 / 4,
        }
    }

    /// À appeler après chaque image : réglages, statistiques, publication, attente.
    pub fn after_frame(
        &mut self,
        renderer: &mut WindowRenderer,
        world: &mut World,
        presented: bool,
        vsync: bool,
    ) {
        self.refresh(renderer, world, presented, vsync);
        self.limiter.wait();
    }

    /// Comme [`Self::after_frame`], sans attendre : le fil de rendu s'occupe de la cadence.
    pub fn refresh(
        &mut self,
        renderer: &mut WindowRenderer,
        world: &mut World,
        presented: bool,
        vsync: bool,
    ) {
        let quality = {
            let mut query = world.query::<&AdvancedRendering>();
            query.iter(world).next().copied()
        };
        self.render_thread = quality.as_ref().is_none_or(|q| q.render_thread)
            && std::env::var("SE_RENDER_THREAD").as_deref() != Ok("off");
        let mut target = resolve(quality.as_ref(), &self.options, vsync);
        if let Some(options) = world.get_resource::<crate::player_options::PlayerOptions>() {
            // Choix du joueur dans l'écran d'options.
            target.fps_limit = options.fps_limit().unwrap_or(target.fps_limit);
            if let Some(vsync) = options.vsync() {
                target.present = if vsync {
                    PresentChoice::Vsync
                } else {
                    PresentChoice::Immediate
                };
            }
        }
        renderer.set_present(target.present);
        renderer.set_frame_latency(target.latency);
        self.limiter.set_fps(target.fps_limit);
        if self.last_target.is_some_and(|t| t != target) {
            // Nouveau réglage : on mesure son effet seul.
            self.stats.clear();
        }
        self.last_target = Some(target);
        self.late_pipelines = renderer.late_pipelines();
        let now = Instant::now();
        if presented {
            self.stats.tick(now);
        }
        if self.published.is_none_or(|t| now - t >= PUBLISH_EVERY) {
            self.published = Some(now);
            let (mode, latency) = renderer.pacing();
            let summary = self.stats.summary();
            let mut value = serde_json::to_value(summary).unwrap_or_default();
            if let Some(map) = value.as_object_mut() {
                map.insert("present".into(), serde_json::json!(target.present.name()));
                map.insert(
                    "present_mode".into(),
                    serde_json::json!(format!("{mode:?}")),
                );
                map.insert(
                    "present_modes".into(),
                    serde_json::json!(
                        renderer
                            .present_modes()
                            .iter()
                            .map(|m| format!("{m:?}"))
                            .collect::<Vec<_>>()
                    ),
                );
                map.insert("frame_latency".into(), serde_json::json!(latency));
                map.insert(
                    "render_thread".into(),
                    serde_json::json!({
                        "enabled": self.render_thread,
                        "images_during_ticks": self.during_ticks,
                        "display_lag_ms": self.lag.as_secs_f64() * 1000.0,
                    }),
                );
                map.insert("fps_limit".into(), serde_json::json!(target.fps_limit));
            }
            if let Some(mut info) = world.get_resource_mut::<RenderInfo>()
                && info.cadence != value
            {
                info.cadence = value;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_overrides_command_line_and_player() {
        let options = PacingOptions {
            fps_limit: 60.0,
            present: Some(PresentChoice::Fast),
            latency: Some(1),
        };
        let none = resolve(None, &PacingOptions::default(), true);
        assert_eq!(
            none,
            PacingTarget {
                present: PresentChoice::Vsync,
                latency: 2,
                fps_limit: 0.0
            }
        );
        assert_eq!(
            resolve(None, &PacingOptions::default(), false).present,
            PresentChoice::Immediate
        );
        let cli = resolve(None, &options, true);
        assert_eq!(
            (cli.present, cli.latency, cli.fps_limit),
            (PresentChoice::Fast, 1, 60.0)
        );
        // Composant aux valeurs par défaut : la ligne de commande garde la main.
        let q = AdvancedRendering::default();
        assert_eq!(resolve(Some(&q), &options, true), cli);
        let q = AdvancedRendering {
            present: Some(PresentMode::Immediate),
            fps_limit: 144.0,
            frame_latency: 3,
            ..AdvancedRendering::default()
        };
        let scene = resolve(Some(&q), &options, true);
        assert_eq!(
            (scene.present, scene.latency, scene.fps_limit),
            (PresentChoice::Immediate, 3, 144.0)
        );
    }

    #[test]
    fn command_line_flags_are_checked() {
        let mut o = PacingOptions::default();
        assert_eq!(o.parse_flag("--fps-limit", Some("120")), Ok(true));
        assert_eq!(o.parse_flag("--present", Some("fast")), Ok(true));
        assert_eq!(o.parse_flag("--latency", Some("1")), Ok(true));
        assert_eq!(o.parse_flag("--seconds", Some("3")), Ok(false));
        assert_eq!(
            o,
            PacingOptions {
                fps_limit: 120.0,
                present: Some(PresentChoice::Fast),
                latency: Some(1)
            }
        );
        assert!(o.parse_flag("--present", Some("turbo")).is_err());
        assert!(o.parse_flag("--latency", Some("9")).is_err());
        assert!(o.parse_flag("--fps-limit", Some("5")).is_err());
        assert!(o.parse_flag("--fps-limit", None).is_err());
    }
}
