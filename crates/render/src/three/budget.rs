//! Phase 94 — Tamis 4 : budget de temps par image et qualité automatique.
//!
//! [`BudgetController`] lisse le temps d'image mesuré et choisit un palier de 0 (qualité
//! demandée) à [`MAX_BUDGET_LEVEL`] ; [`apply_level`] retire au réglage, palier après
//! palier, ce qui coûte le plus pour le moins de perte visible. Hystérésis : on descend
//! vite (dépassement tenu une demi-seconde), on remonte lentement (deux secondes de
//! marge), et on attend une seconde après chaque changement (les temps GPU arrivent avec
//! deux images de retard). Une charge qui saute d'un coup (phase 184) n'attend pas : après
//! quelques images nettement trop longues, on descend d'autant de paliers qu'il en faut.
//!
//! Le temps mesuré est le temps GPU quand le GPU fournit des horodatages : les paliers
//! allègent surtout le GPU, donc une image limitée par le CPU (tri, physique, scripts)
//! ne fait pas baisser la qualité pour rien. Une image dure pourtant un peu plus que le travail
//! du GPU : [`image_time`] en tient compte. Sans horodatage, c'est le temps entre deux images.

use serde::Serialize;

use super::post::{AntiAliasing, FrameBudget, PostSettings};

/// Dernier palier de qualité automatique.
pub const MAX_BUDGET_LEVEL: u8 = 6;

/// Dépassement tenu avant de descendre d'un palier, en secondes.
const DOWN_AFTER: f32 = 0.5;
/// Marge tenue avant de remonter d'un palier, en secondes.
const UP_AFTER: f32 = 2.0;
/// Attente après un changement de palier, en secondes.
const COOLDOWN: f32 = 1.0;
/// Au-dessus de `target × DOWN_RATIO` : trop lent.
const DOWN_RATIO: f32 = 1.05;
/// Une image compte pour `target × OUTLIER` au plus : l'arrivée d'une scène ou un shader
/// compilé (plusieurs secondes au téléphone) ne fait pas baisser la qualité pour longtemps.
const OUTLIER: f32 = 1.5;
/// Dépassement qu'une seule image peut ajouter, en secondes.
const ONE_FRAME: f32 = 0.1;
/// Phase 184 : au-dessus de `target × BURST_RATIO`, la charge a sauté ; au-dessus de
/// `target × STALL`, c'est un incident (chargement, shader compilé) qui ne dit rien de la suite.
const BURST_RATIO: f32 = 1.2;
const STALL: f32 = 3.0;
/// Images trop longues de suite avant de réagir, et attente ensuite : le temps que la mesure voie
/// l'effet (deux images de retard sur la carte).
const BURST_FRAMES: u32 = 4;
const BURST_WAIT: f32 = 0.08;
/// Une hausse plus modeste, au-dessus de `target × RISE_RATIO`, retire un palier si toutes les
/// images de cette durée (s) dépassent : l'attente lente laisserait l'image trop longue des secondes.
const RISE_RATIO: f32 = 1.03;
const RISE_AFTER: f32 = 0.1;
/// Après une baisse, une image encore trop longue pendant cette durée (s) en demande une autre.
const RISE_AGAIN: f32 = 0.05;
/// Une baisse vise nettement sous le temps visé. À 0,95, une charge doublée s'arrêtait souvent au
/// palier 2, à 88 % du budget en moyenne : les écarts ordinaires d'une image à l'autre le
/// dépassaient encore plusieurs secondes (RTX 5070 Ti, 1er janvier 2027, `banc_scene --mode surge`).
const AIM: f32 = 0.85;
/// Part du temps qui reste à chaque palier avec les rayons : mesures de `banc_scene --mode levels` sur
/// RTX 5070 Ti, 31 décembre 2026, scène complète en 1080p. Le premier palier y rend bien moins que
/// les autres : le croire égal aux autres laissait l'image collée au budget.
const LEFT_WITH_RAYS: [f32; MAX_BUDGET_LEVEL as usize + 1] =
    [1.0, 0.95, 0.80, 0.68, 0.57, 0.46, 0.46];
