//! Aperçus, démos et bugs d'un projet (phase 225).
//!
//! - **Images et vidéos** : l'avancement du jeu, visible par l'équipe.
//! - **Démos** : un lien que n'importe qui peut ouvrir, sans compte ni SimpleEngine. Un jeu en
//!   ligne s'y joue dans le navigateur, un jeu seul s'y télécharge. **Une personne la publie**,
//!   depuis le panneau : une IA ne peut que la préparer.
//! - **Bugs** : signalés depuis une démo ou l'éditeur, avec la capture, la version et l'endroit.
//!
//! Tout est dans `projets/<id>/vitrine.json` ; les images et les fichiers sont dans `objets/`.

use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::TeamError;
use crate::repo::{TrialSource, object_path};
use crate::roles::{Permission, clean_path};
use crate::share::{FileRef, Files};
use crate::store::{project_dir, read_json, write_json};
use crate::team::{Caller, Team, forbidden, invalid};
use crate::trial::Online;

/// Fichier d'un projet, dans son dossier.
pub(crate) const SHOWCASE_FILE: &str = "vitrine.json";
/// Une image au plus.
const MAX_IMAGE: u64 = 20 << 20;
/// Une vidéo au plus.
const MAX_VIDEO: u64 = 1 << 30;
/// Un jeu à télécharger au plus.
const MAX_GAME: u64 = 10 << 30;
const MAX_MEDIA: usize = 300;
const MAX_DEMOS: usize = 20;
/// Démos ouvertes en même temps : chacune peut occuper un serveur de jeu.
const MAX_OPEN: usize = 3;
/// Bugs gardés par projet, réglés compris.
const MAX_BUGS: usize = 2000;
/// Capture jointe à un bug.
pub(crate) const MAX_SHOT: usize = 6 << 20;
/// Signalements par adresse et par heure.
const BUGS_PER_HOUR: u32 = 20;

/// Fichiers du jeu qu'une page de démo peut demander. Les scripts et les réglages du serveur
/// n'en font pas partie : ils restent dans l'équipe.
const PAGE_FILES: [&str; 9] = se_core::WEB_ASSET_EXTENSIONS;
/// Liste des écrans, que le navigateur lit d'abord (`se_ui::SCREEN_LIST_FILE`).
const SCREEN_LIST: &str = "ui/ecrans.json";
const SCREEN_THEME: &str = "ui/theme.toml";
const ACCESSIBILITY: &str = "accessibility.toml";

type Res<T> = Result<T, TeamError>;

/// Tout ce qu'un projet montre et reçoit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Showcase {
    version: u32,
    /// Dernier numéro donné.
    last: u64,
    #[serde(default)]
    media: Vec<Media>,
    #[serde(default)]
    demos: Vec<Demo>,
    #[serde(default)]
    bugs: Vec<Bug>,
}

/// Image ou vidéo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Media {
    id: u64,
    title: String,
    /// `image/png`, `video/mp4`…
    kind: String,
    file: FileRef,
    by: String,
    #[serde(default)]
    ai: bool,
    time: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DemoState {
    /// Prête à relire : personne d'autre que l'équipe ne la voit.
    Draft,
    /// Le lien marche.
    Open,
    /// Le lien ne marche plus.
    Closed,
}

/// Jeu à télécharger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Download {
    name: String,
    file: FileRef,
}

/// Démo pour des testeurs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Demo {
    id: u64,
    /// Secret du lien : le connaître suffit pour jouer.
    key: String,
    title: String,
    #[serde(default)]
    text: String,
    /// Version du projet qui se joue, ou dont vient le jeu à télécharger.
    game: u64,
    /// Absent : le jeu se joue dans la page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    download: Option<Download>,
    /// Images et vidéos montrées dans la page.
    #[serde(default)]
    media: Vec<u64>,
    state: DemoState,
    by: String,
    #[serde(default)]
    ai: bool,
    time: u64,
    /// Qui a dit oui.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    published_by: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum BugState {
    /// Personne ne s'en occupe.
    Open,
    /// Quelqu'un s'en occupe.
    Taken,
    /// Corrigé.
    Fixed,
    /// Pas un bug, ou déjà signalé.
    Dropped,
}

/// Bug signalé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Bug {
    id: u64,
    time: u64,
    /// Compte, ou nom que le testeur a donné.
    who: String,
    /// Signalé par un membre de l'équipe, pas par un testeur inconnu.
    #[serde(default)]
    member: bool,
    #[serde(default)]
    ai: bool,
    text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    demo: Option<u64>,
    /// Version du projet où il se voit.
    game: u64,
    /// Scène, relative au projet.
    #[serde(default)]
    scene: String,
    /// Où se trouvait le joueur (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    view: Option<View>,
    /// Endroit décrit avec des mots.
    #[serde(default)]
    spot: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image: Option<FileRef>,
    /// Appareil du testeur.
    #[serde(default)]
    device: String,
    state: BugState,
    /// Qui s'en occupe, ou l'a fini.
    #[serde(default)]
    owner: String,
    /// Dernière note de l'équipe.
    #[serde(default)]
    note: String,
    #[serde(default)]
    changed: u64,
}

/// Point de vue du joueur au moment du signalement.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged, from = "Value")]
pub enum View {
    /// Jeu en 3D : œil, point regardé (m), champ de vision vertical (radians).
    Deep {
        /// Position de l'œil.
        eye: [f64; 3],
        /// Point regardé.
        target: [f64; 3],
        /// Champ de vision vertical.
        fov_y: f64,
    },
    /// Jeu en 2D : centre et hauteur visible (m).
    Flat {
        /// Centre de l'image.
        center: [f64; 2],
        /// Hauteur visible.
        height: f64,
    },
}

