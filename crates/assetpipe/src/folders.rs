//! Dossiers des assets : les lister, en créer, en retirer un vide, et ranger tout seul un
//! projet où les fichiers s'entassent.
//!
//! Comme dans [`crate::ids`], rien n'est écrit ici : chaque fonction rend un [`FilePlan`] que
//! l'éditeur et le MCP exécutent par des commandes annulables.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Serialize;

use crate::PipeError;
use crate::ids::{FileOp, FilePlan, clean_rel, invalid, plan_move};
use crate::refs::list_files;

/// Dossiers que le moteur ou un catalogue lit à un endroit fixe : on y ajoute des fichiers, mais
/// ce qu'ils contiennent ne change pas de place.
const KEPT: &[(&str, &str)] = &[
    ("ui", "un écran s'appelle par son chemin dans « ui »"),
    ("i18n", "le moteur y cherche les traductions"),
    ("materials", "le moteur y cherche les matériaux"),
    ("fonts", "le moteur y cherche les polices"),
    ("worlds", "le moteur y cherche les mondes"),
];
/// Dossiers de départ du moteur : leur contenu se range, eux restent.
const ROOTS: &[&str] = &["scenes", "scripts", "resources"];
/// Réglages lus à la racine des assets (`input.toml`, `loading.toml`, `.seserver`…).
const SETTINGS: &[&str] = &["toml", "json", "seserver", "secluster", "sestore"];
/// Au-delà, un dossier mérite des sous-dossiers.
const CROWDED: usize = 12;
/// Plus petit groupe de fichiers au même début de nom qui reçoit son dossier.
const GROUP: usize = 3;
/// Extension des dossiers d'images calculées d'une matière.
const PATINE: &str = ".patine";

/// Genres de fichiers : dossiers déjà d'usage (le premier est créé s'il n'y en a aucun) et
/// extensions.
const KINDS: &[(&[&str], &[&str])] = &[
    (
        &["images", "image", "img", "sprites", "textures"],
        &[
            "png",
            "jpg",
            "jpeg",
            "ktx2",
            "hdr",
            "psd",
            "ase",
            "aseprite",
            "sesprite",
            "seanim",
            "sepalette",
        ],
    ),
    (
        &["audio", "sons", "son", "sounds", "sound"],
        &["ogg", "wav"],
    ),
    (
        &["models", "modeles", "model", "3d"],
        &["glb", "setree", "fbx", "blend"],
    ),
    (&["scripts"], &["luau", "seflow"]),
    (&["scenes"], &["sescene"]),
    (&["prefabs", "objets"], &["seprefab"]),
];

/// Un dossier des assets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Folder {
    /// Chemin relatif aux assets, `""` pour la racine.
    pub path: String,
    /// Fichiers posés directement dedans.
    pub files: usize,
    /// Fichiers dedans, sous-dossiers compris.
    pub total: usize,
}

/// Rangement proposé.
#[derive(Debug, Clone, Default)]
pub struct Tidy {
    /// Opérations à faire.
    pub plan: FilePlan,
    /// Nombre de fichiers rangés, par dossier d'arrivée.
    pub folders: BTreeMap<String, usize>,
}

fn file_name(rel: &str) -> &str {
    rel.rsplit_once('/').map_or(rel, |(_, n)| n)
}

fn parent(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(d, _)| d)
}

fn top(rel: &str) -> &str {
    rel.split_once('/').map_or(rel, |(d, _)| d)
}

/// Le moteur gère lui-même ce dossier : images calculées d'une matière.
#[must_use]
pub fn is_internal(dir: &str) -> bool {
    dir.split('/').any(|part| part.ends_with(PATINE))
}

/// `dir` et tous ses sous-dossiers, chemins relatifs aux assets, le parent d'abord.
pub(crate) fn tree(assets: &Path, dir: &str) -> Vec<String> {
    let mut out = vec![dir.to_owned()];
    let mut next = 0;
    while let Some(dir) = out.get(next).cloned() {
        next += 1;
        for entry in std::fs::read_dir(assets.join(&dir))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with('.') && entry.path().is_dir() {
                out.push(if dir.is_empty() {
                    name
                } else {
                    format!("{dir}/{name}")
                });
            }
        }
    }
    out.sort();
    out
}

