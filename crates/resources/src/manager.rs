//! Gestionnaire de ressources : découverte, démarrage, arrêt, redémarrage à chaud.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use se_script::ScriptHost;
use serde::Serialize;

use crate::bundle::{BundleFile, ResourceBundle};
use crate::error::io;
use crate::manifest::check_script_path;
use crate::{RESOURCE_EXTENSION, ResourceError, ResourceManifest, is_valid_resource_name};

/// Côté qui exécute les scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    /// Serveur : `server/` + `shared/`. Les scripts `client/` + `shared/` sont diffusés.
    Server,
    /// Client : `client/` + `shared/`, reçus du serveur.
    Client,
    /// Solo (éditeur, test hors ligne) : les trois dossiers.
    Local,
}

impl Side {
    /// Dossiers de scripts exécutés de ce côté, dans l'ordre de chargement.
    #[must_use]
    pub fn folders(self) -> &'static [&'static str] {
        match self {
            Self::Server => &["shared", "server"],
            Self::Client => &["shared", "client"],
            Self::Local => &["shared", "server", "client"],
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Server => "serveur",
            Self::Client => "client",
            Self::Local => "solo",
        }
    }
}

/// État d'une ressource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ResourceState {
    /// Arrêtée : aucun de ses scripts ne tourne.
    Stopped,
    /// Démarrée.
    Started,
    /// Manifeste invalide : impossible à démarrer.
    Broken,
}

/// Description d'une ressource (outil MCP `list_resources`, commande `list`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResourceInfo {
    /// Nom (= dossier).
    pub name: String,
    /// État.
    pub state: ResourceState,
    /// Description du manifeste.
    pub description: String,
    /// Version de la ressource.
    pub resource_version: String,
    /// Dépendances.
    pub dependencies: Vec<String>,
    /// Scripts globaux exécutés de ce côté (chemins complets, ex. `inv/server/main.luau`).
    pub global_scripts: Vec<String>,
    /// Autres scripts `.luau` de ce côté (scripts d'entité).
    pub entity_scripts: Vec<String>,
    /// Nombre de redémarrages depuis le lancement.
    pub restarts: u64,
    /// Dernière erreur (manifeste ou scripts).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Résultat d'un démarrage ou d'un redémarrage.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RestartReport {
    /// Ressource.
    pub resource: String,
    /// Scripts (re)chargés avec succès.
    pub reloaded: Vec<String>,
    /// Scripts déchargés (supprimés du manifeste ou du disque).
    pub unloaded: Vec<String>,
    /// Erreurs (fichier + ligne) ; l'ancienne version de ces scripts reste active.
    pub errors: Vec<String>,
    /// Ressources démarrées en plus (dépendances).
    pub started_dependencies: Vec<String>,
    /// `true` si un paquet de scripts a été préparé pour les clients.
    pub broadcast: bool,
}

impl RestartReport {
    fn new(resource: &str) -> Self {
        Self {
            resource: resource.to_owned(),
            reloaded: Vec::new(),
            unloaded: Vec::new(),
            errors: Vec::new(),
            started_dependencies: Vec::new(),
            broadcast: false,
        }
    }

    /// Résumé d'une ligne.
    #[must_use]
    pub fn summary(&self, verb: &str) -> String {
        let mut s = format!(
            "ressource « {} » {verb} : {} script(s) rechargé(s)",
            self.resource,
            self.reloaded.len()
        );
        if !self.unloaded.is_empty() {
            s.push_str(&format!(", {} déchargé(s)", self.unloaded.len()));
        }
        if !self.started_dependencies.is_empty() {
            s.push_str(&format!(
                ", dépendances démarrées : {}",
                self.started_dependencies.join(", ")
            ));
        }
        if self.broadcast {
            s.push_str(", envoyée aux clients");
        }
        if !self.errors.is_empty() {
            s.push_str(&format!(
                " ; {} erreur(s) : {}",
                self.errors.len(),
                self.errors.join(" | ")
            ));
        }
        s
    }
}

struct Entry {
    manifest: Option<ResourceManifest>,
    state: ResourceState,
    error: Option<String>,
    restarts: u64,
}

/// Ce que le filtre de l'hôte de scripts consulte.
#[derive(Debug, Default)]
struct Gate {
    started: BTreeSet<String>,
}

/// Découvre et pilote les ressources d'un dossier.
pub struct ResourceManager {
    root: PathBuf,
    side: Side,
    entries: BTreeMap<String, Entry>,
    gate: Arc<Mutex<Gate>>,
    outbox: Vec<ResourceBundle>,
    revision: u64,
}

