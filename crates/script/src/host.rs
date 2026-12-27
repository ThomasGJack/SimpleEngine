//! Hôte des scripts : chargement, rechargement à chaud, appel de `on_tick`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use mlua::thread::ThreadStatus;
use mlua::{Function, IntoLuaMulti, Lua, LuaOptions, MultiValue, StdLib, Table, Thread, VmState};
use se_command::{EntityId, SenseEvent, Signal, Signals, assign_ids, entity_by_id};
use se_core::FixedStep;
use se_ecs::ComponentRegistry;
use se_ecs::change_detection::DetectChangesMut;
use se_ecs::world::World;

use crate::api::{ApiContext, with_api};
use crate::budget::{ScriptBudget, ScriptProfiler, ScriptReport};
use crate::bytecode::{BytecodeCache, BytecodeStats, CompileOptions, OPTIMIZATION_LEVEL};
use crate::compat_api::Compat;
use crate::debug::{
    DBG_FN, DBG_HELPER, DebugPause, DebugState, StackFrame, instrument, nearest_lines,
};
use crate::log::clean_lua_error;
use crate::spec::API_EVENTS;
use crate::state::{GlobalScriptStates, ScriptState};
use crate::watch::ScriptWatcher;
use crate::zone::update_zones;
use crate::{LogLevel, Script, ScriptError, ScriptLogs};

/// Temps maximal accordé à un appel de script avant de l'interrompre (boucle infinie).
pub const DEFAULT_TICK_BUDGET: Duration = Duration::from_millis(250);

/// Le chargement d'un script et son `on_start` ont huit fois ce temps : ils préparent la partie et
/// ne tournent qu'une fois. Coupés par une machine occupée, ils laissaient un jeu en ligne sans
/// règles (aucun point compté) jusqu'au rechargement du script.
const START_BUDGET_FACTOR: u32 = 8;

/// Mémoire maximale de la machine Luau (tous les scripts et mods d'un même hôte) : au-delà,
/// l'allocation échoue avec une erreur de script lisible au lieu de faire tomber le
/// processus. Surchargeable par [`MEMORY_LIMIT_ENV`] ou [`ScriptHost::set_memory_limit`].
pub const DEFAULT_MEMORY_LIMIT: usize = 512 * 1024 * 1024;

/// Variable d'environnement : limite de mémoire Luau en Mo (`0` = sans limite).
pub const MEMORY_LIMIT_ENV: &str = "SE_LUAU_MEMORY_MB";

/// Limite lue dans [`MEMORY_LIMIT_ENV`], sinon [`DEFAULT_MEMORY_LIMIT`].
#[must_use]
pub fn memory_limit_from_env() -> usize {
    std::env::var(MEMORY_LIMIT_ENV)
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map_or(DEFAULT_MEMORY_LIMIT, |mb| mb.saturating_mul(1024 * 1024))
}

struct Loaded {
    source: String,
    /// Fonction principale du fichier (couverture de lignes, phase 44).
    main: Option<Function>,
    /// Compteurs de couverture au dernier tick tracé, par ligne.
    hits: BTreeMap<u32, i64>,
    /// Environnement du script (évaluation d'expressions par le débogueur).
    env: Table,
    /// Compilé avec l'instrumentation du débogueur.
    instrumented: bool,
    on_tick: Option<Function>,
    /// `on_start()` des scripts globaux, `on_start(self)` des scripts d'entité.
    on_start: Option<Function>,
    /// Phase 135 : `on_enter`, `on_click`… présentes dans le script ([`API_EVENTS`]).
    handlers: BTreeMap<&'static str, Function>,
    /// Dernière erreur d'exécution notée (évite d'en écrire une par tick).
    last_error: Option<String>,
}

/// Début d'un chemin de script écrit depuis les assets.
const SCRIPTS_PREFIX: &str = "scripts/";

/// Filtre de chargement : `Err(raison)` refuse le script (voir [`ScriptHost::set_load_filter`]).
pub type LoadFilter = Box<dyn Fn(&str) -> Result<(), String> + Send>;

/// Phase 87 : couche d'environnement propre à un script (voir
/// [`ScriptHost::set_env_overlay`]) : reçoit la machine Luau, le nom du script et la table
/// de l'API ; `Some(table)` remplace l'API vue par ce script (la table doit elle-même
/// renvoyer vers l'API pour ce qu'elle ne redéfinit pas).
pub type EnvOverlay = Box<dyn Fn(&Lua, &str, &Table) -> mlua::Result<Option<Table>> + Send>;

impl Loaded {
    /// Fonction globale `name` du script.
    fn function(&self, name: &str) -> Option<Function> {
        self.env.raw_get::<Option<Function>>(name).ok().flatten()
    }
}

/// Erreur lisible si `script` n'a pas de fonction globale `name`.
fn find_function(
    scripts: &BTreeMap<String, Loaded>,
    script: &str,
    name: &str,
) -> Result<(), String> {
    // Script inconnu de l'hôte (tests Luau, évaluation) : rien à vérifier.
    let Some(loaded) = scripts.get(script) else {
        return Ok(());
    };
    if loaded.function(name).is_some() {
        return Ok(());
    }
    let mut known: Vec<String> = loaded
        .env
        .pairs::<String, mlua::Value>()
        .flatten()
        .filter(|(_, v)| v.is_function())
        .map(|(k, _)| k)
        .collect();
    known.sort();
    Err(format!(
        "fonction « {name} » introuvable dans {script} (elle doit être globale : \
         « function {name}(…) », sans « local ») ; fonctions du script : {}",
        if known.is_empty() {
            "aucune".to_owned()
        } else {
            known.join(", ")
        }
    ))
}

/// Argument d'un appel d'événement.
#[derive(Clone)]
enum EventArg {
    Id(EntityId),
    Text(String),
    Json(serde_json::Value),
    Nil,
}

impl EventArg {
    fn id_or_nil(id: Option<EntityId>) -> Self {
        id.map_or(Self::Nil, Self::Id)
    }

    fn to_lua(&self, lua: &Lua) -> mlua::Result<mlua::Value> {
        Ok(match self {
            Self::Id(id) => mlua::Value::Number(id.0 as f64),
            Self::Text(s) => mlua::Value::String(lua.create_string(s)?),
            Self::Json(v) => crate::convert::json_to_lua(lua, v)?,
            Self::Nil => mlua::Value::Nil,
        })
    }
}

/// Appel à faire pendant un tick.
#[derive(Clone)]
enum CallKind {
    /// `on_start()` d'un script global (après chargement ou rechargement).
    Start,
    /// `on_tick(dt)` d'un script global.
    Global,
    /// `on_tick(self, dt)` d'un script d'entité.
    Entity(EntityId),
    /// `on_start(self)` d'un script d'entité (une fois par entité).
    EntityStart(EntityId),
    /// Événement, message ou minuterie (`None` : script global).
    Event(Option<EntityId>, Vec<EventArg>),
}

impl CallKind {
    fn entity(&self) -> Option<EntityId> {
        match self {
            Self::Start | Self::Global => None,
            Self::Entity(id) | Self::EntityStart(id) => Some(*id),
            Self::Event(id, _) => *id,
        }
    }

    fn args(&self, lua: &Lua, dt: f32) -> mlua::Result<MultiValue> {
        match self {
            Self::Start => Ok(MultiValue::new()),
            Self::Global => dt.into_lua_multi(lua),
            Self::Entity(id) => (id.0, dt).into_lua_multi(lua),
            Self::EntityStart(id) => id.0.into_lua_multi(lua),
            Self::Event(id, args) => id
                .iter()
                .map(|id| Ok(mlua::Value::Number(id.0 as f64)))
                .chain(args.iter().map(|a| a.to_lua(lua)))
                .collect(),
        }
    }
}

/// Appel en attente : neuf, ou coroutine arrêtée par le débogueur à reprendre.
enum Pending {
    Fresh(CallKind, String, Function),
    Resume(CallKind, String, Thread),
}

/// Script arrêté à un point d'arrêt.
struct Paused {
    info: DebugPause,
    thread: Thread,
    kind: CallKind,
    /// Appels du tick interrompu qui restent à faire après la reprise.
    remaining: Vec<Pending>,
}

