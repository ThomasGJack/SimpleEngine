//! Phase 58 : outils MCP du code Luau et de Git.
//!
//! `check_script`, `complete_script`, `run_script_tests`, `git_status`, `git_diff`,
//! `git_log`, `git_commit`.

use std::path::PathBuf;

use se_script::{ScriptHost, check_source, complete, run_tests};
use se_vcs::Repo;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ToolDef};

/// Définitions des outils de code et de Git.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn code_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Scripts};
    let path = json!({ "type": "string", "description": "Chemin du .luau relatif au dossier des scripts" });
    vec![
        ToolDef {
            name: "check_script",
            description: "Vérifie la syntaxe d'un script Luau sans l'exécuter : `source` (texte) ou `path` (fichier du dossier des scripts). Renvoie {ok, line, message}.",
            schema: object(json!({ "path": path, "source": { "type": "string" } }), &[]),
            permission: Read,
        },
        ToolDef {
            name: "complete_script",
            description: "Auto-complétion Luau au curseur `line`/`column` (base 1) : mots-clés, API du moteur (entity, world, input, audio, i18n, log, math…), champs après « module. », noms de composants dans entity.get/set, variables du fichier. Texte par `source` ou `path`.",
            schema: object(
                json!({
                    "path": path,
                    "source": { "type": "string" },
                    "line": { "type": "integer", "minimum": 1 },
                    "column": { "type": "integer", "minimum": 1 }
                }),
                &["line", "column"],
            ),
            permission: Read,
        },
        ToolDef {
            name: "run_script_tests",
            description: "Lance les tests Luau (*.test.luau du dossier des scripts) dans la sandbox, chacun avec un monde neuf : test(nom, fn), expect(v).to_be / to_equal / to_be_truthy / to_be_near, expect_error(fn), use_script(\"x.luau\") pour appeler les fonctions d'un script. `file` : un seul fichier ; `filter` : nom de test contenant ce texte. Renvoie réussis/échoués avec message et ligne.",
            schema: object(
                json!({ "file": { "type": "string" }, "filter": { "type": "string" } }),
                &[],
            ),
            permission: Read,
        },
        ToolDef {
            name: "git_status",
            description: "Statut Git du projet : branche, fichiers modifiés / ajoutés / supprimés / non suivis.",
            schema: object(json!({}), &[]),
            permission: Read,
        },
        ToolDef {
            name: "git_diff",
            description: "Différences non validées du projet (texte unifié), pour un fichier (`path`, relatif au dépôt) ou tout. Les fichiers non suivis sont montrés en entier.",
            schema: object(json!({ "path": { "type": "string" } }), &[]),
            permission: Read,
        },
        ToolDef {
            name: "git_log",
            description: "Les `n` derniers commits (défaut 10) : hash, auteur, date, message.",
            schema: object(
                json!({ "n": { "type": "integer", "minimum": 1, "maximum": 200 } }),
                &[],
            ),
            permission: Read,
        },
        ToolDef {
            name: "git_commit",
            description: "Valide les changements du projet avec `message` (une phrase en français). `files` : seulement ces fichiers (chemins relatifs au dépôt), sinon tout. Non annulable par undo (c'est l'historique Git).",
            schema: object(
                json!({
                    "message": { "type": "string" },
                    "files": { "type": "array", "items": { "type": "string" } }
                }),
                &["message"],
            ),
            permission: Scripts,
        },
    ]
}

