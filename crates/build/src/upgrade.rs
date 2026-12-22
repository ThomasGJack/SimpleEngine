//! Mise à jour d'un projet vers la version courante du moteur (phase 157).
//!
//! [`plan`] calcule tout sans rien écrire : scènes et prefabs convertis (phase 111), scripts
//! réécrits avec les nouvelles fonctions, version inscrite dans le `.seproj`. [`UpgradePlan::ops`]
//! donne les fichiers à écrire, copie de sauvegarde comprise, et [`rollback`] rend les
//! originaux.

use std::path::{Path, PathBuf};

use se_compat::{Kind, Relation, Replacements, Version, engine_version, relation, rewrite_luau};
use se_core::{FileKind, content_hash, upgrade_text};
use serde::{Deserialize, Serialize};

use crate::BuildError;
use crate::project::ProjectFile;

/// Dossier des sauvegardes, à côté du `.seproj`.
pub const BACKUP_DIR: &str = ".simpleengine/backups";
/// Fiche d'une sauvegarde.
const MANIFEST: &str = "backup.json";

/// Un fichier que la mise à jour change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileChange {
    /// Chemin relatif au dossier du projet, avec des `/`.
    pub path: String,
    /// Ce qui change, en clair.
    pub changes: Vec<String>,
    /// Lignes modifiées : numéro, avant, après (au plus [`MAX_PREVIEW`]).
    pub preview: Vec<(usize, String, String)>,
    /// Texte d'origine.
    #[serde(skip)]
    pub before: String,
    /// Nouveau texte.
    #[serde(skip)]
    pub after: String,
}

/// Lignes montrées par fichier dans l'aperçu.
pub const MAX_PREVIEW: usize = 20;

/// Ce qu'il reste à écrire à la main.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ManualChange {
    /// Fichier, relatif au projet.
    pub path: String,
    /// Ligne.
    pub line: usize,
    /// Quoi écrire.
    pub message: String,
}

/// Mise à jour calculée d'un projet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpgradePlan {
    /// Version du moteur inscrite dans le projet (`None` : projet d'avant la 0.2).
    pub from: Option<String>,
    /// Version après la mise à jour.
    pub to: String,
    /// `true` si le projet vient d'une version plus récente : rien n'est proposé.
    pub newer: bool,
    /// Fichiers changés.
    pub files: Vec<FileChange>,
    /// Corrections à faire à la main (l'ancienne écriture marche encore en attendant).
    pub manual: Vec<ManualChange>,
    /// Dossier du projet.
    #[serde(skip)]
    pub dir: PathBuf,
}

/// Fichier à écrire : chemin complet, contenu.
pub type WriteOp = (PathBuf, Vec<u8>);

/// Fiche d'une sauvegarde.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    /// Version du format.
    pub version: u32,
    /// Nom du dossier de la sauvegarde.
    pub name: String,
    /// Version du projet avant la mise à jour.
    pub from: Option<String>,
    /// Version après.
    pub to: String,
    /// Fichiers sauvegardés : chemin relatif au projet, empreinte écrite par la mise à jour.
    pub files: Vec<(String, String)>,
    /// `true` : déjà rendue.
    #[serde(default)]
    pub restored: bool,
}

/// Calcule la mise à jour du projet `project_file` vers le moteur en cours.
///
/// # Errors
/// Projet ou fichier illisible.
pub fn plan(project_file: &Path) -> Result<UpgradePlan, BuildError> {
    plan_with(project_file, Replacements::shipped(), engine_version())
}

