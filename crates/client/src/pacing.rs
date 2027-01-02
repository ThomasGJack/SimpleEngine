//! Phase 97 — Tamis : rythme des images dans la fenêtre.
//!
//! Après chaque image : applique le mode de présentation et la latence voulus, compte
//! l'image dans les statistiques de cadence, les publie dans [`RenderInfo`] (outil MCP
//! `get_render_profile`, champ `cadence`), puis attend l'échéance du limiteur de FPS.
//!
//! Priorité des réglages : composant `AdvancedRendering` de la scène (outil MCP
//! `set_frame_pacing`), puis options de la ligne de commande (`--fps-limit`, `--present`,
//! `--latency`, `--created-frames`), puis réglage synchro verticale du joueur.

use std::time::{Duration, Instant};

use se_ecs::world::World;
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
    /// Une image créée entre deux vraies.
    pub created_frames: bool,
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
            "--created-frames" => {
                self.created_frames = match need()? {
                    "on" => true,
                    "off" => false,
                    v => {
                        return Err(format!("« --created-frames {v} » : on ou off attendu"));
                    }
                };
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
    /// Une image créée entre deux vraies.
    pub created_frames: bool,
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
        created_frames: options.created_frames || quality.is_some_and(|q| q.created_frames),
    }
}

/// Une image créée ne sert que si l'écran a la place d'en montrer deux par vraie image : sinon elle
/// prendrait celle d'une vraie, et le jeu répondrait moins vite.
#[derive(Debug, Clone, Copy, Default)]
struct Usefulness {
    useful: bool,
    /// Temps passé à penser le contraire (s).
    doubt: f32,
    /// Fois où arrêter était une erreur : on attend deux fois plus avant de réessayer.
    mistakes: i32,
}