fn lock(gate: &Mutex<Gate>) -> std::sync::MutexGuard<'_, Gate> {
    gate.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Fichiers `.luau` sous `dir` (récursif), chemins relatifs à `base` avec `/`, triés.
fn luau_files(base: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<PathBuf> = read.filter_map(|e| e.ok().map(|e| e.path())).collect();
    items.sort();
    for path in items {
        if path.is_dir() {
            luau_files(base, &path, out);
        } else if path.extension().is_some_and(|e| e == "luau")
            && let Ok(rel) = path.strip_prefix(base)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

impl ResourceManager {
    /// Découvre les ressources de `root` (un sous-dossier `<nom>/` contenant `<nom>.seres`).
    /// Un manifeste invalide n'empêche pas les autres : la ressource est marquée
    /// [`ResourceState::Broken`] avec l'erreur.
    ///
    /// # Errors
    /// [`ResourceError::Io`] si `root` ne peut pas être créé ou lu.
    pub fn scan(root: impl Into<PathBuf>, side: Side) -> Result<Self, ResourceError> {
        let root = root.into();
        std::fs::create_dir_all(&root).map_err(|e| io(&root, &e))?;
        let mut manager = Self {
            root,
            side,
            entries: BTreeMap::new(),
            gate: Arc::new(Mutex::new(Gate::default())),
            outbox: Vec::new(),
            revision: 0,
        };
        manager.refresh()?;
        Ok(manager)
    }

    /// Relit le dossier : nouvelles ressources, manifestes modifiés, ressources supprimées
    /// (une ressource démarrée supprimée du disque reste connue jusqu'à son arrêt).
    ///
    /// # Errors
    /// [`ResourceError::Io`] si le dossier est illisible.
    pub fn refresh(&mut self) -> Result<(), ResourceError> {
        let read = std::fs::read_dir(&self.root).map_err(|e| io(&self.root, &e))?;
        let mut seen = BTreeSet::new();
        for item in read.filter_map(Result::ok) {
            let dir = item.path();
            let Some(name) = dir.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                continue;
            };
            let manifest_path = dir.join(format!("{name}.{RESOURCE_EXTENSION}"));
            if !dir.is_dir() || !manifest_path.is_file() {
                continue;
            }
            seen.insert(name.clone());
            let loaded = ResourceManifest::load(&manifest_path).and_then(|m| {
                if m.name == name {
                    Ok(m)
                } else {
                    Err(ResourceError::Manifest {
                        path: manifest_path.display().to_string(),
                        message: format!(
                            "le champ name (« {} ») doit être le nom du dossier (« {name} »)",
                            m.name
                        ),
                    })
                }
            });
            let entry = self.entries.entry(name).or_insert(Entry {
                manifest: None,
                state: ResourceState::Stopped,
                error: None,
                restarts: 0,
            });
            match loaded {
                Ok(m) => {
                    entry.manifest = Some(m);
                    if entry.state == ResourceState::Broken {
                        entry.state = ResourceState::Stopped;
                    }
                    entry.error = None;
                }
                Err(e) => {
                    entry.error = Some(e.to_string());
                    if entry.state != ResourceState::Started {
                        entry.state = ResourceState::Broken;
                    }
                }
            }
        }
        self.entries
            .retain(|name, e| seen.contains(name) || e.state == ResourceState::Started);
        Ok(())
    }

    /// Dossier des ressources (racine des scripts de l'hôte).
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Côté.
    #[must_use]
    pub fn side(&self) -> Side {
        self.side
    }

    /// Installe sur `host` le filtre qui refuse les scripts d'un autre côté (ex. `server/`
    /// sur un client), hors ressource, ou d'une ressource arrêtée. L'hôte doit avoir
    /// [`Self::root`] comme dossier de scripts.
    pub fn install_filter(&self, host: &mut ScriptHost) {
        let gate = Arc::clone(&self.gate);
        let side = self.side;
        host.set_load_filter(Box::new(move |name: &str| {
            let mut parts = name.split('/');
            let (Some(resource), Some(folder)) = (parts.next(), parts.next()) else {
                return Err(
                    "les scripts doivent appartenir à une ressource (« <ressource>/server/x.luau »)"
                        .to_owned(),
                );
            };
            if !side.folders().contains(&folder) {
                return Err(format!(
                    "le dossier « {folder}/ » n'est pas exécuté côté {} (dossiers : {})",
                    side.label(),
                    side.folders().join(", ")
                ));
            }
            if !lock(&gate).started.contains(resource) {
                return Err(format!(
                    "la ressource « {resource} » n'est pas démarrée (restart_resource ou « start {resource} »)"
                ));
            }
            Ok(())
        }));
    }

    fn not_found(&self, name: &str) -> ResourceError {
        let existing = if self.entries.is_empty() {
            "aucune".to_owned()
        } else {
            self.entries.keys().cloned().collect::<Vec<_>>().join(", ")
        };
        ResourceError::NotFound {
            name: name.to_owned(),
            existing,
        }
    }

    fn manifest(&self, name: &str) -> Result<&ResourceManifest, ResourceError> {
        let entry = self.entries.get(name).ok_or_else(|| self.not_found(name))?;
        entry
            .manifest
            .as_ref()
            .ok_or_else(|| ResourceError::Dependency {
                name: name.to_owned(),
                message: format!(
                    "manifeste invalide : {}",
                    entry.error.as_deref().unwrap_or("inconnu")
                ),
            })
    }

    /// État de `name`.
    #[must_use]
    pub fn state(&self, name: &str) -> Option<ResourceState> {
        self.entries.get(name).map(|e| e.state)
    }

    /// Scripts globaux de `name` exécutés de ce côté (chemins complets).
    fn globals(&self, name: &str, manifest: &ResourceManifest) -> Vec<String> {
        self.side
            .folders()
            .iter()
            .flat_map(|f| manifest.globals_of(f).iter())
            .map(|s| format!("{name}/{s}"))
            .collect()
    }

    /// Tous les `.luau` de `name` exécutables de ce côté (chemins complets).
    fn side_files(&self, name: &str) -> Vec<String> {
        let mut out = Vec::new();
        for folder in self.side.folders() {
            luau_files(&self.root, &self.root.join(name).join(folder), &mut out);
        }
        out
    }

    /// Ressources, triées par nom.
    #[must_use]
    pub fn list(&self) -> Vec<ResourceInfo> {
        self.entries
            .iter()
            .map(|(name, e)| {
                let (description, resource_version, dependencies, globals) = match &e.manifest {
                    Some(m) => (
                        m.description.clone(),
                        m.resource_version.clone(),
                        m.dependencies.clone(),
                        self.globals(name, m),
                    ),
                    None => (String::new(), String::new(), Vec::new(), Vec::new()),
                };
                let entity_scripts = self
                    .side_files(name)
                    .into_iter()
                    .filter(|f| !globals.contains(f))
                    .collect();
                ResourceInfo {
                    name: name.clone(),
                    state: e.state,
                    description,
                    resource_version,
                    dependencies,
                    global_scripts: globals,
                    entity_scripts,
                    restarts: e.restarts,
                    error: e.error.clone(),
                }
            })
            .collect()
    }

    /// Ordre de démarrage de `name` : ses dépendances (récursivement) puis elle-même.
    fn start_order(&self, name: &str) -> Result<Vec<String>, ResourceError> {
        fn visit(
            m: &ResourceManager,
            name: &str,
            path: &mut Vec<String>,
            out: &mut Vec<String>,
        ) -> Result<(), ResourceError> {
            if out.iter().any(|n| n == name) {
                return Ok(());
            }
            if path.iter().any(|n| n == name) {
                path.push(name.to_owned());
                return Err(ResourceError::Dependency {
                    name: path[0].clone(),
                    message: format!("dépendances circulaires : {}", path.join(" → ")),
                });
            }
            let manifest = m.manifest(name).map_err(|e| match e {
                ResourceError::NotFound { existing, .. } if !path.is_empty() => {
                    ResourceError::Dependency {
                        name: path[path.len() - 1].clone(),
                        message: format!(
                            "dépendance « {name} » introuvable ; ressources existantes : {existing}"
                        ),
                    }
                }
                other => other,
            })?;
            path.push(name.to_owned());
            for dep in manifest.dependencies.clone() {
                visit(m, &dep, path, out)?;
            }
            path.pop();
            out.push(name.to_owned());
            Ok(())
        }
        let mut out = Vec::new();
        visit(self, name, &mut Vec::new(), &mut out)?;
        Ok(out)
    }

    /// Démarre `name` (et ses dépendances arrêtées). Sans effet si elle tourne déjà.
    ///
    /// # Errors
    /// Ressource inconnue, manifeste invalide, dépendance absente ou circulaire.
    pub fn start(
        &mut self,
        name: &str,
        host: &mut ScriptHost,
    ) -> Result<RestartReport, ResourceError> {
        self.refresh()?;
        let order = self.start_order(name)?;
        let mut report = RestartReport::new(name);
        for res in order {
            if self.state(&res) == Some(ResourceState::Started) {
                continue;
            }
            let sub = self.load_resource(&res, host)?;
            if res == name {
                report.reloaded = sub.reloaded;
                report.errors = sub.errors;
                report.broadcast = sub.broadcast;
            } else {
                report.started_dependencies.push(res);
                report.errors.extend(sub.errors);
            }
        }
        Ok(report)
    }

    /// Démarre une ressource dont les dépendances tournent déjà.
    fn load_resource(
        &mut self,
        name: &str,
        host: &mut ScriptHost,
    ) -> Result<RestartReport, ResourceError> {
        let manifest = self.manifest(name)?.clone();
        lock(&self.gate).started.insert(name.to_owned());
        let mut report = RestartReport::new(name);
        for script in self.globals(name, &manifest) {
            match host.load_global(&script) {
                Ok(()) => report.reloaded.push(script),
                Err(e) => report.errors.push(e.to_string()),
            }
        }
        self.finish(name, &mut report);
        Ok(report)
    }

    /// Note l'état, les erreurs et prépare le paquet pour les clients.
    fn finish(&mut self, name: &str, report: &mut RestartReport) {
        if let Some(entry) = self.entries.get_mut(name) {
            entry.state = ResourceState::Started;
            entry.error = if report.errors.is_empty() {
                None
            } else {
                Some(report.errors.join(" | "))
            };
        }
        if self.side == Side::Server {
            match self.client_bundle(name) {
                Ok(bundle) => {
                    self.outbox.push(bundle);
                    report.broadcast = true;
                }
                Err(e) => report.errors.push(e.to_string()),
            }
        }
    }

    /// Redémarre `name` à chaud : relit le manifeste, recompile ses scripts (les globaux
    /// rappellent `on_start()`), décharge ceux qui ont disparu. Le monde ECS n'est pas
    /// touché : aucune perte d'état. Une ressource arrêtée est démarrée.
    ///
    /// # Errors
    /// Comme [`Self::start`].
    pub fn restart(
        &mut self,
        name: &str,
        host: &mut ScriptHost,
    ) -> Result<RestartReport, ResourceError> {
        self.refresh()?;
        if self.state(name) != Some(ResourceState::Started) {
            return self.start(name, host);
        }
        let manifest = self.manifest(name)?.clone();
        let mut report = RestartReport::new(name);
        let globals = self.globals(name, &manifest);
        let on_disk: BTreeSet<String> = self.side_files(name).into_iter().collect();
        let prefix = format!("{name}/");
        let previously_global: BTreeSet<String> = host
            .globals()
            .into_iter()
            .filter(|g| g.starts_with(&prefix))
            .map(str::to_owned)
            .collect();
        // Scripts disparus du disque, ou globaux retirés du manifeste.
        for old in &previously_global {
            if !globals.contains(old) {
                host.unload(old);
                report.unloaded.push(old.clone());
            }
        }
        let used: Vec<String> = host
            .loaded()
            .into_iter()
            .filter(|s| s.starts_with(&prefix))
            .map(str::to_owned)
            .collect();
        for script in used {
            if globals.contains(&script) || report.unloaded.contains(&script) {
                continue;
            }
            if on_disk.contains(&script) {
                match host.reload(&script) {
                    Ok(()) => report.reloaded.push(script),
                    Err(e) => report.errors.push(e.to_string()),
                }
            } else {
                host.unload(&script);
                report.unloaded.push(script);
            }
        }
        for script in &globals {
            match host.load_global(script) {
                Ok(()) => report.reloaded.push(script.clone()),
                Err(e) => report.errors.push(e.to_string()),
            }
        }
        if let Some(entry) = self.entries.get_mut(name) {
            entry.restarts += 1;
        }
        self.finish(name, &mut report);
        Ok(report)
    }

    /// Arrête `name` et les ressources démarrées qui en dépendent. Renvoie les ressources
    /// arrêtées (dépendantes d'abord).
    ///
    /// # Errors
    /// [`ResourceError::NotFound`].
    pub fn stop(
        &mut self,
        name: &str,
        host: &mut ScriptHost,
    ) -> Result<Vec<String>, ResourceError> {
        if !self.entries.contains_key(name) {
            return Err(self.not_found(name));
        }
        let mut stopped = Vec::new();
        self.stop_rec(name, host, &mut stopped);
        Ok(stopped)
    }

    fn stop_rec(&mut self, name: &str, host: &mut ScriptHost, stopped: &mut Vec<String>) {
        if self.state(name) != Some(ResourceState::Started) || stopped.iter().any(|s| s == name) {
            return;
        }
        let dependents: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, e)| {
                e.state == ResourceState::Started
                    && e.manifest
                        .as_ref()
                        .is_some_and(|m| m.dependencies.iter().any(|d| d == name))
            })
            .map(|(n, _)| n.clone())
            .collect();
        for dep in dependents {
            self.stop_rec(&dep, host, stopped);
        }
        lock(&self.gate).started.remove(name);
        host.unload_prefix(&format!("{name}/"));
        if let Some(entry) = self.entries.get_mut(name) {
            entry.state = if entry.manifest.is_some() {
                ResourceState::Stopped
            } else {
                ResourceState::Broken
            };
        }
        if self.side == Side::Server {
            self.revision += 1;
            self.outbox
                .push(ResourceBundle::stopped(name, self.revision));
        }
        stopped.push(name.to_owned());
    }

    /// Démarre toutes les ressources valides (ordre des dépendances, puis alphabétique).
    /// Renvoie un rapport par ressource démarrée ; une ressource en échec n'arrête pas
    /// les autres (son erreur est dans [`Self::list`]).
    pub fn start_all(&mut self, host: &mut ScriptHost) -> Vec<RestartReport> {
        let names: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, e)| e.state == ResourceState::Stopped)
            .map(|(n, _)| n.clone())
            .collect();
        let mut reports = Vec::new();
        for name in names {
            if self.state(&name) == Some(ResourceState::Started) {
                continue;
            }
            match self.start(&name, host) {
                Ok(r) => reports.push(r),
                Err(e) => {
                    if let Some(entry) = self.entries.get_mut(&name) {
                        entry.error = Some(e.to_string());
                    }
                }
            }
        }
        reports
    }

    /// Crée une ressource vide : dossier, manifeste et dossiers `server/`, `client/`,
    /// `shared/`. Elle reste arrêtée.
    ///
    /// # Errors
    /// Nom invalide, ressource déjà existante, écriture impossible.
    pub fn create(&mut self, manifest: &ResourceManifest) -> Result<PathBuf, ResourceError> {
        if !is_valid_resource_name(&manifest.name) {
            return Err(ResourceError::Invalid(format!(
                "nom de ressource « {} » invalide : lettres minuscules, chiffres, « _ » ou « - », commençant par une lettre",
                manifest.name
            )));
        }
        let text = manifest.to_toml();
        ResourceManifest::from_toml(&text, &manifest.name)?;
        let dir = self.root.join(&manifest.name);
        if dir.exists() {
            return Err(ResourceError::AlreadyExists {
                name: manifest.name.clone(),
                path: dir.display().to_string(),
            });
        }
        for folder in ["server", "client", "shared"] {
            let sub = dir.join(folder);
            std::fs::create_dir_all(&sub).map_err(|e| io(&sub, &e))?;
        }
        let path = dir.join(format!("{}.{RESOURCE_EXTENSION}", manifest.name));
        se_core::write_atomic(&path, text).map_err(|e| io(&path, &e))?;
        self.refresh()?;
        Ok(dir)
    }

    /// Paquet à envoyer aux clients pour `name` : manifeste + scripts `client/` et
    /// `shared/` (jamais `server/`).
    ///
    /// # Errors
    /// Ressource inconnue, manifeste invalide, script illisible.
    pub fn client_bundle(&mut self, name: &str) -> Result<ResourceBundle, ResourceError> {
        let manifest = self.manifest(name)?.clone();
        let mut paths = Vec::new();
        let dir = self.root.join(name);
        for folder in ["shared", "client"] {
            luau_files(&dir, &dir.join(folder), &mut paths);
        }
        let mut files = Vec::new();
        for path in paths {
            let folder = path.split('/').next().unwrap_or_default();
            check_script_path(&path, folder).map_err(ResourceError::Invalid)?;
            let full = dir.join(&path);
            let source = std::fs::read_to_string(&full).map_err(|e| io(&full, &e))?;
            files.push(BundleFile { path, source });
        }
        self.revision += 1;
        Ok(ResourceBundle {
            resource: name.to_owned(),
            revision: self.revision,
            stopped: false,
            manifest: manifest.to_toml(),
            files,
        })
    }

    /// Paquets préparés pour les clients depuis le dernier appel (côté serveur). La couche
    /// réseau les diffuse ; un client qui se connecte reçoit [`Self::client_bundle`] de
    /// chaque ressource démarrée.
    pub fn drain_outbox(&mut self) -> Vec<ResourceBundle> {
        std::mem::take(&mut self.outbox)
    }

    /// Ressources démarrées, triées.
    #[must_use]
    pub fn started(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|(_, e)| e.state == ResourceState::Started)
            .map(|(n, _)| n.clone())
            .collect()
    }
}
