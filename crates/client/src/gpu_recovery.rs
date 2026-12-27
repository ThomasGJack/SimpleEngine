//! Phase 120 : le jeu survit à une perte du GPU (pilote réinitialisé ou mis à jour, carte
//! débranchée, mise en veille). L'état du jeu vit dans l'ECS : il suffit de rouvrir le
//! périphérique et de recharger textures et modèles.

use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use se_ecs::world::World;
use se_ecs::{
    AdvancedRendering, GpuLossRequest, GpuRecoveries, GpuRecoveryStep, HdrMode, HdrOutput,
};
use se_render::{HdrChoice, HdrRequest, WindowRecovery, WindowRenderer};

/// Délai entre deux essais tant que le pilote n'est pas revenu.
const RETRY_EVERY: Duration = Duration::from_millis(250);
/// Au-delà, le GPU ne reviendra pas : arrêt avec un message clair.
const GIVE_UP_AFTER: Duration = Duration::from_secs(30);
/// Pertes tolérées dans [`LOSS_WINDOW`] : un GPU qui tombe sans arrêt est en panne.
const MAX_LOSSES: usize = 5;
/// Relecture de l'écran et des réglages HDR : la fenêtre peut changer d'écran.
const HDR_CHECK_EVERY: Duration = Duration::from_millis(500);
/// Fenêtre de comptage de [`MAX_LOSSES`].
const LOSS_WINDOW: Duration = Duration::from_secs(60);

/// Où en est la reprise avant de dessiner une image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuState {
    /// Tout va bien : dessiner.
    Ready,
    /// Le périphérique vient d'être recréé : oublier textures et modèles, puis dessiner.
    Restored,
    /// Le pilote n'est pas encore revenu : ne rien dessiner cette fois.
    Waiting,
}

struct Pending {
    recovery: WindowRecovery,
    /// Vraie perte du GPU (sinon : passage en HDR ou retour, phase 124).
    loss: bool,
    since: Instant,
    next_try: Instant,
}

/// Étapes chronométrées d'une reprise.
pub(crate) struct Steps {
    last: Instant,
    list: Vec<GpuRecoveryStep>,
}

impl Steps {
    pub(crate) fn since(start: Instant) -> Self {
        Self {
            last: start,
            list: Vec::new(),
        }
    }

    /// Fin de l'étape en cours.
    pub(crate) fn done(&mut self, name: &'static str) {
        let now = Instant::now();
        self.list.push(GpuRecoveryStep {
            name,
            seconds: now.duration_since(self.last).as_secs_f32(),
        });
        self.last = now;
    }
}

/// Reprise du rendu d'une fenêtre.
#[derive(Default)]
pub struct GpuRecovery {
    pending: Option<Pending>,
    /// Reprise faite, première image pas encore affichée : début de la perte et raison.
    showing: Option<(Instant, String, Steps)>,
    losses: Vec<Instant>,
    /// Dernière lecture de l'écran et des réglages HDR.
    hdr_checked: Option<Instant>,
}

impl GpuRecovery {
    /// À appeler avant chaque image. Provoque la perte demandée par `test_gpu_loss`, remarque
    /// une perte réelle et recrée le rendu. `renderer` est vide tant que l'état est
    /// [`GpuState::Waiting`].
    ///
    /// # Errors
    /// GPU absent depuis plus de 30 s, ou perdu plus de 5 fois en une minute.
    pub fn check(
        &mut self,
        renderer: &mut Option<WindowRenderer>,
        world: &mut World,
    ) -> Result<GpuState> {
        let now = Instant::now();
        if world.remove_resource::<GpuLossRequest>().is_some()
            && let Some(r) = renderer.as_ref()
        {
            r.gpu().health.force_loss(&r.gpu().device);
        }
        if let Some(reason) = renderer.as_ref().and_then(|r| r.gpu().health.lost()) {
            self.losses
                .retain(|at| now.duration_since(*at) < LOSS_WINDOW);
            self.losses.push(now);
            if self.losses.len() > MAX_LOSSES {
                bail!(
                    "{reason} ; {} pertes en une minute : mettre à jour le pilote ou vérifier la carte graphique",
                    self.losses.len()
                );
            }
            if cfg!(target_arch = "wasm32") {
                bail!("{reason} ; rechargez la page pour reprendre");
            }
            eprintln!("[gpu] {reason} ; le rendu est relancé");
            self.pending = renderer.take().map(|r| Pending {
                recovery: r.into_recovery(),
                loss: true,
                since: now,
                next_try: now,
            });
        } else if self
            .hdr_checked
            .is_none_or(|t| now.duration_since(t) >= HDR_CHECK_EVERY)
            && let Some(r) = renderer.as_mut()
        {
            self.hdr_checked = Some(now);
            let reopen = r.set_hdr(hdr_request(world));
            publish_hdr(world, r);
            // Dans une page, le navigateur choisit la sortie : rien à rouvrir.
            if reopen && !cfg!(target_arch = "wasm32") {
                eprintln!("[rendu] sortie HDR : {}", r.hdr_status().reason);
                self.pending = renderer.take().map(|r| Pending {
                    recovery: r.into_recovery(),
                    loss: false,
                    since: now,
                    next_try: now,
                });
            }
        }
        let Some(pending) = &mut self.pending else {
            return Ok(GpuState::Ready);
        };
        if now < pending.next_try {
            return Ok(GpuState::Waiting);
        }
        match pending.recovery.restore() {
            Ok(restored) => {
                if pending.loss {
                    let mut steps = Steps::since(pending.since);
                    steps.done("carte graphique rouverte");
                    let reason = pending.recovery.reason().to_owned();
                    self.showing = Some((pending.since, reason, steps));
                }
                publish_hdr(world, &restored);
                self.pending = None;
                forget_in_world(world);
                *renderer = Some(restored);
                Ok(GpuState::Restored)
            }
            Err(e) if pending.since.elapsed() > GIVE_UP_AFTER => bail!(
                "{} ; aucun GPU utilisable depuis {} s ({e}) ; relancez le jeu",
                pending.recovery.reason(),
                GIVE_UP_AFTER.as_secs()
            ),
            Err(_) => {
                pending.next_try = Instant::now() + RETRY_EVERY;
                Ok(GpuState::Waiting)
            }
        }
    }

