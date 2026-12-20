//! Apprentissage pendant la partie (phase 69), facultatif et borné.
//!
//! Désactivé par défaut. Une fois activé (section `[brain_learning]` du `.seserver`), les
//! cerveaux listés s'améliorent avec les mini vies qui les utilisent : stratégies
//! d'évolution « en miroir » sur la population. À chaque fenêtre, la moitié des PNJ joue
//! `θ + σε`, l'autre `θ − σε` ; la différence de satisfaction ([`Living::reward`]) donne la
//! direction du pas.
//!
//! Les bornes :
//! - seuls les cerveaux de `brains` apprennent ;
//! - les poids ne s'éloignent jamais de plus de `max_change` (relatif) du cerveau gelé ;
//! - budget CPU par tick : au-delà, l'apprentissage se met en pause tout seul ;
//! - si la satisfaction tombe sous celle du cerveau gelé, retour automatique au gelé ;
//! - [`revert_to_frozen`] revient au cerveau gelé en un clic (outil MCP `brain_learning`).
//!
//! Le fichier `.sebrain` n'est jamais modifié : un redémarrage ou un `restart <ressource>`
//! repart du cerveau gelé (relu s'il a changé).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_command::EntityId;
use se_core::FixedStep;
use serde::{Deserialize, Serialize};

use crate::component::Brain;
use crate::file::LoadedBrain;
use crate::library::BrainLibrary;
use crate::living::Living;
use crate::math::BrainRng;
use crate::spec::Precision;

/// Suffixe des variantes « plus » (θ + σε) rangées dans la [`BrainLibrary`].
pub const PLUS_SUFFIX: &str = "#plus";
/// Suffixe des variantes « moins » (θ − σε).
pub const MINUS_SUFFIX: &str = "#moins";
/// Fenêtres gardées dans l'historique.
const HISTORY: usize = 32;

/// Réglages de l'apprentissage pendant la partie.
#[derive(Resource, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OnlineLearning {
    /// Actif ? (défaut : non).
    pub enabled: bool,
    /// Cerveaux autorisés à apprendre (chemins `.sebrain`) ; vide : aucun.
    pub brains: Vec<String>,
    /// Budget CPU moyen par tick (ms) ; dépassé, l'apprentissage se met en pause.
    pub cpu_budget_ms: f32,
    /// Écart maximal des poids au cerveau gelé (‖θ − θ₀‖ / ‖θ₀‖).
    pub max_change: f32,
    /// Durée d'une fenêtre d'essai (s de jeu).
    pub window_s: f32,
    /// Amplitude des essais (σ).
    pub sigma: f32,
    /// Pas d'apprentissage.
    pub learning_rate: f32,
    /// PNJ minimum pour apprendre (en dessous : rien ne change).
    pub min_npcs: usize,
    /// Retour automatique au gelé si la satisfaction perd plus que cette part (0,1 = 10 %)
    /// sur trois fenêtres de suite.
    pub revert_drop: f32,
}

impl Default for OnlineLearning {
    fn default() -> Self {
        Self {
            enabled: false,
            brains: Vec::new(),
            cpu_budget_ms: 0.5,
            max_change: 0.15,
            window_s: 30.0,
            sigma: 0.03,
            learning_rate: 0.02,
            min_npcs: 4,
            revert_drop: 0.1,
        }
    }
}

/// Une fenêtre terminée.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OnlineWindow {
    /// Numéro de la fenêtre.
    pub window: u64,
    /// Satisfaction moyenne (0 à 1) du groupe « plus ».
    pub plus: f32,
    /// Satisfaction moyenne du groupe « moins ».
    pub minus: f32,
    /// Écart des poids au gelé après le pas (relatif).
    pub change: f32,
}

/// État d'un cerveau qui apprend.
#[derive(Debug, Clone)]
struct Learner {
    frozen: Arc<LoadedBrain>,
    frozen_params: Vec<f32>,
    frozen_norm: f32,
    params: Vec<f32>,
    noise: Vec<f32>,
    window: u64,
    elapsed: f32,
    start: BTreeMap<u64, (f32, f32)>,
    baseline: Option<f32>,
    below: u32,
    history: Vec<OnlineWindow>,
}