/// Lu à la main : une page peut envoyer n'importe quoi, et un point de vue illisible ne doit pas
/// faire perdre le signalement. [`View::sane`] l'écarte ensuite.
impl From<Value> for View {
    fn from(v: Value) -> Self {
        let number = |v: &Value| v.as_f64().unwrap_or(f64::NAN);
        if v.get("eye").is_some() {
            let at = |k: &str| [0, 1, 2].map(|i| number(&v[k][i]));
            Self::Deep {
                eye: at("eye"),
                target: at("target"),
                fov_y: number(&v["fov_y"]),
            }
        } else {
            Self::Flat {
                center: [0, 1].map(|i| number(&v["center"][i])),
                height: number(&v["height"]),
            }
        }
    }
}

impl View {
    fn sane(&self) -> bool {
        let near = |all: &[f64]| all.iter().all(|x| x.is_finite() && x.abs() < 1e9);
        match self {
            Self::Deep { eye, target, fov_y } => {
                near(eye) && near(target) && (0.01..3.1).contains(fov_y)
            }
            Self::Flat { center, height } => near(center) && (1e-3..1e7).contains(height),
        }
    }
}

/// Image ou vidéo à ajouter, déjà envoyée.
#[derive(Debug, Clone, Deserialize)]
pub struct NewMedia {
    /// Empreinte du fichier reçu.
    pub hash: String,
    /// Ce qu'on y voit.
    #[serde(default)]
    pub title: String,
}

/// Démo à préparer ou à changer ; un champ absent ne change pas.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DemoChange {
    /// Titre.
    pub title: Option<String>,
    /// Quoi essayer, en quelques lignes.
    pub text: Option<String>,
    /// Version du projet ; absente à la création : l'état actuel.
    pub version: Option<u64>,
    /// Jeu exporté à télécharger, déjà envoyé : empreinte et nom de fichier.
    pub file: Option<(String, String)>,
    /// Images et vidéos de la page, par numéro.
    pub media: Option<Vec<u64>>,
}

/// Bug tel qu'il arrive.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NewBug {
    /// Ce qui ne va pas.
    pub text: String,
    /// Nom donné par le testeur.
    pub name: String,
    /// Version du projet (signalé depuis l'éditeur).
    pub version: Option<u64>,
    /// Scène (signalé depuis l'éditeur).
    pub scene: String,
    /// Position du joueur.
    pub place: Option<Vec<f64>>,
    /// Point de vue.
    pub view: Option<View>,
    /// Endroit décrit avec des mots.
    pub spot: String,
    /// Appareil.
    pub device: String,
}

/// Suite donnée à un bug.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BugChange {
    /// `open`, `taken`, `fixed` ou `dropped`.
    pub state: Option<String>,
    /// Note pour l'équipe.
    pub note: Option<String>,
}

/// Fichier à envoyer au navigateur.
pub(crate) enum Served {
    /// Contenu sur le disque : chemin, taille, type.
    File(PathBuf, u64, String),
    /// Contenu calculé.
    Text(String),
}

/// Vitrines déjà lues. À prendre après `repos` ; ni les serveurs de test ni les comptes ne sont
/// tenus en même temps.
#[derive(Default)]
pub(crate) struct Showcases {
    all: BTreeMap<String, Showcase>,
    /// Signalements reçus par adresse, dans l'heure notée.
    reports: BTreeMap<IpAddr, (u64, u32)>,
    /// Fichiers de jeu servis aux pages, par projet et version. Une version ne change jamais.
    pages: BTreeMap<(String, u64), Arc<Page>>,
}

/// Ce qu'une page peut demander d'une version, par chemin relatif aux assets.
struct Page {
    files: Files,
    screens: String,
}

impl Showcases {
    pub(crate) fn forget(&mut self, project: Option<&str>) {
        self.pages.clear();
        match project {
            Some(id) => drop(self.all.remove(id)),
            None => self.all.clear(),
        }
    }
}

impl Showcase {
    fn next(&mut self) -> u64 {
        self.version = 1;
        self.last += 1;
        self.last
    }

    fn hashes(&self) -> impl Iterator<Item = &String> {
        let media = self.media.iter().map(|m| &m.file.hash);
        let games = self.demos.iter().filter_map(|d| d.download.as_ref());
        let shots = self.bugs.iter().filter_map(|b| b.image.as_ref());
        media
            .chain(games.map(|g| &g.file.hash))
            .chain(shots.map(|f| &f.hash))
    }

    fn demo(&mut self, n: u64) -> Res<&mut Demo> {
        let known = ids(self.demos.iter().map(|d| d.id));
        let found = self.demos.iter_mut().find(|d| d.id == n);
        found.ok_or_else(|| unknown("démo", n, &known))
    }

    fn bug(&mut self, n: u64) -> Res<&mut Bug> {
        let known = ids(self.bugs.iter().rev().map(|b| b.id));
        let found = self.bugs.iter_mut().find(|b| b.id == n);
        found.ok_or_else(|| unknown("bug", n, &known))
    }

    fn check_media(&self, wanted: &[u64]) -> Res<()> {
        for n in wanted {
            if !self.media.iter().any(|m| m.id == *n) {
                let known = ids(self.media.iter().map(|m| m.id));
                return Err(unknown("image ou vidéo", *n, &known));
            }
        }
        Ok(())
    }
}

/// Contenus cités par une vitrine lue ailleurs (sauvegarde).
pub(crate) fn hashes_in(bytes: &[u8]) -> Result<HashSet<String>, String> {
    let all: Showcase = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    Ok(all.hashes().cloned().collect())
}

fn ids(all: impl Iterator<Item = u64>) -> String {
    let all: Vec<String> = all.take(20).map(|n| n.to_string()).collect();
    if all.is_empty() {
        "aucun".to_owned()
    } else {
        all.join(", ")
    }
}

fn unknown(what: &str, n: u64, known: &str) -> TeamError {
    TeamError::NotFound(format!("{what} {n} : numéro inconnu ; numéros : {known}"))
}

