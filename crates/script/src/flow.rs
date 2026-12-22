//! Phase 44 : voir la réflexion de l'IA.
//!
//! Chaque script peut avoir, à côté de lui, un fichier `<script>.seflow` (JSON lisible) qui
//! décrit son déroulé en étapes : titre, explication en français, lignes du script
//! concernées, étapes suivantes. L'IA l'écrit avec l'outil MCP `explain_script` juste après
//! `write_script` ; l'éditeur le dessine en schéma (panneau « Réflexion IA ») et allume
//! l'étape en cours pendant l'exécution grâce à la trace des lignes de [`crate::ScriptHost`].
//!
//! Sans `.seflow`, [`auto_flow`] déduit un déroulé minimal des fonctions et commentaires.

use serde::{Deserialize, Serialize};

/// Version du format `.seflow`.
pub const FLOW_VERSION: u32 = 1;
/// Extension ajoutée au nom du script.
pub const FLOW_EXTENSION: &str = "seflow";

/// Nature d'une étape, pour sa forme dans le schéma.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    /// Point d'entrée (fonction appelée par le moteur).
    Start,
    /// Action.
    #[default]
    Action,
    /// Choix (si… sinon…).
    Decision,
    /// Fin.
    End,
}

/// Une étape du déroulé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowStep {
    /// Identifiant court, unique dans le fichier.
    pub id: String,
    /// Titre (quelques mots).
    pub title: String,
    /// Explication en français, sans jargon.
    #[serde(default)]
    pub detail: String,
    /// Forme.
    #[serde(default)]
    pub kind: StepKind,
    /// Lignes du script [début, fin] (1 = première ligne), pour allumer l'étape en cours.
    #[serde(default)]
    pub lines: Option<[u32; 2]>,
    /// Étapes suivantes (identifiants) ; vide = étape suivante dans la liste.
    #[serde(default)]
    pub next: Vec<String>,
    /// Libellés des flèches (« oui », « non »…), dans l'ordre de `next`.
    #[serde(default)]
    pub labels: Vec<String>,
}

/// Qui a écrit le script et l'explication (lien vers le journal IA).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FlowAuthor {
    /// Client MCP (ex. « claude-code »), vide si écrit à la main.
    #[serde(default)]
    pub client: String,
    /// Numéro de l'entrée du journal IA qui a écrit le script (`write_script`).
    #[serde(default)]
    pub script_entry: Option<u64>,
    /// Numéro de l'entrée du journal IA qui a écrit cette explication.
    #[serde(default)]
    pub flow_entry: Option<u64>,
}

/// Déroulé d'un script (`.seflow`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScriptFlow {
    /// Version du format ([`FLOW_VERSION`]).
    pub version: u32,
    /// Script décrit (chemin relatif au dossier des scripts).
    pub script: String,
    /// Ce que fait le script, en une ou deux phrases.
    #[serde(default)]
    pub summary: String,
    /// Étapes, dans l'ordre de lecture.
    pub steps: Vec<FlowStep>,
    /// Auteur.
    #[serde(default)]
    pub author: FlowAuthor,
    /// Vrai si le déroulé a été deviné par le moteur (pas d'explication de l'IA).
    #[serde(default)]
    pub auto: bool,
}

/// Chemin du `.seflow` d'un script : `ia.luau` → `ia.luau.seflow`.
#[must_use]
pub fn flow_path_for(script: &str) -> String {
    format!("{script}.{FLOW_EXTENSION}")
}

impl ScriptFlow {
    /// Lit un `.seflow`.
    ///
    /// # Errors
    /// Message lisible : JSON invalide ou version inconnue.
    pub fn from_json(text: &str, file: &str) -> Result<Self, String> {
        let text = text.trim_start_matches('\u{feff}');
        let flow: Self =
            serde_json::from_str(text).map_err(|e| format!("« {file} » invalide : {e}"))?;
        if flow.version != FLOW_VERSION {
            return Err(format!(
                "« {file} » : version {} non prise en charge (attendue : {FLOW_VERSION})",
                flow.version
            ));
        }
        Ok(flow)
    }