/// Tous les dossiers des assets, racine comprise, dans l'ordre alphabétique. Les dossiers vides
/// y sont ; les dossiers cachés et les images calculées des matières, non.
///
/// # Errors
/// Dossier des assets illisible.
pub fn list_folders(assets: &Path) -> Result<Vec<Folder>, PipeError> {
    let mut found: BTreeMap<String, Folder> = tree(assets, "")
        .into_iter()
        .filter(|d| !is_internal(d))
        .map(|path| {
            let folder = Folder {
                path: path.clone(),
                files: 0,
                total: 0,
            };
            (path, folder)
        })
        .collect();
    for file in list_files(assets)? {
        let mut dir = parent(&file);
        if let Some(folder) = found.get_mut(dir) {
            folder.files += 1;
        }
        loop {
            if let Some(folder) = found.get_mut(dir) {
                folder.total += 1;
            }
            if dir.is_empty() {
                break;
            }
            dir = parent(dir);
        }
    }
    Ok(found.into_values().collect())
}

/// Nom accepté par Windows, Linux et macOS : un projet passe d'une machine à l'autre.
fn check_names(rel: &str) -> Result<(), PipeError> {
    const DEVICES: &[&str] = &["con", "prn", "aux", "nul"];
    for part in rel.split('/') {
        let refuse = |why: &str| Err(invalid(rel, format!("nom « {part} » refusé : {why}")));
        if part.contains(['<', '>', ':', '"', '|', '?', '*']) || part.contains(char::is_control) {
            return refuse("les caractères < > : \" | ? * ne marchent pas sous Windows");
        }
        if part.ends_with(['.', ' ']) || part.starts_with(' ') {
            return refuse(
                "il ne peut ni commencer par une espace, ni finir par un point ou une espace",
            );
        }
        if part.len() > 120 {
            return refuse("il est trop long (120 octets au plus)");
        }
        let stem = part.split('.').next().unwrap_or(part).to_ascii_lowercase();
        let port = stem
            .strip_prefix("com")
            .or_else(|| stem.strip_prefix("lpt"))
            .is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()));
        if DEVICES.contains(&stem.as_str()) || port {
            return refuse("Windows réserve ce nom");
        }
    }
    Ok(())
}

/// Refuse un déplacement qui casserait le jeu sans que les liens puissent suivre.
pub(crate) fn check_move(from: &str, to: &str) -> Result<(), PipeError> {
    check_names(to)?;
    let stay = |why: &str| Err(invalid(from, format!("doit rester à sa place : {why}")));
    if to.strip_prefix(from).is_some_and(|r| r.starts_with('/')) {
        return Err(invalid(from, "un dossier ne se range pas dans lui-même"));
    }
    if ROOTS.contains(&from) {
        return stay("le moteur commence par ce dossier ; déplacer plutôt ce qu'il contient");
    }
    if let Some((_, why)) = KEPT.iter().find(|(dir, _)| top(from) == *dir) {
        return stay(why);
    }
    // `resources/<nom>/…` : une ressource garde tous ses fichiers, décrits par son manifeste.
    let resource = |rel: &str| {
        let mut parts = rel.split('/');
        (parts.next() == Some("resources")).then(|| parts.next().unwrap_or_default().to_owned())
    };
    if resource(from) != resource(to) {
        return stay("les fichiers d'une ressource (« resources/<nom> ») restent ensemble");
    }
    let settings = from
        .rsplit_once('.')
        .is_some_and(|(_, ext)| SETTINGS.contains(&ext.to_ascii_lowercase().as_str()));
    if settings && !from.contains('/') {
        return stay("le moteur lit ce fichier à la racine des assets");
    }
    Ok(())
}

/// Crée des dossiers, parents compris. Ceux qui existent déjà sont laissés tels quels.
///
/// # Errors
/// Nom refusé, ou fichier qui porte déjà ce nom.
pub fn plan_create_folders(assets: &Path, paths: &[String]) -> Result<FilePlan, PipeError> {
    let mut plan = FilePlan::default();
    for path in paths {
        let rel = clean_rel(path.trim_end_matches('/'))?;
        check_names(&rel)?;
        let mut so_far = String::new();
        for part in rel.split('/') {
            if !so_far.is_empty() {
                so_far.push('/');
            }
            so_far.push_str(part);
            if assets.join(&so_far).is_file() {
                return Err(invalid(&rel, format!("« {so_far} » est un fichier")));
            }
        }
        let dir = assets.join(&rel);
        if !dir.is_dir() {
            plan.ops.push(FileOp::MakeDir(dir));
        }
    }
    Ok(plan)
}

