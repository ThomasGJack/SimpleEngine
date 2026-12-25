//! Avancement d'un chargement : étapes, part de la barre, échecs.

use se_ecs::resource::Resource;
use serde::Serialize;

use crate::timings::{Guide, Moment, StepTiming, Timeline};

/// Étapes du moteur.
pub mod steps {
    /// Connexion au serveur.
    pub const CONNECT: &str = "connect";
    /// Téléchargement des fichiers du jeu.
    pub const DOWNLOAD: &str = "download";
    /// Lecture de la scène.
    pub const SCENE: &str = "scene";
    /// Ouverture du moteur 3D.
    pub const ENGINE: &str = "engine";
    /// Modèles 3D.
    pub const MODELS: &str = "models";
    /// Images.
    pub const TEXTURES: &str = "textures";
    /// Sons et musiques.
    pub const SOUNDS: &str = "sounds";
    /// Shaders.
    pub const SHADERS: &str = "shaders";
    /// Première image, hors écran.
    pub const PREPARE: &str = "prepare";
    /// Toutes, dans l'ordre où elles se suivent d'ordinaire.
    pub const ALL: [&str; 9] = [
        CONNECT, DOWNLOAD, SCENE, ENGINE, MODELS, TEXTURES, SOUNDS, SHADERS, PREPARE,
    ];
}

/// Au-delà, la barre attend la fin réelle.
const ALMOST: f64 = 0.99;
/// Écart (s) entre deux points gardés de l'histoire d'une étape.
const SAMPLE: f64 = 0.02;

/// Ce que compte une étape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    /// Fichiers, shaders, objets…
    #[default]
    Items,
    /// Octets.
    Bytes,
}

/// Où en est une étape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// Pas commencée.
    Waiting,
    /// En cours.
    Running,
    /// Terminée.
    Done,
}

/// Une étape du chargement.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    /// Identifiant ([`steps`], ou celui du créateur).
    pub id: String,
    /// Texte d'une étape du créateur (ou `@clé`) ; `None` : texte du moteur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Ce qui est compté.
    pub unit: Unit,
    /// Fait.
    pub done: f64,
    /// À faire en tout ; `None` : inconnu, l'étape ne montre alors aucun nombre.
    pub total: Option<f64>,
    /// État.
    pub state: StepState,
    /// Début, en secondes depuis celui du chargement.
    pub start: Option<f64>,
    /// Fin.
    pub end: Option<f64>,
    /// L'étape appartient au jeu : elle finit quand un script le dit.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub custom: bool,
    #[serde(skip)]
    history: Vec<(f64, f64)>,
    #[serde(skip)]
    moved: f64,
}

impl Step {
    fn new(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            label: None,
            unit: Unit::Items,
            done: 0.0,
            total: None,
            state: StepState::Waiting,
            start: None,
            end: None,
            custom: false,
            history: Vec::new(),
            moved: 0.0,
        }
    }

    /// Durée, si l'étape est finie.
    #[must_use]
    pub fn seconds(&self) -> Option<f64> {
        Some(self.end? - self.start?)
    }

    fn timing(&self) -> Option<StepTiming> {
        let (start, end) = (self.start?, self.end?);
        let total = self.total.unwrap_or(0.0).max(self.done);
        let mut curve: Vec<Moment> = Vec::new();
        if total > 0.0 {
            for (done, at) in &self.history {
                let share = (done / total).min(1.0);
                if curve.last().is_none_or(|m| share - m.share >= 1.0 / 32.0) {
                    curve.push(Moment { share, at: *at });
                }
            }
        }
        Some(StepTiming {
            start,
            end,
            total,
            curve,
        })
    }
}

/// Cause d'un échec.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum FailureKind {
    /// Fichiers absents ou abîmés.
    Missing {
        /// Leurs chemins.
        files: Vec<String>,
    },
    /// Le serveur ne répond pas.
    Unreachable {
        /// Son adresse.
        address: String,
    },
    /// Le téléchargement s'est coupé ; il reprend seul si la connexion revient.
    Cut,
    /// Une étape du jeu n'avance plus.
    Stuck,
    /// Autre cause, dite par `detail`.
    Other,
}