/// Sans les rayons, un palier rend environ un cinquième du temps.
const LEFT_BY_LEVEL: f32 = 0.8;
/// Images que la carte met à montrer l'effet d'un changement.
const LAG: u32 = 2;
/// Ce qu'une image dure de plus que le travail du GPU, au plus : remise des commandes, affichage.
/// Mesuré sur RTX 5070 Ti : 7,46 ms par image pour 6,96 de GPU.
const AROUND_GPU: f32 = 1.08;
/// En dessous de `target × UP_RATIO` : assez de marge pour remonter.
const UP_RATIO: f32 = 0.7;

/// État du budget de temps (profil, outil MCP `get_render_profile`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct BudgetStats {
    /// Baisse automatique active.
    pub enabled: bool,
    /// Temps visé, en ms.
    pub target_ms: f32,
    /// Temps lissé mesuré, en ms.
    pub measured_ms: f32,
    /// Palier actuel (0 = qualité demandée).
    pub level: u8,
    /// Ce que le palier a retiré, dans l'ordre.
    pub reductions: Vec<&'static str>,
    /// Changements de palier depuis le début.
    pub changes: u32,
}

/// Contrôleur du budget de temps (voir le module).
#[derive(Debug, Clone, Default)]
pub struct BudgetController {
    level: u8,
    smoothed: f32,
    over: f32,
    under: f32,
    cooldown: f32,
    changes: u32,
    /// Images trop longues de suite.
    burst: u32,
    /// Durée (s) de la suite d'images un peu trop longues en cours.
    rise: f32,
    /// Images dont la mesure date d'avant la dernière baisse.
    lag: u32,
    /// Temps restant (s) où une hausse demande vite une autre baisse.
    again: f32,
    /// L'image se sert des rayons : ses paliers ne rendent pas le même temps.
    rays: bool,
}

/// Durée d'une image (ms) à tenir sous le budget : le temps du GPU, et ce qui l'entoure quand c'est
/// lui qui donne la cadence. `dt` : secondes depuis l'image précédente. Une image que le processeur
/// ou l'écran retient ne compte pas pour plus que le GPU.
#[must_use]
pub(super) fn image_time(gpu_ms: f32, dt: f32) -> f32 {
    (dt * 1000.0).clamp(gpu_ms, gpu_ms * AROUND_GPU)
}

impl BudgetController {
    /// Palier actuel.
    #[must_use]
    pub fn level(&self) -> u8 {
        self.level
    }

    /// Contrôleur déjà au palier `level`.
    #[cfg(test)]
    pub(super) fn at(level: u8) -> Self {
        Self {
            level,
            ..Self::default()
        }
    }

    /// L'image à venir se sert ou non des rayons.
    pub(super) fn set_rays(&mut self, rays: bool) {
        self.rays = rays;
    }

    /// Premier palier plus bas dont l'image, longue de `ratio` fois le budget au palier actuel,
    /// passe dessous ; le dernier si aucun ne suffit.
    fn level_for(&self, ratio: f32) -> u8 {
        let left = |level: u8| {
            if self.rays {
                LEFT_WITH_RAYS[usize::from(level.min(MAX_BUDGET_LEVEL))]
            } else {
                LEFT_BY_LEVEL.powi(level.into())
            }
        };
        let now = left(self.level);
        (self.level + 1..MAX_BUDGET_LEVEL)
            .find(|level| ratio * left(*level) / now <= AIM)
            .unwrap_or(MAX_BUDGET_LEVEL)
    }

    /// Le dernier changement n'est pas encore à l'image : les mesures en route datent d'avant lui.
    pub(super) fn hold(&mut self) {
        self.lag = LAG;
        self.burst = 0;
        self.rise = 0.0;
    }