/// Retire un dossier qui ne contient aucun fichier (ses sous-dossiers vides partent avec lui).
///
/// # Errors
/// Dossier absent, ou qui contient encore des fichiers.
pub fn plan_remove_folder(assets: &Path, path: &str) -> Result<FilePlan, PipeError> {
    let rel = clean_rel(path.trim_end_matches('/'))?;
    let folders = list_folders(assets)?;
    let Some(folder) = folders.iter().find(|f| f.path == rel) else {
        let known: Vec<&str> = folders.iter().map(|f| f.path.as_str()).skip(1).collect();
        return Err(PipeError::Missing {
            what: "dossier".to_owned(),
            path: rel,
            hint: format!("dossiers existants : {}", known.join(", ")),
        });
    };
    if folder.total > 0 {
        return Err(invalid(
            &rel,
            format!(
                "ce dossier contient encore {} fichier(s) : les déplacer d'abord",
                folder.total
            ),
        ));
    }
    let mut plan = FilePlan::default();
    for dir in tree(assets, &rel).iter().rev() {
        plan.ops.push(FileOp::RemoveDir(assets.join(dir)));
    }
    Ok(plan)
}

/// Début commun d'un nom : `joueur_bleu.png` et `joueur-rouge2.png` donnent `joueur`.
fn family(name: &str) -> Option<String> {
    let stem = name.split_once('.').map_or(name, |(s, _)| s);
    let end = stem
        .find(['_', '-', ' ', '('])
        .unwrap_or_else(|| stem.trim_end_matches(|c: char| c.is_ascii_digit()).len());
    let start = stem[..end].trim_end_matches(|c: char| c.is_ascii_digit());
    (start.chars().count() >= 3).then(|| start.to_lowercase())
}

fn kind_of(rel: &str) -> Option<&'static [&'static str]> {
    let ext = file_name(rel).rsplit_once('.')?.1.to_ascii_lowercase();
    KINDS
        .iter()
        .find(|(_, exts)| exts.contains(&ext.as_str()))
        .map(|(dirs, _)| *dirs)
}