/// Charge et exécute les scripts Luau d'un dossier.
pub struct ScriptHost {
    lua: Lua,
    api: Table,
    root: PathBuf,
    /// Scripts du projet hors ressources, quand `root` est le dossier des ressources.
    loose: Option<PathBuf>,
    registry: ComponentRegistry,
    scripts: BTreeMap<String, Loaded>,
    /// Scripts dont le chargement a échoué, avec l'erreur (réessayés au prochain changement).
    failed: BTreeMap<String, String>,
    /// Scripts globaux (sans entité, ex. scripts de ressource) : `on_start()` puis `on_tick(dt)`.
    globals: BTreeSet<String>,
    /// Phase 135 : dernier signal lu dans [`Signals`].
    signal_cursor: u64,
    /// Entités dont `on_start(self)` a échoué : rappelé quand le script est corrigé.
    failed_starts: BTreeSet<(EntityId, String)>,
    retry_starts: BTreeSet<(EntityId, String)>,
    /// Scripts globaux dont `on_start()` doit être appelé au prochain tick.
    pending_start: BTreeSet<String>,
    filter: Option<LoadFilter>,
    /// Phase 157 : fonctions dépassées encore servies.
    compat: Compat,
    overlay: Option<EnvOverlay>,
    /// Erreurs d'exécution du dernier tick, répétées comprises (voir [`Self::take_tick_errors`]).
    tick_errors: Vec<(String, String)>,
    watcher: Option<ScriptWatcher>,
    epoch: Instant,
    deadline: Arc<AtomicU64>,
    budget: Duration,
    /// Limite de mémoire Luau en octets (`0` = sans limite).
    memory_limit: usize,
    reloads: u64,
    debug: Arc<Mutex<DebugState>>,
    /// Scripts compilés en mode débogage (instrumentés).
    debug_files: BTreeSet<String>,
    paused: Option<Paused>,
    /// Reprise demandée (`continue` ou `step`) pour le prochain tick.
    resume: bool,
    /// Messages et erreurs des scripts (console, `get_logs`).
    pub logs: ScriptLogs,
    /// Phase 44 : trace des lignes exécutées (couverture Luau ; désactivée par défaut).
    tracing: bool,
    /// Lignes vues pendant le dernier tick où le script a tourné, par script.
    last_trace: BTreeMap<String, Vec<u32>>,
    /// Numéro du dernier tick tracé, et tick où chaque ligne a tourné pour la dernière fois.
    trace_tick: u64,
    line_ticks: BTreeMap<String, BTreeMap<u32, u64>>,
    /// Phase 102 : bytecode des sources déjà compilées.
    bytecode: BytecodeCache,
    /// Phase 102 : temps de chaque script, budgets.
    profiler: ScriptProfiler,
    /// Compilation native demandée (fonctionnalité `luau-native`).
    native: bool,
}

/// « attempt to call a nil value » ne dit pas quel nom : il est cherché sur la ligne en cause.
fn name_the_culprit(world: &World, source: &str, message: String) -> String {
    if !message.contains("attempt to call a nil") && !message.contains("attempt to index nil") {
        return message;
    }
    let line = message
        .split_once(".luau:")
        .and_then(|(_, rest)| rest.split_once(':'))
        .and_then(|(line, _)| line.trim().parse::<u32>().ok());
    crate::names::KnownNames::of(world)
        .unknown_in(source)
        .into_iter()
        .find(|u| Some(u.line) == line)
        .map_or(message.clone(), |u| format!("{message} ({})", u.message))
}

/// Une ligne écrite hors de toute fonction s'exécute au chargement, sans le reste de l'API.
fn loading_error(e: &mlua::Error) -> ScriptError {
    const GONE: &str = "a destructed callback or destructed userdata method was called";
    let message = crate::log::clean_lua_error(e);
    if message.contains(GONE) {
        ScriptError::Lua(message.replace(
            GONE,
            "cette ligne s'exécute au chargement du script, avant le jeu : la mettre dans \
             « function on_start(self) … end »",
        ))
    } else if message.contains("attempt to index nil with") {
        ScriptError::Lua(format!(
            "{message}. Si c'est un module du moteur, cette ligne s'exécute trop tôt : la mettre \
             dans « function on_start(self) … end »"
        ))
    } else {
        ScriptError::Lua(message)
    }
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

/// Appels « module.fonction( » d'une ligne de script.
fn module_calls(line: &str) -> Vec<(&str, &str)> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    line.split('(')
        .filter_map(|before| {
            let before = before.trim_end();
            let start = before.rfind(|c| !word(c) && c != '.').map_or(0, |i| {
                i + before[i..].chars().next().map_or(1, char::len_utf8)
            });
            before[start..].split_once('.')
        })
        .filter(|(module, name)| !module.is_empty() && !name.is_empty() && !name.contains('.'))
        .collect()
}

impl ScriptHost {
    /// Nomme la fonction qui manque quand un script appelle « entity.destroy » au lieu de
    /// « entity.delete », avec celles qui existent : Luau dit seulement « a nil value ».
    fn missing_function(&self, message: String) -> String {
        if !message.contains("attempt to call a nil value") {
            return message;
        }
        let (file, line, _) = crate::log::split_location(&message, "");
        let source = std::fs::read_to_string(self.script_file(&file)).unwrap_or_default();
        let text = line
            .and_then(|n| source.lines().nth((n as usize).saturating_sub(1)))
            .unwrap_or_default();
        for (module, name) in module_calls(text) {
            let Ok(table) = self.api.get::<mlua::Table>(module) else {
                continue;
            };
            if !matches!(table.raw_get(name), Ok(mlua::Value::Nil)) {
                continue;
            }
            let mut names: Vec<String> = table
                .pairs::<String, mlua::Value>()
                .flatten()
                .filter(|(_, v)| v.is_function())
                .map(|(k, _)| k)
                .collect();
            names.sort();
            return format!(
                "{message} : « {module}.{name} » n'existe pas ; fonctions de {module} : {}",
                names.join(", ")
            );
        }
        message
    }

    /// Registre de composants des scripts.
    #[must_use]
    pub fn registry(&self) -> &ComponentRegistry {
        &self.registry
    }