/// État public d'un cerveau (outil MCP `brain_learning`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LearnerStatus {
    /// Cerveau.
    pub brain: String,
    /// Fenêtres terminées.
    pub windows: u64,
    /// Écart actuel au gelé (relatif).
    pub change: f32,
    /// Satisfaction du cerveau gelé (première fenêtre), si mesurée.
    pub baseline: Option<f32>,
    /// Dernières fenêtres.
    pub history: Vec<OnlineWindow>,
}

/// État de l'apprentissage (ressource ECS).
#[derive(Resource, Debug, Default)]
pub struct OnlineState {
    learners: BTreeMap<String, Learner>,
    /// Temps moyen par tick (ms, moyenne glissante) — mesure seulement.
    pub avg_ms: f32,
    /// Pourquoi l'apprentissage est en pause (budget, retour automatique…).
    pub paused: Option<String>,
    /// Retours au gelé (manuels ou automatiques).
    pub reverts: u32,
}

impl OnlineState {
    /// État lisible de chaque cerveau qui apprend.
    #[must_use]
    pub fn status(&self) -> Vec<LearnerStatus> {
        self.learners
            .iter()
            .map(|(k, l)| LearnerStatus {
                brain: k.clone(),
                windows: l.window,
                change: relative_change(&l.params, &l.frozen_params, l.frozen_norm),
                baseline: l.baseline,
                history: l.history.clone(),
            })
            .collect()
    }
}