impl Usefulness {
    /// `interval` : temps entre deux vraies images ; `load` : travail du processeur ou de la carte
    /// graphique, le plus long, pour une vraie image ; `refresh` : temps entre deux
    /// rafraîchissements de l'écran (ms).
    fn update(&mut self, interval: f32, load: f32, refresh: f32) -> bool {
        let says = if self.useful {
            load >= refresh * 1.5
        } else {
            interval > refresh * 1.7
        };
        if says == self.useful {
            self.doubt = 0.0;
        } else {
            self.doubt += (interval / 1000.0).min(0.1);
            let patience = if self.useful {
                2.0_f32.powi(self.mistakes)
            } else {
                1.0
            };
            if self.doubt >= patience {
                // Le jeu n'a pas suivi l'écran sans les images créées.
                if says {
                    self.mistakes = (self.mistakes + 1).min(6);
                }
                self.useful = says;
                self.doubt = 0.0;
            }
        }
        self.useful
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
    usefulness: Usefulness,
    /// Fin de l'image précédente, et rafraîchissement de l'écran (ms).
    last_real: Option<Instant>,
    refresh_ms: Option<f32>,
    /// Pourquoi aucune image n'est créée alors que le jeu en demande.
    creation_error: Option<String>,
    created: Option<se_render::CreatedFrames>,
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
            usefulness: Usefulness::default(),
            last_real: None,
            refresh_ms: None,
            creation_error: None,
            created: None,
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

    /// Bilan des images créées, si le jeu en montre.
    #[must_use]
    pub fn created(&self) -> Option<se_render::CreatedFrames> {
        self.created
    }

    /// « (+60 images créées) » à écrire après les vraies images par seconde ; vide s'il n'y en a pas.
    #[must_use]
    pub fn created_note(&self, fps: f64) -> String {
        match &self.created {
            Some(c) if c.created > 0 && c.real > 0 => format!(
                " (+ {:.0} images créées)",
                fps * (c.created as f64 / c.real as f64).min(1.0)
            ),
            _ => String::new(),
        }
    }

    /// Crée des images entre les vraies, si le jeu le demande et que l'écran peut les montrer.
    fn create_frames(&mut self, renderer: &mut WindowRenderer, wanted: bool, presented: bool) {
        let now = Instant::now();
        if self.refresh_ms.is_none() && wanted {
            self.refresh_ms = renderer.refresh_ms();
        }
        if presented && let Some(last) = self.last_real.replace(now) {
            let interval = now.duration_since(last).as_secs_f32() * 1000.0;
            let busy = (interval - renderer.surface_wait_ms()).max(0.0);
            let load = renderer
                .gpu_frame_ms()
                .map_or(f32::MAX, |gpu| (gpu as f32).max(busy));
            match self.refresh_ms {
                Some(refresh) => {
                    self.usefulness.update(interval, load, refresh);
                }
                None => self.usefulness.useful = true,
            }
        }
        let on = wanted && self.usefulness.useful;
        // Un échec ne se reproduit pas à chaque image.
        if !wanted {
            self.creation_error = None;
        }
        if on != renderer.creates_frames()
            && self.creation_error.is_none()
            && let Err(e) = renderer.set_frame_creation(on)
        {
            self.creation_error = Some(e.to_string());
        }
        self.created = renderer.created_frames();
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
        let created = self.created.map_or_else(String::new, |c| {
            format!(
                " ; {} images créées en plus, une image montrée toutes les {:.1} ms (irrégularité {:.0} %), vraie image retenue {:.1} ms",
                c.created,
                c.step_ms,
                c.uneven * 100.0,
                c.held_ms
            )
        });
        format!(
            "cadence : médiane {:.1} ms, 99e centile {:.1} ms, pire {:.1} ms, {} saccades ; {} images montrées pendant la logique, retard d'affichage {:.0} ms ; {} shaders compilés en cours de partie{created}",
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
        self.create_frames(renderer, target.created_frames, presented);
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
                    "created_frames".into(),
                    serde_json::json!({
                        "wanted": target.created_frames,
                        "active": renderer.creates_frames(),
                        "error": self.creation_error,
                        "shown": self.created,
                    }),
                );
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
            created_frames: false,
        };
        let none = resolve(None, &PacingOptions::default(), true);
        assert_eq!(
            none,
            PacingTarget {
                present: PresentChoice::Vsync,
                latency: 2,
                fps_limit: 0.0,
                created_frames: false,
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
    fn created_images_never_take_the_place_of_real_ones() {
        // Écran à 60 Hz, jeu à 50 images par seconde : il tomberait à 30.
        let mut choice = Usefulness::default();
        for _ in 0..200 {
            assert!(!choice.update(20.0, 20.0, 16.7));
        }
        // Écran à 144 Hz, jeu à 60 images par seconde.
        let mut choice = Usefulness::default();
        assert!(!choice.update(16.7, 16.0, 6.9), "on attend une seconde");
        for _ in 0..70 {
            choice.update(16.7, 16.0, 6.9);
        }
        assert!(choice.useful);
        // Une image lente ou rapide n'y change rien.
        assert!(choice.update(8.0, 3.0, 6.9));
        assert!(choice.update(16.7, 16.0, 6.9));
        // Le jeu s'allège : il peut suivre l'écran tout seul.
        let mut images = 0;
        while choice.update(13.9, 4.0, 6.9) {
            images += 1;
            assert!(images < 400, "elles devraient s'arrêter");
        }
        for _ in 0..1000 {
            assert!(!choice.update(6.9, 4.0, 6.9));
        }
        // Un jeu qui ne suit pas malgré un travail court ne fait pas clignoter le réglage.
        let mut changes = 0;
        for _ in 0..3600 {
            let before = choice.useful;
            changes += u32::from(choice.update(16.7, 4.0, 6.9) != before);
        }
        assert!(changes < 12, "{changes} changements en une minute");
    }

    #[test]
    fn command_line_flags_are_checked() {
        let mut o = PacingOptions::default();
        assert_eq!(o.parse_flag("--fps-limit", Some("120")), Ok(true));
        assert_eq!(o.parse_flag("--present", Some("fast")), Ok(true));
        assert_eq!(o.parse_flag("--latency", Some("1")), Ok(true));
        assert_eq!(o.parse_flag("--created-frames", Some("on")), Ok(true));
        assert!(o.parse_flag("--created-frames", Some("oui")).is_err());
        assert_eq!(o.parse_flag("--seconds", Some("3")), Ok(false));
        assert_eq!(
            o,
            PacingOptions {
                fps_limit: 120.0,
                present: Some(PresentChoice::Fast),
                latency: Some(1),
                created_frames: true,
            }
        );
        assert!(o.parse_flag("--present", Some("turbo")).is_err());
        assert!(o.parse_flag("--latency", Some("9")).is_err());
        assert!(o.parse_flag("--fps-limit", Some("5")).is_err());
        assert!(o.parse_flag("--fps-limit", None).is_err());
    }
}