    /// Ajoute la mesure d'une image (`frame_ms`) arrivée `dt` secondes après la
    /// précédente ; renvoie le palier à appliquer.
    pub fn update(&mut self, settings: &FrameBudget, frame_ms: f32, dt: f32) -> u8 {
        if !settings.enabled {
            *self = Self {
                changes: self.changes,
                ..Self::default()
            };
            return 0;
        }
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.5)
        } else {
            0.0
        };
        if frame_ms.is_finite() && frame_ms > 0.0 {
            let ratio = frame_ms / settings.target_ms;
            if ratio < BURST_RATIO {
                self.burst = 0;
            } else if ratio < STALL {
                self.burst += 1;
            }
            if ratio < RISE_RATIO {
                self.rise = 0.0;
            } else if ratio < STALL && self.lag == 0 {
                self.rise += dt.min(RISE_AFTER / BURST_FRAMES as f32);
            }
            self.lag = self.lag.saturating_sub(1);
            self.again = (self.again - dt).max(0.0);
            // Pendant l'attente d'une baisse lente, l'image ne doit pas rester trop longue pour autant.
            let waiting = self.cooldown > 0.0;
            let burst = self.burst >= BURST_FRAMES + frames(BURST_WAIT, dt) * u32::from(waiting);
            let rise = self.rise
                >= if self.again > 0.0 {
                    RISE_AGAIN
                } else {
                    RISE_AFTER
                };
            if (burst || rise) && ratio < STALL && self.level < MAX_BUDGET_LEVEL {
                self.level = self.level_for(ratio);
                self.changed();
                (self.lag, self.again) = (LAG, COOLDOWN);
                self.smoothed = settings.target_ms;
                return self.level;
            }
            let frame_ms = frame_ms.min(settings.target_ms * OUTLIER);
            // Moyenne glissante d'environ un quart de seconde.
            let k = (dt / 0.25).clamp(0.05, 1.0);
            self.smoothed = if self.smoothed > 0.0 {
                self.smoothed + (frame_ms - self.smoothed) * k
            } else {
                frame_ms
            };
        }
        if self.cooldown > 0.0 {
            self.cooldown -= dt;
            return self.level;
        }
        let target = settings.target_ms;
        if self.smoothed > target * DOWN_RATIO {
            self.over += dt.min(ONE_FRAME);
            self.under = 0.0;
        } else if self.smoothed < target * UP_RATIO {
            self.under += dt;
            self.over = 0.0;
        } else {
            self.over = 0.0;
            self.under = 0.0;
        }
        if self.over >= DOWN_AFTER && self.level < MAX_BUDGET_LEVEL {
            self.level += 1;
            self.changed();
        } else if self.under >= UP_AFTER && self.level > 0 {
            self.level -= 1;
            self.changed();
        }
        self.level
    }

    fn changed(&mut self) {
        self.over = 0.0;
        self.under = 0.0;
        self.burst = 0;
        self.rise = 0.0;
        self.cooldown = COOLDOWN;
        self.changes += 1;
    }

    /// État pour le profil.
    #[must_use]
    pub fn stats(&self, settings: &FrameBudget) -> BudgetStats {
        let mut probe = PostSettings::default();
        BudgetStats {
            enabled: settings.enabled,
            target_ms: settings.target_ms,
            measured_ms: self.smoothed,
            level: self.level,
            reductions: apply_level(&mut probe, self.level),
            changes: self.changes,
        }
    }
}

/// Images que dure `time` à `dt` secondes l'une.
fn frames(time: f32, dt: f32) -> u32 {
    (time / dt.max(1e-3)).ceil() as u32
}

