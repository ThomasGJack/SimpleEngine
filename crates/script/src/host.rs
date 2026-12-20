//! Hôte des scripts : chargement, rechargement à chaud, appel de `on_tick`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use mlua::{Function, Lua, LuaOptions, StdLib, Table, VmState};
use se_command::{EntityId, assign_ids};
use se_core::FixedStep;
use se_ecs::ComponentRegistry;

use crate::api::{ApiContext, with_api};
use crate::log::clean_lua_error;
use crate::watch::ScriptWatcher;
use crate::{LogLevel, Script, ScriptError, ScriptLogs};

/// Temps maximal accordé à un appel de script avant de l'interrompre (boucle infinie).
pub const DEFAULT_TICK_BUDGET: Duration = Duration::from_millis(250);

struct Loaded {
    source: String,
    /// Fonction principale du fichier (couverture de lignes, phase 44).
    main: Option<Function>,
    /// Compteurs de couverture au dernier tick tracé, par ligne.
    hits: BTreeMap<u32, i64>,
    on_tick: Option<Function>,
    /// `on_start()` des scripts globaux.
    on_start: Option<Function>,
    /// Dernière erreur d'exécution notée (évite d'en écrire une par tick).
    last_error: Option<String>,
}

/// Filtre de chargement : `Err(raison)` refuse le script (voir [`ScriptHost::set_load_filter`]).
pub type LoadFilter = Box<dyn Fn(&str) -> Result<(), String> + Send>;

/// Appel à faire pendant un tick.
enum CallKind {
    /// `on_start()` d'un script global (après chargement ou rechargement).
    Start,
    /// `on_tick(dt)` d'un script global.
    Global,
    /// `on_tick(self, dt)` d'un script d'entité.
    Entity(EntityId),
}

/// Charge et exécute les scripts Luau d'un dossier.
pub struct ScriptHost {
    lua: Lua,
    api: Table,
    root: PathBuf,
    registry: ComponentRegistry,
    scripts: BTreeMap<String, Loaded>,
    /// Scripts dont le chargement a échoué, avec l'erreur (réessayés au prochain changement).
    failed: BTreeMap<String, String>,
    /// Scripts globaux (sans entité, ex. scripts de ressource) : `on_start()` puis `on_tick(dt)`.
    globals: BTreeSet<String>,
    /// Scripts globaux dont `on_start()` doit être appelé au prochain tick.
    pending_start: BTreeSet<String>,
    filter: Option<LoadFilter>,
    watcher: Option<ScriptWatcher>,
    epoch: Instant,
    deadline: Arc<AtomicU64>,
    budget: Duration,
    reloads: u64,
    /// Messages et erreurs des scripts (console, `get_logs`).
    pub logs: ScriptLogs,
    /// Phase 44 : trace des lignes exécutées (couverture Luau ; désactivée par défaut).
    tracing: bool,
    /// Lignes vues pendant le dernier tick où le script a tourné, par script.
    last_trace: BTreeMap<String, Vec<u32>>,
    /// Numéro du dernier tick tracé, et tick où chaque ligne a tourné pour la dernière fois.
    trace_tick: u64,
    line_ticks: BTreeMap<String, BTreeMap<u32, u64>>,
}

fn readonly_hint(message: String) -> String {
    if message.contains("readonly") {
        format!(
            "{message} — les variables globales sont gelées après le chargement : l'état \
             doit vivre dans l'ECS (entity.set), ou dans une variable locale de la fonction"
        )
    } else {
        message
    }
}