    /// Hôte pour les scripts du dossier `root`, avec le registre de composants du moteur
    /// (il doit contenir `Script`, voir [`crate::register_script_component`]).
    ///
    /// # Errors
    /// [`ScriptError::Lua`] si la machine Luau ne peut pas être créée.
    pub fn new(root: impl Into<PathBuf>, registry: ComponentRegistry) -> Result<Self, ScriptError> {
        // Bibliothèques sûres uniquement : pas de fichiers, réseau ni OS (Luau n'a pas `io`).
        let libs = StdLib::MATH
            | StdLib::STRING
            | StdLib::TABLE
            | StdLib::UTF8
            | StdLib::BIT
            | StdLib::COROUTINE
            | StdLib::DEBUG;
        let lua = Lua::new_with(libs, LuaOptions::default())?;
        // Débogueur : `__se_dbg` reçoit `coroutine.yield` et `debug.info`, puis ces deux
        // bibliothèques sont retirées : les scripts n'y ont pas accès.
        let debug = Arc::new(Mutex::new(DebugState::default()));
        let hit_state = Arc::clone(&debug);
        let hit = lua.create_function(move |_, (file, line): (usize, u32)| {
            Ok(hit_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .hit(file, line))
        })?;
        let coroutine: Table = lua.globals().get("coroutine")?;
        let debug_lib: Table = lua.globals().get("debug")?;
        let dbg_fn: Function = lua.load(DBG_HELPER).set_name("=debogueur").call((
            hit,
            coroutine.get::<Function>("yield")?,
            debug_lib.get::<Function>("info")?,
        ))?;
        lua.globals().raw_remove("coroutine")?;
        lua.globals().raw_remove("debug")?;
        crate::print::install(&lua)?;
        lua.sandbox(true)?;
        // Un script (ou un mod) qui alloue sans fin reçoit une erreur « not enough memory »
        // au lieu d'épuiser la RAM du serveur.
        let memory_limit = memory_limit_from_env();
        lua.set_memory_limit(memory_limit)?;
        let epoch = Instant::now();
        let deadline = Arc::new(AtomicU64::new(0));
        let watch_deadline = Arc::clone(&deadline);
        // Phase 102 : l'horloge n'est lue qu'une interruption sur 64 (boucles serrées :
        // quelques microsecondes de retard au pire pour couper une boucle infinie).
        let ticks = std::sync::atomic::AtomicU32::new(0);
        lua.set_interrupt(move |_| {
            let limit = watch_deadline.load(Ordering::Relaxed);
            if limit == 0 || !ticks.fetch_add(1, Ordering::Relaxed).is_multiple_of(64) {
                return Ok(VmState::Continue);
            }
            #[allow(clippy::cast_possible_truncation)]
            let now = epoch.elapsed().as_nanos() as u64;
            if now > limit {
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
        // Phase 102 : bibliothèques sûres copiées dans `api` : un niveau de recherche de
        // moins pour `math`, `string`, `table`… (le repli sur les globales reste).
        for pair in lua.globals().pairs::<mlua::Value, mlua::Value>() {
            let (k, v) = pair?;
            api.raw_set(k, v)?;
        }
        api.raw_set(DBG_FN, dbg_fn)?;
        Ok(Self {
            lua,
            api,
            root: root.into(),
            loose: None,
            registry,
            scripts: BTreeMap::new(),
            failed: BTreeMap::new(),
            globals: BTreeSet::new(),
            signal_cursor: 0,
            failed_starts: BTreeSet::new(),
            retry_starts: BTreeSet::new(),
            pending_start: BTreeSet::new(),
            filter: None,
            compat: Compat::default(),
            overlay: None,
            tick_errors: Vec::new(),
            watcher: None,
            epoch,
            deadline,
            budget: DEFAULT_TICK_BUDGET,
            memory_limit,
            reloads: 0,
            debug,
            debug_files: BTreeSet::new(),
            paused: None,
            resume: false,
            logs: ScriptLogs::default(),
            tracing: false,
            last_trace: BTreeMap::new(),
            trace_tick: 0,
            line_ticks: BTreeMap::new(),
            bytecode: BytecodeCache::new(),
            profiler: ScriptProfiler::default(),
            native: true,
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

    /// Ajoute le dossier des scripts du projet qui n'appartiennent à aucune ressource
    /// (`assets/scripts`) : [`Self::root`] est alors celui des ressources, et le filtre des
    /// ressources ne s'applique qu'à lui. À appeler avant [`Self::watch`].
    pub fn set_loose_folder(&mut self, folder: impl Into<PathBuf>) {
        self.loose = Some(folder.into());
    }

    /// Dossier des scripts hors ressources ([`Self::set_loose_folder`]).
    #[must_use]
    pub fn loose_folder(&self) -> Option<&Path> {
        self.loose.as_deref()
    }

    /// Dossier où se trouve (ou s'écrirait) le script `name` : une ressource garde les siens,
    /// tout autre script est dans le dossier des scripts libres s'il y en a un.
    #[must_use]
    pub fn folder_of(&self, name: &str) -> &Path {
        let Some(loose) = &self.loose else {
            return &self.root;
        };
        let of_resource = name
            .split_once('/')
            .is_some_and(|(first, _)| self.root.join(first).is_dir());
        if self.root.join(name).is_file() || (of_resource && !loose.join(name).is_file()) {
            &self.root
        } else {
            loose
        }
    }

    /// Phase 157 : remplace la table des fonctions dépassées (tests d'une version à venir).
    pub fn set_replacements(&mut self, table: se_compat::Replacements, engine: se_compat::Version) {
        self.compat = Compat::new(table, engine);
    }

    /// Phase 157 : fonctions que les scripts peuvent appeler (`module.fonction`), triées,
    /// extensions du jeu comprises et anciennes écritures exclues.
    ///
    /// # Errors
    /// [`ScriptError::Lua`] si l'API ne peut pas être construite.
    pub fn api_names(&self, world: &mut se_ecs::world::World) -> Result<Vec<String>, ScriptError> {
        let mut logs = ScriptLogs::default();
        let compat = Compat::new(
            se_compat::Replacements::default(),
            se_compat::engine_version(),
        );
        let ctx = ApiContext {
            world: std::cell::RefCell::new(world),
            registry: &self.registry,
            logs: std::cell::RefCell::new(&mut logs),
            current: std::cell::RefCell::new(String::new()),
            entity: std::cell::Cell::new(None),
            has_function: &|_, _| Ok(()),
            compat: &compat,
        };
        let mut names = with_api(
            &self.lua,
            &self.api,
            &ctx,
            || -> mlua::Result<Vec<String>> {
                let mut names = Vec::new();
                for pair in self.api.pairs::<String, mlua::Value>() {
                    let (module, value) = pair?;
                    match value {
                        mlua::Value::Table(table) => {
                            for pair in table.pairs::<mlua::Value, mlua::Value>() {
                                if let (mlua::Value::String(name), mlua::Value::Function(_)) = pair?
                                {
                                    names.push(format!("{module}.{}", name.to_string_lossy()));
                                }
                            }
                        }
                        mlua::Value::Function(_) if module != DBG_FN => names.push(module),
                        _ => {}
                    }
                }
                Ok(names)
            },
        )??;
        names.sort();
        Ok(names)
    }

    /// Change le temps maximal d'un appel de script.
    pub fn set_budget(&mut self, budget: Duration) {
        self.budget = budget;
    }

    /// Change la mémoire maximale de la machine Luau, en octets (`0` = sans limite).
    ///
    /// # Errors
    /// Limite refusée par Luau (plus basse que la mémoire déjà utilisée).
    pub fn set_memory_limit(&mut self, bytes: usize) -> Result<(), ScriptError> {
        self.lua.set_memory_limit(bytes)?;
        self.memory_limit = bytes;
        Ok(())
    }

    /// Mémoire utilisée par la machine Luau, en octets.
    #[must_use]
    pub fn used_memory(&self) -> usize {
        self.lua.used_memory()
    }

    /// Active le rechargement à chaud : surveille le dossier des scripts.
    ///
    /// # Errors
    /// [`ScriptError::Watch`] si le dossier ne peut pas être surveillé.
    pub fn watch(&mut self) -> Result<(), ScriptError> {
        self.watcher = Some(ScriptWatcher::new(
            std::iter::once(self.root.as_path()).chain(self.loose.as_deref()),
        )?);
        Ok(())
    }

    /// Installe un filtre consulté avant chaque chargement : un script refusé n'est ni lu ni
    /// exécuté ([`ScriptError::Denied`]). Sert aux ressources (côté serveur / client,
    /// ressources arrêtées).
    pub fn set_load_filter(&mut self, filter: LoadFilter) {
        self.filter = Some(filter);
    }

    /// Donne une graine à `math.random` : les mêmes tirages à chaque relecture d'une partie.
    pub fn seed_random(&self, seed: u64) {
        let seeded = self
            .lua
            .globals()
            .get::<Table>("math")
            .and_then(|math| math.get::<Function>("randomseed"))
            .and_then(|f| f.call::<()>(seed & 0xffff_ffff));
        // `math` est toujours présent : rien d'autre à faire si l'appel échoue.
        let _ = seeded;
    }

    /// Phase 87 : erreurs d'exécution (script, message avec ligne) depuis le dernier appel,
    /// y compris celles qui se répètent à chaque tick (le journal ne les note qu'une fois).
    pub fn take_tick_errors(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.tick_errors)
    }

    /// Phase 87 : donne à certains scripts une API à eux (mods : permissions, exports, bus
    /// d'événements). Appliqué aux prochains chargements.
    pub fn set_env_overlay(&mut self, overlay: EnvOverlay) {
        self.overlay = Some(overlay);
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
        self.profiler.forget(name);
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

    /// Active ou coupe la compilation native de Luau pour les prochains chargements
    /// (les scripts déjà chargés gardent leur mode jusqu'à leur rechargement).
    pub fn set_native(&mut self, on: bool) {
        self.native = on;
    }

    #[allow(clippy::unused_self)]
    fn apply_native(&self, on: bool) {
        #[cfg(all(feature = "luau-native", not(target_arch = "wasm32")))]
        self.lua.enable_jit(on);
        #[cfg(not(all(feature = "luau-native", not(target_arch = "wasm32"))))]
        let _ = on;
    }

    /// `true` si les scripts sont compilés en code machine (fonctionnalité `luau-native`
    /// et processeur pris en charge : x86-64 ou ARM64).
    #[must_use]
    pub fn native_enabled(&self) -> bool {
        self.native
            && cfg!(all(feature = "luau-native", not(target_arch = "wasm32")))
            && cfg!(any(target_arch = "x86_64", target_arch = "aarch64"))
    }

    /// Range aussi le bytecode compilé dans `dir` (dossier de cache du moteur, jamais un
    /// dossier de mod : Luau ne vérifie pas le bytecode qu'il charge).
    pub fn set_bytecode_cache_dir(&mut self, dir: Option<PathBuf>) {
        self.bytecode.set_dir(dir);
    }

    /// Compteurs du cache de bytecode.
    #[must_use]
    pub fn bytecode_stats(&self) -> BytecodeStats {
        self.bytecode.stats()
    }

    /// Compile d'avance les scripts nommés (sans les exécuter) pour remplir le cache de
    /// bytecode : un chargement ou un `restart` ultérieur n'aura plus rien à compiler.
    /// Renvoie le nombre de scripts compilés ; les erreurs sont listées sans arrêter les autres.
    pub fn precompile<'a>(
        &mut self,
        names: impl IntoIterator<Item = &'a str>,
    ) -> (usize, Vec<ScriptError>) {
        let options = CompileOptions::default();
        let mut ok = 0;
        let mut errors = Vec::new();
        for name in names {
            let path = self.script_file(name);
            match std::fs::read_to_string(&path) {
                Ok(source) => match self.bytecode.get_or_compile(&source, options) {
                    Ok(_) => ok += 1,
                    Err(e) => errors.push(ScriptError::Lua(format!(
                        "{name} : {}",
                        clean_lua_error(&e)
                    ))),
                },
                Err(e) => errors.push(ScriptError::Io {
                    path: path.display().to_string(),
                    message: e.to_string(),
                }),
            }
        }
        (ok, errors)
    }

    /// Budgets de temps des scripts (mesure et avertissements, jamais de saut d'appel).
    pub fn set_script_budget(&mut self, budget: ScriptBudget) {
        self.profiler.set_budget(budget);
    }

    /// Budgets de temps des scripts.
    #[must_use]
    pub fn script_budget(&self) -> ScriptBudget {
        self.profiler.budget()
    }

    /// Rapport de temps par script (outil MCP `script_budget`, éditeur, banc).
    #[must_use]
    pub fn script_report(&self) -> ScriptReport {
        self.profiler.report(self.native_enabled())
    }

    /// Remet à zéro les mesures des scripts.
    pub fn reset_script_report(&mut self) {
        self.profiler.reset();
    }

    fn arm(&self) {
        #[allow(clippy::cast_possible_truncation)]
        let limit = (self.epoch.elapsed() + self.budget * START_BUDGET_FACTOR).as_nanos() as u64;
        self.deadline.store(limit, Ordering::Relaxed);
    }

    fn disarm(&self) {
        self.deadline.store(0, Ordering::Relaxed);
        // Après un appel qui a beaucoup alloué (ou heurté la limite de mémoire), on récupère
        // tout de suite la mémoire des tables devenues inaccessibles : les scripts suivants
        // ne doivent pas payer pour celui qui a échoué.
        if self.memory_limit != 0 && self.lua.used_memory() > self.memory_limit / 2 {
            let _ = self.lua.gc_collect();
        }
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
        self.compat.forget(name);
        let env = self.lua.create_table()?;
        let meta = self.lua.create_table()?;
        let view = match &self.overlay {
            Some(overlay) => {
                overlay(&self.lua, name, &self.api)?.unwrap_or_else(|| self.api.clone())
            }
            None => self.api.clone(),
        };
        meta.set("__index", view)?;
        env.set_metatable(Some(meta))?;
        let instrumented = self.debug_files.contains(name);
        let code = if instrumented {
            let index = self.debug_state().file_index(name);
            instrument(&source, index).source
        } else {
            source.clone()
        };
        // Phase 102 : bytecode optimisé (niveau 2) pris dans le cache, compilation native
        // de Luau si disponible. Les scripts instrumentés (débogueur) ou tracés (couverture)
        // restent interprétés au niveau 1 : leurs lignes doivent correspondre au texte.
        let plain = !instrumented && !self.tracing;
        let options = CompileOptions {
            optimization: if plain { OPTIMIZATION_LEVEL } else { 1 },
            coverage: if self.tracing { 2 } else { 0 },
        };
        let bytecode = if instrumented {
            None
        } else {
            // Erreur de syntaxe : on retombe sur le chargement du texte, qui nomme le fichier.
            self.bytecode.get_or_compile(&code, options).ok()
        };
        self.apply_native(plain && self.native);
        self.arm();
        let chunk = match &bytecode {
            Some(b) => self.lua.load(&b[..]),
            None => self.lua.load(&code).set_compiler(
                mlua::chunk::Compiler::new()
                    .set_optimization_level(options.optimization)
                    .set_coverage_level(options.coverage),
            ),
        };
        let result = chunk
            .set_name(format!("={name}"))
            .set_environment(env.clone())
            .into_function()
            .and_then(|f| f.call::<mlua::Value>(()).map(|out| (f, out)));
        self.apply_native(self.native);
        self.disarm();
        crate::print::collect(&self.lua, &mut self.logs);
        let (main, returned) = result.map_err(|e| loading_error(&e))?;
        let on_tick: Option<Function> = env.raw_get("on_tick")?;
        let on_start: Option<Function> = env.raw_get("on_start")?;
        let mut handlers = BTreeMap::new();
        for event in API_EVENTS {
            if let Some(f) = env.raw_get::<Option<Function>>(event.name)? {
                handlers.insert(event.name, f);
            }
        }
        self.warn_never_called(name, &source, &env, &returned);
        env.set_readonly(true);
        // Phase 102 : environnement gelé → `safeenv` : appels directs des fonctions intégrées
        // (`math.sin`, `string.sub`… sans recherche de nom), `pairs`/`ipairs` rapides. Les
        // tables de l'API changent à chaque tick : l'indicateur n'est posé qu'après le
        // chargement, si bien qu'aucune valeur d'import n'est figée.
        if plain {
            env.set_safeenv(true);
        }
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
                env,
                instrumented,
                on_tick,
                on_start,
                handlers,
                last_error: None,
            },
        );
        self.failed.remove(name);
        Ok(())
    }

    /// Prévient d'une fonction `on_…` que le moteur n'appellera jamais : nom inventé, ou
    /// fonctions rangées dans une table rendue par le script.
    fn warn_never_called(
        &mut self,
        name: &str,
        source: &str,
        env: &mlua::Table,
        returned: &mlua::Value,
    ) {
        let functions = |table: &mlua::Table| -> Vec<String> {
            table
                .pairs::<String, Function>()
                .filter_map(Result::ok)
                .map(|(key, _)| key)
                .filter(|key| key.starts_with("on_"))
                .collect()
        };
        let known: Vec<&str> = API_EVENTS.iter().map(|e| e.name).collect();
        let mut warnings = Vec::new();
        if let mlua::Value::Table(table) = returned
            && let Some(first) = functions(table).into_iter().min()
        {
            warnings.push(format!(
                "« {first} » est dans une table rendue par « return » : le moteur ne l'appelle \
                 pas. Écrire « function {first}(self) … end » directement dans le script"
            ));
        }
        let mut unknown = functions(env);
        // Un nom utilisé ailleurs dans le script est appelé par lui (message, minuteur…).
        unknown.retain(|f| !known.contains(&f.as_str()) && source.matches(f.as_str()).count() == 1);
        unknown.sort();
        for function in unknown {
            warnings.push(format!(
                "« {function} » n'est pas un événement du moteur : il ne l'appellera jamais. \
                 Événements : {}",
                known.join(", ")
            ));
        }
        for warning in warnings {
            self.logs.push(LogLevel::Warn, name, None, warning);
        }
    }

    /// (Re)charge le script `name` depuis le disque. En cas d'erreur, l'ancienne version
    /// reste active et l'erreur est notée dans [`Self::logs`].
    ///
    /// # Errors
    /// [`ScriptError::Io`] ou [`ScriptError::Lua`] (fichier + ligne).
    pub fn reload(&mut self, name: &str) -> Result<(), ScriptError> {
        if let Some(filter) = &self.filter
            && self.folder_of(name) == self.root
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
        let path = self.script_file(name);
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
                let retry_starts = &mut self.retry_starts;
                self.failed_starts.retain(|(id, script)| {
                    let fixed = script == name;
                    if fixed {
                        retry_starts.insert((*id, script.clone()));
                    }
                    !fixed
                });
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
        let folders: Vec<PathBuf> = std::iter::once(&self.root)
            .chain(&self.loose)
            .map(|folder| folder.canonicalize().unwrap_or_else(|_| folder.clone()))
            .collect();
        let mut reloaded = Vec::new();
        for path in changed {
            let path = path.canonicalize().unwrap_or(path);
            let Some(rel) = folders.iter().find_map(|f| path.strip_prefix(f).ok()) else {
                continue;
            };
            let short = rel.to_string_lossy().replace('\\', "/");
            let long = format!("{SCRIPTS_PREFIX}{short}");
            for name in [short, long] {
                if !self.scripts.contains_key(&name) && !self.failed.contains_key(&name) {
                    continue; // script pas (encore) utilisé
                }
                // Un éditeur peut signaler plusieurs événements : on ne recharge que si le
                // texte a vraiment changé.
                let unchanged = std::fs::read_to_string(&path)
                    .ok()
                    .is_some_and(|s| self.scripts.get(&name).is_some_and(|l| l.source == s));
                if !unchanged && self.reload(&name).is_ok() {
                    reloaded.push(name);
                }
            }
        }
        reloaded
    }

    /// Un tick de scripts : rechargements en attente, `on_start`, événements et messages
    /// reçus, minuteries qui sonnent, puis `on_tick(self, dt)` de chaque entité portant un
    /// [`Script`], par ordre d'ID (déterministe). Renvoie le nombre
    /// d'appels réussis. Les erreurs vont dans [`Self::logs`] sans arrêter les autres scripts.
    pub fn run_tick(&mut self, world: &mut World, dt: f32) -> usize {
        let ok = self.run_tick_inner(world, dt);
        for (name, us) in self.profiler.end_tick() {
            let budget = self.profiler.budget().per_script.as_secs_f64() * 1e6;
            self.logs.push(
                LogLevel::Warn,
                &name,
                None,
                format!(
                    "script lent : {us:.0} µs ce tick pour un budget de {budget:.0} µs \
                     (voir le rapport script_budget)"
                ),
            );
        }
        if let Some(mut detail) = world.get_resource_mut::<se_detail::Detail>() {
            detail.announce(se_detail::Other {
                name: "scripts",
                label: "scripts",
                ms: self.profiler.last_tick_ms(),
                eased: None,
            });
        }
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
        if let Some(paused) = self.paused.take() {
            if !std::mem::take(&mut self.resume) {
                // Script figé au point d'arrêt : aucun script ne tourne.
                self.paused = Some(paused);
                return 0;
            }
            let mut queue = vec![Pending::Resume(
                paused.kind,
                paused.info.file,
                paused.thread,
            )];
            queue.extend(paused.remaining);
            return self.execute(world, dt, queue);
        }
        self.resume = false;
        assign_ids(world, &self.registry);
        update_zones(world, &self.registry);
        let mut query = world.query::<(&EntityId, &Script)>();
        let mut targets: Vec<(EntityId, String)> = query
            .iter(world)
            .flat_map(|(id, s)| s.paths().map(|p| (*id, p.to_owned())))
            .collect();
        // Tri stable : les scripts d'un même objet gardent leur ordre.
        targets.sort_by_key(|t| t.0);
        for (_, path) in &targets {
            if !self.scripts.contains_key(path) && !self.failed.contains_key(path) {
                let _ = self.reload(path);
            }
        }
        // Ordre d'un tick : démarrages, événements et messages, minuteries, puis `on_tick`.
        let mut calls: Vec<Pending> = Vec::new();
        let starts = std::mem::take(&mut self.pending_start);
        for name in &starts {
            let start = self.scripts.get(name).and_then(|l| l.on_start.clone());
            if let Some(f) = start {
                calls.push(Pending::Fresh(CallKind::Start, name.clone(), f));
            }
        }
        self.queue_entity_starts(world, &targets, &mut calls);
        self.queue_signals(world, &targets, &mut calls);
        // Menu de pause : les boutons répondent encore, le temps du jeu est arrêté.
        if se_core::GamePaused::is_on(world) {
            return if calls.is_empty() {
                0
            } else {
                self.execute(world, dt, calls)
            };
        }
        self.queue_timers(world, dt, &mut calls);
        for name in &self.globals {
            if let Some(f) = self.scripts.get(name).and_then(|l| l.on_tick.clone()) {
                calls.push(Pending::Fresh(CallKind::Global, name.clone(), f));
            }
        }
        calls.extend(targets.into_iter().filter_map(|(id, path)| {
            let f = self.scripts.get(&path)?.on_tick.clone()?;
            Some(Pending::Fresh(CallKind::Entity(id), path, f))
        }));
        if calls.is_empty() {
            return 0;
        }
        self.execute(world, dt, calls)
    }

    /// `on_start(self)` des entités nouvelles, ou qui ont changé de script. Le démarrage est
    /// noté dans l'ECS : un rechargement du script ne le rejoue pas.
    fn queue_entity_starts(
        &mut self,
        world: &mut World,
        targets: &[(EntityId, String)],
        calls: &mut Vec<Pending>,
    ) {
        for (id, path) in targets {
            let Some(f) = self.scripts.get(path).and_then(|l| l.on_start.clone()) else {
                continue;
            };
            let Ok(e) = entity_by_id(world, *id) else {
                continue;
            };
            let retry = self.retry_starts.remove(&(*id, path.clone()));
            let first = world.get::<Script>(e).is_some_and(|s| s.path == *path);
            let started = world.get::<ScriptState>(e).is_some_and(|s| {
                if first {
                    s.script == *path
                } else {
                    s.others.contains_key(path)
                }
            });
            if started && !retry {
                continue;
            }
            if !started {
                let mut state = world.get::<ScriptState>(e).cloned().unwrap_or_default();
                let all: Vec<&str> = targets
                    .iter()
                    .skip(targets.partition_point(|t| t.0 < *id))
                    .take_while(|t| t.0 == *id)
                    .map(|t| t.1.as_str())
                    .collect();
                state.begin(path, &all);
                world.entity_mut(e).insert(state);
            }
            calls.push(Pending::Fresh(CallKind::EntityStart(*id), path.clone(), f));
        }
    }

    /// Distribue les signaux déposés depuis le dernier tick (contacts, zones, clics, joueurs,
    /// messages) aux scripts qui les attendent.
    fn queue_signals(
        &mut self,
        world: &mut World,
        targets: &[(EntityId, String)],
        calls: &mut Vec<Pending>,
    ) {
        let (signals, lost) = {
            let queue = world.get_resource_or_insert_with(Signals::default);
            let (new, lost) = queue.since(self.signal_cursor);
            let signals: Vec<Signal> = new.cloned().collect();
            self.signal_cursor = queue.last_seq();
            (signals, lost)
        };
        if lost > 0 {
            self.logs.push(
                LogLevel::Warn,
                "<moteur>",
                None,
                format!("{lost} événement(s) perdu(s) : trop d'événements en un seul tick"),
            );
        }
        if signals.is_empty() {
            return;
        }
        // Abonnés par message : scripts globaux d'abord, puis entités par ID.
        let mut subscribers: BTreeMap<String, Vec<(Option<EntityId>, String, String)>> =
            BTreeMap::new();
        if signals.iter().any(|s| matches!(s, Signal::Message { .. })) {
            let mut add = |id: Option<EntityId>, state: &ScriptState| {
                for sub in &state.subscriptions {
                    subscribers.entry(sub.message.clone()).or_default().push((
                        id,
                        state.script.clone(),
                        sub.function.clone(),
                    ));
                }
            };
            if let Some(states) = world.get_resource::<GlobalScriptStates>() {
                for (name, state) in &states.0 {
                    if self.globals.contains(name) {
                        add(None, state);
                    }
                }
            }
            for (id, path) in targets {
                if self.scripts.contains_key(path)
                    && let Ok(e) = entity_by_id(world, *id)
                    && let Some(state) = world.get::<ScriptState>(e).and_then(|s| s.of(path))
                {
                    add(Some(*id), state);
                }
            }
        }
        for signal in signals {
            match signal {
                Signal::Contact { a, b, started } => {
                    let name = if started {
                        "on_contact"
                    } else {
                        "on_contact_end"
                    };
                    self.queue_global_event(name, &[EventArg::Id(a), EventArg::Id(b)], calls);
                    self.queue_entity_event(targets, a, name, vec![EventArg::Id(b)], calls);
                    self.queue_entity_event(targets, b, name, vec![EventArg::Id(a)], calls);
                }
                Signal::Zone {
                    zone,
                    other,
                    entered,
                } => {
                    let name = if entered { "on_enter" } else { "on_exit" };
                    self.queue_global_event(
                        name,
                        &[EventArg::Id(zone), EventArg::Id(other)],
                        calls,
                    );
                    self.queue_entity_event(targets, zone, name, vec![EventArg::Id(other)], calls);
                }
                Signal::Click { target, button, by } => {
                    let rest = vec![EventArg::Text(button), EventArg::id_or_nil(by)];
                    let mut all = vec![EventArg::Id(target)];
                    all.extend(rest.iter().cloned());
                    self.queue_global_event("on_click", &all, calls);
                    self.queue_entity_event(targets, target, "on_click", rest, calls);
                }
                Signal::Player {
                    player,
                    name,
                    joined,
                } => {
                    let handler = if joined {
                        "on_player_join"
                    } else {
                        "on_player_leave"
                    };
                    let args = vec![EventArg::Id(player), EventArg::Text(name)];
                    self.queue_event_for_all(targets, handler, &args, calls);
                }
                Signal::Arrive { entity, reached } => {
                    let done = EventArg::Json(reached.into());
                    let all = [EventArg::Id(entity), done.clone()];
                    self.queue_global_event("on_arrive", &all, calls);
                    self.queue_entity_event(targets, entity, "on_arrive", vec![done], calls);
                }
                Signal::Served { queue, entity } => {
                    let all = [EventArg::Id(queue), EventArg::Id(entity)];
                    self.queue_global_event("on_served", &all, calls);
                    self.queue_entity_event(
                        targets,
                        queue,
                        "on_served",
                        vec![EventArg::Id(entity)],
                        calls,
                    );
                }
                Signal::Burst {
                    entity,
                    kind,
                    position,
                    energy,
                } => {
                    let rest = vec![
                        EventArg::Text(kind),
                        EventArg::Json(serde_json::json!(position)),
                        EventArg::Json(serde_json::json!(energy)),
                    ];
                    let mut all = vec![EventArg::Id(entity)];
                    all.extend(rest.iter().cloned());
                    self.queue_global_event("on_burst", &all, calls);
                    self.queue_entity_event(targets, entity, "on_burst", rest, calls);
                }
                Signal::Sense {
                    entity,
                    event,
                    other,
                    kind,
                    position,
                } => {
                    let position = EventArg::Json(serde_json::json!(position));
                    let (name, rest) = match event {
                        SenseEvent::See => ("on_see", vec![EventArg::id_or_nil(other)]),
                        SenseEvent::Lose => ("on_lose", vec![EventArg::id_or_nil(other), position]),
                        SenseEvent::Hear => (
                            "on_hear",
                            vec![EventArg::Text(kind), position, EventArg::id_or_nil(other)],
                        ),
                        SenseEvent::GiveUp => ("on_give_up", Vec::new()),
                    };
                    let mut all = vec![EventArg::Id(entity)];
                    all.extend(rest.iter().cloned());
                    self.queue_global_event(name, &all, calls);
                    self.queue_entity_event(targets, entity, name, rest, calls);
                }
                Signal::Anim {
                    entity,
                    name,
                    clip,
                    data,
                } => {
                    let rest = vec![
                        EventArg::Text(name),
                        EventArg::Json(data),
                        EventArg::Text(clip),
                    ];
                    let mut all = vec![EventArg::Id(entity)];
                    all.extend(rest.iter().cloned());
                    self.queue_global_event("on_anim_event", &all, calls);
                    self.queue_entity_event(targets, entity, "on_anim_event", rest, calls);
                }
                Signal::Fire {
                    entity,
                    burning,
                    position,
                    ..
                } => {
                    let rest = vec![
                        EventArg::Json(burning.into()),
                        EventArg::Json(serde_json::json!(position)),
                    ];
                    let mut all = vec![EventArg::Id(entity)];
                    all.extend(rest.iter().cloned());
                    self.queue_global_event("on_fire", &all, calls);
                    self.queue_entity_event(targets, entity, "on_fire", rest, calls);
                }
                Signal::Power { entity, on, fault } => {
                    let rest = vec![
                        EventArg::Json(on.into()),
                        EventArg::Json(fault.map_or(serde_json::Value::Null, |f| f.label().into())),
                    ];
                    let mut all = vec![EventArg::Id(entity)];
                    all.extend(rest.iter().cloned());
                    self.queue_global_event("on_power", &all, calls);
                    self.queue_entity_event(targets, entity, "on_power", rest, calls);
                }
                Signal::Break {
                    entity,
                    by,
                    pieces,
                    position,
                    energy,
                } => {
                    let rest = vec![
                        EventArg::id_or_nil(by),
                        EventArg::Json(pieces.into()),
                        EventArg::Json(serde_json::json!(position)),
                        EventArg::Json(energy.into()),
                    ];
                    let mut all = vec![EventArg::Id(entity)];
                    all.extend(rest.iter().cloned());
                    self.queue_global_event("on_break", &all, calls);
                    self.queue_entity_event(targets, entity, "on_break", rest, calls);
                }
                Signal::Hurt { target, damage, by } => {
                    let rest = vec![EventArg::Json(damage.into()), EventArg::id_or_nil(by)];
                    let mut all = vec![EventArg::Id(target)];
                    all.extend(rest.iter().cloned());
                    self.queue_global_event("on_hurt", &all, calls);
                    self.queue_entity_event(targets, target, "on_hurt", rest, calls);
                }
                Signal::UiAction { action, screen } => {
                    let args = [EventArg::Text(action), EventArg::Text(screen)];
                    self.queue_event_for_all(targets, "on_ui_action", &args, calls);
                }
                Signal::UiChange { key, value } => {
                    let args = [EventArg::Text(key), EventArg::Json(value)];
                    self.queue_event_for_all(targets, "on_ui_change", &args, calls);
                }
                Signal::Message {
                    name,
                    data,
                    from,
                    to,
                } => {
                    for (id, script, function) in subscribers.get(&name).into_iter().flatten() {
                        if to.is_some() && *id != to {
                            continue;
                        }
                        let args = vec![EventArg::Json(data.clone()), EventArg::id_or_nil(from)];
                        self.queue_named(*id, script, function, args, calls);
                    }
                }
            }
        }
    }

    /// Événement qui ne vise aucune entité : tous les scripts qui l'attendent.
    fn queue_event_for_all(
        &self,
        targets: &[(EntityId, String)],
        name: &str,
        args: &[EventArg],
        calls: &mut Vec<Pending>,
    ) {
        self.queue_global_event(name, args, calls);
        for of_entity in targets.chunk_by(|a, b| a.0 == b.0) {
            self.queue_entity_event(targets, of_entity[0].0, name, args.to_vec(), calls);
        }
    }

    fn queue_global_event(&self, name: &str, args: &[EventArg], calls: &mut Vec<Pending>) {
        for script in &self.globals {
            if let Some(f) = self.scripts.get(script).and_then(|l| l.handlers.get(name)) {
                calls.push(Pending::Fresh(
                    CallKind::Event(None, args.to_vec()),
                    script.clone(),
                    f.clone(),
                ));
            }
        }
    }

    fn queue_entity_event(
        &self,
        targets: &[(EntityId, String)],
        id: EntityId,
        name: &str,
        args: Vec<EventArg>,
        calls: &mut Vec<Pending>,
    ) {
        let first = targets.partition_point(|t| t.0 < id);
        for (_, path) in targets[first..].iter().take_while(|t| t.0 == id) {
            if let Some(f) = self.scripts.get(path).and_then(|l| l.handlers.get(name)) {
                calls.push(Pending::Fresh(
                    CallKind::Event(Some(id), args.clone()),
                    path.clone(),
                    f.clone(),
                ));
            }
        }
    }

    /// Appelle la fonction `function` de `script`, désignée par un abonnement ou une
    /// minuterie ; erreur lisible si elle a disparu depuis (script modifié).
    fn queue_named(
        &mut self,
        id: Option<EntityId>,
        script: &str,
        function: &str,
        args: Vec<EventArg>,
        calls: &mut Vec<Pending>,
    ) {
        let found = self.scripts.get(script).and_then(|l| l.function(function));
        match found {
            Some(f) => calls.push(Pending::Fresh(
                CallKind::Event(id, args),
                script.to_owned(),
                f,
            )),
            None => {
                if let Err(e) = find_function(&self.scripts, script, function)
                    && let Some(l) = self.scripts.get_mut(script)
                    && l.last_error.as_ref() != Some(&e)
                {
                    self.logs.push(LogLevel::Error, script, None, e.clone());
                    l.last_error = Some(e);
                }
            }
        }
    }

    /// Fait avancer les minuteries des scripts de cet hôte et prépare celles qui sonnent.
    fn queue_timers(&mut self, world: &mut World, dt: f32, calls: &mut Vec<Pending>) {
        let dt = f64::from(dt);
        let mut due: Vec<(Option<EntityId>, String, String, serde_json::Value)> = Vec::new();
        if let Some(mut states) = world.get_resource_mut::<GlobalScriptStates>() {
            for (name, state) in &mut states.0 {
                if self.globals.contains(name) {
                    for (function, data) in state.advance(dt) {
                        due.push((None, name.clone(), function, data));
                    }
                }
            }
        }
        let mut rings: Vec<(EntityId, String, String, serde_json::Value)> = Vec::new();
        let mut query = world.query::<(&EntityId, &Script, &mut ScriptState)>();
        for (id, script, mut state) in query.iter_mut(world) {
            if state.timers.is_empty() && state.others.is_empty() {
                continue;
            }
            // Le compte à rebours n'est pas un « changement » : ni réplication ni resynchro.
            let state = state.bypass_change_detection();
            for path in script.paths() {
                if let Some(state) = state.of_mut(path)
                    && !state.timers.is_empty()
                    && self.scripts.contains_key(path)
                {
                    for (function, data) in state.advance(dt) {
                        rings.push((*id, path.to_owned(), function, data));
                    }
                }
            }
        }
        // Tri stable : par entité, puis ordre de création des minuteries.
        rings.sort_by_key(|r| r.0);
        due.extend(rings.into_iter().map(|(id, s, f, d)| (Some(id), s, f, d)));
        for (id, script, function, data) in due {
            let args = vec![EventArg::Json(data)];
            self.queue_named(id, &script, &function, args, calls);
        }
    }

    /// Exécute une file d'appels ; s'arrête au premier point d'arrêt atteint (le reste de la
    /// file est gardé pour la reprise).
    #[allow(clippy::too_many_lines)]
    fn execute(&mut self, world: &mut World, dt: f32, calls: Vec<Pending>) -> usize {
        let mut logs = std::mem::take(&mut self.logs);
        let mut errors: Vec<(String, String)> = Vec::new();
        let mut failed_starts: Vec<(EntityId, String)> = Vec::new();
        let mut ok = 0;
        let mut paused: Option<Paused> = None;
        {
            let scripts = &self.scripts;
            let has_function = |script: &str, name: &str| find_function(scripts, script, name);
            let ctx = ApiContext {
                world: std::cell::RefCell::new(world),
                registry: &self.registry,
                logs: std::cell::RefCell::new(&mut logs),
                current: std::cell::RefCell::new(String::new()),
                entity: std::cell::Cell::new(None),
                has_function: &has_function,
                compat: &self.compat,
            };
            let epoch = self.epoch;
            let budget = self.budget;
            let deadline = &self.deadline;
            let lua = &self.lua;
            let debug_files = &self.debug_files;
            let debug = &self.debug;
            let profiler = &mut self.profiler;
            let result = with_api(&self.lua, &self.api, &ctx, || {
                let mut queue = calls.into_iter();
                while let Some(call) = queue.next() {
                    // Entité supprimée plus tôt dans le même tick : plus rien à exécuter.
                    if let Pending::Fresh(CallKind::Entity(id), ..) = &call
                        && entity_by_id(&mut ctx.world.borrow_mut(), *id).is_err()
                    {
                        continue;
                    }
                    let budget = match &call {
                        Pending::Fresh(CallKind::Start | CallKind::EntityStart(_), ..)
                        | Pending::Resume(CallKind::Start | CallKind::EntityStart(_), ..) => {
                            budget * START_BUDGET_FACTOR
                        }
                        _ => budget,
                    };
                    #[allow(clippy::cast_possible_truncation)]
                    deadline.store(
                        (epoch.elapsed() + budget).as_nanos() as u64,
                        Ordering::Relaxed,
                    );
                    let started = Instant::now();
                    // Appel direct, ou dans une coroutine pour un script en mode débogage.
                    let (kind, path, call) = match call {
                        Pending::Fresh(kind, path, f) => (kind, path, Ok(f)),
                        Pending::Resume(kind, path, thread) => (kind, path, Err(thread)),
                    };
                    ctx.entity.set(kind.entity());
                    ctx.current.replace(path.clone());
                    // Entité supprimée plus tôt dans le tick : son événement n'a plus de sens.
                    if let (CallKind::Event(Some(id), _), Ok(_)) = (&kind, &call)
                        && entity_by_id(&mut ctx.world.borrow_mut(), *id).is_err()
                    {
                        continue;
                    }
                    let outcome = match call {
                        Ok(f) if !debug_files.contains(&path) => match &kind {
                            // Appel le plus fréquent : sans liste d'arguments intermédiaire.
                            CallKind::Entity(id) => f.call::<()>((id.0, dt)),
                            other => other.args(lua, dt).and_then(|a| f.call::<()>(a)),
                        }
                        .map(|()| None),
                        Ok(f) => lua.create_thread(f).and_then(|thread| {
                            let values = thread.resume::<MultiValue>(kind.args(lua, dt)?)?;
                            Ok(yielded(thread, values))
                        }),
                        Err(thread) => thread
                            .resume::<MultiValue>(())
                            .map(|values| yielded(thread, values)),
                    };
                    profiler.record(&path, started.elapsed());
                    match outcome {
                        Ok(None) => ok += 1,
                        Ok(Some((thread, stack))) => {
                            let line = stack.first().map_or(0, |f| f.line);
                            let reason = debug
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .last_reason;
                            paused = Some(Paused {
                                info: DebugPause {
                                    file: path,
                                    line,
                                    reason,
                                    entity: kind.entity(),
                                    stack,
                                },
                                thread,
                                kind,
                                remaining: queue.collect(),
                            });
                            break;
                        }
                        Err(e) => {
                            if let CallKind::EntityStart(id) = kind {
                                failed_starts.push((id, path.clone()));
                            }
                            errors.push((path, clean_lua_error(&e)));
                        }
                    }
                }
                deadline.store(0, Ordering::Relaxed);
            });
            if let Err(e) = result {
                errors.push(("<moteur>".to_owned(), clean_lua_error(&e)));
            }
        }
        crate::print::collect(&self.lua, &mut logs);
        self.failed_starts.extend(failed_starts);
        for (path, message) in errors {
            let message = self.missing_function(readonly_hint(message));
            self.tick_errors.push((path.clone(), message.clone()));
            let entry = self.scripts.get_mut(&path);
            let repeated = entry
                .as_ref()
                .is_some_and(|l| l.last_error.as_deref() == Some(message.as_str()));
            if !repeated {
                let source = entry.as_ref().map_or("", |l| l.source.as_str());
                logs.push_lua_error(&path, &name_the_culprit(world, source, message.clone()));
            }
            if let Some(l) = entry {
                l.last_error = Some(message);
            }
        }
        if let Some(p) = &paused {
            let what = if p.info.reason == "step" {
                "pas à pas"
            } else {
                "point d'arrêt"
            };
            logs.push(
                LogLevel::Info,
                &p.info.file,
                Some(p.info.line),
                format!("{what} : script arrêté (continue ou step pour reprendre)"),
            );
        }
        self.paused = paused;
        self.logs = logs;
        ok
    }

    fn debug_state(&self) -> std::sync::MutexGuard<'_, DebugState> {
        self.debug.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fichier du script `name`. Un chemin écrit depuis les assets, comme ceux des modèles
    /// (« scripts/porte.luau » au lieu de « porte.luau »), désigne le même fichier.
    fn script_file(&self, name: &str) -> PathBuf {
        let path = se_core::asset_path(self.folder_of(name), name);
        if let Some(short) = name.strip_prefix(SCRIPTS_PREFIX)
            && !path.exists()
        {
            let folder = self.folder_of(short);
            if folder.file_name().is_some_and(|n| n == "scripts") {
                return se_core::asset_path(folder, short);
            }
        }
        path
    }

    fn read_source(&self, name: &str) -> Result<String, ScriptError> {
        if let Some(loaded) = self.scripts.get(name) {
            return Ok(loaded.source.clone());
        }
        let path = self.script_file(name);
        std::fs::read_to_string(&path).map_err(|e| ScriptError::Io {
            path: path.display().to_string(),
            message: e.to_string(),
        })
    }

    /// Lignes de `name` où un point d'arrêt est possible (débogueur).
    ///
    /// # Errors
    /// [`ScriptError::Io`] si le script est illisible.
    pub fn breakable_lines(&self, name: &str) -> Result<Vec<u32>, ScriptError> {
        Ok(crate::debug::breakable_lines(&self.read_source(name)?)
            .into_iter()
            .collect())
    }

    /// Passe `name` en mode débogage : il est recompilé avec l'instrumentation (sans relancer
    /// `on_start` ; l'état est dans l'ECS, rien n'est perdu).
    fn enable_debug(&mut self, name: &str) -> Result<(), ScriptError> {
        if !self.debug_files.insert(name.to_owned()) {
            return Ok(());
        }
        if let Some(source) = self
            .scripts
            .get(name)
            .filter(|l| !l.instrumented)
            .map(|l| l.source.clone())
        {
            let (on_start_pending, last_error) = (
                self.pending_start.contains(name),
                self.scripts.get(name).and_then(|l| l.last_error.clone()),
            );
            self.compile(name, source)?;
            if let Some(l) = self.scripts.get_mut(name) {
                l.last_error = last_error;
            }
            if on_start_pending {
                self.pending_start.insert(name.to_owned());
            }
        }
        Ok(())
    }

    /// Pose un point d'arrêt à la ligne `line` de `name` (le script passe en mode débogage).
    /// Renvoie la ligne retenue.
    ///
    /// # Errors
    /// [`ScriptError::Debug`] si la ligne n'est pas une instruction (avec les lignes possibles
    /// les plus proches), [`ScriptError::Io`] si le script est illisible.
    pub fn set_breakpoint(&mut self, name: &str, line: u32) -> Result<u32, ScriptError> {
        let lines = crate::debug::breakable_lines(&self.read_source(name)?);
        if !lines.contains(&line) {
            return Err(ScriptError::Debug(format!(
                "« {name} » ligne {line} : pas d'instruction ici (ligne vide, commentaire, \
                 fin de bloc ou suite d'expression) ; lignes possibles les plus proches : {}",
                nearest_lines(&lines, line)
            )));
        }
        self.enable_debug(name)?;
        self.debug_state()
            .breakpoints
            .entry(name.to_owned())
            .or_default()
            .insert(line);
        Ok(line)
    }

    /// Retire un point d'arrêt. Renvoie `true` s'il existait.
    pub fn clear_breakpoint(&mut self, name: &str, line: u32) -> bool {
        let mut state = self.debug_state();
        let removed = state
            .breakpoints
            .get_mut(name)
            .is_some_and(|lines| lines.remove(&line));
        state.breakpoints.retain(|_, lines| !lines.is_empty());
        removed
    }

    /// Retire tous les points d'arrêt (de `name`, ou de tous les scripts). Renvoie le nombre
    /// de points retirés.
    pub fn clear_breakpoints(&mut self, name: Option<&str>) -> usize {
        let mut state = self.debug_state();
        match name {
            Some(name) => state.breakpoints.remove(name).map_or(0, |l| l.len()),
            None => {
                let n = state.breakpoints.values().map(BTreeSet::len).sum();
                state.breakpoints.clear();
                n
            }
        }
    }

    /// Points d'arrêt posés, par script puis ligne.
    #[must_use]
    pub fn breakpoints(&self) -> Vec<(String, u32)> {
        self.debug_state()
            .breakpoints
            .iter()
            .flat_map(|(f, lines)| lines.iter().map(move |l| (f.clone(), *l)))
            .collect()
    }

    /// Où le script est arrêté, s'il l'est.
    #[must_use]
    pub fn paused(&self) -> Option<&DebugPause> {
        self.paused.as_ref().map(|p| &p.info)
    }

    /// `true` si un script est arrêté au débogueur (les scripts ne tournent plus).
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused.is_some()
    }

    /// Reprend l'exécution au prochain tick, jusqu'au prochain point d'arrêt.
    /// Renvoie `false` si aucun script n'était arrêté.
    pub fn debug_continue(&mut self) -> bool {
        self.debug_state().step = false;
        self.resume = self.paused.is_some();
        self.resume
    }

    /// Exécute jusqu'à la prochaine ligne instrumentée (pas à pas, entre dans les fonctions).
    /// Sans script arrêté, s'arrête à la première ligne exécutée d'un script en mode débogage.
    pub fn debug_step(&mut self) -> bool {
        self.debug_state().step = true;
        self.resume = self.paused.is_some();
        true
    }

    /// Évalue une expression Luau dans l'environnement du script arrêté (ou de `name` si
    /// aucun ne l'est), avec l'API du moteur : `entity.get(self_id, "Transform")`, une
    /// constante du script… Les variables locales ne sont pas visibles (limite de Luau).
    ///
    /// # Errors
    /// [`ScriptError::Lua`] (expression invalide), [`ScriptError::NotLoaded`].
    pub fn debug_eval(
        &mut self,
        world: &mut World,
        name: Option<&str>,
        expression: &str,
    ) -> Result<serde_json::Value, ScriptError> {
        let target = match (name, &self.paused) {
            (Some(n), _) => n.to_owned(),
            (None, Some(p)) => p.info.file.clone(),
            (None, None) => {
                return Err(ScriptError::Debug(
                    "aucun script arrêté : précise le script où évaluer l'expression".to_owned(),
                ));
            }
        };
        let env = self
            .scripts
            .get(&target)
            .map(|l| l.env.clone())
            .ok_or_else(|| self.not_loaded(&target))?;
        let self_id = self.paused.as_ref().and_then(|p| p.info.entity);
        let mut logs = std::mem::take(&mut self.logs);
        let result = {
            let scripts = &self.scripts;
            let has_function = |script: &str, name: &str| find_function(scripts, script, name);
            let ctx = ApiContext {
                world: std::cell::RefCell::new(world),
                registry: &self.registry,
                logs: std::cell::RefCell::new(&mut logs),
                current: std::cell::RefCell::new(target.clone()),
                entity: std::cell::Cell::new(self_id),
                has_function: &has_function,
                compat: &self.compat,
            };
            let lua = &self.lua;
            self.arm();
            let result = with_api(
                lua,
                &self.api,
                &ctx,
                || -> mlua::Result<serde_json::Value> {
                    // `self` = entité arrêtée, accessible dans l'expression.
                    let scope = lua.create_table()?;
                    let meta = lua.create_table()?;
                    meta.set("__index", env.clone())?;
                    scope.set_metatable(Some(meta))?;
                    if let Some(id) = self_id {
                        scope.raw_set("self", id.0)?;
                    }
                    let value: mlua::Value = lua
                        .load(format!("return {expression}"))
                        .set_name("=evaluation")
                        .set_environment(scope)
                        .eval()?;
                    crate::convert::lua_to_json(&value, 0)
                },
            );
            self.disarm();
            result.and_then(|r| r)
        };
        self.logs = logs;
        Ok(result?)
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
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    se_core::non_send_scope(world, |world, host: &mut ScriptHost| {
        host.run_tick(world, dt);
    });
}

/// Donne à l'hôte de scripts du monde tous les composants de `registry`. À appeler une fois le
/// moteur monté : ceux enregistrés après la création de l'hôte lui seraient inconnus.
pub fn share_registry(world: &mut World, registry: &ComponentRegistry) {
    if let Some(mut host) = world.get_non_send_mut::<ScriptHost>() {
        host.registry = registry.clone();
    }
}

/// Branche les scripts sur les parties rejouables (phase 111) : actions d'`input.toml` de chaque
/// joueur, volumes et mixage lus par les scripts, signaux (clics, joueurs, interface…),
/// minuteries des scripts globaux et graine de `math.random`.
pub fn add_session_hooks(world: &mut World) {
    use crate::{ScriptActions, ScriptAudio};
    let mut hooks = world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .clone();
    hooks.channel(
        "actions",
        |world| serde_json::to_value(world.get_resource::<ScriptActions>()?).ok(),
        |world, value| {
            let actions: Option<ScriptActions> =
                serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
            match actions {
                Some(actions) => world.insert_resource(actions),
                None => {
                    world.remove_resource::<ScriptActions>();
                }
            }
            Ok(())
        },
    );
    hooks.channel(
        "audio",
        |world| serde_json::to_value(world.get_resource::<ScriptAudio>()?).ok(),
        |world, value| {
            let audio: Option<ScriptAudio> =
                serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
            if let Some(audio) = audio {
                world
                    .get_resource_or_insert_with(ScriptAudio::default)
                    .restore(audio);
            }
            Ok(())
        },
    );
    // Phase 135 : ce que les scripts vont recevoir au début du tick. Le numéro du dernier
    // signal distingue deux ticks qui apportent les mêmes signaux.
    hooks.channel(
        "signals",
        |world| {
            let cursor = world.get_non_send::<ScriptHost>()?.signal_cursor;
            let queue = world.get_resource::<Signals>()?;
            let new: Vec<&Signal> = queue.since(cursor).0.collect();
            (!new.is_empty()).then(|| serde_json::json!([queue.last_seq(), new]))
        },
        |world, value| {
            let recorded: Option<(u64, Vec<Signal>)> =
                serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
            let signals = recorded.map(|(_, s)| s).unwrap_or_default();
            let Some(cursor) = world.get_non_send::<ScriptHost>().map(|h| h.signal_cursor) else {
                return Ok(());
            };
            let cursor = world
                .get_resource_or_insert_with(Signals::default)
                .replace_since(cursor, signals);
            if let Some(mut host) = world.get_non_send_mut::<ScriptHost>() {
                host.signal_cursor = cursor;
            }
            Ok(())
        },
    );
    // Phase 135 : abonnements et minuteries des scripts globaux, sans entité pour les porter.
    hooks.channel(
        "global_scripts",
        |world| {
            let states = world.get_resource::<GlobalScriptStates>()?;
            (!states.0.is_empty())
                .then(|| serde_json::to_value(states).ok())
                .flatten()
        },
        |world, value| {
            let states: Option<GlobalScriptStates> =
                serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
            world.insert_resource(states.unwrap_or_default());
            Ok(())
        },
    );
    hooks.reset("scripts", |world, seed| {
        if let Some(host) = world.get_non_send::<ScriptHost>() {
            host.seed_random(seed);
        }
    });
    world.insert_resource(hooks);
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

/// Après `resume` : `None` si la coroutine est finie, sinon la pile relevée par `__se_dbg`.
fn yielded(thread: Thread, values: MultiValue) -> Option<(Thread, Vec<StackFrame>)> {
    if thread.status() != ThreadStatus::Resumable {
        return None;
    }
    let mut stack = Vec::new();
    if let Some(mlua::Value::Table(frames)) = values.into_iter().next() {
        for frame in frames.sequence_values::<Table>().flatten() {
            let source: String = frame.get(1).unwrap_or_default();
            let line: u32 = frame.get(2).unwrap_or_default();
            let function: String = frame.get(3).unwrap_or_default();
            stack.push(StackFrame {
                source,
                function,
                line,
            });
        }
    }
    Some((thread, stack))
}