fn norm(v: &[f32]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

fn relative_change(params: &[f32], frozen: &[f32], frozen_norm: f32) -> f32 {
    let d: f32 = params
        .iter()
        .zip(frozen)
        .map(|(a, b)| (a - b) * (a - b))
        .sum::<f32>()
        .sqrt();
    d / frozen_norm.max(1e-6)
}

/// Variante d'un cerveau avec d'autres poids (même précision que le gelé).
fn variant(frozen: &LoadedBrain, params: &[f32], suffix: &str) -> LoadedBrain {
    let mut net = frozen.net.to_f32();
    net.set_params(params);
    if frozen.spec.precision == Precision::I8 {
        net = net.quantize();
    }
    LoadedBrain {
        path: format!("{}{suffix}", frozen.path),
        spec: frozen.spec.clone(),
        net,
    }
}

/// Le chemin gelé d'un chemin de cerveau (sans suffixe de variante).
#[must_use]
pub fn frozen_path(path: &str) -> &str {
    path.strip_suffix(PLUS_SUFFIX)
        .or_else(|| path.strip_suffix(MINUS_SUFFIX))
        .unwrap_or(path)
}

/// Revient au cerveau gelé : tous les PNJ reprennent le fichier `.sebrain`, les variantes
/// sont oubliées et l'état d'apprentissage est effacé. Renvoie le nombre de PNJ remis.
pub fn revert_to_frozen(world: &mut World) -> usize {
    let mut variants = Vec::new();
    if let Some(mut state) = world.get_resource_mut::<OnlineState>() {
        variants = state.learners.keys().cloned().collect();
        state.learners.clear();
        state.reverts += 1;
    }
    if let Some(mut lib) = world.get_resource_mut::<BrainLibrary>() {
        for p in &variants {
            lib.forget(&format!("{p}{PLUS_SUFFIX}"));
            lib.forget(&format!("{p}{MINUS_SUFFIX}"));
        }
    }
    let mut n = 0;
    let mut q = world.query::<&mut Brain>();
    for mut b in q.iter_mut(world) {
        let base = frozen_path(&b.brain);
        if base.len() != b.brain.len() {
            b.brain = base.to_owned();
            n += 1;
        }
    }
    n
}

/// Système à pas fixe : fait avancer l'apprentissage des cerveaux autorisés.
pub fn online_step(world: &mut World) {
    let Some(settings) = world.get_resource::<OnlineLearning>().cloned() else {
        return;
    };
    if !settings.enabled || settings.brains.is_empty() {
        return;
    }
    let paused = world
        .get_resource::<OnlineState>()
        .is_some_and(|s| s.paused.is_some());
    if paused {
        return;
    }
    let begin = Instant::now();
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let mut state = world.remove_resource::<OnlineState>().unwrap_or_default();
    let mut auto_revert = None;
    for path in &settings.brains {
        if let Some(reason) = step_brain(world, &settings, &mut state, path, dt) {
            auto_revert = Some(reason);
        }
    }
    // Budget CPU : moyenne glissante, pause au-delà (mesure de cette machine seulement).
    let ms = begin.elapsed().as_secs_f32() * 1000.0;
    state.avg_ms = if state.avg_ms == 0.0 {
        ms
    } else {
        state.avg_ms * 0.95 + ms * 0.05
    };
    if state.avg_ms > settings.cpu_budget_ms {
        state.paused = Some(format!(
            "budget CPU dépassé : {:.2} ms par tick en moyenne, {:.2} ms permis",
            state.avg_ms, settings.cpu_budget_ms
        ));
    }
    world.insert_resource(state);
    if let Some(reason) = auto_revert {
        revert_to_frozen(world);
        if let Some(mut s) = world.get_resource_mut::<OnlineState>() {
            s.paused = Some(reason);
        }
    }
}

/// PNJ qui utilisent `path` (ou une de ses variantes) : (id, satisfaction cumulée, temps).
fn users(world: &mut World, path: &str) -> Vec<(u64, f32, f32)> {
    let mut q = world.query::<(&EntityId, &Brain, &Living)>();
    let mut out: Vec<(u64, f32, f32)> = q
        .iter(world)
        .filter(|(_, b, _)| frozen_path(&b.brain) == path)
        .map(|(id, _, l)| (id.0, l.reward, l.reward_time))
        .collect();
    out.sort_by_key(|u| u.0);
    out
}

/// Donne à chaque PNJ de `path` sa variante (ids pairs : plus, impairs : moins).
fn assign(world: &mut World, path: &str) {
    let plus = format!("{path}{PLUS_SUFFIX}");
    let minus = format!("{path}{MINUS_SUFFIX}");
    let mut q = world.query::<(&EntityId, &mut Brain)>();
    for (id, mut b) in q.iter_mut(world) {
        if frozen_path(&b.brain) != path {
            continue;
        }
        let want = if id.0 % 2 == 0 { &plus } else { &minus };
        if b.brain != *want {
            b.brain.clone_from(want);
        }
    }
}

/// Un tick pour un cerveau. Renvoie une raison de retour automatique au gelé.
fn step_brain(
    world: &mut World,
    settings: &OnlineLearning,
    state: &mut OnlineState,
    path: &str,
    dt: f32,
) -> Option<String> {
    // Cerveau gelé (relu par `restart <ressource>` s'il a changé : on repart de lui).
    let frozen = {
        let mut lib = world.get_resource_mut::<BrainLibrary>()?;
        lib.get_or_load(path).ok()?
    };
    let fresh = state
        .learners
        .get(path)
        .is_none_or(|l| !Arc::ptr_eq(&l.frozen, &frozen));
    if fresh {
        let frozen_params = frozen.net.to_f32().params();
        let frozen_norm = norm(&frozen_params);
        state.learners.insert(
            path.to_owned(),
            Learner {
                frozen: frozen.clone(),
                params: frozen_params.clone(),
                frozen_params,
                frozen_norm,
                noise: Vec::new(),
                window: 0,
                elapsed: 0.0,
                start: BTreeMap::new(),
                baseline: None,
                below: 0,
                history: Vec::new(),
            },
        );
    }
    let learner = state.learners.get_mut(path)?;
    let users = users(world, path);
    if users.len() < settings.min_npcs.max(2) {
        return None;
    }
    if learner.noise.is_empty() {
        start_window(world, learner, settings, path, &users);
        return None;
    }
    learner.elapsed += dt;
    if learner.elapsed < settings.window_s {
        return None;
    }
    // Fin de fenêtre : satisfaction moyenne de chaque groupe.
    let (mut plus, mut np, mut minus, mut nm) = (0.0, 0u32, 0.0, 0u32);
    for (id, reward, time) in &users {
        let Some((r0, t0)) = learner.start.get(id) else {
            continue;
        };
        let span = time - t0;
        if span <= 0.0 {
            continue;
        }
        let rate = (reward - r0) / span;
        if id % 2 == 0 {
            plus += rate;
            np += 1;
        } else {
            minus += rate;
            nm += 1;
        }
    }
    let mut revert = None;
    if np > 0 && nm > 0 {
        let (plus, minus) = (plus / np as f32, minus / nm as f32);
        let mean = (plus + minus) * 0.5;
        // Pas d'ES en miroir : direction du meilleur groupe, normalisée par σ.
        let g = (plus - minus) / (2.0 * settings.sigma.max(1e-6));
        for (p, e) in learner.params.iter_mut().zip(&learner.noise) {
            *p += settings.learning_rate * g * e;
        }
        // Borne : jamais plus loin que `max_change` du cerveau gelé.
        let change = relative_change(&learner.params, &learner.frozen_params, learner.frozen_norm);
        if change > settings.max_change {
            let k = settings.max_change / change;
            for (p, f) in learner.params.iter_mut().zip(&learner.frozen_params) {
                *p = f + (*p - f) * k;
            }
        }
        let change = relative_change(&learner.params, &learner.frozen_params, learner.frozen_norm);
        learner.window += 1;
        learner.history.push(OnlineWindow {
            window: learner.window,
            plus,
            minus,
            change,
        });
        let excess = learner.history.len().saturating_sub(HISTORY);
        learner.history.drain(..excess);
        match learner.baseline {
            None => learner.baseline = Some(mean),
            Some(base) if mean < base * (1.0 - settings.revert_drop) => {
                learner.below += 1;
                if learner.below >= 3 {
                    revert = Some(format!(
                        "retour automatique au cerveau gelé « {path} » : satisfaction {mean:.2} \
                         contre {base:.2} au départ, trois fenêtres de suite"
                    ));
                }
            }
            Some(_) => learner.below = 0,
        }
    }
    if revert.is_none() {
        start_window(world, learner, settings, path, &users);
    }
    revert
}

/// Nouvelle fenêtre : nouveau bruit, variantes rangées, PNJ répartis, départs notés.
fn start_window(
    world: &mut World,
    learner: &mut Learner,
    settings: &OnlineLearning,
    path: &str,
    users: &[(u64, f32, f32)],
) {
    let seed = learner.window.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ path.len() as u64;
    let mut rng = BrainRng::new(seed);
    // Bruit à l'échelle des poids : σ × ‖θ₀‖ / √n par composante.
    let n = learner.params.len().max(1) as f32;
    let scale = settings.sigma * learner.frozen_norm / n.sqrt();
    learner.noise = (0..learner.params.len())
        .map(|_| rng.signed() * scale * 1.732)
        .collect();
    let plus: Vec<f32> = learner
        .params
        .iter()
        .zip(&learner.noise)
        .map(|(p, e)| p + e)
        .collect();
    let minus: Vec<f32> = learner
        .params
        .iter()
        .zip(&learner.noise)
        .map(|(p, e)| p - e)
        .collect();
    let (vp, vm) = (
        variant(&learner.frozen, &plus, PLUS_SUFFIX),
        variant(&learner.frozen, &minus, MINUS_SUFFIX),
    );
    if let Some(mut lib) = world.get_resource_mut::<BrainLibrary>() {
        lib.insert(&format!("{path}{PLUS_SUFFIX}"), Arc::new(vp));
        lib.insert(&format!("{path}{MINUS_SUFFIX}"), Arc::new(vm));
    }
    assign(world, path);
    learner.start = users.iter().map(|(id, r, t)| (*id, (*r, *t))).collect();
    learner.elapsed = 0.0;
}

/// Marque : système déjà ajouté.
#[derive(Resource)]
struct OnlineInstalled;

/// Installe l'apprentissage pendant la partie avec ces réglages (désactivé si
/// `settings.enabled` est faux : le système ne fait alors rien).
pub fn install_online_learning(engine: &mut se_core::Engine, settings: OnlineLearning) {
    engine.world.insert_resource(settings);
    engine.world.init_resource::<OnlineState>();
    if engine.world.get_resource::<OnlineInstalled>().is_none() {
        engine.world.insert_resource(OnlineInstalled);
        engine.add_fixed_systems(online_step);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_path_strips_variants() {
        assert_eq!(frozen_path("a/b.sebrain#plus"), "a/b.sebrain");
        assert_eq!(frozen_path("a/b.sebrain#moins"), "a/b.sebrain");
        assert_eq!(frozen_path("a/b.sebrain"), "a/b.sebrain");
    }

    #[test]
    fn change_is_relative() {
        let f = [3.0, 4.0];
        assert!((relative_change(&[3.0, 4.5], &f, 5.0) - 0.1).abs() < 1e-6);
    }
}