/// Échec montré au joueur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    /// Étape en cause.
    pub step: String,
    /// Cause.
    #[serde(flatten)]
    pub kind: FailureKind,
    /// Message technique (console, IA), ou message du serveur.
    pub detail: String,
    /// Le jeu peut commencer quand même.
    pub can_continue: bool,
    /// Il y a un menu où revenir.
    pub can_menu: bool,
}

/// Choix du joueur sur l'écran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// Réessayer.
    Retry,
    /// Jouer sans ce qui manque.
    Continue,
    /// Revenir au menu.
    Menu,
    /// Le chargement est fini, commencer.
    Play,
}

impl Answer {
    /// Action d'un bouton de l'écran (`loading:retry`…).
    #[must_use]
    pub fn from_action(action: &str) -> Option<Self> {
        Some(match action {
            "loading:retry" => Self::Retry,
            "loading:continue" => Self::Continue,
            "loading:menu" => Self::Menu,
            "loading:play" => Self::Play,
            _ => return None,
        })
    }
}

/// Demande d'un script (`loading.*`), traitée par le client entre deux images.
#[derive(Debug, Clone, PartialEq)]
pub enum LoadingOrder {
    /// Montre l'écran jusqu'à [`LoadingOrder::Hide`].
    Show,
    /// Avancement d'une étape du jeu.
    Step {
        /// Identifiant.
        id: String,
        /// Texte, ou `@clé`.
        label: Option<String>,
        /// Fait.
        done: f64,
        /// En tout.
        total: Option<f64>,
    },
    /// Étape du jeu finie.
    Finish(String),
    /// Le jeu peut commencer.
    Hide,
    /// Réponse donnée à la place du joueur (IA, essais).
    Answer(Answer),
}

/// Demandes des scripts en attente.
#[derive(Resource, Debug, Default)]
pub struct LoadingOrders(pub Vec<LoadingOrder>);

/// Écran montré par la fenêtre : une capture prise pendant le chargement lui ressemble.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct LoadingLook {
    /// Réglages.
    pub config: crate::LoadingConfig,
    /// Nom du jeu.
    pub name: String,
}

/// Image de l'écran demandée hors de la fenêtre (aperçu, IA) : la capture suivante la prend.
#[derive(Resource, Debug, Clone)]
pub struct LoadingPreview {
    /// Avancement montré.
    pub loading: Loading,
    /// Réglages et nom du jeu.
    pub look: LoadingLook,
    /// Secondes depuis l'ouverture : astuce et reflet.
    pub seconds: f64,
    /// Tout est prêt, le jeu attend un appui.
    pub press: bool,
}