    /// `true` si l'échec du dessin vient d'une perte du GPU : la reprise se fera à l'image
    /// suivante au lieu d'arrêter le jeu.
    #[must_use]
    pub fn explains_failure(renderer: Option<&WindowRenderer>) -> bool {
        renderer.is_some_and(|r| r.gpu().health.lost().is_some())
    }

    /// Une image est affichée : la reprise en cours est finie, sa durée est publiée.
    pub fn frame_shown(&mut self, world: &mut World) {
        if let Some((since, reason, mut steps)) = self.showing.take() {
            steps.done("première image");
            record(world, since, reason, steps);
        }
    }
}

/// Phase 124 : sortie HDR voulue par la scène (composant `AdvancedRendering`).
fn hdr_request(world: &mut World) -> HdrRequest {
    let mut query = world.query::<&AdvancedRendering>();
    let Some(q) = query.iter(world).next() else {
        return HdrRequest::default();
    };
    let given = |v: f32| (v > 0.0).then_some(v);
    HdrRequest {
        choice: match q.hdr {
            HdrMode::Off => HdrChoice::Off,
            HdrMode::Auto => HdrChoice::Auto,
            HdrMode::On => HdrChoice::On,
        },
        paper_white: given(q.hdr_paper_white),
        peak: given(q.hdr_peak),
    }
}

/// Publie l'état de la sortie HDR (outil MCP `get_hdr_output`).
fn publish_hdr(world: &mut World, renderer: &WindowRenderer) {
    let value = serde_json::to_value(renderer.hdr_status()).unwrap_or_default();
    world.insert_resource(HdrOutput(value));
}

/// Oublie ce que le monde gardait de l'ancien périphérique : tissus simulés sur le GPU et
/// capacités de l'adaptateur (le nouveau peut ne pas offrir la même chose).
pub(crate) fn forget_in_world(world: &mut World) {
    if let Some(mut cloth) = world.get_non_send_mut::<crate::cloth_view::ClothSystem>() {
        cloth.gpu_lost();
    }
    if let Some(mut people) = world.get_non_send_mut::<crate::people_view::PeopleSystem>() {
        people.gpu_lost();
    }
    if let Some(mut view) = world.get_non_send_mut::<crate::loose_view::LooseView>() {
        view.gpu_lost();
    }
    if let Some(mut view) = world.get_non_send_mut::<crate::rubble_view::RubbleHeaps>() {
        view.gpu_lost();
    }
    if let Some(mut view) = world.get_non_send_mut::<crate::soil_bench_view::SoilBenchView>() {
        view.gpu_lost();
    }
    if let Some(mut flags) = world.get_non_send_mut::<crate::flag_view::FlagSystem>() {
        flags.gpu_lost();
    }
    if let Some(mut clothes) = world.get_non_send_mut::<crate::clothes_view::LivingClothes>() {
        clothes.gpu_lost();
    }
    world.remove_resource::<se_ecs::GpuCapabilities>();
}

/// Publie une reprise réussie (console et ressource [`GpuRecoveries`]).
pub(crate) fn record(world: &mut World, since: Instant, reason: String, steps: Steps) {
    let seconds = since.elapsed().as_secs_f32();
    let detail: Vec<String> = steps
        .list
        .iter()
        .map(|s| format!("{} {:.2} s", s.name, s.seconds))
        .collect();
    eprintln!(
        "[gpu] rendu revenu en {seconds:.2} s ({})",
        detail.join(", ")
    );
    let mut recoveries = world.get_resource_or_insert_with(GpuRecoveries::default);
    recoveries.count += 1;
    recoveries.last_seconds = seconds;
    recoveries.last_reason = reason;
    recoveries.last_steps = steps.list;
}
