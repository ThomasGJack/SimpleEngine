//! Mode nuit : plusieurs agents travaillent en parallèle, chacun sur sa branche de scène.
//! Au matin, seules les branches dont les vérifications passent ont été fusionnées dans
//! `main` ; un rapport Markdown dit qui a fait quoi, pour combien de tokens.

use std::path::Path;

use se_core::SceneFile;
use serde::{Deserialize, Serialize};

use crate::{
    Agent, AgentConfig, AgentError, AgentReport, AgentRole, Budget, EngineExecutor, LlmProvider,
    MAIN_BRANCH, MergeReport, SceneBranches, Session, TokenUsage,
};

/// Version du format `night.toml`.
pub const NIGHT_PLAN_VERSION: u32 = 1;

/// Un agent du plan de nuit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NightAgentPlan {
    /// Nom unique (aussi nom de sa branche : `nuit-<nom>`).
    pub name: String,
    /// Spécialité.
    pub role: AgentRole,
    /// Tâche.
    pub task: String,
    /// Budget propre (sinon celui du plan).
    #[serde(default)]
    pub budget: Option<Budget>,
    /// Tours de modèle au plus.
    #[serde(default)]
    pub max_steps: Option<usize>,
}

/// Plan de nuit (`night.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NightPlan {
    /// Version du format.
    pub version: u32,
    /// Budget par défaut de chaque agent.
    #[serde(default)]
    pub budget: Budget,
    /// Agents.
    #[serde(default)]
    pub agents: Vec<NightAgentPlan>,
}

impl NightPlan {
    /// Lit un plan depuis du TOML.
    ///
    /// # Errors
    /// Message lisible (TOML invalide, version, noms en double).
    pub fn from_toml_str(text: &str) -> Result<Self, String> {
        let plan: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        if plan.version != NIGHT_PLAN_VERSION {
            return Err(format!(
                "version {} non prise en charge (attendue : {NIGHT_PLAN_VERSION})",
                plan.version
            ));
        }
        let mut names: Vec<&str> = plan.agents.iter().map(|a| a.name.as_str()).collect();
        names.sort_unstable();
        if let Some(w) = names.windows(2).find(|w| w[0] == w[1]) {
            return Err(format!("agent « {} » en double dans le plan", w[0]));
        }
        Ok(plan)
    }

    /// Lit un `night.toml`.
    ///
    /// # Errors
    /// [`AgentError`] si le fichier est illisible ou invalide.
    pub fn load(path: &Path) -> Result<Self, AgentError> {
        let text = std::fs::read_to_string(path).map_err(|e| AgentError::io(path, &e))?;
        Self::from_toml_str(&text).map_err(|e| AgentError::format(path, e))
    }

    /// Tâches prêtes à lancer ; `provider` donne le modèle de chaque agent.
    pub fn tasks(
        &self,
        mut provider: impl FnMut(&NightAgentPlan) -> Box<dyn LlmProvider>,
    ) -> Vec<NightTask> {
        self.agents
            .iter()
            .map(|a| {
                let mut config = AgentConfig::new(a.name.clone(), a.role);
                config.budget = a.budget.unwrap_or(self.budget);
                if let Some(steps) = a.max_steps {
                    config.max_steps = steps;
                }
                NightTask {
                    config,
                    task: a.task.clone(),
                    provider: provider(a),
                }
            })
            .collect()
    }
}

/// Une tâche de nuit : agent + modèle.
pub struct NightTask {
    /// Réglages de l'agent.
    pub config: AgentConfig,
    /// Tâche.
    pub task: String,
    /// Modèle.
    pub provider: Box<dyn LlmProvider>,
}

/// Ce qu'il est advenu de la branche d'un agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NightOutcome {
    /// Vérifications vertes, fusionnée dans `main`.
    Merged(MergeReport),
    /// Aucun changement à fusionner.
    NoChange,
    /// Vérifications rouges : branche gardée, `main` intact.
    CheckFailed(String),
    /// Conflit avec un autre agent : branche gardée, `main` intact.
    Conflict(String),
    /// L'agent n'a pas pu travailler.
    Error(String),
}