    /// JSON indenté.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Vérifie le déroulé pour un script de `line_count` lignes.
    ///
    /// # Errors
    /// Message lisible : aucune étape, identifiant en double, lien vers une étape absente,
    /// lignes hors du script.
    pub fn validate(&self, line_count: usize) -> Result<(), String> {
        if self.steps.is_empty() {
            return Err("le déroulé n'a aucune étape".into());
        }
        let ids: Vec<&str> = self.steps.iter().map(|s| s.id.as_str()).collect();
        for (i, step) in self.steps.iter().enumerate() {
            if step.id.trim().is_empty() || step.title.trim().is_empty() {
                return Err(format!(
                    "étape {} : `id` et `title` sont obligatoires",
                    i + 1
                ));
            }
            if ids.iter().filter(|id| **id == step.id).count() > 1 {
                return Err(format!("identifiant « {} » en double", step.id));
            }
            for next in &step.next {
                if !ids.contains(&next.as_str()) {
                    return Err(format!(
                        "étape « {} » : suivante « {next} » introuvable ; étapes : {}",
                        step.id,
                        ids.join(", ")
                    ));
                }
            }
            if let Some([a, b]) = step.lines {
                let max = u32::try_from(line_count).unwrap_or(u32::MAX);
                if a == 0 || a > b || b > max {
                    return Err(format!(
                        "étape « {} » : lignes [{a}, {b}] hors du script (1 à {line_count})",
                        step.id
                    ));
                }
            }
        }
        Ok(())
    }

    /// Étapes dont les lignes contiennent une des lignes `hit` (étapes en cours).
    #[must_use]
    pub fn active_steps(&self, hit: &[u32]) -> Vec<&str> {
        self.steps
            .iter()
            .filter(|s| {
                s.lines
                    .is_some_and(|[a, b]| hit.iter().any(|l| (a..=b).contains(l)))
            })
            .map(|s| s.id.as_str())
            .collect()
    }

    /// Suivantes d'une étape (la suivante dans la liste si `next` est vide).
    #[must_use]
    pub fn successors(&self, index: usize) -> Vec<usize> {
        let Some(step) = self.steps.get(index) else {
            return Vec::new();
        };
        if step.next.is_empty() {
            if step.kind == StepKind::End || index + 1 >= self.steps.len() {
                return Vec::new();
            }
            return vec![index + 1];
        }
        step.next
            .iter()
            .filter_map(|n| self.steps.iter().position(|s| &s.id == n))
            .collect()
    }
}