impl LoadingPreview {
    /// Échecs qu'un aperçu sait montrer.
    pub const FAILURES: [&'static str; 4] = ["missing", "unreachable", "cut", "stuck"];

    /// Écran de `look` à `share` (0 à 1), avec l'échec `failure` ([`Self::FAILURES`]).
    #[must_use]
    pub fn sample(look: LoadingLook, share: f64, failure: Option<&str>) -> Self {
        let mut planned: Vec<(&str, Option<&str>)> = vec![
            (steps::DOWNLOAD, None),
            (steps::ENGINE, None),
            (steps::MODELS, None),
            (steps::TEXTURES, None),
            (steps::SHADERS, None),
        ];
        let own = look.config.steps.iter();
        planned.extend(own.map(|s| (s.id.as_str(), Some(s.text.as_str()))));
        let mut loading = Loading::preview(&planned, share);
        let kind = match failure {
            Some("missing") => Some((
                steps::MODELS,
                FailureKind::Missing {
                    files: vec!["models/maison.glb".to_owned()],
                },
            )),
            Some("unreachable") => Some((
                steps::CONNECT,
                FailureKind::Unreachable {
                    address: "203.0.113.7:7777".to_owned(),
                },
            )),
            Some("cut") => Some((steps::DOWNLOAD, FailureKind::Cut)),
            Some("stuck") => {
                let own = look.config.steps.first();
                Some((own.map_or(steps::PREPARE, |s| &s.id), FailureKind::Stuck))
            }
            _ => None,
        };
        if let Some((step, kind)) = kind {
            loading.fail(Failure {
                step: step.to_owned(),
                can_continue: matches!(kind, FailureKind::Missing { .. } | FailureKind::Stuck),
                can_menu: true,
                detail: String::new(),
                kind,
            });
        }
        Self {
            press: loading.is_complete() && look.config.press_to_play,
            seconds: share * 10.0,
            loading,
            look,
        }
    }
}

/// Un chargement. Ressource du monde : lue par l'écran, les scripts et l'IA.
#[derive(Resource, Debug, Clone, Default)]
pub struct Loading {
    key: String,
    elapsed: f64,
    steps: Vec<Step>,
    guide: Timeline,
    /// Déroulement à suivre si les shaders se recompilent contre toute attente.
    slow: Option<Timeline>,
    /// Barre et part au moment de passer à `slow` : la suite se répartit sur ce qui reste.
    turned: Option<(f64, f64)>,
    /// Instant du chargement précédent où en est celui-ci (s).
    reached: f64,
    shown: f64,
    failure: Option<Failure>,
    ready: bool,
    active: bool,
}

impl Loading {
    /// Commence un chargement. `key` : ce qui est chargé (`launch:scenes/a.sescene`) ; `guide` :
    /// durées attendues ([`crate::Timings::guide`]) ; `steps` : étapes prévues.
    #[must_use]
    pub fn begin(key: &str, guide: impl Into<Guide>, steps: &[&str]) -> Self {
        let mut guide = guide.into();
        // Prévues dès le début, ou jamais.
        for id in [steps::DOWNLOAD, steps::CONNECT] {
            if !steps.contains(&id) {
                guide.expected.skip(id);
                if let Some(slow) = &mut guide.slow {
                    slow.skip(id);
                }
            }
        }
        Self {
            key: key.to_owned(),
            guide: guide.expected,
            slow: guide.slow,
            steps: steps.iter().map(|id| Step::new(id)).collect(),
            active: true,
            ..Self::default()
        }
    }

    /// Ce qui est chargé.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// L'écran est montré : le jeu attend.
    #[must_use]
    pub fn active(&self) -> bool {
        self.active
    }

    /// Secondes depuis le début, sans l'attente d'une réponse du joueur.
    #[must_use]
    pub fn elapsed(&self) -> f64 {
        self.elapsed
    }

    /// Étapes, dans l'ordre d'affichage.
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Étape nommée `id`.
    #[must_use]
    pub fn step(&self, id: &str) -> Option<&Step> {
        self.steps.iter().find(|s| s.id == id)
    }

    fn step_mut(&mut self, id: &str) -> &mut Step {
        let i = self
            .steps
            .iter()
            .position(|s| s.id == id)
            .unwrap_or_else(|| {
                self.steps.push(Step::new(id));
                self.steps.len() - 1
            });
        &mut self.steps[i]
    }

    /// Ajoute une étape du jeu, ou change son texte.
    pub fn custom(&mut self, id: &str, label: Option<&str>) {
        let step = self.step_mut(id);
        step.custom = true;
        if let Some(label) = label {
            step.label = Some(label.to_owned());
        }
    }

    /// Commence une étape dont la durée ne se compte pas. Sans effet si elle est commencée.
    pub fn start(&mut self, id: &str) {
        let now = self.elapsed;
        let step = self.step_mut(id);
        if step.state == StepState::Waiting {
            step.state = StepState::Running;
            step.start = Some(now);
            step.moved = now;
        }
    }

    /// Avancement compté d'une étape ; la commence au besoin.
    pub fn count(&mut self, id: &str, unit: Unit, done: f64, total: Option<f64>) {
        self.start(id);
        let now = self.elapsed;
        let step = self.step_mut(id);
        if step.state == StepState::Done {
            return;
        }
        let done = if done.is_finite() { done.max(0.0) } else { 0.0 };
        let total = total.filter(|t| t.is_finite() && *t > 0.0);
        step.unit = unit;
        if step.done != done || step.total != total {
            step.moved = now;
        }
        step.total = total;
        step.done = total.map_or(done, |t| done.min(t));
        if step.history.last().is_none_or(|(_, at)| now - at >= SAMPLE) {
            step.history.push((step.done, now));
        }
    }