/// Comme [`plan`], avec une table et une version choisies (tests d'une version à venir).
///
/// # Errors
/// Voir [`plan`].
pub fn plan_with(
    project_file: &Path,
    table: &Replacements,
    engine: Version,
) -> Result<UpgradePlan, BuildError> {
    let text = read(project_file)?;
    let project = ProjectFile::from_toml(&text, &project_file.display().to_string())?;
    let dir = project_dir(project_file);
    let mut plan = UpgradePlan {
        from: project.engine.clone(),
        to: engine.to_string(),
        newer: matches!(
            relation(project.engine.as_deref(), engine),
            Relation::Newer(_)
        ),
        files: Vec::new(),
        manual: Vec::new(),
        dir: dir.clone(),
    };
    if plan.newer {
        return Ok(plan);
    }
    let mut files = Vec::new();
    let assets = project.assets_dir(&dir);
    collect(&assets, &mut files)?;
    // Ressources rangées à côté des assets (jeux créés par `create_game`).
    let resources = dir.join(crate::RESOURCES_DIR);
    if !resources.starts_with(&assets) {
        collect(&resources, &mut files)?;
    }
    files.sort();
    files.dedup();
    for file in files {
        let rel = relative(&dir, &file);
        let before = read(&file)?;
        let mut changes = Vec::new();
        let after = if file.extension().is_some_and(|e| e == "luau") {
            let out = rewrite_luau(&before, table);
            changes.extend(
                out.changed
                    .iter()
                    .map(|(line, old, new)| format!("ligne {line} : {old} → {new}")),
            );
            plan.manual
                .extend(out.manual.into_iter().map(|m| ManualChange {
                    path: rel.clone(),
                    line: m.line,
                    message: m.message,
                }));
            out.text
        } else {
            let (text, what) = convert(&file, &before, table)?;
            changes = what;
            text
        };
        if after != before {
            plan.files.push(change(rel, changes, before, after));
        }
    }
    if relation(project.engine.as_deref(), engine) != Relation::Same {
        let after = set_engine(&text, &plan.to);
        let what = format!(
            "version du moteur : {} → {}",
            plan.from.as_deref().unwrap_or("absente"),
            plan.to
        );
        plan.files.push(change(
            relative(&dir, project_file),
            vec![what],
            text,
            after,
        ));
    }
    Ok(plan)
}

/// Convertit une scène ou un prefab d'un ancien format (phase 111) et renomme ses composants
/// remplacés. Renvoie le texte et ce qui a changé.
fn convert(
    path: &Path,
    text: &str,
    table: &Replacements,
) -> Result<(String, Vec<String>), BuildError> {
    let kind = path
        .extension()
        .and_then(|e| FileKind::from_extension(&e.to_string_lossy()));
    let Some(kind) = kind else {
        return Ok((text.to_owned(), Vec::new()));
    };
    let origin = path.display().to_string();
    let upgraded = upgrade_text(kind, text, &origin).map_err(|e| BuildError::Project {
        path: origin,
        reason: e.to_string(),
    })?;
    let mut changes = Vec::new();
    let mut text = match upgraded {
        Some((text, done)) => {
            changes.push(format!("format {} → {}", done.from, done.to));
            changes.extend(done.changes.iter().map(|c| (*c).to_owned()));
            text
        }
        None => text.to_owned(),
    };
    for entry in table.of(Kind::Component) {
        // Clé JSON, telle que le moteur l'écrit.
        let (old, new) = (format!("\"{}\":", entry.old), format!("\"{}\":", entry.new));
        if text.contains(&old) {
            text = text.replace(&old, &new);
            changes.push(format!("composant {} → {}", entry.old, entry.new));
        }
    }
    Ok((text, changes))
}

/// Dossier d'un `.seproj` (`.` s'il est donné sans dossier).
fn project_dir(project_file: &Path) -> PathBuf {
    match project_file.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_owned(),
        _ => PathBuf::from("."),
    }
}

fn read(path: &Path) -> Result<String, BuildError> {
    std::fs::read_to_string(path).map_err(|e| BuildError::io(path, &e))
}