/// Retire au réglage ce que coûte le palier `level` (cumulatif) ; renvoie la liste de ce
/// qui a été retiré.
pub fn apply_level(s: &mut PostSettings, level: u8) -> Vec<&'static str> {
    let mut done = Vec::new();
    let min_scale = s.budget.min_render_scale.clamp(0.25, 1.0);
    let scale = |s: &mut PostSettings, factor: f32| {
        s.render_scale = (s.render_scale * factor).max(min_scale.min(s.render_scale));
    };
    let rays = s.ray_tracing.wants_hybrid();
    if level >= 1 {
        // Effets chers et peu visibles en mouvement. Avec les rayons, SSR et SSAO ne servent déjà
        // plus : ce sont les rayons et le nombre de pixels qui coûtent.
        let rt = &mut s.ray_tracing;
        rt.ao_samples = (rt.ao_samples / 2).max(1);
        rt.shadow_samples = (rt.shadow_samples / 2).max(1);
        if rays {
            s.lueur.rays_per_probe = (s.lueur.rays_per_probe / 2).max(16);
            scale(s, 0.9);
        }
        s.ssr.enabled = false;
        s.motion_blur.enabled = false;
        s.depth_of_field.enabled = false;
        s.ssao.samples = (s.ssao.samples / 2).max(4);
        done.push(if rays {
            "échelle 90 %, moitié moins de rayons, flou"
        } else {
            "reflets écran, flou, SSAO allégée"
        });
    }
    if level >= 2 {
        scale(s, if rays { 0.9 } else { 0.85 });
        s.shadows.resolution = (s.shadows.resolution / 2).max(512);
        s.shadows.point_resolution = (s.shadows.point_resolution / 2).max(128);
        s.contact_shadows.enabled = false;
        done.push("échelle réduite, ombres moitié");
    }
    if level >= 3 {
        s.ssao.enabled = false;
        s.reflections.enabled = false;
        s.bloom.levels = s.bloom.levels.saturating_sub(2).max(2);
        s.gi.probes_per_frame = 1;
        s.lueur.rays_per_probe = 16;
        s.lueur.reflections = false;
        s.ray_tracing.reflections = false;
        done.push("SSAO, reflets par rayons et sonde, bloom réduit, Lueur allégée");
    }
    if level >= 4 {
        scale(s, 0.8);
        // À deux, l'ombre d'un petit objet à quelques mètres fondait presque entière.
        s.shadows.cascades = s.shadows.cascades.min(3);
        s.shadows.point_shadows = false;
        s.culling.min_screen_px = (s.culling.min_screen_px * 2.0).max(3.0);
        done.push("échelle -20 %, 3 cascades, petits objets écartés");
    }
    if level >= 5 {
        scale(s, 0.8);
        s.msaa = 1;
        if s.anti_aliasing == AntiAliasing::Taa {
            s.anti_aliasing = AntiAliasing::Smaa;
        }
        s.lueur.cascades = s.lueur.cascades.min(2);
        s.ray_tracing.bounce_light = false;
        s.shadows.cascades = s.shadows.cascades.min(2);
        s.shadows.distance = s.shadows.distance.min(40.0);
        done.push(
            "échelle -20 %, sans MSAA ni TAA ni rebonds par pixel, 2 cascades, ombres à 40 m",
        );
    }
    if level >= 6 {
        s.render_scale = min_scale.min(s.render_scale);
        s.lueur.enabled = false;
        s.gi.enabled = false;
        s.ray_tracing.ao = false;
        s.shadows.cascades = 1;
        done.push("échelle minimale, sans GI");
    }
    done
}