/// Propose un rangement : les fichiers laissés à la racine vont dans le dossier de leur genre
/// (images, sons, modèles…), et un dossier de plus de douze fichiers reçoit un sous-dossier par
/// famille de noms (`joueur_bleu`, `joueur_rouge`… dans `joueur/`). Ce qui est déjà rangé ne
/// bouge pas. `only` : ce dossier seul, sous-dossiers compris (`""` : tout).
///
/// # Errors
/// Dossier absent, assets illisibles, ou déplacement impossible.
pub fn plan_tidy(assets: &Path, only: &str) -> Result<Tidy, PipeError> {
    let only = only.trim_matches('/');
    let folders: BTreeSet<String> = list_folders(assets)?.into_iter().map(|f| f.path).collect();
    if !folders.contains(only) {
        return Err(PipeError::Missing {
            what: "dossier".to_owned(),
            path: only.to_owned(),
            hint: "voir asset_folders".to_owned(),
        });
    }
    let files = list_files(assets)?;
    // Où est chaque fichier après la première étape.
    let mut place: BTreeMap<&str, String> = BTreeMap::new();
    for file in &files {
        let inside = only.is_empty() || file.starts_with(&format!("{only}/"));
        let fixed = top(file) == "resources" || KEPT.iter().any(|(dir, _)| top(file) == *dir);
        let Some(dirs) = kind_of(file).filter(|_| inside && !fixed && !is_internal(file)) else {
            continue;
        };
        let to = if file.contains('/') {
            file.clone()
        } else {
            let used = dirs.iter().find(|d| folders.contains(**d));
            format!("{}/{file}", used.unwrap_or(&dirs[0]))
        };
        place.insert(file, to);
    }
    let mut crowds: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (file, to) in &place {
        crowds.entry(parent(to).to_owned()).or_default().push(file);
    }
    for (dir, files) in crowds {
        if files.len() <= CROWDED {
            continue;
        }
        let mut families: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for file in &files {
            if let Some(name) = family(file_name(file)) {
                families.entry(name).or_default().push(file);
            }
        }
        for (name, members) in families {
            let different: BTreeSet<&str> = members
                .iter()
                .map(|f| file_name(f).split_once('.').map_or(*f, |(stem, _)| stem))
                .collect();
            let same_as_parent = file_name(&dir).to_lowercase() == name;
            if different.len() < GROUP || members.len() == files.len() || same_as_parent {
                continue;
            }
            for file in members {
                place.insert(file, format!("{dir}/{name}/{}", file_name(file)));
            }
        }
    }
    // Deux fichiers de même nom ne se rejoignent pas : le second reste où il est.
    let mut taken: BTreeSet<String> = files.iter().cloned().collect();
    let pairs: Vec<(String, String)> = place
        .into_iter()
        .filter(|(from, to)| from != to && taken.insert(to.clone()))
        .map(|(from, to)| (from.to_owned(), to))
        .collect();
    if pairs.is_empty() {
        return Ok(Tidy::default());
    }
    let plan = plan_move(assets, &pairs)?;
    let mut folders = BTreeMap::new();
    for to in plan.moves.values() {
        *folders.entry(parent(to).to_owned()).or_default() += 1;
    }
    Ok(Tidy { plan, folders })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::path::PathBuf;

    use super::*;
    use crate::ids::broken_links;

    fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let base = std::env::temp_dir().join(format!("se_dossiers_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("assets");
        std::fs::create_dir_all(&root).unwrap();
        for (file, text) in files {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        root
    }

    fn paths(root: &Path) -> Vec<String> {
        let folders = list_folders(root).unwrap();
        folders.into_iter().skip(1).map(|f| f.path).collect()
    }

    fn mv(root: &Path, from: &str, to: &str) -> Result<(), PipeError> {
        plan_move(root, &[(from.to_owned(), to.to_owned())])?.apply()
    }

    #[test]
    fn folders_are_created_counted_and_removed_when_empty() {
        let a = project("creer", &[("img/a.png", "a"), ("x.png", "x")]);
        let new = ["img/ennemis/volants/".to_owned(), "audio".to_owned()];
        plan_create_folders(&a, &new).unwrap().apply().unwrap();
        plan_create_folders(&a, &new).unwrap().apply().unwrap();
        assert_eq!(
            paths(&a),
            ["audio", "img", "img/ennemis", "img/ennemis/volants"]
        );
        let root = &list_folders(&a).unwrap()[0];
        assert_eq!((root.files, root.total), (1, 2));
        for bad in ["../dehors", "a:b", "con", ".cache", "fin.", "", "x.png/y"] {
            assert!(plan_create_folders(&a, &[bad.to_owned()]).is_err(), "{bad}");
        }
        let e = plan_remove_folder(&a, "img").unwrap_err().to_string();
        assert!(e.contains("1 fichier"), "{e}");
        let e = plan_remove_folder(&a, "sons").unwrap_err().to_string();
        assert!(e.contains("audio"), "{e}");
        let plan = plan_remove_folder(&a, "img/ennemis").unwrap();
        plan.apply().unwrap();
        assert_eq!(paths(&a), ["audio", "img"]);
    }

    #[test]
    fn a_folder_moves_whole_and_leaves_nothing_behind() {
        let a = project(
            "bouger",
            &[
                ("img/heros/a.png", "a"),
                (
                    "scenes/s.sescene",
                    r#"{"image": "img/heros/a.png", "kit": "img/heros/k.sekit"}"#,
                ),
                ("img/heros/k.sekit", "{}"),
                ("mat/brique.sepatine", "{}"),
                ("mat/brique.patine/patine.json", "{}"),
            ],
        );
        std::fs::create_dir_all(a.join("img/heros/vide")).unwrap();
        mv(&a, "img/heros", "persos/").unwrap();
        assert_eq!(
            paths(&a),
            [
                "img",
                "mat",
                "persos",
                "persos/heros",
                "persos/heros/vide",
                "scenes"
            ]
        );
        let scene = std::fs::read_to_string(a.join("scenes/s.sescene")).unwrap();
        assert!(scene.contains("persos/heros/a.png"), "{scene}");
        assert!(scene.contains("persos/heros/k.sekit"), "{scene}");
        // Un dossier vide se renomme, un fichier remonte à la racine.
        mv(&a, "img", "images").unwrap();
        mv(&a, "persos/heros/a.png", "/").unwrap();
        assert!(a.join("images").is_dir() && !a.join("img").exists());
        assert!(a.join("a.png").is_file());
        // Les images calculées suivent leur matière.
        mv(&a, "mat/brique.sepatine", "murs/rouge.sepatine").unwrap();
        assert!(a.join("murs/rouge.patine/patine.json").is_file());
        assert!(!a.join("mat/brique.patine").exists());
    }

    #[test]
    fn what_the_engine_reads_at_a_fixed_place_stays() {
        let a = project(
            "fixe",
            &[
                ("input.toml", ""),
                ("ui/menu.seui", "{}"),
                ("scripts/a.luau", ""),
                ("resources/arene/server/main.luau", ""),
            ],
        );
        for (from, to) in [
            ("input.toml", "reglages/"),
            ("ui/menu.seui", "ui/menus/"),
            ("scripts", "code"),
            ("resources/arene/server/main.luau", "scripts/"),
            ("scripts/a.luau", "resources/arene/server/"),
        ] {
            let e = mv(&a, from, to).unwrap_err().to_string();
            assert!(e.contains("rester"), "{e}");
        }
        plan_create_folders(&a, &["scripts/pnj".to_owned()])
            .unwrap()
            .apply()
            .unwrap();
        assert!(mv(&a, "scripts/pnj", "scripts/pnj/encore").is_err());
        mv(&a, "scripts/a.luau", "scripts/pnj/").unwrap();
    }

    #[test]
    fn a_sprite_and_its_exports_stay_together() {
        let a = project(
            "sprite",
            &[
                ("i/h.sesprite", "{}"),
                ("i/h.png", "h"),
                ("i/h.seanim", "{}"),
                ("i/h2.png", "2"),
            ],
        );
        mv(&a, "i/h.png", "i/heros/").unwrap();
        for file in [
            "i/heros/h.sesprite",
            "i/heros/h.png",
            "i/heros/h.seanim",
            "i/h2.png",
        ] {
            assert!(a.join(file).is_file(), "{file}");
        }
        // Deux places demandées : chacun la sienne.
        let pairs = [("i/heros/h.png", "x/"), ("i/heros/h.sesprite", "y/")];
        let pairs = pairs.map(|(from, to)| (from.to_owned(), to.to_owned()));
        plan_move(&a, &pairs).unwrap().apply().unwrap();
        assert!(a.join("x/h.png").is_file() && a.join("y/h.sesprite").is_file());
    }

    #[test]
    fn a_messy_project_tidies_itself_once() {
        let mut files: Vec<(String, &str)> = Vec::new();
        for color in ["bleu", "rouge", "vert", "rose"] {
            files.push((format!("images/joueur_{color}.png"), "j"));
            files.push((format!("images/joueur_{color}.sesprite"), "{}"));
        }
        for n in 1..=4 {
            files.push((format!("images/arbre{n}.png"), "t"));
        }
        for name in [
            "images/ciel.png",
            "saut.ogg",
            "heros.png",
            "pause.luau",
            "input.toml",
        ] {
            files.push((name.to_owned(), "x"));
        }
        files.push((
            "niveau.sescene".to_owned(),
            r#"{"a": "heros.png", "b": "images/joueur_bleu.png", "c": "saut.ogg"}"#,
        ));
        let files: Vec<(&str, &str)> = files.iter().map(|(f, t)| (f.as_str(), *t)).collect();
        let a = project("ranger", &files);
        std::fs::create_dir(a.join("sons")).unwrap();
        let tidy = plan_tidy(&a, "").unwrap();
        assert_eq!(tidy.folders["images/joueur"], 8);
        assert_eq!(tidy.folders["images/arbre"], 4);
        tidy.plan.apply().unwrap();
        for file in [
            "images/heros.png",
            "images/ciel.png",
            "images/joueur/joueur_bleu.sesprite",
            "sons/saut.ogg",
            "scripts/pause.luau",
            "scenes/niveau.sescene",
            "input.toml",
        ] {
            assert!(a.join(file).is_file(), "{file}");
        }
        let scene = std::fs::read_to_string(a.join("scenes/niveau.sescene")).unwrap();
        for link in [
            "images/heros.png",
            "images/joueur/joueur_bleu.png",
            "sons/saut.ogg",
        ] {
            assert!(scene.contains(link), "{scene}");
        }
        assert!(broken_links(&a).unwrap().is_empty());
        // Une deuxième fois ne change rien.
        let again = plan_tidy(&a, "").unwrap();
        assert!(again.plan.ops.is_empty(), "{:?}", again.plan.ops);
        assert!(plan_tidy(&a, "absent").is_err());
    }
}