fn relative(dir: &Path, path: &Path) -> String {
    path.strip_prefix(dir)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Fichiers que la mise à jour sait changer, sous `dir` (dossiers cachés exclus).
fn collect(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), BuildError> {
    if !dir.is_dir() {
        return Ok(());
    }
    let entries = std::fs::read_dir(dir).map_err(|e| BuildError::io(dir, &e))?;
    for entry in entries {
        let entry = entry.map_err(|e| BuildError::io(dir, &e))?;
        let path = entry.path();
        // Un lien symbolique peut sortir du projet ou tourner en rond : il n'est pas suivi.
        let kind = entry.file_type().map_err(|e| BuildError::io(&path, &e))?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if kind.is_dir() {
            collect(&path, out)?;
        } else if kind.is_file()
            && path
                .extension()
                .is_some_and(|e| e == "luau" || e == "sescene" || e == "seprefab")
        {
            out.push(path);
        }
    }
    Ok(())
}

fn change(path: String, changes: Vec<String>, before: String, after: String) -> FileChange {
    let preview = differing_lines(&before, &after);
    FileChange {
        path,
        changes,
        preview,
        before,
        after,
    }
}

/// Lignes différentes entre le premier et le dernier écart.
fn differing_lines(before: &str, after: &str) -> Vec<(usize, String, String)> {
    let (old, new): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (old, new) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    (0..old.len().max(new.len()))
        .filter_map(|i| {
            let (a, b) = (
                old.get(i).copied().unwrap_or(""),
                new.get(i).copied().unwrap_or(""),
            );
            (a != b).then(|| (head + i + 1, a.to_owned(), b.to_owned()))
        })
        .take(MAX_PREVIEW)
        .collect()
}

/// Inscrit `engine` dans le texte d'un `.seproj` sans toucher aux commentaires.
#[must_use]
pub fn set_engine(text: &str, engine: &str) -> String {
    let line = format!("engine = \"{engine}\"");
    let mut out: Vec<String> = text.lines().map(str::to_owned).collect();
    let key = |l: &str, name: &str| {
        l.trim_start()
            .strip_prefix(name)
            .is_some_and(|r| r.trim_start().starts_with('='))
    };
    // Les clés de premier niveau s'arrêtent à la première section.
    let top = out
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .unwrap_or(out.len());
    if let Some(i) = out[..top].iter().position(|l| key(l, "engine")) {
        out[i] = line;
    } else {
        let at = out[..top]
            .iter()
            .position(|l| key(l, "version"))
            .map_or(0, |i| i + 1);
        out.insert(at, line);
    }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    out.join(newline) + newline
}

impl UpgradePlan {
    /// `true` si le projet est déjà à jour.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Phrase de résumé.
    #[must_use]
    pub fn summary(&self) -> String {
        let from = self.from.as_deref().unwrap_or("avant 0.2");
        if self.newer {
            return format!(
                "ce projet vient de SimpleEngine {from}, plus récent que ce moteur ({}) : installer la version {from} ou une plus récente",
                self.to
            );
        }
        let manual = match self.manual.len() {
            0 => String::new(),
            n => format!(" ; {n} appel(s) à réécrire à la main"),
        };
        if self.is_empty() {
            format!("projet déjà à jour ({}){manual}", self.to)
        } else {
            format!(
                "{from} → {} : {} fichier(s) à mettre à jour{manual}",
                self.to,
                self.files.len()
            )
        }
    }

    /// Fichiers à écrire : d'abord la sauvegarde des originaux, puis les nouveaux textes.
    ///
    /// # Errors
    /// Un fichier a changé depuis le calcul, ou la fiche de sauvegarde ne peut être créée.
    pub fn ops(&self) -> Result<(Backup, Vec<WriteOp>), BuildError> {
        for file in &self.files {
            let path = self.dir.join(&file.path);
            if read(&path)? != file.before {
                return Err(BuildError::Project {
                    path: file.path.clone(),
                    reason: "modifié depuis l'aperçu : relancer la mise à jour".to_owned(),
                });
            }
        }
        let root = self.dir.join(BACKUP_DIR);
        let number = backup_names(&root)
            .iter()
            .filter_map(|n| n.split('-').next()?.parse::<u32>().ok())
            .max()
            .unwrap_or(0)
            + 1;
        let backup = Backup {
            version: 1,
            name: format!("{number:04}-vers-{}", self.to),
            from: self.from.clone(),
            to: self.to.clone(),
            files: self
                .files
                .iter()
                .map(|f| (f.path.clone(), content_hash(f.after.as_bytes())))
                .collect(),
            restored: false,
        };
        let folder = root.join(&backup.name);
        let mut ops = vec![(folder.join(MANIFEST), manifest_text(&backup)?)];
        ops.extend(self.files.iter().map(|f| {
            (
                folder.join("files").join(&f.path),
                f.before.clone().into_bytes(),
            )
        }));
        ops.extend(
            self.files
                .iter()
                .map(|f| (self.dir.join(&f.path), f.after.clone().into_bytes())),
        );
        Ok((backup, ops))
    }
}

fn manifest_text(backup: &Backup) -> Result<Vec<u8>, BuildError> {
    serde_json::to_vec_pretty(backup).map_err(|e| BuildError::Project {
        path: backup.name.clone(),
        reason: e.to_string(),
    })
}

/// Écrit les fichiers d'un plan ou d'un retour arrière.
///
/// # Errors
/// Écriture impossible.
pub fn apply(ops: &[WriteOp]) -> Result<(), BuildError> {
    for (path, bytes) in ops {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| BuildError::io(dir, &e))?;
        }
        se_core::write_atomic(path, bytes).map_err(|e| BuildError::io(path, &e))?;
    }
    Ok(())
}