/// Une ligne, sans retour ni caractère invisible.
fn line(what: &str, text: &str, min: usize, max: usize) -> Res<String> {
    let text = text.trim();
    let n = text.chars().count();
    if n < min || n > max || text.chars().any(char::is_control) {
        return invalid(format!(
            "{what} : de {min} à {max} caractères, sur une ligne"
        ));
    }
    Ok(text.to_owned())
}

/// Quelques lignes.
fn lines(what: &str, text: &str, min: usize, max: usize) -> Res<String> {
    let clean: String = text
        .replace("\r\n", "\n")
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    let clean = clean.trim();
    let n = clean.chars().count();
    if n < min || n > max {
        return invalid(format!("{what} : de {min} à {max} caractères"));
    }
    Ok(clean.to_owned())
}

/// Ce qu'un inconnu a écrit, réduit à une ligne courte au lieu d'être refusé.
fn short(text: &str, max: usize) -> String {
    let one: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    one.trim().chars().take(max).collect()
}

/// Type d'une image ou d'une vidéo, d'après son contenu : le nom du fichier ne prouve rien.
fn media_kind(start: &[u8]) -> Option<&'static str> {
    match start {
        [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("video/mp4"),
        [0x1a, 0x45, 0xdf, 0xa3, ..] => Some("video/webm"),
        _ => None,
    }
}

fn start_of(path: &Path) -> Res<Vec<u8>> {
    let mut start = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(16).read_to_end(&mut start))
        .map_err(|e| TeamError::file(path, e))?;
    Ok(start)
}

/// Type envoyé avec un fichier du jeu : jamais une page ni un script.
fn page_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or_default() {
        "png" => "image/png",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "ttf" => "font/ttf",
        "glb" => "model/gltf-binary",
        _ => "application/octet-stream",
    }
}

/// Fichier de réglages que le navigateur lit en plus de [`PAGE_FILES`].
fn page_setting(path: &str) -> bool {
    [SCREEN_THEME, ACCESSIBILITY, "loading.toml", "render.toml"].contains(&path)
        || (path.strip_prefix("i18n/"))
            .is_some_and(|name| name.ends_with(".json") && !name.contains('/'))
}

/// Même contenu que `se_ui::ScreenList`, d'après la liste des fichiers du projet.
fn screen_list(files: &Files, assets: &str) -> String {
    let inside = |p: &String| Some(p.strip_prefix(assets)?.strip_prefix('/')?.to_owned());
    let screens: Vec<String> = files
        .keys()
        .filter_map(inside)
        .filter(|p| p.starts_with("ui/") && p.ends_with(".seui"))
        .collect();
    let mut list = json!({ "version": 1, "screens": screens });
    for (name, path) in [("theme", SCREEN_THEME), ("accessibility", ACCESSIBILITY)] {
        if files.contains_key(&format!("{assets}/{path}")) {
            list[name] = json!(path);
        }
    }
    list.to_string()
}

impl Team {
    fn showcases(&self) -> MutexGuard<'_, Showcases> {
        self.showcases
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn showcase_path(&self, id: &str) -> PathBuf {
        project_dir(&self.root, id).join(SHOWCASE_FILE)
    }