impl ScriptHost {
    /// Hôte pour les scripts du dossier `root`, avec le registre de composants du moteur
    /// (il doit contenir `Script`, voir [`crate::register_script_component`]).
    ///
    /// # Errors
    /// [`ScriptError::Lua`] si la machine Luau ne peut pas être créée.
    pub fn new(root: impl Into<PathBuf>, registry: ComponentRegistry) -> Result<Self, ScriptError> {
        // Bibliothèques sûres uniquement : pas de fichiers, réseau ni OS (Luau n'a pas `io`).
        let libs = StdLib::MATH | StdLib::STRING | StdLib::TABLE | StdLib::UTF8 | StdLib::BIT;
        let lua = Lua::new_with(libs, LuaOptions::default())?;
        lua.sandbox(true)?;
        let epoch = Instant::now();
        let deadline = Arc::new(AtomicU64::new(0));
        let watch_deadline = Arc::clone(&deadline);
        lua.set_interrupt(move |_| {
            let limit = watch_deadline.load(Ordering::Relaxed);
            #[allow(clippy::cast_possible_truncation)]
            let now = epoch.elapsed().as_nanos() as u64;
            if limit != 0 && now > limit {
                return Err(mlua::Error::runtime(
                    "script interrompu : temps maximal dépassé (boucle infinie ?)",
                ));
            }
            Ok(VmState::Continue)
        });
        // `api` : tables entity/world/log, puis repli sur les globales (math, string…).
        let api = lua.create_table()?;
        let api_meta = lua.create_table()?;
        api_meta.set("__index", lua.globals())?;
        api.set_metatable(Some(api_meta))?;
        Ok(Self {
            lua,
            api,
            root: root.into(),
            registry,
            scripts: BTreeMap::new(),
            failed: BTreeMap::new(),
            globals: BTreeSet::new(),
            pending_start: BTreeSet::new(),
            filter: None,
            watcher: None,
            epoch,
            deadline,
            budget: DEFAULT_TICK_BUDGET,
            reloads: 0,
            logs: ScriptLogs::default(),
            tracing: false,
            last_trace: BTreeMap::new(),
            trace_tick: 0,
            line_ticks: BTreeMap::new(),
        })
    }

    /// Phase 44 : active ou coupe la trace des lignes exécutées (panneau « Réflexion IA »,
    /// outil `get_script_flow`). Coûte un peu de temps à chaque appel de fonction Luau.
    ///
    /// Les scripts chargés sont recompilés avec (ou sans) la couverture de lignes Luau.
    pub fn set_tracing(&mut self, on: bool) {
        if self.tracing == on {
            return;
        }
        self.tracing = on;
        self.last_trace.clear();
        self.line_ticks.clear();
        let loaded: Vec<(String, String)> = self
            .scripts
            .iter()
            .map(|(n, l)| (n.clone(), l.source.clone()))
            .collect();
        for (name, source) in loaded {
            if let Err(e) = self.compile(&name, source) {
                self.logs.push_lua_error(&name, &e.to_string());
            }
        }
    }

    /// Vrai si la trace est active.
    #[must_use]
    pub fn tracing(&self) -> bool {
        self.tracing
    }

    /// Compare les compteurs de couverture au tick précédent : lignes exécutées ce tick.
    fn collect_trace(&mut self) {
        self.trace_tick += 1;
        for (name, loaded) in &mut self.scripts {
            let Some(main) = &loaded.main else { continue };
            let hits = coverage_hits(main);
            let ran: Vec<u32> = hits
                .iter()
                .filter(|(line, count)| loaded.hits.get(line).is_none_or(|old| *count > old))
                .map(|(line, _)| *line)
                .collect();
            loaded.hits = hits;
            if !ran.is_empty() {
                let ticks = self.line_ticks.entry(name.clone()).or_default();
                for line in &ran {
                    ticks.insert(*line, self.trace_tick);
                }
                self.last_trace.insert(name.clone(), ran);
            }
        }
    }

    /// Lignes de `name` vues pendant le dernier tick où il a tourné (trace active).
    #[must_use]
    pub fn traced_lines(&self, name: &str) -> &[u32] {
        self.last_trace.get(name).map_or(&[], Vec::as_slice)
    }

    /// Lignes de `name` exécutées pendant les `ticks` derniers ticks tracés, avec leur âge
    /// en ticks (0 = dernier tick). Sert à garder allumée une branche qui n'a duré qu'un tick.
    #[must_use]
    pub fn recent_lines(&self, name: &str, ticks: u64) -> Vec<(u32, u64)> {
        self.line_ticks.get(name).map_or_else(Vec::new, |lines| {
            lines
                .iter()
                .map(|(line, at)| (*line, self.trace_tick.saturating_sub(*at)))
                .filter(|(_, age)| *age < ticks)
                .collect()
        })
    }

    /// Dossier des scripts.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Change le temps maximal d'un appel de script.
    pub fn set_budget(&mut self, budget: Duration) {
        self.budget = budget;
    }

    /// Active le rechargement à chaud : surveille le dossier des scripts.
    ///
    /// # Errors
    /// [`ScriptError::Watch`] si le dossier ne peut pas être surveillé.
    pub fn watch(&mut self) -> Result<(), ScriptError> {
        self.watcher = Some(ScriptWatcher::new(&self.root)?);
        Ok(())
    }