fn backup_names(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Inscrit la version du moteur dans un projet enregistré par lui : un projet sans version ou
/// plus ancien prend celle-ci, un projet plus récent garde la sienne. `true` si le fichier a
/// changé.
///
/// # Errors
/// Projet illisible ou écriture impossible.
pub fn stamp(project_file: &Path) -> Result<bool, BuildError> {
    let text = read(project_file)?;
    let project = ProjectFile::from_toml(&text, &project_file.display().to_string())?;
    if matches!(
        relation(project.engine.as_deref(), engine_version()),
        Relation::Same | Relation::Newer(_)
    ) {
        return Ok(false);
    }
    let text = set_engine(&text, se_compat::ENGINE_VERSION);
    se_core::write_atomic(project_file, text).map_err(|e| BuildError::io(project_file, &e))?;
    Ok(true)
}

/// Projet `.seproj` du dossier `dir` : celui nommé `name`, sinon le seul présent.
///
/// # Errors
/// Aucun projet, plusieurs sans `name`, ou nom qui sort du dossier.
pub fn find_project(dir: &Path, name: Option<&str>) -> Result<PathBuf, BuildError> {
    let fail = |reason: String| BuildError::Project {
        path: dir.display().to_string(),
        reason,
    };
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".seproj"))
        .collect();
    found.sort();
    match (name, found.as_slice()) {
        (Some(name), _) if found.iter().any(|f| f == name) => Ok(dir.join(name)),
        (Some(name), _) => Err(fail(format!(
            "projet « {name} » introuvable ; projets : {}",
            found.join(", ")
        ))),
        (None, [only]) => Ok(dir.join(only)),
        (None, []) => Err(fail("aucun fichier .seproj dans ce dossier".to_owned())),
        (None, _) => Err(fail(format!(
            "plusieurs projets, préciser lequel : {}",
            found.join(", ")
        ))),
    }
}

/// Sauvegardes du projet, de la plus ancienne à la plus récente.
#[must_use]
pub fn backups(project_file: &Path) -> Vec<Backup> {
    let root = project_dir(project_file).join(BACKUP_DIR);
    backup_names(&root)
        .iter()
        .filter_map(|name| {
            let text = std::fs::read_to_string(root.join(name).join(MANIFEST)).ok()?;
            serde_json::from_str::<Backup>(&text)
                .ok()
                .filter(|b| b.name == *name)
        })
        .collect()
}