    fn showcase<'a>(&self, all: &'a mut Showcases, id: &str) -> Res<&'a Showcase> {
        if !all.all.contains_key(id) {
            let read = read_json(&self.showcase_path(id))?.unwrap_or_default();
            all.all.insert(id.to_owned(), read);
        }
        Ok(all.all.entry(id.to_owned()).or_default())
    }

    fn see<T>(&self, id: &str, f: impl FnOnce(&Showcase) -> T) -> Res<T> {
        Ok(f(self.showcase(&mut self.showcases(), id)?))
    }

    /// Change une vitrine ; rien n'est gardé si `f` refuse ou si le disque est plein.
    fn arrange<T>(&self, id: &str, f: impl FnOnce(&mut Showcase) -> Res<T>) -> Res<T> {
        let mut all = self.showcases();
        let mut next = self.showcase(&mut all, id)?.clone();
        let out = f(&mut next)?;
        let path = self.showcase_path(id);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| TeamError::file(dir, e))?;
        }
        write_json(&path, &next)?;
        all.all.insert(id.to_owned(), next);
        Ok(out)
    }

    /// Contenus cités par la vitrine d'un projet.
    pub(crate) fn showcase_hashes(&self, id: &str) -> Res<HashSet<String>> {
        self.see(id, |s| s.hashes().cloned().collect())
    }

    pub(crate) fn forget_showcase(&self, id: Option<&str>) {
        self.showcases().forget(id);
    }

    /// Au moins un de ces droits.
    fn require_one(&self, who: &Caller, id: &str, any: &[Permission]) -> Res<()> {
        let mut refused = None;
        for p in any {
            match self.require(who, id, *p) {
                Ok(_) => return Ok(()),
                Err(e) => drop(refused.get_or_insert(e)),
            }
        }
        refused.map_or(Ok(()), Err)
    }

    // ----- Images et vidéos ------------------------------------------------------------

    /// Images, vidéos et démos d'un projet.
    ///
    /// # Errors
    /// Droit de les voir manquant.
    pub fn project_showcase(&self, who: &Caller, id: &str) -> Res<Value> {
        let role = self.require(who, id, Permission::Media)?;
        let (media, demos) = self.see(id, |s| {
            let mut demos = s.demos.clone();
            demos.reverse();
            (
                s.media.iter().rev().cloned().collect::<Vec<_>>(),
                demos
                    .iter()
                    .map(|d| {
                        let bugs = s.bugs.iter().filter(|b| b.demo == Some(d.id)).count();
                        let mut v = json!(d);
                        v["bugs"] = json!(bugs);
                        v
                    })
                    .collect::<Vec<_>>(),
            )
        })?;
        let mut demos = demos;
        let has = |p| role.permissions.contains(&p);
        for d in &mut demos {
            if let Some(n) = d["id"].as_u64() {
                d["server"] = self.trials.of_demo(id, n);
            }
            // Le lien d'une démo pas encore publiée ne mène nulle part.
            if d["state"] != "open"
                && let Some(d) = d.as_object_mut()
            {
                d.remove("key");
            }
        }
        let source = self.trial_source(id, None).ok();
        Ok(json!({
            "latest": source.as_ref().map(|s| s.version),
            "media": media, "demos": demos,
            "can_add": has(Permission::Edit) || has(Permission::Demo),
            "can_demo": has(Permission::Demo),
            "online": source.is_some_and(|s| self.online_config(&s.files).is_ok()),
        }))
    }

    /// Ajoute une image ou une vidéo déjà envoyée. Rend son numéro.
    ///
    /// # Errors
    /// Droits manquants, fichier pas reçu, type refusé, trop gros.
    pub fn add_media(&self, who: &Caller, id: &str, new: &NewMedia) -> Res<u64> {
        self.require_one(who, id, &[Permission::Edit, Permission::Demo])?;
        let title = line("titre", &new.title, 0, 120)?;
        let file = self.received_file(id, &new.hash)?;
        let path = object_path(&self.root, &file.hash);
        let Some(kind) = media_kind(&start_of(&path)?) else {
            return invalid(
                "type de fichier refusé ; images : PNG, JPEG, WebP, GIF ; vidéos : MP4, WebM",
            );
        };
        let most = if kind.starts_with("image") {
            MAX_IMAGE
        } else {
            MAX_VIDEO
        };
        if file.size > most {
            return invalid(format!(
                "fichier trop gros : {} Mo, {} Mo au plus",
                file.size >> 20,
                most >> 20
            ));
        }
        let (by, ai, time) = (self.name_of(who), who.ai, self.now());
        let shown = title.clone();
        let n = self.arrange(id, |s| {
            if s.media.len() >= MAX_MEDIA {
                return invalid(format!(
                    "{MAX_MEDIA} images et vidéos au plus par projet : en retirer d'abord"
                ));
            }
            let id = s.next();
            s.media.push(Media {
                id,
                title,
                kind: kind.to_owned(),
                file,
                by,
                ai,
                time,
            });
            Ok(id)
        })?;
        let what = if kind.starts_with("image") {
            "image ajoutée"
        } else {
            "vidéo ajoutée"
        };
        self.note(Some(who), Some(id), format!("{what} : « {shown} »"));
        Ok(n)
    }

    /// Retire une image ou une vidéo, et de la page des démos.
    ///
    /// # Errors
    /// Droits manquants, numéro inconnu.
    pub fn remove_media(&self, who: &Caller, id: &str, n: u64) -> Res<()> {
        self.require_one(who, id, &[Permission::Edit, Permission::Demo])?;
        let title = self.arrange(id, |s| {
            s.check_media(&[n])?;
            let title = (s.media.iter().find(|m| m.id == n)).map(|m| m.title.clone());
            s.media.retain(|m| m.id != n);
            for d in &mut s.demos {
                d.media.retain(|m| *m != n);
            }
            Ok(title.unwrap_or_default())
        })?;
        self.note(
            Some(who),
            Some(id),
            format!("image ou vidéo retirée : « {title} »"),
        );
        Ok(())
    }

    pub(crate) fn media_file(&self, who: &Caller, id: &str, n: u64) -> Res<Served> {
        self.require(who, id, Permission::Media)?;
        self.see(id, |s| self.media_of(s, n))?
    }

    fn media_of(&self, s: &Showcase, n: u64) -> Res<Served> {
        s.check_media(&[n])?;
        let m = s.media.iter().find(|m| m.id == n);
        let m = m.ok_or_else(|| unknown("image ou vidéo", n, "aucun"))?;
        Ok(self.stored(&m.file, &m.kind))
    }

    fn stored(&self, file: &FileRef, kind: &str) -> Served {
        let path = object_path(&self.root, &file.hash);
        Served::File(path, file.size, kind.to_owned())
    }

    // ----- Démos -----------------------------------------------------------------------

    fn demo_file(&self, id: &str, (hash, name): &(String, String)) -> Res<Download> {
        let name = line("nom du fichier", name, 5, 120)?;
        let file = self.received_file(id, hash)?;
        let zip = start_of(&object_path(&self.root, &file.hash))?.starts_with(b"PK");
        let good = [".zip", ".apk"].iter().any(|e| name.ends_with(e)) && !name.contains(['/', '"']);
        if !zip || !good {
            return invalid(
                "jeu à télécharger : une archive .zip du jeu exporté, ou un .apk pour Android",
            );
        }
        if file.size > MAX_GAME {
            return invalid(format!("jeu trop gros : {} Go au plus", MAX_GAME >> 30));
        }
        Ok(Download { name, file })
    }

    /// La version demandée, si elle peut se jouer dans une page.
    fn demo_source(&self, id: &str, version: Option<u64>, online: bool) -> Res<TrialSource> {
        let source = self.trial_source(id, version)?;
        if online {
            self.check_trial_engine(&source)?;
            self.online_config(&source.files).map_err(|e| match e {
                TeamError::Invalid(m) if m.starts_with("ce jeu se joue seul") => {
                    TeamError::Invalid(
                        "ce jeu se joue seul : il ne marche pas dans une page. Donner le jeu \
                         exporté (.zip), que les testeurs téléchargeront"
                            .to_owned(),
                    )
                }
                e => e,
            })?;
        }
        Ok(source)
    }

    /// Prépare une démo, que personne ne voit encore. Rend son numéro.
    ///
    /// # Errors
    /// Droits manquants, version injouable, texte refusé.
    pub fn prepare_demo(&self, who: &Caller, id: &str, new: &DemoChange) -> Res<u64> {
        self.require(who, id, Permission::Demo)?;
        let title = line("titre", new.title.as_deref().unwrap_or_default(), 2, 80)?;
        let text = lines("texte", new.text.as_deref().unwrap_or_default(), 0, 1000)?;
        let download = new.file.as_ref().map(|f| self.demo_file(id, f));
        let download = download.transpose()?;
        let source = self.demo_source(id, new.version, download.is_none())?;
        let key = crate::secret::random_token()?[..24].to_owned();
        let (by, ai, time) = (self.name_of(who), who.ai, self.now());
        let media = new.media.clone().unwrap_or_default();
        let shown = title.clone();
        let n = self.arrange(id, |s| {
            s.check_media(&media)?;
            if s.demos.len() >= MAX_DEMOS {
                return invalid(format!(
                    "{MAX_DEMOS} démos au plus par projet : en supprimer une d'abord"
                ));
            }
            let id = s.next();
            s.demos.push(Demo {
                id,
                key,
                title,
                text,
                game: source.version,
                download,
                media,
                state: DemoState::Draft,
                by,
                ai,
                time,
                published_by: None,
            });
            Ok(id)
        })?;
        self.note(
            Some(who),
            Some(id),
            format!("démo {n} « {shown} » préparée, {}", source.what()),
        );
        Ok(n)
    }

    /// Change une démo. Une fois publiée, seule une personne peut le faire, depuis le panneau :
    /// des inconnus voient le résultat.
    ///
    /// # Errors
    /// Droits manquants, démo inconnue, version injouable.
    pub fn change_demo(
        &self,
        who: &Caller,
        id: &str,
        n: u64,
        panel: bool,
        change: &DemoChange,
    ) -> Res<()> {
        self.require(who, id, Permission::Demo)?;
        let title = (change.title.as_ref())
            .map(|t| line("titre", t, 2, 80))
            .transpose()?;
        let text = (change.text.as_ref())
            .map(|t| lines("texte", t, 0, 1000))
            .transpose()?;
        let download = (change.file.as_ref())
            .map(|f| self.demo_file(id, f))
            .transpose()?;
        let (state, online) = self
            .arrange_read(id, n)
            .map(|d| (d.state, d.download.is_none() && download.is_none()))?;
        if state == DemoState::Open && (who.ai || !panel) {
            return forbidden(
                "démo déjà publiée : une personne la change, dans le panneau. Une IA peut en \
                 préparer une autre",
            );
        }
        let game = (change.version)
            .map(|v| self.demo_source(id, Some(v), online))
            .transpose()?
            .map(|s| s.version);
        self.arrange(id, |s| {
            if let Some(media) = &change.media {
                s.check_media(media)?;
            }
            let d = s.demo(n)?;
            if let Some(title) = title {
                d.title = title;
            }
            if let Some(text) = text {
                d.text = text;
            }
            if let Some(media) = &change.media {
                d.media.clone_from(media);
            }
            if let Some(file) = download {
                d.download = Some(file);
            }
            d.game = game.unwrap_or(d.game);
            Ok(())
        })?;
        if game.is_some() {
            self.trials.close_demo(id, n, "la démo change de version");
        }
        self.note(Some(who), Some(id), format!("démo {n} modifiée"));
        Ok(())
    }

    fn arrange_read(&self, id: &str, n: u64) -> Res<Demo> {
        self.see(id, |s| s.clone().demo(n).cloned())?
    }

    /// Ouvre le lien d'une démo à tous ceux qui le reçoivent. `panel` : la demande vient du
    /// panneau, où une personne est connectée ; une IA ne peut donc pas le faire, même avec la
    /// connexion de l'éditeur. `web` : le client navigateur est installé.
    ///
    /// # Errors
    /// Droits manquants, demande faite par une IA ou hors du panneau.
    pub fn publish_demo(
        &self,
        who: &Caller,
        id: &str,
        n: u64,
        panel: bool,
        web: bool,
    ) -> Res<String> {
        self.require(who, id, Permission::Demo)?;
        if who.ai || !panel {
            return forbidden(
                "publier une démo demande le oui d'une personne : dans le panneau, page « Aperçus \
                 et démos », bouton « Publier »",
            );
        }
        let demo = self.arrange_read(id, n)?;
        if demo.download.is_none() {
            if !web {
                return invalid(
                    "le client navigateur n'est pas installé sur cette machine : relancer la \
                     commande d'installation du serveur d'équipe",
                );
            }
            // Redit ici ce qui empêcherait de jouer : un testeur ne pourrait rien y faire.
            self.demo_source(id, Some(demo.game), true)?;
            self.check_demo_servers(id)?;
        }
        let by = self.name_of(who);
        let key = self.arrange(id, |s| {
            let open = |d: &&Demo| d.state == DemoState::Open && d.id != n;
            if s.demos.iter().filter(open).count() >= MAX_OPEN {
                return Err(TeamError::Conflict(format!(
                    "{MAX_OPEN} démos ouvertes au plus par projet : en fermer une d'abord"
                )));
            }
            let d = s.demo(n)?;
            d.state = DemoState::Open;
            d.published_by = Some(by);
            Ok(d.key.clone())
        })?;
        self.note(
            Some(who),
            Some(id),
            format!("démo {n} « {} » publiée", demo.title),
        );
        Ok(key)
    }

    /// Ferme une démo : son lien ne marche plus, ses joueurs sont déconnectés.
    ///
    /// # Errors
    /// Droits manquants, démo inconnue ou pas ouverte.
    pub fn close_demo(&self, who: &Caller, id: &str, n: u64) -> Res<()> {
        self.require(who, id, Permission::Demo)?;
        self.arrange(id, |s| {
            let d = s.demo(n)?;
            if d.state != DemoState::Open {
                return Err(TeamError::Conflict(format!(
                    "la démo {n} n'est pas ouverte"
                )));
            }
            d.state = DemoState::Closed;
            Ok(())
        })?;
        self.trials.close_demo(id, n, "démo fermée");
        self.note(Some(who), Some(id), format!("démo {n} fermée"));
        Ok(())
    }

    /// Supprime une démo ; les bugs signalés restent.
    ///
    /// # Errors
    /// Droits manquants, démo inconnue, demande faite par une IA sur une démo publiée.
    pub fn delete_demo(&self, who: &Caller, id: &str, n: u64) -> Res<()> {
        self.require(who, id, Permission::Demo)?;
        self.arrange(id, |s| {
            if s.demo(n)?.state != DemoState::Draft && who.ai {
                return forbidden(
                    "une IA ne supprime que les démos jamais publiées ; elle peut fermer celle-ci",
                );
            }
            s.demos.retain(|d| d.id != n);
            Ok(())
        })?;
        self.trials.close_demo(id, n, "démo supprimée");
        self.note(Some(who), Some(id), format!("démo {n} supprimée"));
        Ok(())
    }

    // ----- Page publique ---------------------------------------------------------------

    /// Démo ouverte sous ce lien.
    fn public_demo(&self, key: &str) -> Res<(String, Demo)> {
        let projects: Vec<String> = self.lock().data.projects.keys().cloned().collect();
        let mut all = self.showcases();
        if key.len() == 24 {
            for id in projects {
                let s = self.showcase(&mut all, &id)?;
                let open = |d: &&Demo| d.state == DemoState::Open && d.key == key;
                if let Some(d) = s.demos.iter().find(open) {
                    return Ok((id, d.clone()));
                }
            }
        }
        Err(TeamError::NotFound(
            "cette démo n'existe pas ou n'est plus ouverte : demander un nouveau lien à la \
             personne qui l'a envoyé"
                .to_owned(),
        ))
    }

    /// Ce que montre la page d'une démo. Ni le projet, ni l'équipe, ni les noms des comptes.
    ///
    /// # Errors
    /// Lien inconnu ou démo fermée.
    pub fn demo_page(&self, key: &str) -> Res<Value> {
        let (id, d) = self.public_demo(key)?;
        let media: Vec<Value> = self.see(&id, |s| {
            let shown = |n: &u64| s.media.iter().find(|m| m.id == *n);
            (d.media.iter().filter_map(shown))
                .map(|m| json!({ "id": m.id, "title": m.title, "kind": m.kind }))
                .collect()
        })?;
        Ok(json!({
            "title": d.title, "text": d.text, "media": media, "version": d.game,
            "download": d.download.map(|g| json!({ "name": g.name, "bytes": g.file.size })),
        }))
    }

    /// Un testeur veut jouer : le serveur du jeu démarre s'il ne tourne pas.
    ///
    /// # Errors
    /// Lien inconnu, jeu à télécharger, plus de place sur le serveur.
    pub fn play_demo(&self, key: &str) -> Res<Value> {
        let (id, d) = self.public_demo(key)?;
        if d.download.is_some() {
            return invalid("ce jeu se télécharge : il ne se joue pas dans la page");
        }
        self.run_demo(&id, d.id, &d.title, d.game)
    }

    /// Port local du jeu d'une démo, s'il tourne.
    pub(crate) fn demo_port(&self, key: &str) -> Res<u16> {
        let (id, d) = self.public_demo(key)?;
        self.trials
            .demo_port(&id, d.id)
            .ok_or_else(|| TeamError::Conflict("le jeu n'est pas encore ouvert".to_owned()))
    }

    pub(crate) fn demo_media(&self, key: &str, n: u64) -> Res<Served> {
        let (id, d) = self.public_demo(key)?;
        if !d.media.contains(&n) {
            return Err(unknown("image ou vidéo", n, &ids(d.media.into_iter())));
        }
        self.see(&id, |s| self.media_of(s, n))?
    }

    /// Jeu à télécharger, et son nom.
    pub(crate) fn demo_download(&self, key: &str) -> Res<(Served, String)> {
        let (_, d) = self.public_demo(key)?;
        let g = d.download.ok_or_else(|| {
            TeamError::NotFound("ce jeu se joue dans la page, il ne se télécharge pas".to_owned())
        })?;
        Ok((self.stored(&g.file, "application/octet-stream"), g.name))
    }

    /// Fichier du jeu demandé par la page : image, modèle, son, écran… de la version de la démo.
    pub(crate) fn demo_asset(&self, key: &str, path: &str) -> Res<Served> {
        let (id, d) = self.public_demo(key)?;
        let absent = || TeamError::NotFound(format!("fichier « {path} » absent de cette démo"));
        let clean = clean_path(path)
            .filter(|p| d.download.is_none() && p == path)
            .ok_or_else(absent)?;
        let page = self.demo_files(&id, d.game)?;
        if clean == SCREEN_LIST {
            return Ok(Served::Text(page.screens.clone()));
        }
        let file = page.files.get(&clean).ok_or_else(absent)?;
        Ok(self.stored(file, page_type(&clean)))
    }

    /// Fichiers d'une version qu'une page peut demander.
    fn demo_files(&self, id: &str, game: u64) -> Res<Arc<Page>> {
        let key = (id.to_owned(), game);
        if let Some(page) = self.showcases().pages.get(&key) {
            return Ok(page.clone());
        }
        let source = self.trial_source(id, Some(game))?;
        let assets = self.seproj(&source.files)?.1.assets;
        let page = Arc::new(Page {
            screens: screen_list(&source.files, &assets),
            files: source
                .files
                .iter()
                .filter_map(|(p, f)| {
                    let p = p.strip_prefix(&assets)?.strip_prefix('/')?;
                    let extension = p.rsplit('.').next().unwrap_or_default().to_lowercase();
                    let shown = PAGE_FILES.contains(&extension.as_str()) || page_setting(p);
                    shown.then(|| (p.to_owned(), f.clone()))
                })
                .collect(),
        });
        let mut all = self.showcases();
        if all.pages.len() >= 8 {
            all.pages.clear();
        }
        all.pages.insert(key, page.clone());
        Ok(page)
    }

    /// Bug signalé depuis la page d'une démo, par quelqu'un qui n'a pas de compte.
    ///
    /// # Errors
    /// Lien inconnu, texte vide, capture refusée, trop de signalements.
    pub fn report_demo_bug(&self, key: &str, ip: IpAddr, new: &NewBug, shot: &[u8]) -> Res<u64> {
        let (id, d) = self.public_demo(key)?;
        // Le message d'un plantage s'ajoute aux 2 000 caractères du testeur.
        let text = lines("description du bug", &new.text, 5, 2600)?;
        let hour = self.now() / 3600;
        {
            let mut all = self.showcases();
            all.reports.retain(|_, (h, _)| *h == hour);
            let sent = all.reports.entry(ip.to_canonical()).or_insert((hour, 0));
            if sent.1 >= BUGS_PER_HOUR {
                return Err(TeamError::TooMany {
                    seconds: 3600 - self.now() % 3600,
                });
            }
            sent.1 += 1;
        }
        let name = short(&new.name, 40);
        let n = self.file_bug(
            &id,
            new,
            shot,
            Bug {
                who: if name.is_empty() {
                    "Testeur".to_owned()
                } else {
                    name
                },
                text,
                demo: Some(d.id),
                game: d.game,
                scene: self.start_scene(&id, d.game).unwrap_or_default(),
                ..blank_bug()
            },
        )?;
        self.note(
            None,
            Some(&id),
            format!("bug {n} signalé depuis la démo « {} »", d.title),
        );
        Ok(n)
    }

    /// Scène où commence une partie, relative au projet.
    fn start_scene(&self, id: &str, version: u64) -> Res<String> {
        let source = self.trial_source(id, Some(version))?;
        let (_, project) = self.seproj(&source.files)?;
        let mut scene = project.start_scene;
        if let Some(Online { server }) = &project.multiplayer
            && let Some(f) = source.files.get(&format!("{}/{server}", project.assets))
            && let Ok(text) = std::fs::read_to_string(object_path(&self.root, &f.hash))
            && let Ok(config) = toml::from_str::<toml::Table>(&text)
            && let Some(name) = config.get("scene").and_then(toml::Value::as_str)
        {
            // Relative au `.seserver`.
            scene = match server.rsplit_once('/') {
                Some((dir, _)) => format!("{dir}/{name}"),
                None => name.to_owned(),
            };
        }
        let scene = clean_path(&format!("{}/{scene}", project.assets));
        Ok(scene
            .filter(|p| source.files.contains_key(p))
            .unwrap_or_default())
    }

    // ----- Bugs ------------------------------------------------------------------------

    fn file_bug(&self, id: &str, new: &NewBug, shot: &[u8], mut bug: Bug) -> Res<u64> {
        if !shot.is_empty() {
            let kind = media_kind(shot).filter(|k| k.starts_with("image"));
            if kind.is_none() || shot.len() > MAX_SHOT {
                return invalid(format!(
                    "capture refusée : une image PNG, JPEG, WebP ou GIF de {} Mo au plus",
                    MAX_SHOT >> 20
                ));
            }
            let hash = crate::sha256_hex(shot);
            crate::repo::keep_object(&self.root, &hash, shot)?;
            let size = shot.len() as u64;
            bug.image = Some(FileRef { hash, size });
        }
        let at = |v: &Vec<f64>| -> Option<[f64; 3]> {
            let near = v.iter().all(|x| x.is_finite() && x.abs() < 1e9);
            match (near, v.as_slice()) {
                (true, [x, y]) => Some([*x, *y, 0.0]),
                (true, [x, y, z]) => Some([*x, *y, *z]),
                _ => None,
            }
        };
        bug.place = new.place.as_ref().and_then(at);
        bug.view = new.view.filter(View::sane);
        bug.spot = short(&new.spot, 200);
        bug.device = short(&new.device, 80);
        bug.time = self.now();
        bug.changed = bug.time;
        self.arrange(id, |s| {
            if s.bugs.len() >= MAX_BUGS {
                // Les plus anciens réglés laissent leur place, jamais un bug ouvert.
                let done = |b: &Bug| matches!(b.state, BugState::Fixed | BugState::Dropped);
                let Some(old) = s.bugs.iter().position(done) else {
                    return Err(TeamError::Conflict(format!(
                        "{MAX_BUGS} bugs attendent déjà l'équipe : elle doit en régler avant d'en \
                         recevoir d'autres"
                    )));
                };
                s.bugs.remove(old);
            }
            bug.id = s.next();
            let n = bug.id;
            s.bugs.push(bug);
            Ok(n)
        })
    }

    /// Bug signalé par un membre, depuis l'éditeur ou le panneau.
    ///
    /// # Errors
    /// Droits manquants, texte vide, version inconnue, capture refusée.
    pub fn report_bug(&self, who: &Caller, id: &str, new: &NewBug, shot: &[u8]) -> Res<u64> {
        self.require(who, id, Permission::Report)?;
        let text = lines("description du bug", &new.text, 5, 2000)?;
        let source = self.trial_source(id, new.version)?;
        let scene = match clean_path(&new.scene) {
            Some(scene) if source.files.contains_key(&scene) => scene,
            Some(_) => String::new(),
            None => self.start_scene(id, source.version).unwrap_or_default(),
        };
        let n = self.file_bug(
            id,
            new,
            shot,
            Bug {
                who: self.name_of(who),
                member: true,
                ai: who.ai,
                text,
                game: source.version,
                scene,
                ..blank_bug()
            },
        )?;
        self.note(Some(who), Some(id), format!("bug {n} signalé"));
        Ok(n)
    }

    /// Bugs d'un projet, les plus récents d'abord.
    ///
    /// # Errors
    /// Droits manquants.
    pub fn bugs(&self, who: &Caller, id: &str) -> Res<Value> {
        let seers = [Permission::View, Permission::Report];
        self.require_one(who, id, &seers)?;
        let manage = self.require(who, id, Permission::Edit).is_ok();
        let bugs = self.see(id, |s| {
            let show = |b: &Bug| shown_bug(s, b);
            s.bugs.iter().rev().map(show).collect::<Vec<_>>()
        })?;
        let latest = self.trial_source(id, None).map(|s| s.version).ok();
        Ok(json!({ "bugs": bugs, "can_manage": manage, "latest": latest }))
    }

    /// Un bug.
    ///
    /// # Errors
    /// Droits manquants, bug inconnu.
    pub fn bug(&self, who: &Caller, id: &str, n: u64) -> Res<Value> {
        let seers = [Permission::View, Permission::Report];
        self.require_one(who, id, &seers)?;
        self.see(id, |s| {
            let b = s.clone().bug(n).cloned()?;
            Ok(shown_bug(s, &b))
        })?
    }

    pub(crate) fn bug_image(&self, who: &Caller, id: &str, n: u64) -> Res<Served> {
        let seers = [Permission::View, Permission::Report];
        self.require_one(who, id, &seers)?;
        let image = self.see(id, |s| s.clone().bug(n).map(|b| b.image.clone()))??;
        let image =
            image.ok_or_else(|| TeamError::NotFound(format!("le bug {n} n'a pas de capture")))?;
        let start = start_of(&object_path(&self.root, &image.hash))?;
        Ok(self.stored(&image, media_kind(&start).unwrap_or("image/png")))
    }

    /// Change l'état d'un bug, ou y laisse une note.
    ///
    /// # Errors
    /// Droits manquants, bug ou état inconnu.
    pub fn change_bug(&self, who: &Caller, id: &str, n: u64, change: &BugChange) -> Res<()> {
        self.require(who, id, Permission::Edit)?;
        let state = match change.state.as_deref() {
            None => None,
            Some("open") => Some(BugState::Open),
            Some("taken") => Some(BugState::Taken),
            Some("fixed") => Some(BugState::Fixed),
            Some("dropped") => Some(BugState::Dropped),
            Some(other) => {
                return invalid(format!(
                    "état « {other} » inconnu ; états : open (à faire), taken (je m'en occupe), \
                     fixed (corrigé), dropped (sans suite)"
                ));
            }
        };
        let note = (change.note.as_ref())
            .map(|t| lines("note", t, 0, 500))
            .transpose()?;
        let (name, now) = (self.name_of(who), self.now());
        let owner = if who.ai {
            format!("IA de {name}")
        } else {
            name
        };
        self.arrange(id, |s| {
            let b = s.bug(n)?;
            if let Some(state) = state {
                b.state = state;
                b.owner = if state == BugState::Open {
                    String::new()
                } else {
                    owner
                };
            }
            if let Some(note) = note {
                b.note = note;
            }
            b.changed = now;
            Ok(())
        })?;
        let word = match state {
            Some(BugState::Open) => "rouvert",
            Some(BugState::Taken) => "pris en charge",
            Some(BugState::Fixed) => "corrigé",
            Some(BugState::Dropped) => "classé sans suite",
            None => "annoté",
        };
        self.note(Some(who), Some(id), format!("bug {n} {word}"));
        Ok(())
    }

    /// Supprime un bug (message déplacé, capture gênante).
    ///
    /// # Errors
    /// Réservé à une personne qui peut modifier le projet.
    pub fn delete_bug(&self, who: &Caller, id: &str, n: u64) -> Res<()> {
        self.require(who, id, Permission::Edit)?;
        if who.ai {
            return forbidden("une IA ne supprime pas un bug : le classer sans suite (dropped)");
        }
        self.arrange(id, |s| {
            s.bug(n)?;
            s.bugs.retain(|b| b.id != n);
            Ok(())
        })?;
        self.note(Some(who), Some(id), format!("bug {n} supprimé"));
        Ok(())
    }
}