    /// Installe un filtre consulté avant chaque chargement : un script refusé n'est ni lu ni
    /// exécuté ([`ScriptError::Denied`]). Sert aux ressources (côté serveur / client,
    /// ressources arrêtées).
    pub fn set_load_filter(&mut self, filter: LoadFilter) {
        self.filter = Some(filter);
    }

    /// Charge `name` comme script global : `on_start()` est appelé au prochain tick (et après
    /// chaque rechargement), puis `on_tick(dt)` à chaque tick, avant les scripts d'entité.
    ///
    /// # Errors
    /// Comme [`Self::reload`].
    pub fn load_global(&mut self, name: &str) -> Result<(), ScriptError> {
        self.reload(name)?;
        self.globals.insert(name.to_owned());
        self.pending_start.insert(name.to_owned());
        Ok(())
    }

    /// Décharge `name` (script global ou d'entité). Renvoie `true` s'il était chargé.
    /// Un script d'entité déchargé sera rechargé au prochain tick sauf si le filtre le refuse.
    pub fn unload(&mut self, name: &str) -> bool {
        self.globals.remove(name);
        self.pending_start.remove(name);
        self.failed.remove(name);
        self.scripts.remove(name).is_some()
    }

    /// Décharge tous les scripts (chargés ou en erreur) dont le nom commence par `prefix`
    /// (ex. `inventaire/`). Renvoie les scripts déchargés, triés.
    pub fn unload_prefix(&mut self, prefix: &str) -> Vec<String> {
        let names: BTreeSet<String> = self
            .scripts
            .keys()
            .chain(self.failed.keys())
            .filter(|n| n.starts_with(prefix))
            .cloned()
            .collect();
        for name in &names {
            self.unload(name);
        }
        names.into_iter().collect()
    }

    /// `true` si `name` est chargé ou a échoué (il est « utilisé »).
    #[must_use]
    pub fn is_known(&self, name: &str) -> bool {
        self.scripts.contains_key(name) || self.failed.contains_key(name)
    }

    /// Scripts globaux, triés.
    #[must_use]
    pub fn globals(&self) -> Vec<&str> {
        self.globals.iter().map(String::as_str).collect()
    }

    /// Scripts chargés, triés.
    #[must_use]
    pub fn loaded(&self) -> Vec<&str> {
        self.scripts.keys().map(String::as_str).collect()
    }

    /// Nombre de rechargements réussis depuis la création.
    #[must_use]
    pub fn reload_count(&self) -> u64 {
        self.reloads
    }

    fn arm(&self) {
        #[allow(clippy::cast_possible_truncation)]
        let limit = (self.epoch.elapsed() + self.budget).as_nanos() as u64;
        self.deadline.store(limit, Ordering::Relaxed);
    }

    fn disarm(&self) {
        self.deadline.store(0, Ordering::Relaxed);
    }

    /// Compile `source` sans l'exécuter (outil MCP `check_script`).
    ///
    /// # Errors
    /// [`ScriptError::Lua`] avec fichier et ligne en cas d'erreur de syntaxe.
    pub fn check(&self, name: &str, source: &str) -> Result<(), ScriptError> {
        self.lua
            .load(source)
            .set_name(format!("={name}"))
            .into_function()?;
        Ok(())
    }

    /// Exécute `source` comme script `name` dans un environnement neuf, puis le gèle.
    fn compile(&mut self, name: &str, source: String) -> Result<(), ScriptError> {
        let env = self.lua.create_table()?;
        let meta = self.lua.create_table()?;
        meta.set("__index", self.api.clone())?;
        env.set_metatable(Some(meta))?;
        self.arm();
        let compiler =
            mlua::chunk::Compiler::new().set_coverage_level(if self.tracing { 2 } else { 0 });
        let result = self
            .lua
            .load(&source)
            .set_name(format!("={name}"))
            .set_environment(env.clone())
            .set_compiler(compiler)
            .into_function()
            .and_then(|f| f.call::<()>(()).map(|()| f));
        self.disarm();
        let main = result?;
        let on_tick: Option<Function> = env.raw_get("on_tick")?;
        let on_start: Option<Function> = env.raw_get("on_start")?;
        env.set_readonly(true);
        self.scripts.insert(
            name.to_owned(),
            Loaded {
                source,
                // Les lignes du chargement (définitions de fonctions) ne comptent pas
                // comme « exécutées pendant un tick ».
                hits: if self.tracing {
                    coverage_hits(&main)
                } else {
                    BTreeMap::new()
                },
                main: self.tracing.then_some(main),
                on_tick,
                on_start,
                last_error: None,
            },
        );
        self.failed.remove(name);
        Ok(())
    }