    /// Termine une étape. Une étape jamais commencée a duré zéro seconde.
    pub fn finish(&mut self, id: &str) {
        self.start(id);
        let now = self.elapsed;
        let step = self.step_mut(id);
        if step.state != StepState::Done {
            step.state = StepState::Done;
            step.end = Some(now);
            if let Some(total) = step.total {
                step.done = total;
            }
        }
    }

    /// Ces étapes sont à refaire (nouvel essai) : leur compte repart, la barre reste où elle est.
    pub fn redo(&mut self, id: &str) {
        let step = self.step_mut(id);
        let fresh = Step {
            label: step.label.take(),
            custom: step.custom,
            unit: step.unit,
            ..Step::new(id)
        };
        *step = fresh;
    }

    /// Toutes les étapes sont finies.
    #[must_use]
    pub fn all_done(&self) -> bool {
        self.steps.iter().all(|s| s.state == StepState::Done)
    }

    /// Étape du jeu qui n'a pas bougé depuis `patience` secondes.
    #[must_use]
    pub fn stuck(&self, patience: f64) -> Option<&Step> {
        self.steps
            .iter()
            .find(|s| s.custom && s.state != StepState::Done && self.elapsed - s.moved >= patience)
    }

    /// Le temps passe : fait avancer la barre. Un échec arrête le compte.
    pub fn tick(&mut self, seconds: f64) {
        if !self.active || self.failure.is_some() || self.ready {
            return;
        }
        self.elapsed += seconds.max(0.0);
        if self.drags()
            && let Some(slow) = self.slow.take()
        {
            self.guide = slow;
            self.reached = 0.0;
            self.turned = Some((self.shown, self.share(0.0)));
        }
        let mut share = self.share(seconds);
        if let Some((shown, from)) = self.turned {
            let left = (1.0 - from).max(0.001);
            share = shown + (1.0 - shown) * ((share - from) / left).max(0.0);
        }
        self.shown = self.shown.max(share.min(ALMOST));
    }

    /// Les shaders prennent bien plus longtemps que prévu : ils se recompilent.
    fn drags(&self) -> bool {
        [steps::SHADERS, steps::PREPARE].iter().any(|id| {
            let running = self.step(id).filter(|s| s.state == StepState::Running);
            let since = running.and_then(|s| s.start).map(|at| self.elapsed - at);
            let known = self.guide.steps.get(*id).map_or(0.0, |k| k.end - k.start);
            since.is_some_and(|since| since > known * 1.5 + 0.4)
        })
    }

    /// Part du temps déjà passée, d'après le déroulement attendu.
    fn share(&mut self, seconds: f64) -> f64 {
        let total = self.guide.total.max(0.001);
        let (low, high) = self.bounds(total);
        self.reached = self
            .reached
            .max((self.reached + seconds).min(high))
            .max(low)
            .min(total);
        // Cette fois peut être plus lente ou plus rapide que la précédente.
        let inertia = total * 0.15;
        let pace = ((self.elapsed + inertia) / (self.reached + inertia)).clamp(0.3, 4.0);
        let left = (total - self.reached) * pace;
        if self.elapsed > 0.0 {
            self.elapsed / (self.elapsed + left)
        } else {
            0.0
        }
    }

    /// Entre quels instants du chargement précédent se place celui-ci.
    fn bounds(&self, total: f64) -> (f64, f64) {
        let (mut low, mut high) = (f64::INFINITY, total);
        for step in self.steps.iter().filter(|s| s.state != StepState::Done) {
            let Some(known) = self.guide.steps.get(&step.id) else {
                continue;
            };
            let whole = step.total.map(|t| t.max(known.total));
            let (from, to) = match (step.state, whole) {
                (StepState::Running, Some(whole)) => {
                    let next = match step.unit {
                        Unit::Items => step.done + 1.0,
                        Unit::Bytes => step.done + whole * 0.02,
                    };
                    (known.at(step.done / whole), known.at(next / whole))
                }
                (StepState::Running, None) => (known.start, known.end),
                _ => (known.start, known.start),
            };
            low = low.min(from);
            high = high.min(to);
        }
        if low.is_infinite() {
            // Plus rien de connu en cours : il ne reste que l'imprévu.
            let left = self.steps.iter().any(|s| s.state != StepState::Done);
            low = if left { self.reached } else { total };
        }
        (low, high.max(low))
    }