/// Bilan d'un agent de nuit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NightAgentResult {
    /// Branche de travail.
    pub branch: String,
    /// Bilan de l'agent (absent s'il n'a pas démarré).
    pub report: Option<AgentReport>,
    /// Sort de la branche.
    pub outcome: NightOutcome,
}

/// Rapport du matin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NightReport {
    /// Un résultat par agent, dans l'ordre du plan.
    pub agents: Vec<NightAgentResult>,
    /// Vérification finale de `main`.
    pub main_check: Result<(), String>,
    /// Session complète (tous les agents), rejouable.
    pub session: Session,
}

impl NightReport {
    /// `true` si `main` est vert au matin.
    #[must_use]
    pub fn main_is_green(&self) -> bool {
        self.main_check.is_ok()
    }

    /// Branches fusionnées.
    #[must_use]
    pub fn merged(&self) -> usize {
        self.agents
            .iter()
            .filter(|a| matches!(a.outcome, NightOutcome::Merged(_)))
            .count()
    }

    /// Rapport lisible en Markdown.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let usage: TokenUsage = self.session.usage();
        let mut out = format!(
            "# Rapport du matin\n\n`main` : **{}** — {} branche(s) fusionnée(s) sur {} — {} tokens, coût {:.4}\n\n",
            match &self.main_check {
                Ok(()) => "vert".to_owned(),
                Err(e) => format!("rouge ({e})"),
            },
            self.merged(),
            self.agents.len(),
            usage.total(),
            self.session.cost()
        );
        out.push_str("| Agent | Rôle | Étapes | Outils (erreurs) | Tokens | Fin | Branche |\n|---|---|---|---|---|---|---|\n");
        for a in &self.agents {
            let (name, role, steps, tools, tokens, stop) = match &a.report {
                Some(r) => (
                    r.name.clone(),
                    r.role.as_str(),
                    r.steps.to_string(),
                    format!("{} ({})", r.tool_calls, r.tool_errors),
                    r.usage.total().to_string(),
                    r.stop.to_string(),
                ),
                None => (
                    a.branch.clone(),
                    "?",
                    "0".into(),
                    "0".into(),
                    "0".into(),
                    "non démarré".into(),
                ),
            };
            let outcome = match &a.outcome {
                NightOutcome::Merged(m) => format!("fusionnée ({})", m.diff.summary()),
                NightOutcome::NoChange => "aucun changement".to_owned(),
                NightOutcome::CheckFailed(e) => format!("gardée, vérification rouge : {e}"),
                NightOutcome::Conflict(e) => format!("gardée, conflit : {e}"),
                NightOutcome::Error(e) => format!("erreur : {e}"),
            };
            out.push_str(&format!(
                "| {name} | {role} | {steps} | {tools} | {tokens} | {stop} | `{}` : {outcome} |\n",
                a.branch
            ));
        }
        out
    }
}

struct Worked {
    report: AgentReport,
    session: Session,
    scene: Result<SceneFile, String>,
}