    /// (Re)charge le script `name` depuis le disque. En cas d'erreur, l'ancienne version
    /// reste active et l'erreur est notée dans [`Self::logs`].
    ///
    /// # Errors
    /// [`ScriptError::Io`] ou [`ScriptError::Lua`] (fichier + ligne).
    pub fn reload(&mut self, name: &str) -> Result<(), ScriptError> {
        if let Some(filter) = &self.filter
            && let Err(reason) = filter(name)
        {
            let message = ScriptError::Denied {
                name: name.to_owned(),
                reason,
            };
            if self.failed.get(name) != Some(&message.to_string()) {
                self.logs
                    .push(LogLevel::Warn, name, None, message.to_string());
            }
            self.failed.insert(name.to_owned(), message.to_string());
            return Err(message);
        }
        let path = self.root.join(name);
        let result = std::fs::read_to_string(&path)
            .map_err(|e| ScriptError::Io {
                path: path.display().to_string(),
                message: e.to_string(),
            })
            .and_then(|source| {
                let had = self.scripts.contains_key(name);
                self.compile(name, source)?;
                if self.globals.contains(name) {
                    self.pending_start.insert(name.to_owned());
                }
                if had {
                    self.reloads += 1;
                    self.logs
                        .push(LogLevel::Info, name, None, "script rechargé".to_owned());
                }
                Ok(())
            });
        if let Err(e) = &result {
            let message = e.to_string();
            if self.failed.get(name) != Some(&message) {
                self.logs.push_lua_error(name, &message);
            }
            self.failed.insert(name.to_owned(), message);
        }
        result
    }

    /// Recharge les scripts modifiés sur le disque (si [`Self::watch`] est actif).
    /// Renvoie les scripts rechargés avec succès.
    pub fn poll_changes(&mut self) -> Vec<String> {
        let Some(watcher) = &self.watcher else {
            return Vec::new();
        };
        let changed = watcher.changed();
        let root = self
            .root
            .canonicalize()
            .unwrap_or_else(|_| self.root.clone());
        let mut reloaded = Vec::new();
        for path in changed {
            let path = path.canonicalize().unwrap_or(path);
            let Ok(rel) = path.strip_prefix(&root) else {
                continue;
            };
            let name = rel.to_string_lossy().replace('\\', "/");
            if !self.scripts.contains_key(&name) && !self.failed.contains_key(&name) {
                continue; // script pas (encore) utilisé
            }
            // Un éditeur peut signaler plusieurs événements : on ne recharge que si le texte
            // a vraiment changé.
            let unchanged = std::fs::read_to_string(&path)
                .ok()
                .is_some_and(|s| self.scripts.get(&name).is_some_and(|l| l.source == s));
            if !unchanged && self.reload(&name).is_ok() {
                reloaded.push(name);
            }
        }
        reloaded
    }

    /// Un tick de scripts : rechargements en attente, puis `on_tick(self, dt)` de chaque
    /// entité portant un [`Script`], par ordre d'ID (déterministe). Renvoie le nombre
    /// d'appels réussis. Les erreurs vont dans [`Self::logs`] sans arrêter les autres scripts.
    pub fn run_tick(&mut self, world: &mut World, dt: f32) -> usize {
        let ok = self.run_tick_inner(world, dt);
        if self.tracing {
            self.collect_trace();
        }
        // Les fronts d'actions (just_pressed…) ont été vus par ce tick.
        if let Some(mut actions) = world.get_resource_mut::<crate::ScriptActions>() {
            actions.end_tick();
        }
        ok
    }