/// Déroulé deviné quand l'IA n'a pas écrit d'explication : une étape par fonction, avec le
/// commentaire qui la précède comme explication.
#[must_use]
pub fn auto_flow(script: &str, source: &str) -> ScriptFlow {
    let lines: Vec<&str> = source.lines().collect();
    let mut steps: Vec<FlowStep> = Vec::new();
    let mut summary = String::new();
    // Résumé : commentaires du haut du fichier (hors directives --!).
    for line in &lines {
        let t = line.trim();
        if let Some(c) = t.strip_prefix("--") {
            if !c.starts_with('!') && !c.trim().is_empty() {
                if !summary.is_empty() {
                    summary.push(' ');
                }
                summary.push_str(c.trim());
            }
        } else if !t.is_empty() || !summary.is_empty() {
            break;
        }
    }
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim_start();
        let rest = t
            .strip_prefix("local function ")
            .or_else(|| t.strip_prefix("function "));
        if let Some(rest) = rest {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.' || *c == ':')
                .collect();
            // Commentaire juste au-dessus.
            let mut comment: Vec<&str> = Vec::new();
            let mut j = i;
            while j > 0 {
                let above = lines[j - 1].trim();
                match above.strip_prefix("--") {
                    Some(c) if !c.starts_with('!') => comment.insert(0, c.trim()),
                    _ => break,
                }
                j -= 1;
            }
            // Fin de la fonction : prochain `end` au même retrait.
            let indent = lines[i].len() - t.len();
            let mut end = i;
            for (k, line) in lines.iter().enumerate().skip(i + 1) {
                let lt = line.trim_start();
                if line.len() - lt.len() == indent && lt.starts_with("end") {
                    end = k;
                    break;
                }
            }
            let entry = name.starts_with("on_");
            let title = match name.as_str() {
                "on_tick" => "À chaque tick (20 fois par seconde)".to_owned(),
                "on_enter" => "Quand quelqu'un entre dans la zone".to_owned(),
                "on_exit" => "Quand quelqu'un sort de la zone".to_owned(),
                "on_contact" => "Quand une entité la touche".to_owned(),
                "on_contact_end" => "Quand le contact cesse".to_owned(),
                "on_click" => "Au clic".to_owned(),
                "on_player_join" => "À l'arrivée d'un joueur".to_owned(),
                "on_player_leave" => "Au départ d'un joueur".to_owned(),
                "on_anim_event" => "À un événement de son animation".to_owned(),
                "on_break" => "Quand il se brise".to_owned(),
                "on_hurt" => "Quand il est blessé".to_owned(),
                "on_start" => "Au démarrage".to_owned(),
                other => format!("Fonction {other}"),
            };
            #[allow(clippy::cast_possible_truncation)]
            steps.push(FlowStep {
                id: if name.is_empty() {
                    format!("f{i}")
                } else {
                    name.clone()
                },
                title,
                detail: if comment.is_empty() {
                    "Pas d'explication écrite : demander à l'IA d'appeler explain_script.".into()
                } else {
                    comment.join(" ")
                },
                kind: if entry {
                    StepKind::Start
                } else {
                    StepKind::Action
                },
                lines: Some([i as u32 + 1, end.max(i) as u32 + 1]),
                next: Vec::new(),
                labels: Vec::new(),
            });
            i = end.max(i) + 1;
            continue;
        }
        i += 1;
    }
    if steps.is_empty() {
        #[allow(clippy::cast_possible_truncation)]
        steps.push(FlowStep {
            id: "script".into(),
            title: "Script".into(),
            detail: "Aucune fonction trouvée.".into(),
            kind: StepKind::Action,
            lines: (!lines.is_empty()).then_some([1, lines.len() as u32]),
            next: Vec::new(),
            labels: Vec::new(),
        });
    }
    ScriptFlow {
        version: FLOW_VERSION,
        script: script.to_owned(),
        summary,
        steps,
        author: FlowAuthor::default(),
        auto: true,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const SRC: &str = "--!strict\n-- Fait clignoter.\n\n-- Distance entre deux.\nlocal function dist(a: number): number\n    return a\nend\n\nfunction on_tick(self: number, dt: number)\n    if dt > 0 then\n        dist(1)\n    end\nend\n";

    #[test]
    fn auto_flow_lists_functions_with_comments() {
        let flow = auto_flow("a.luau", SRC);
        assert!(flow.auto);
        assert_eq!(flow.summary, "Fait clignoter.");
        assert_eq!(flow.steps.len(), 2);
        assert_eq!(flow.steps[0].detail, "Distance entre deux.");
        assert_eq!(flow.steps[0].lines, Some([5, 7]));
        assert_eq!(flow.steps[1].kind, StepKind::Start);
        assert_eq!(flow.steps[1].lines, Some([9, 13]));
        flow.validate(13).unwrap();
        assert_eq!(flow.active_steps(&[11]), vec!["on_tick"]);
    }

    #[test]
    fn validate_reports_bad_links_and_lines() {
        let mut flow = auto_flow("a.luau", SRC);
        flow.steps[0].next = vec!["nope".into()];
        assert!(flow.validate(13).unwrap_err().contains("nope"));
        flow.steps[0].next.clear();
        flow.steps[0].lines = Some([5, 99]);
        assert!(flow.validate(13).unwrap_err().contains("hors du script"));
        let back = ScriptFlow::from_json(&flow.to_json(), "a.seflow").unwrap();
        assert_eq!(back, flow);
    }
}

#[cfg(test)]
mod trace_tests {
    #![allow(clippy::unwrap_used)]

    use se_core::Engine;

    use crate::{ScriptHost, auto_flow, register_script_component, run_scripts};

    #[test]
    fn tracing_lights_the_running_step() {
        let dir = std::env::temp_dir().join(format!("se_flow_trace_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = "--!strict\n-- Avance.\n\nlocal function speed(): number\n    return 2\nend\n\nfunction on_tick(self: number, dt: number)\n    local t = entity.get(self, \"Transform\")\n    t.translation[1] += speed() * dt\n    entity.set(self, \"Transform\", t)\nend\n";
        std::fs::write(dir.join("a.luau"), src).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        register_script_component(&mut engine.registry).unwrap();
        let mut host = ScriptHost::new(&dir, engine.registry.clone()).unwrap();
        host.set_tracing(true);
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(run_scripts);
        let components = serde_json::from_value(serde_json::json!({
            "Transform": { "translation": [0, 0] },
            "Script": { "path": "a.luau" }
        }))
        .unwrap();
        se_command::Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        }
        .apply(&mut engine.world, &engine.registry)
        .unwrap();
        engine.run_ticks(2);
        let host = engine.world.get_non_send::<ScriptHost>().unwrap();
        let lines = host.traced_lines("a.luau").to_vec();
        assert!(!lines.is_empty(), "aucune ligne tracée");
        let flow = auto_flow("a.luau", src);
        let active = flow.active_steps(&lines);
        assert!(
            active.contains(&"on_tick"),
            "lignes {lines:?}, étapes actives {active:?}"
        );
    }
}