impl ToolContext<'_> {
    /// Dossier des scripts : celui de l'hôte Luau, sinon `<assets>/scripts`.
    fn scripts_root(&self) -> PathBuf {
        self.engine.world.get_non_send::<ScriptHost>().map_or_else(
            || self.assets_root.join("scripts"),
            |h| h.root().to_path_buf(),
        )
    }

    /// Texte d'un script : `source`, sinon le fichier `path`.
    fn script_text(&self, args: &Map<String, Value>) -> Result<(String, String), String> {
        if let Some(Value::String(source)) = args.get("source") {
            let name = args
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("source.luau")
                .to_owned();
            return Ok((name, source.clone()));
        }
        let rel = arg_str(args, "path").map_err(|_| {
            "argument « source » (texte) ou « path » (fichier .luau) requis".to_owned()
        })?;
        let file = safe_path(&self.scripts_root(), rel, "luau")?;
        let text = std::fs::read_to_string(&file)
            .map_err(|e| format!("script « {rel} » illisible : {e}"))?;
        Ok((rel.to_owned(), text))
    }

    fn repo(&self) -> Result<Repo, String> {
        Repo::open(self.assets_root).map_err(|e| e.to_string())
    }

    fn check_script(&self, args: &Map<String, Value>) -> Out {
        let (name, source) = self.script_text(args)?;
        let result = check_source(&name, &source).map_err(|e| e.to_string())?;
        let (value, summary) = match result {
            None => (
                json!({ "ok": true }),
                format!("« {name} » : syntaxe correcte"),
            ),
            Some(err) => (
                json!({ "ok": false, "line": err.line, "message": err.message }),
                format!(
                    "« {name} » : erreur ligne {} : {}",
                    err.line.map_or("?".to_owned(), |l| l.to_string()),
                    err.message
                ),
            ),
        };
        Ok((vec![json_text(&value)], summary))
    }

    fn complete_script(&self, args: &Map<String, Value>) -> Out {
        let (name, source) = self.script_text(args)?;
        let num = |key: &str| {
            args.get(key)
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n >= 1)
                .ok_or_else(|| format!("argument « {key} » manquant (entier ≥ 1, base 1)"))
        };
        let (line, column) = (num("line")?, num("column")?);
        let components: Vec<String> = self
            .engine
            .registry
            .names()
            .iter()
            .map(ToString::to_string)
            .collect();
        let items = complete(&source, line, column, &components);
        let summary = format!(
            "{} proposition(s) pour « {name} » ligne {line}, colonne {column}",
            items.len()
        );
        Ok((vec![json_text(&json!({ "items": items }))], summary))
    }

    fn run_script_tests(&self, args: &Map<String, Value>) -> Out {
        let root = self.scripts_root();
        let file = args.get("file").and_then(Value::as_str);
        let filter = args.get("filter").and_then(Value::as_str);
        let report =
            run_tests(&root, &self.engine.registry, file, filter).map_err(|e| e.to_string())?;
        let summary = report.summary();
        let value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
        Ok((vec![json_text(&value)], summary))
    }

    fn git_status(&self) -> Out {
        let status = self.repo()?.status().map_err(|e| e.to_string())?;
        let summary = format!(
            "branche « {} » : {} fichier(s) changé(s)",
            status.branch,
            status.files.len()
        );
        let value = serde_json::to_value(&status).map_err(|e| e.to_string())?;
        Ok((vec![json_text(&value)], summary))
    }

    fn git_diff(&self, args: &Map<String, Value>) -> Out {
        let path = args.get("path").and_then(Value::as_str);
        let diff = self.repo()?.diff(path).map_err(|e| e.to_string())?;
        let summary = format!(
            "diff de {} : {} ligne(s)",
            path.unwrap_or("tout le projet"),
            diff.lines().count()
        );
        let text = if diff.is_empty() {
            "aucun changement non validé".to_owned()
        } else {
            diff
        };
        Ok((vec![crate::ToolContent::Text(text)], summary))
    }

    fn git_log(&self, args: &Map<String, Value>) -> Out {
        let n = args
            .get("n")
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(10);
        let log = self.repo()?.log(n).map_err(|e| e.to_string())?;
        let summary = format!("{} commit(s)", log.len());
        let value = serde_json::to_value(&log).map_err(|e| e.to_string())?;
        Ok((vec![json_text(&json!({ "commits": value }))], summary))
    }

    fn git_commit(&self, args: &Map<String, Value>) -> Out {
        let message = arg_str(args, "message")?;
        let files: Vec<String> = match args.get("files") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| "« files » : liste de chemins (texte) attendue".to_owned())
                })
                .collect::<Result<_, _>>()?,
            Some(_) => return Err("« files » : liste de chemins attendue".to_owned()),
        };
        let commit = self
            .repo()?
            .commit(message, &files)
            .map_err(|e| e.to_string())?;
        let summary = format!("commit {} : {}", commit.hash, commit.subject);
        let value = serde_json::to_value(&commit).map_err(|e| e.to_string())?;
        Ok((vec![json_text(&value)], summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_code(&mut self, tool: &str, args: &Map<String, Value>) -> Option<Out> {
        Some(match tool {
            "check_script" => self.check_script(args),
            "complete_script" => self.complete_script(args),
            "run_script_tests" => self.run_script_tests(args),
            "git_status" => self.git_status(),
            "git_diff" => self.git_diff(args),
            "git_log" => self.git_log(args),
            "git_commit" => self.git_commit(args),
            _ => return None,
        })
    }
}