/// Lance la nuit : chaque tâche dans son fil, sur sa branche `nuit-<agent>` créée depuis
/// `main`. Ensuite, dans l'ordre du plan : vérification de la branche (`check`), fusion dans
/// `main`, nouvelle vérification de `main` (annulée si elle échoue).
///
/// `make_executor` construit le moteur d'un agent à partir de la scène de sa branche.
pub fn run_night<E, C>(
    branches: &SceneBranches,
    tasks: Vec<NightTask>,
    make_executor: E,
    check: C,
) -> NightReport
where
    E: Fn(&SceneFile) -> Result<EngineExecutor, String> + Sync,
    C: Fn(&SceneFile) -> Result<(), String> + Sync,
{
    // `main` passe une fois par le moteur : les champs par défaut sont écrits, et seules les
    // vraies modifications des agents apparaissent ensuite dans les comparaisons.
    if let Ok(main) = branches.load(MAIN_BRANCH)
        && let Ok(mut exec) = make_executor(&main)
        && let Ok(normalized) = exec.scene()
    {
        let _ = branches.save(MAIN_BRANCH, &normalized);
    }
    let mut prepared = Vec::new();
    let mut results: Vec<Option<NightAgentResult>> = Vec::new();
    for task in tasks {
        let branch = format!("nuit-{}", task.config.name);
        match branches.create(&branch, MAIN_BRANCH) {
            Ok(scene) => {
                prepared.push((results.len(), branch, scene, task));
                results.push(None);
            }
            Err(e) => results.push(Some(NightAgentResult {
                branch,
                report: None,
                outcome: NightOutcome::Error(e.to_string()),
            })),
        }
    }

    let make_executor = &make_executor;
    let worked: Vec<(usize, String, Result<Worked, String>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = prepared
            .into_iter()
            .map(|(slot, branch, scene, task)| {
                let handle = scope.spawn(move || -> Result<Worked, String> {
                    let mut exec = make_executor(&scene)?;
                    let mut session = Session::new(format!("nuit-{}", task.config.name));
                    let mut agent = Agent::new(task.config, task.provider);
                    let report = agent.run(&task.task, &mut exec, &mut session);
                    Ok(Worked {
                        report,
                        session,
                        scene: exec.scene(),
                    })
                });
                (slot, branch, handle)
            })
            .collect();
        handles
            .into_iter()
            .map(|(slot, branch, h)| {
                let r = h
                    .join()
                    .unwrap_or_else(|_| Err("le fil de l'agent a paniqué".to_owned()));
                (slot, branch, r)
            })
            .collect()
    });

    let mut session = Session::new("nuit");
    for (slot, branch, result) in worked {
        let entry = match result {
            Err(e) => NightAgentResult {
                branch,
                report: None,
                outcome: NightOutcome::Error(e),
            },
            Ok(w) => {
                session.extend(w.session);
                let outcome = settle(branches, &branch, w.scene, &check);
                NightAgentResult {
                    branch,
                    report: Some(w.report),
                    outcome,
                }
            }
        };
        results[slot] = Some(entry);
    }
    let main_check = branches
        .load(MAIN_BRANCH)
        .map_err(|e| e.to_string())
        .and_then(|s| check(&s));
    NightReport {
        agents: results.into_iter().flatten().collect(),
        main_check,
        session,
    }
}

/// Vérifie puis fusionne la branche d'un agent.
fn settle<C>(
    branches: &SceneBranches,
    branch: &str,
    scene: Result<SceneFile, String>,
    check: &C,
) -> NightOutcome
where
    C: Fn(&SceneFile) -> Result<(), String>,
{
    let scene = match scene {
        Ok(s) => s,
        Err(e) => return NightOutcome::Error(e),
    };
    if let Err(e) = branches.save(branch, &scene) {
        return NightOutcome::Error(e.to_string());
    }
    if let Err(e) = check(&scene) {
        return NightOutcome::CheckFailed(e);
    }
    match branches.changes(branch) {
        Ok(d) if d.is_empty() => return NightOutcome::NoChange,
        Ok(_) => {}
        Err(e) => return NightOutcome::Error(e.to_string()),
    }
    let before = match branches.load(MAIN_BRANCH) {
        Ok(s) => s,
        Err(e) => return NightOutcome::Error(e.to_string()),
    };
    match branches.merge(branch, MAIN_BRANCH) {
        Ok(report) => {
            let after = branches.load(MAIN_BRANCH).map_err(|e| e.to_string());
            match after.and_then(|s| check(&s)) {
                Ok(()) => NightOutcome::Merged(report),
                Err(e) => {
                    // Les deux branches passent seules mais pas ensemble : on revient en arrière.
                    let _ = branches.save(MAIN_BRANCH, &before);
                    NightOutcome::CheckFailed(format!("après fusion dans main : {e}"))
                }
            }
        }
        Err(AgentError::MergeConflict { details, .. }) => NightOutcome::Conflict(details),
        Err(e) => NightOutcome::Error(e.to_string()),
    }
}