/// Prépare le retour à l'état d'avant la dernière mise à jour. Un fichier retouché depuis
/// n'est écrasé qu'avec `force`.
///
/// # Errors
/// Aucune sauvegarde, sauvegarde abîmée, ou fichier retouché sans `force`.
pub fn rollback(project_file: &Path, force: bool) -> Result<(Backup, Vec<WriteOp>), BuildError> {
    let dir = project_dir(project_file);
    let fail = |reason: String| BuildError::Project {
        path: project_file.display().to_string(),
        reason,
    };
    let mut backup = backups(project_file)
        .into_iter()
        .rfind(|b| !b.restored)
        .ok_or_else(|| fail("aucune mise à jour à annuler".to_owned()))?;
    let folder = dir.join(BACKUP_DIR).join(&backup.name);
    let mut ops = Vec::new();
    let mut edited = Vec::new();
    for (rel, written) in &backup.files {
        if !crate::project::is_safe_relative(rel) {
            return Err(fail(format!("sauvegarde abîmée : chemin « {rel} » refusé")));
        }
        let path = dir.join(rel);
        let now = std::fs::read(&path).ok();
        if now.is_some_and(|b| content_hash(&b) != *written) {
            edited.push(rel.clone());
        }
        let original = folder.join("files").join(rel);
        let bytes = std::fs::read(&original).map_err(|e| BuildError::io(&original, &e))?;
        ops.push((path, bytes));
    }
    if !edited.is_empty() && !force {
        return Err(fail(format!(
            "modifié(s) depuis la mise à jour : {} ; confirmer pour perdre ces modifications",
            edited.join(", ")
        )));
    }
    backup.restored = true;
    ops.push((folder.join(MANIFEST), manifest_text(&backup)?));
    Ok((backup, ops))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "[[replaced]]\nkind = \"luau\"\nold = \"entity.has\"\nnew = \"entity.exists\"\nsince = \"0.3.0\"\nremoved_in = \"0.5.0\"\n";
    const PROJECT: &str = "# Mon jeu\nversion = 1\nname = \"Jeu\" # affiché\nstart_scene = \"scenes/a.sescene\"\n\n[steam]\napp_id = 480\n";

    fn project(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("se-upgrade-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, text) in [
            ("jeu.seproj", PROJECT),
            (
                "assets/scripts/a.luau",
                "-- entity.has\nif entity.has(1) then end\n",
            ),
            ("resources/r/server/b.luau", "entity.has(2)\n"),
            ("assets/scripts/c.luau", "entity.exists(1)\n"),
        ] {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir.join("jeu.seproj")
    }

    #[test]
    fn upgrade_then_rollback() {
        let file = project("tour");
        let dir = file.parent().unwrap().to_owned();
        let table = Replacements::from_toml(TABLE, "t").unwrap();
        let engine = Version::new(0, 3, 0);
        let plan = plan_with(&file, &table, engine).unwrap();
        let paths: Vec<&str> = plan.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "assets/scripts/a.luau",
                "resources/r/server/b.luau",
                "jeu.seproj"
            ]
        );
        assert_eq!(plan.files[0].preview.len(), 1);
        assert_eq!(plan.files[0].preview[0].0, 2);
        // L'aperçu n'écrit rien.
        assert_eq!(std::fs::read_to_string(&file).unwrap(), PROJECT);
        assert!(!dir.join(".simpleengine").exists());

        let (_, ops) = plan.ops().unwrap();
        apply(&ops).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(
            text,
            PROJECT.replace("version = 1\n", "version = 1\nengine = \"0.3.0\"\n")
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("assets/scripts/a.luau")).unwrap(),
            "-- entity.has\nif entity.exists(1) then end\n"
        );
        assert!(plan_with(&file, &table, engine).unwrap().is_empty());

        // Un fichier retouché depuis demande une confirmation.
        std::fs::write(dir.join("resources/r/server/b.luau"), "retouche").unwrap();
        let err = rollback(&file, false).unwrap_err().to_string();
        assert!(err.contains("b.luau"), "{err}");
        let (_, ops) = rollback(&file, true).unwrap();
        apply(&ops).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), PROJECT);
        assert_eq!(
            std::fs::read_to_string(dir.join("resources/r/server/b.luau")).unwrap(),
            "entity.has(2)\n"
        );
        assert!(rollback(&file, false).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn old_scenes_are_converted_and_components_renamed() {
        let file = project("scene");
        let scene = file.parent().unwrap().join("assets/scenes/a.sescene");
        std::fs::create_dir_all(scene.parent().unwrap()).unwrap();
        std::fs::write(
            &scene,
            "{\"version\": 1, \"entities\": [{\"components\": {\"Label\": \"Label\"}}]}",
        )
        .unwrap();
        let table = Replacements::from_toml(
            "[[replaced]]\nkind = \"component\"\nold = \"Label\"\nnew = \"Name\"\nsince = \"0.3.0\"\nremoved_in = \"0.5.0\"\n",
            "t",
        )
        .unwrap();
        let plan = plan_with(&file, &table, Version::new(0, 3, 0)).unwrap();
        let change = plan
            .files
            .iter()
            .find(|f| f.path.ends_with("a.sescene"))
            .unwrap();
        assert!(
            change.after.contains("\"Name\": \"Label\""),
            "{}",
            change.after
        );
        assert!(
            change
                .after
                .contains(&format!("\"version\": {}", se_core::SCENE_VERSION))
        );
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_newer_project_is_left_alone() {
        let file = project("recent");
        let text = set_engine(PROJECT, "0.9.0");
        std::fs::write(&file, text).unwrap();
        let plan = plan_with(&file, &Replacements::default(), Version::new(0, 3, 0)).unwrap();
        assert!(plan.newer && plan.is_empty());
        assert!(plan.summary().contains("0.9.0"));
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn saving_stamps_old_projects_only() {
        let file = project("tampon");
        assert!(stamp(&file).unwrap());
        assert!(!stamp(&file).unwrap());
        assert_eq!(
            ProjectFile::load(&file).unwrap().engine.as_deref(),
            Some(se_compat::ENGINE_VERSION)
        );
        std::fs::write(&file, set_engine(PROJECT, "99.0.0")).unwrap();
        assert!(!stamp(&file).unwrap());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn engine_line_is_replaced_in_place() {
        let once = set_engine(PROJECT, "0.2.0");
        let twice = set_engine(&once, "0.3.0");
        assert_eq!(twice, set_engine(PROJECT, "0.3.0"));
        assert!(set_engine("a = 1\r\n", "0.2.0").ends_with("a = 1\r\n"));
    }
}