fn blank_bug() -> Bug {
    Bug {
        id: 0,
        time: 0,
        who: String::new(),
        member: false,
        ai: false,
        text: String::new(),
        demo: None,
        game: 0,
        scene: String::new(),
        place: None,
        view: None,
        spot: String::new(),
        image: None,
        device: String::new(),
        state: BugState::Open,
        owner: String::new(),
        note: String::new(),
        changed: 0,
    }
}

fn shown_bug(s: &Showcase, b: &Bug) -> Value {
    let mut v = json!(b);
    v["image"] = json!(b.image.is_some());
    v["demo_title"] = json!(
        b.demo
            .and_then(|n| s.demos.iter().find(|d| d.id == n))
            .map(|d| &d.title)
    );
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_what_its_content_says() {
        assert_eq!(media_kind(b"\x89PNG\r\n\x1a\nxx"), Some("image/png"));
        assert_eq!(media_kind(b"\0\0\0\x20ftypisom"), Some("video/mp4"));
        for bad in [
            &b"<svg onload=alert(1)>"[..],
            b"<!doctype html>",
            b"",
            b"MZ",
        ] {
            assert_eq!(media_kind(bad), None);
        }
    }

    #[test]
    fn a_stranger_cannot_break_the_list() {
        assert_eq!(short("  L\u{e9}a\n\u{7}x ", 5), "L\u{e9}a  ");
        assert!(lines("texte", "a\0b", 5, 10).is_err());
        assert_eq!(
            lines("texte", " a\r\nb\u{1b} ", 1, 10).ok(),
            Some("a\nb".into())
        );
        let mad = View::Deep {
            eye: [f64::NAN, 0.0, 0.0],
            target: [0.0; 3],
            fov_y: 1.0,
        };
        assert!(!mad.sane());
        let read = |text: &str| serde_json::from_str::<NewBug>(text).unwrap().view;
        let flat = View::Flat {
            center: [1.5, 0.0],
            height: 14.0,
        };
        let sent = r#"{"view":{"center":[1.5,0],"height":14}}"#;
        assert_eq!(read(sent), Some(flat));
        assert_eq!(
            serde_json::from_str::<View>(&json!(flat).to_string()).unwrap(),
            flat
        );
        assert!(!read(r#"{"view":{"center":"ici"}}"#).unwrap().sane());
    }
}