    /// Durée attendue d'après les chargements précédents (s).
    #[must_use]
    pub fn expected(&self) -> f64 {
        self.guide.total
    }

    /// Avancement montré, de 0 à 1. Ne recule jamais ; 1 seulement quand tout est prêt.
    #[must_use]
    pub fn progress(&self) -> f64 {
        self.shown
    }

    /// Étape à nommer sous la barre : celle qui retient le chargement.
    #[must_use]
    pub fn current(&self) -> Option<&Step> {
        let running = || self.steps.iter().filter(|s| s.state == StepState::Running);
        let end = |s: &Step| self.guide.steps.get(&s.id).map_or(0.0, |k| k.end);
        running()
            .max_by(|a, b| end(a).total_cmp(&end(b)))
            .or_else(|| self.steps.iter().find(|s| s.state == StepState::Waiting))
            .or(self.steps.last())
    }

    /// Montre un échec ; le premier reste affiché.
    pub fn fail(&mut self, failure: Failure) {
        self.failure.get_or_insert(failure);
    }

    /// Échec montré.
    #[must_use]
    pub fn failure(&self) -> Option<&Failure> {
        self.failure.as_ref()
    }

    /// L'échec est réglé, ou le joueur a répondu.
    pub fn resume(&mut self) {
        self.failure = None;
        let now = self.elapsed;
        self.steps.iter_mut().for_each(|s| s.moved = now);
    }

    /// Tout est prêt : barre pleine. L'écran peut rester (durée minimale, bouton « Jouer »).
    pub fn complete(&mut self) {
        let ids: Vec<String> = self.steps.iter().map(|s| s.id.clone()).collect();
        for id in ids {
            self.finish(&id);
        }
        self.shown = 1.0;
        self.ready = true;
    }

    /// La barre est pleine.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.ready
    }

    /// Retire l'écran.
    pub fn close(&mut self) {
        self.active = false;
    }

    /// Durées de ce chargement, à garder pour le suivant.
    #[must_use]
    pub fn timeline(&self) -> Timeline {
        Timeline {
            total: self.elapsed,
            steps: self
                .steps
                .iter()
                .filter_map(|s| Some((s.id.clone(), s.timing()?)))
                .collect(),
        }
    }

    /// Aperçu fixe de l'écran à `share` (0 à 1) : étapes d'avant finies, suivantes en attente.
    #[must_use]
    pub fn preview(steps: &[(&str, Option<&str>)], share: f64) -> Self {
        let ids: Vec<&str> = steps.iter().map(|(id, _)| *id).collect();
        let mut out = Self::begin("preview", Timeline::default(), &ids);
        let share = share.clamp(0.0, 1.0);
        let place = share * steps.len() as f64;
        for (i, (id, label)) in steps.iter().enumerate() {
            if label.is_some() {
                out.custom(id, *label);
            }
            let part = place - i as f64;
            if part >= 0.0 && share > 0.0 {
                let part = part.min(1.0);
                match *id {
                    steps::DOWNLOAD => {
                        out.count(id, Unit::Bytes, (part * 26e6).round(), Some(26e6));
                    }
                    steps::CONNECT | steps::SCENE | steps::ENGINE | steps::PREPARE => out.start(id),
                    _ => out.count(id, Unit::Items, (part * 52.0).floor(), Some(52.0)),
                }
                if part >= 1.0 {
                    out.finish(id);
                }
            }
        }
        out.shown = share;
        out.ready = share >= 1.0;
        out
    }