    fn run_tick_inner(&mut self, world: &mut World, dt: f32) -> usize {
        self.poll_changes();
        assign_ids(world, &self.registry);
        let mut query = world.query::<(&EntityId, &Script)>();
        let mut targets: Vec<(EntityId, String)> = query
            .iter(world)
            .map(|(id, s)| (*id, s.path.clone()))
            .collect();
        targets.sort_unstable();
        for (_, path) in &targets {
            if !self.scripts.contains_key(path) && !self.failed.contains_key(path) {
                let _ = self.reload(path);
            }
        }
        let mut calls: Vec<(CallKind, String, Function)> = Vec::new();
        let starts = std::mem::take(&mut self.pending_start);
        for name in &starts {
            let start = self.scripts.get(name).and_then(|l| l.on_start.clone());
            if let Some(f) = start {
                calls.push((CallKind::Start, name.clone(), f));
            }
        }
        for name in &self.globals {
            if let Some(f) = self.scripts.get(name).and_then(|l| l.on_tick.clone()) {
                calls.push((CallKind::Global, name.clone(), f));
            }
        }
        calls.extend(targets.into_iter().filter_map(|(id, path)| {
            let f = self.scripts.get(&path)?.on_tick.clone()?;
            Some((CallKind::Entity(id), path, f))
        }));
        if calls.is_empty() {
            return 0;
        }

        let mut logs = std::mem::take(&mut self.logs);
        let mut errors: Vec<(String, String)> = Vec::new();
        let mut ok = 0;
        {
            let ctx = ApiContext {
                world: std::cell::RefCell::new(world),
                registry: &self.registry,
                logs: std::cell::RefCell::new(&mut logs),
                current: std::cell::RefCell::new(String::new()),
            };
            let epoch = self.epoch;
            let budget = self.budget;
            let deadline = &self.deadline;
            let result = with_api(&self.lua, &self.api, &ctx, || {
                for (kind, path, f) in &calls {
                    ctx.current.replace(path.clone());
                    #[allow(clippy::cast_possible_truncation)]
                    deadline.store(
                        (epoch.elapsed() + budget).as_nanos() as u64,
                        Ordering::Relaxed,
                    );
                    let result = match kind {
                        CallKind::Start => f.call::<()>(()),
                        CallKind::Global => f.call::<()>(dt),
                        CallKind::Entity(id) => f.call::<()>((id.0, dt)),
                    };
                    match result {
                        Ok(()) => ok += 1,
                        Err(e) => errors.push((path.clone(), clean_lua_error(&e))),
                    }
                }
                deadline.store(0, Ordering::Relaxed);
            });
            if let Err(e) = result {
                errors.push(("<moteur>".to_owned(), clean_lua_error(&e)));
            }
        }
        for (path, message) in errors {
            let message = readonly_hint(message);
            let entry = self.scripts.get_mut(&path);
            let repeated = entry
                .as_ref()
                .is_some_and(|l| l.last_error.as_deref() == Some(message.as_str()));
            if !repeated {
                logs.push_lua_error(&path, &message);
            }
            if let Some(l) = entry {
                l.last_error = Some(message);
            }
        }
        self.logs = logs;
        ok
    }

    /// Erreur de chargement actuelle de `name`, s'il y en a une.
    #[must_use]
    pub fn load_error(&self, name: &str) -> Option<&str> {
        self.failed.get(name).map(String::as_str)
    }

    /// Message d'erreur listant les scripts chargés.
    #[must_use]
    pub fn not_loaded(&self, name: &str) -> ScriptError {
        let loaded = if self.scripts.is_empty() {
            "aucun".to_owned()
        } else {
            self.loaded().join(", ")
        };
        ScriptError::NotLoaded {
            name: name.to_owned(),
            loaded,
        }
    }
}

/// Système exclusif à ajouter à la logique à pas fixe (`Engine::add_fixed_systems`) :
/// exécute les scripts si un [`ScriptHost`] est présent dans le monde (ressource non-Send).
pub fn run_scripts(world: &mut World) {
    let Some(mut host) = world.remove_non_send::<ScriptHost>() else {
        return;
    };
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    host.run_tick(world, dt);
    world.insert_non_send(host);
}

/// Compteurs de passage par ligne (couverture Luau) de `main` et de ses fonctions.
fn coverage_hits(main: &Function) -> BTreeMap<u32, i64> {
    let mut hits: BTreeMap<u32, i64> = BTreeMap::new();
    main.coverage(|info| {
        for (line, count) in info.hits.iter().enumerate() {
            if *count > 0
                && let Ok(line) = u32::try_from(line)
            {
                *hits.entry(line).or_default() += i64::from(*count);
            }
        }
    });
    hits
}