/// Période de mise à jour (s) de ce qui est à `distance` m de la caméra : 0 = à chaque
/// image, 1/15 s au-delà de `far`, 1/7,5 s au-delà de `2 × far`.
#[must_use]
pub fn far_update_period(distance: f32, far: f32) -> f32 {
    if far <= 0.0 || !distance.is_finite() || distance < far {
        0.0
    } else if distance < far * 2.0 {
        1.0 / 15.0
    } else {
        1.0 / 7.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> FrameBudget {
        FrameBudget {
            enabled: true,
            ..FrameBudget::default()
        }
    }

    #[test]
    fn slow_frames_lower_quality_then_margin_raises_it_back() {
        let mut c = BudgetController::default();
        let b = on();
        // 30 ms pendant 3 s à 60 images/s : plusieurs paliers.
        for _ in 0..180 {
            c.update(&b, 30.0, 1.0 / 60.0);
        }
        let low = c.level();
        assert!(low >= 2, "palier {low}");
        // 5 ms pendant 20 s : retour à 0.
        for _ in 0..1200 {
            c.update(&b, 5.0, 1.0 / 60.0);
        }
        assert_eq!(c.level(), 0);
    }

    #[test]
    fn one_endless_frame_does_not_lower_quality() {
        let mut c = BudgetController::default();
        c.update(&on(), 6_600.0, 0.5);
        for _ in 0..600 {
            c.update(&on(), 14.0, 1.0 / 60.0);
        }
        assert_eq!(c.stats(&on()).changes, 0);
    }

    #[test]
    fn a_doubled_load_comes_back_under_budget_in_a_quarter_second() {
        let b = on();
        let loads = [1.1_f32, 1.15, 1.25, 1.4, 1.7, 2.0];
        for (load, rate) in loads.into_iter().flat_map(|l| [(l, 60.0), (l, 140.0)]) {
            let mut c = BudgetController::default();
            for _ in 0..120 {
                c.update(&b, b.target_ms * 0.95, 1.0 / rate);
            }
            assert_eq!(c.level(), 0);
            // Chaque palier rend un cinquième du temps ; la carte répond deux images plus tard.
            let mut shown = [0_u8; 3];
            let mut back = None;
            for image in 0..240 {
                let ms = b.target_ms * 0.95 * load * 0.8_f32.powi(shown[2].into());
                shown = [c.update(&b, ms, 1.0 / rate), shown[0], shown[1]];
                if ms > b.target_ms * RISE_RATIO {
                    back = None;
                } else {
                    back = back.or(Some(image));
                }
            }
            let back = back.unwrap();
            let back = back as f32 / rate;
            assert!(back <= 0.25, "charge {load} à {rate} images/s : {back} s");
        }
    }

    /// Avec les rayons, le premier palier rend peu : une hausse de quelques centièmes doit quand même
    /// ramener l'image nettement sous le budget, et pas juste à son ras.
    #[test]
    fn with_rays_a_rise_ends_clearly_under_budget() {
        let b = on();
        for load in [1.04_f32, 1.1, 1.18, 1.3, 1.5, 2.0] {
            let mut c = BudgetController::default();
            c.set_rays(true);
            let mut shown = [0_u8; 3];
            let mut last = 0.0;
            for _ in 0..70 {
                let left = LEFT_WITH_RAYS[usize::from(shown[2])];
                last = b.target_ms * load * left;
                shown = [c.update(&b, last, 1.0 / 140.0), shown[0], shown[1]];
            }
            // Au dernier palier il n'y a plus rien à retirer : tenir le budget suffit.
            let aim = if c.level() == MAX_BUDGET_LEVEL {
                1.0
            } else {
                AIM
            };
            assert!(last <= b.target_ms * aim, "charge {load} : {last} ms");
            // Et sans aller plus bas qu'il ne faut.
            let above = LEFT_WITH_RAYS[usize::from(c.level()) - 1];
            assert!(load * above > AIM, "charge {load} : palier {}", c.level());
        }
    }

    /// La carte tient le budget de justesse, l'image non : elle doit s'alléger quand même. Une
    /// image que le processeur retient ne coûte rien à la qualité.
    #[test]
    fn what_surrounds_the_card_counts_only_when_the_card_sets_the_pace() {
        assert_eq!(image_time(7.5, 0.0080), 8.0);
        assert_eq!(image_time(7.5, 0.0400), 7.5 * AROUND_GPU);
        assert_eq!(image_time(7.5, 0.0020), 7.5);
        let b = on();
        let level = |gpu: f32, dt: f32| {
            let mut c = BudgetController::default();
            // Un sixième de seconde : la première réaction.
            for _ in 0..10 {
                c.update(&b, image_time(gpu, dt), dt);
            }
            c.level()
        };
        let target = b.target_ms;
        assert!(level(target * 1.02, target * 1.09e-3) > 0);
        assert_eq!(level(target * 0.9, target * 2e-3), 0);
    }

    #[test]
    fn a_short_rise_does_not_lower_quality() {
        let mut c = BudgetController::default();
        let b = on();
        for i in 0..600 {
            // Cinq images un peu trop longues de temps en temps.
            let ratio = if i % 60 < 5 { 1.15 } else { 0.95 };
            c.update(&b, b.target_ms * ratio, 1.0 / 60.0);
        }
        assert_eq!(c.stats(&b).changes, 0);
    }

    #[test]
    fn a_loading_stall_is_not_a_burst() {
        let mut c = BudgetController::default();
        for i in 0..600 {
            // Dix images de chargement très longues, d'affilée.
            let ms = if (100..110).contains(&i) { 200.0 } else { 12.0 };
            c.update(&on(), ms, 1.0 / 60.0);
        }
        assert_eq!(c.stats(&on()).changes, 0);
    }

    #[test]
    fn steady_frames_near_target_do_not_oscillate() {
        let mut c = BudgetController::default();
        let b = on();
        for i in 0..2000u32 {
            let ms = if i.is_multiple_of(2) { 15.0 } else { 17.0 };
            c.update(&b, ms, 1.0 / 60.0);
        }
        assert_eq!(c.level(), 0);
        assert_eq!(c.stats(&b).changes, 0);
    }

    #[test]
    fn disabled_budget_keeps_requested_quality() {
        let mut c = BudgetController::default();
        for _ in 0..600 {
            assert_eq!(c.update(&FrameBudget::default(), 100.0, 1.0 / 60.0), 0);
        }
    }

    #[test]
    fn levels_are_cumulative_and_respect_min_scale() {
        let base = PostSettings::preset(super::super::post::Quality::Ultra);
        let mut prev = base.render_scale;
        for level in 0..=MAX_BUDGET_LEVEL {
            let mut s = base.clone();
            let list = apply_level(&mut s, level);
            assert_eq!(list.len(), level as usize);
            assert!(s.render_scale <= prev + 1e-6);
            assert!(s.render_scale >= base.budget.min_render_scale - 1e-6);
            prev = s.render_scale;
        }
        let mut s = base.clone();
        apply_level(&mut s, MAX_BUDGET_LEVEL);
        assert!(!s.ssr.enabled && !s.lueur.enabled && s.msaa == 1);
    }

    #[test]
    fn every_level_lightens_what_rays_cost() {
        let base = PostSettings::preset(super::super::post::Quality::High);
        let at = |level| {
            let mut s = base.clone();
            apply_level(&mut s, level);
            s
        };
        // Rayons par pixel de l'image : le premier palier doit déjà en retirer plus de la moitié.
        let traced = |s: &PostSettings| {
            let rt = &s.ray_tracing;
            let own =
                rt.ao_samples * u32::from(rt.ao || rt.bounce_light) + u32::from(rt.reflections);
            s.render_scale.powi(2) * (own + rt.shadow_samples) as f32
        };
        assert!(traced(&at(1)) < 0.5 * traced(&at(0)));
        for level in 1..=MAX_BUDGET_LEVEL {
            assert!(
                traced(&at(level)) < traced(&at(level - 1)),
                "palier {level}"
            );
        }
        assert!(at(2).ray_tracing.reflections && !at(3).ray_tracing.reflections);
        assert!(!at(MAX_BUDGET_LEVEL).ray_tracing.wants_hybrid());
    }

    #[test]
    fn far_updates_slow_down_with_distance() {
        assert_eq!(far_update_period(10.0, 40.0), 0.0);
        assert!((far_update_period(50.0, 40.0) - 1.0 / 15.0).abs() < 1e-6);
        assert!((far_update_period(100.0, 40.0) - 1.0 / 7.5).abs() < 1e-6);
        assert_eq!(far_update_period(1000.0, 0.0), 0.0);
    }
}