    /// État lisible par l'IA (`loading_status`).
    #[must_use]
    pub fn snapshot(&self) -> serde_json::Value {
        let steps: Vec<serde_json::Value> = self
            .steps
            .iter()
            .map(|s| {
                let mut value = serde_json::to_value(s).unwrap_or_default();
                value["seconds"] = serde_json::json!(s.seconds());
                value
            })
            .collect();
        serde_json::json!({
            "loading": self.active,
            "what": self.key,
            "progress": (self.shown * 1000.0).round() / 1000.0,
            "seconds": (self.elapsed * 1000.0).round() / 1000.0,
            "expected_seconds": self.guide.total,
            "complete": self.ready,
            "failure": self.failure,
            "steps": steps,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Timings;

    /// Chargement joué : (étape, début, fin, nombre d'éléments ; 0 = sans compte).
    type Script = [(&'static str, f64, f64, u32)];

    /// Joue `script` image par image ; renvoie le plus grand écart entre la barre et la part du
    /// temps réellement écoulée, et les durées relevées.
    fn play(script: &Script, guide: impl Into<Guide>) -> (f64, Timeline) {
        let ids: Vec<&str> = script.iter().map(|s| s.0).collect();
        let mut loading = Loading::begin("essai", guide, &ids);
        let total = script.iter().map(|s| s.2).fold(0.0, f64::max);
        let (dt, mut now, mut before, mut worst) = (1.0 / 60.0, 0.0, 0.0, 0.0_f64);
        while now < total {
            now += dt;
            for (id, start, end, count) in script {
                if now >= *end {
                    loading.finish(id);
                } else if now >= *start && *count > 0 {
                    let share = (now - start) / (end - start);
                    let done = (share * f64::from(*count)).floor();
                    loading.count(id, Unit::Items, done, Some(f64::from(*count)));
                } else if now >= *start {
                    loading.start(id);
                }
            }
            loading.tick(dt);
            let shown = loading.progress();
            assert!(shown >= before, "la barre recule : {before} puis {shown}");
            assert!(shown < 1.0, "pleine avant la fin");
            before = shown;
            worst = worst.max((shown - now / total).abs());
        }
        loading.complete();
        assert_eq!(loading.progress(), 1.0);
        (worst, loading.timeline())
    }

    const GAME: &Script = &[
        (steps::ENGINE, 0.0, 1.0, 0),
        (steps::MODELS, 1.0, 3.5, 120),
        (steps::SHADERS, 1.0, 7.0, 52),
        (steps::PREPARE, 7.0, 7.8, 0),
    ];

    #[test]
    fn a_step_that_will_not_happen_takes_no_room() {
        let whole = Timings::default().guide("online:x", "").expected.total;
        let loading = Loading::begin(
            "online:x",
            Timings::default().guide("x", ""),
            &[steps::CONNECT],
        );
        assert_eq!(loading.expected(), whole - 8.0);
        assert_eq!(loading.guide.steps[steps::CONNECT].start, 0.0);
    }

    #[test]
    fn the_second_launch_follows_real_time() {
        let (_, first) = play(GAME, Timings::default().guide("launch:a", ""));
        let (same, _) = play(GAME, first.clone());
        assert!(same < 0.05, "écart {same}");
        // Deux fois plus vite, puis deux fois plus lentement.
        for scale in [0.5, 2.0] {
            let other: Vec<_> = GAME
                .iter()
                .map(|(id, a, b, n)| (*id, a * scale, b * scale, *n))
                .collect();
            let (off, _) = play(&other, first.clone());
            assert!(off < 0.15, "×{scale} : écart {off}");
        }
    }

    #[test]
    fn shaders_already_in_the_driver_cache_keep_the_bar_close() {
        let (_, first) = play(GAME, Timeline::default());
        let warm: &Script = &[
            (steps::ENGINE, 0.0, 0.8, 0),
            (steps::MODELS, 0.8, 3.2, 120),
            (steps::SHADERS, 0.8, 1.6, 52),
            (steps::PREPARE, 3.2, 3.9, 0),
        ];
        let (_, second) = play(warm, first);
        let (off, _) = play(warm, second);
        assert!(off < 0.05, "écart {off}");
    }

    #[test]
    fn an_unknown_total_is_said_and_a_growing_one_does_not_move_the_bar_back() {
        let mut loading = Loading::begin("x", Timings::default().guide("x", ""), &[steps::MODELS]);
        loading.count(steps::MODELS, Unit::Items, 3.0, Some(3.0));
        loading.tick(0.5);
        let before = loading.progress();
        loading.count(steps::MODELS, Unit::Items, 3.0, Some(300.0));
        loading.tick(0.1);
        assert!(loading.progress() >= before);
        loading.count(steps::MODELS, Unit::Items, 4.0, None);
        assert_eq!(loading.step(steps::MODELS).and_then(|s| s.total), None);
        assert!(!loading.all_done());
    }

    #[test]
    fn a_failure_stops_the_clock_and_a_retry_goes_on() {
        let mut loading = Loading::begin("x", Timings::default().guide("x", ""), &[steps::MODELS]);
        loading.start(steps::MODELS);
        loading.tick(1.0);
        loading.fail(Failure {
            step: steps::MODELS.to_owned(),
            kind: FailureKind::Missing {
                files: vec!["models/chaise.glb".to_owned()],
            },
            detail: String::new(),
            can_continue: true,
            can_menu: false,
        });
        loading.tick(60.0);
        assert_eq!(loading.elapsed(), 1.0);
        loading.resume();
        loading.redo(steps::MODELS);
        let before = loading.progress();
        loading.start(steps::MODELS);
        loading.tick(0.5);
        assert!(loading.progress() >= before && loading.failure().is_none());
    }

    #[test]
    fn a_step_of_the_game_that_stops_moving_is_noticed() {
        let mut loading = Loading::begin("x", Timeline::default(), &[]);
        loading.custom("monde", Some("Génération"));
        loading.count("monde", Unit::Items, 1.0, Some(4.0));
        loading.tick(5.0);
        assert!(loading.stuck(10.0).is_none());
        loading.tick(6.0);
        assert_eq!(loading.stuck(10.0).map(|s| s.id.as_str()), Some("monde"));
        loading.count("monde", Unit::Items, 2.0, Some(4.0));
        assert!(loading.stuck(10.0).is_none());
    }

    #[test]
    fn shaders_compiled_again_do_not_leave_the_bar_almost_full() {
        // (étape, début, fin, compte), comme sur une RTX 5070 Ti.
        let warm: &Script = &[
            (steps::ENGINE, 0.0, 2.05, 0),
            (steps::MODELS, 2.05, 2.6, 40),
            (steps::SHADERS, 2.05, 2.4, 50),
            (steps::PREPARE, 2.6, 2.75, 0),
        ];
        let cold: &Script = &[
            (steps::ENGINE, 0.0, 2.05, 0),
            (steps::MODELS, 2.05, 2.65, 40),
            (steps::SHADERS, 2.05, 14.4, 50),
            (steps::PREPARE, 14.4, 24.75, 0),
        ];
        let mut timings = Timings::default();
        let (_, first) = play(cold, timings.guide("launch:a", "v1"));
        timings.record("launch:a", "v1", first);
        let (gap, second) = play(warm, timings.guide("launch:a", "v1"));
        assert!(gap < 0.15, "deuxième lancement : {gap}");
        timings.record("launch:a", "v1", second);
        let (gap, _) = play(warm, timings.guide("launch:a", "v1"));
        assert!(gap < 0.05, "troisième : {gap}");
        let (gap, _) = play(cold, timings.guide("launch:a", "v2"));
        assert!(gap < 0.05, "jeu mis à jour : {gap}");
        // Cache vidé sans prévenir : la barre est déjà loin, mais elle avance encore à la fin.
        let ids: Vec<&str> = cold.iter().map(|s| s.0).collect();
        let mut loading = Loading::begin("launch:a", timings.guide("launch:a", "v1"), &ids);
        let mut seen = Vec::new();
        for i in 1..=2475 {
            let now = f64::from(i) * 0.01;
            for (id, start, end, count) in cold {
                if now >= *end {
                    loading.finish(id);
                } else if now >= *start && *count > 0 {
                    let count = f64::from(*count);
                    let done = ((now - start) / (end - start) * count).floor();
                    loading.count(id, Unit::Items, done, Some(count));
                } else if now >= *start {
                    loading.start(id);
                }
            }
            loading.tick(0.01);
            seen.push(loading.progress());
        }
        let at = |seconds: usize| seen[seconds * 100 - 1];
        assert!(at(5) < 0.85 && at(12) < 0.93, "{} {}", at(5), at(12));
        assert!(at(18) - at(8) > 0.05 && at(24) - at(18) > 0.03);
    }
}
