//! Phase 87 (Greffe 2) : les mods en Luau.
//!
//! Les scripts des mods tournent dans la sandbox des ressources (aucun accès fichiers,
//! réseau ou OS), dans un hôte à part : `<id>/server/…`, `<id>/client/…`, `<id>/shared/…`.
//! Chaque mod ne voit que les parties de l'API qu'il a demandées dans `[permissions]` et que
//! le créateur du jeu accorde ; il écrit l'ECS uniquement par l'API (donc par `Command`).
//!
//! API propre aux mods :
//! - `export("nom", fn)` et `exports["auteur.mod"].nom(...)` (façon FiveM) ;
//! - `events.on("auteur.mod:evenement", fn)` et `events.emit("<mon id>:evenement", data)` :
//!   bus à espaces de noms, un mod n'émet que sous son propre id ;
//! - `hooks.on("on_vehicle_spawn", fn)` : hooks ouverts par le créateur, déclenchés par le
//!   jeu ([`ModRuntime::fire_hook`]) ;
//! - `systems.add("nom", fn(dt))` : système du mod, nommé `<id>:nom` ;
//! - `mod.id`, `mod.set(e, "Turbo", v)` / `mod.get(e, "Turbo")` : composants du mod rangés
//!   sous `<id>:Turbo` dans le composant `Data` de l'entité.
//!
//! Sécurité : une erreur nomme le mod, le fichier et la ligne ; un mod est désactivé après
//! [`MAX_CRASHES`] plantages, tout de suite s'il touche une API non autorisée ; un admin peut
//! le couper ([`ModRuntime::disable`], kill switch).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bevy_ecs::world::World;
use mlua::{Lua, Table};
use se_ecs::ComponentRegistry;
use se_script::{LogLevel, ScriptHost, ScriptLogs};
use serde_json::Value;

use crate::ModError;
use crate::manifest::ModSide;
use crate::order::LoadOrder;
use crate::package::ModPackage;
use crate::vfs::RefusedMod;

/// Version de l'API Luau des mods (semver ; `[compat] api` dans `mod.toml`).
pub const MOD_API_VERSION: &str = "1.0.0";
/// Plantages avant désactivation automatique d'un mod.
pub const MAX_CRASHES: u32 = 3;
/// Fonctions dépréciées : (ancienne, nouvelle, version de retrait prévue).
pub const DEPRECATED: &[(&str, &str, &str)] = &[("events.send", "events.emit", "2.0.0")];
/// Dossier caché de l'aiguilleur du bus dans l'hôte des mods.
const BUS_SCRIPT: &str = "~greffe/bus.luau";

/// Tables de l'API → permission qui les ouvre. Ce qui n'est ni ici ni dans
/// [`ALWAYS_ALLOWED`] (services de gameplay : `inventory`, `wallet`…) demande `entities`.
pub const GATED: &[(&str, &str)] = &[
    ("entity", "entities"),
    ("world", "entities"),
    ("ui", "ui"),
    ("audio", "audio"),
    ("input", "input"),
    ("render", "render"),
    ("net", "net_events"),
    ("db", "db"),
    ("hooks", "hooks"),
    ("exports", "exports"),
    ("export", "exports"),
];

/// Toujours disponibles (bibliothèques sûres et API propre aux mods).
pub const ALWAYS_ALLOWED: &[&str] = &[
    "math",
    "string",
    "table",
    "utf8",
    "bit32",
    "buffer",
    "vector",
    "log",
    "i18n",
    "mod",
    "events",
    "systems",
    "print",
    "type",
    "typeof",
    "tostring",
    "tonumber",
    "pairs",
    "ipairs",
    "next",
    "select",
    "error",
    "pcall",
    "xpcall",
    "assert",
    "unpack",
    "setmetatable",
    "getmetatable",
    "rawget",
    "rawset",
    "rawequal",
    "rawlen",
    "os",
    "_VERSION",
    "__se_dbg",
];

/// Aiguilleur : systèmes et hooks des mods, chaque appel protégé et attribué à son mod.
const BUS_SOURCE: &str = r"
function on_tick(dt)
    local bus = __bus
    for _, s in ipairs(bus.systems) do
        if not bus.is_disabled(s.id) then
            local ok, err = pcall(s.fn, dt)
            if not ok then bus.report(s.id, 'système ' .. s.name, tostring(err)) end
        end
    end
    for _, h in ipairs(bus.take_hooks()) do
        for _, f in ipairs(bus.hooks[h.name] or {}) do
            if not bus.is_disabled(f.id) then
                local ok, err = pcall(f.fn, h.args)
                if not ok then bus.report(f.id, 'hook ' .. h.name, tostring(err)) end
            end
        end
    end
end
";

/// Couche d'API d'un mod (arguments : bus, api, id, tables refusées, avertissement).
const PRELUDE: &str = r#"
local bus, api, id, denied = ...
local overlay = {}
local warned = {}
local function deprecated(old, new)
    if not warned[old] then
        warned[old] = true
        bus.warn(id, old .. ' est déprécié : utiliser ' .. new)
    end
end
overlay.export = function(name, fn)
    if type(name) ~= 'string' or type(fn) ~= 'function' then
        error('export(nom, fonction) attendu', 2)
    end
    bus.exports[id] = bus.exports[id] or {}
    bus.exports[id][name] = fn
end
overlay.exports = setmetatable({}, { __index = function(_, other)
    if bus.is_disabled(other) then
        error('mod « ' .. tostring(other) .. ' » désactivé : ses exports ne répondent plus', 2)
    end
    local t = bus.exports[other]
    if t == nil then
        error('aucun export du mod « ' .. tostring(other) .. ' » (installé, déclaré en dépendance ?)', 2)
    end
    return setmetatable({}, { __index = function(_, fname)
        local f = t[fname]
        if f == nil then error('le mod « ' .. other .. ' » n\'exporte pas « ' .. tostring(fname) .. ' »', 2) end
        return f
    end })
end })
local function emit(name, data)
    if type(name) ~= 'string' or string.sub(name, 1, #id + 1) ~= id .. ':' then
        error('un mod émet seulement sous son id : « ' .. id .. ':nom », reçu « ' .. tostring(name) .. ' »', 3)
    end
    for _, h in ipairs(bus.handlers[name] or {}) do
        if not bus.is_disabled(h.id) then
            local ok, err = pcall(h.fn, data)
            if not ok then bus.report(h.id, 'événement ' .. name, tostring(err)) end
        end
    end
end
overlay.events = {
    on = function(name, fn)
        if type(name) ~= 'string' or not string.find(name, ':', 1, true) then
            error('événement « auteur.mod:nom » attendu', 2)
        end
        bus.handlers[name] = bus.handlers[name] or {}
        table.insert(bus.handlers[name], { id = id, fn = fn })
    end,
    emit = function(name, data) emit(name, data) end,
    send = function(name, data) deprecated('events.send', 'events.emit'); emit(name, data) end,
}
overlay.hooks = {
    on = function(hook, fn)
        if not bus.open_hooks[hook] then
            error('hook « ' .. tostring(hook) .. ' » fermé par le créateur du jeu ; hooks ouverts : ' .. bus.open_list, 2)
        end
        bus.hooks[hook] = bus.hooks[hook] or {}
        table.insert(bus.hooks[hook], { id = id, fn = fn })
    end,
}
overlay.systems = {
    add = function(name, fn)
        table.insert(bus.systems, { id = id, name = id .. ':' .. name, fn = fn })
    end,
}
overlay.mod = {
    id = id,
    set = function(e, name, value)
        local d = api.entity.get(e, 'Data') or {}
        d[id .. ':' .. name] = value
        api.entity.set(e, 'Data', d)
    end,
    get = function(e, name)
        local d = api.entity.get(e, 'Data')
        return d and d[id .. ':' .. name]
    end,
}
return setmetatable(overlay, { __index = function(_, key)
    local perm = denied[key]
    if perm then
        error('mod « ' .. id .. ' » : permission « ' .. perm .. ' » non demandée ou non accordée (table « ' .. key .. ' »)', 2)
    end
    return api[key]
end })
"#;

/// Réglages de l'hôte des mods.
#[derive(Debug, Clone)]
pub struct ModRuntimeConfig {
    /// Côté de cet hôte (serveur ou client) : `server/` ou `client/`, plus `shared/`.
    pub side: ModSide,
    /// Permissions que le créateur du jeu accorde aux mods.
    pub granted: Vec<String>,
    /// Hooks ouverts par le créateur.
    pub hooks: Vec<String>,
}

/// État d'un mod chargé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModStatus {
    /// Identifiant.
    pub id: String,
    /// Scripts chargés.
    pub scripts: Vec<String>,
    /// Plantages comptés.
    pub crashes: u32,
    /// Raison de la désactivation (`None` : actif).
    pub disabled: Option<String>,
}

#[derive(Default)]
struct Shared {
    disabled: BTreeSet<String>,
    hook_queue: Vec<(String, Value)>,
    reports: Vec<(String, String)>,
    warnings: Vec<(String, String)>,
    denied: BTreeMap<String, BTreeMap<String, String>>,
}

/// Hôte Luau des mods.
pub struct ModRuntime {
    host: ScriptHost,
    staging: PathBuf,
    config: ModRuntimeConfig,
    shared: Arc<Mutex<Shared>>,
    mods: BTreeMap<String, ModStatus>,
    /// Ordre de chargement.
    order: Vec<String>,
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tables refusées à un mod qui a demandé `requested`.
#[must_use]
pub fn denied_tables(requested: &[String]) -> BTreeMap<String, String> {
    GATED
        .iter()
        .filter(|(_, perm)| !requested.iter().any(|r| r == perm))
        .map(|(table, perm)| ((*table).to_owned(), (*perm).to_owned()))
        .collect()
}

fn create_bus(lua: &Lua, shared: &Arc<Mutex<Shared>>, hooks: &[String]) -> mlua::Result<Table> {
    let bus = lua.create_table()?;
    for key in ["exports", "handlers", "hooks"] {
        bus.set(key, lua.create_table()?)?;
    }
    bus.set("systems", lua.create_table()?)?;
    let open = lua.create_table()?;
    for h in hooks {
        open.set(h.as_str(), true)?;
    }
    bus.set("open_hooks", open)?;
    bus.set(
        "open_list",
        if hooks.is_empty() {
            "aucun".to_owned()
        } else {
            hooks.join(", ")
        },
    )?;
    let s = Arc::clone(shared);
    bus.set(
        "is_disabled",
        lua.create_function(move |_, id: String| Ok(lock(&s).disabled.contains(&id)))?,
    )?;
    let s = Arc::clone(shared);
    bus.set(
        "report",
        lua.create_function(move |_, (id, place, err): (String, String, String)| {
            lock(&s).reports.push((id, format!("{place} : {err}")));
            Ok(())
        })?,
    )?;
    let s = Arc::clone(shared);
    bus.set(
        "warn",
        lua.create_function(move |_, (id, text): (String, String)| {
            lock(&s).warnings.push((id, text));
            Ok(())
        })?,
    )?;
    let s = Arc::clone(shared);
    bus.set(
        "take_hooks",
        lua.create_function(move |lua, ()| {
            let queue = std::mem::take(&mut lock(&s).hook_queue);
            let out = lua.create_table()?;
            for (i, (name, args)) in queue.into_iter().enumerate() {
                let item = lua.create_table()?;
                item.set("name", name)?;
                item.set("args", se_script::json_to_lua(lua, &args)?)?;
                out.set(i + 1, item)?;
            }
            Ok(out)
        })?,
    )?;
    Ok(bus)
}

impl ModRuntime {
    /// Hôte des mods ; ses scripts sont copiés dans `staging`.
    ///
    /// # Errors
    /// Dossier impossible à créer, machine Luau impossible à créer.
    pub fn new(
        staging: &Path,
        registry: ComponentRegistry,
        config: ModRuntimeConfig,
    ) -> Result<Self, ModError> {
        let _ = std::fs::remove_dir_all(staging);
        let bus_path = staging.join(BUS_SCRIPT);
        if let Some(parent) = bus_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ModError::io(parent, &e))?;
        }
        std::fs::write(&bus_path, BUS_SOURCE).map_err(|e| ModError::io(&bus_path, &e))?;
        let mut host = ScriptHost::new(staging, registry).map_err(|e| ModError::Io {
            path: staging.display().to_string(),
            reason: e.to_string(),
        })?;
        let shared = Arc::new(Mutex::new(Shared::default()));
        let overlay_shared = Arc::clone(&shared);
        let hooks = config.hooks.clone();
        host.set_env_overlay(Box::new(move |lua, name, api| {
            let bus: Table = match lua.named_registry_value::<Option<Table>>("greffe_bus")? {
                Some(b) => b,
                None => {
                    let b = create_bus(lua, &overlay_shared, &hooks)?;
                    lua.set_named_registry_value("greffe_bus", b.clone())?;
                    b
                }
            };
            let id = name.split('/').next().unwrap_or_default().to_owned();
            if name == BUS_SCRIPT {
                let t = lua.create_table()?;
                t.set("__bus", bus)?;
                let meta = lua.create_table()?;
                meta.set("__index", api.clone())?;
                t.set_metatable(Some(meta))?;
                return Ok(Some(t));
            }
            let denied = lua.create_table()?;
            if let Some(map) = lock(&overlay_shared).denied.get(&id) {
                for (table, perm) in map {
                    denied.set(table.as_str(), perm.as_str())?;
                }
            }
            let overlay: Table =
                lua.load(PRELUDE)
                    .set_name("=greffe")
                    .call((bus, api.clone(), id, denied))?;
            Ok(Some(overlay))
        }));
        host.load_global(BUS_SCRIPT).map_err(|e| ModError::Io {
            path: BUS_SCRIPT.to_owned(),
            reason: e.to_string(),
        })?;
        Ok(Self {
            host,
            staging: staging.to_path_buf(),
            config,
            shared,
            mods: BTreeMap::new(),
            order: Vec::new(),
        })
    }

    /// Charge les scripts des mods dans l'ordre des dépendances. Un mod qui demande une
    /// permission non accordée, ou dont un script ne compile pas, est refusé.
    pub fn load(&mut self, packages: &[ModPackage], order: &LoadOrder) -> Vec<RefusedMod> {
        let mut refused = Vec::new();
        for id in &order.ids {
            let Some(pkg) = packages.iter().find(|p| p.id() == id) else {
                continue;
            };
            if let Err(e) = self.load_one(pkg) {
                self.host.unload_prefix(&format!("{id}/"));
                lock(&self.shared).disabled.insert(id.clone());
                refused.push(RefusedMod {
                    id: id.clone(),
                    reason: e.to_string(),
                });
            }
        }
        self.after_tick();
        refused
    }

    fn load_one(&mut self, pkg: &ModPackage) -> Result<(), ModError> {
        let id = pkg.id().to_owned();
        let refuse = |reason: String| ModError::Refused {
            id: id.clone(),
            reason,
        };
        let side = pkg.manifest.side.kind;
        let wanted_dir = match self.config.side {
            ModSide::Client => "client/",
            _ => "server/",
        };
        if side != ModSide::Both && side != self.config.side {
            return Ok(());
        }
        let requested = &pkg.manifest.permissions.requests;
        if let Some(bad) = requested
            .iter()
            .find(|p| !self.config.granted.iter().any(|g| g == *p))
        {
            return Err(refuse(format!(
                "permission « {bad} » refusée par le créateur du jeu ; permissions accordées : {}",
                if self.config.granted.is_empty() {
                    "aucune".to_owned()
                } else {
                    self.config.granted.join(", ")
                }
            )));
        }
        lock(&self.shared)
            .denied
            .insert(id.clone(), denied_tables(requested));
        let mut scripts = Vec::new();
        for rel in pkg.files()? {
            if !(rel.starts_with(wanted_dir) || rel.starts_with("shared/"))
                || !rel.ends_with(".luau")
            {
                continue;
            }
            let dest = self.staging.join(&id).join(&rel);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| ModError::io(parent, &e))?;
            }
            let src = pkg.root.join(&rel);
            std::fs::copy(&src, &dest).map_err(|e| ModError::io(&src, &e))?;
            scripts.push(format!("{id}/{rel}"));
        }
        // shared/ d'abord, puis le côté : un mod peut s'appuyer sur ses fichiers communs.
        scripts.sort_by_key(|s| (!s.contains("/shared/"), s.clone()));
        for name in &scripts {
            self.host
                .load_global(name)
                .map_err(|e| refuse(format!("{e}")))?;
        }
        self.order.push(id.clone());
        self.mods.insert(
            id.clone(),
            ModStatus {
                id,
                scripts,
                crashes: 0,
                disabled: None,
            },
        );
        Ok(())
    }

    /// Fait tourner un tick des mods (`on_start`, `on_tick`, systèmes, hooks en attente),
    /// puis compte les plantages et désactive les mods fautifs.
    pub fn tick(&mut self, world: &mut World, dt: f32) {
        self.host.run_tick(world, dt);
        self.after_tick();
    }

    fn after_tick(&mut self) {
        let mut crashes: Vec<(String, String)> = Vec::new();
        for (file, message) in self.host.take_tick_errors() {
            if let Some(id) = file.split('/').next()
                && self.mods.contains_key(id)
            {
                let text = if message.contains(&file) {
                    message
                } else {
                    format!("{file} : {message}")
                };
                crashes.push((id.to_owned(), text));
            }
        }
        let (reports, warnings) = {
            let mut s = lock(&self.shared);
            (
                std::mem::take(&mut s.reports),
                std::mem::take(&mut s.warnings),
            )
        };
        for (id, text) in warnings {
            self.host.logs.push(
                LogLevel::Warn,
                &format!("{id}/"),
                None,
                format!("mod « {id} » : {text}"),
            );
        }
        for (id, text) in reports {
            self.host.logs.push(
                LogLevel::Error,
                &format!("{id}/"),
                None,
                format!("mod « {id} » : {text}"),
            );
            crashes.push((id, text));
        }
        for (id, text) in crashes {
            let Some(status) = self.mods.get_mut(&id) else {
                continue;
            };
            if status.disabled.is_some() {
                continue;
            }
            status.crashes += 1;
            let permission = text.contains("permission «");
            if permission || status.crashes >= MAX_CRASHES {
                let reason = if permission {
                    format!("API non autorisée : {text}")
                } else {
                    format!(
                        "désactivé automatiquement après {MAX_CRASHES} plantages (dernier : {text})"
                    )
                };
                self.disable(&id, &reason);
            }
        }
    }

    /// Kill switch : décharge le mod et coupe ses exports, systèmes et handlers.
    pub fn disable(&mut self, id: &str, reason: &str) -> bool {
        let Some(status) = self.mods.get_mut(id) else {
            return false;
        };
        if status.disabled.is_some() {
            return false;
        }
        status.disabled = Some(reason.to_owned());
        lock(&self.shared).disabled.insert(id.to_owned());
        self.host.unload_prefix(&format!("{id}/"));
        self.host.logs.push(
            LogLevel::Warn,
            &format!("{id}/"),
            None,
            format!("mod « {id} » désactivé : {reason}"),
        );
        true
    }

    /// Déclenche un hook ouvert par le créateur ; les mods le reçoivent au prochain tick.
    ///
    /// # Errors
    /// Hook non ouvert (le message liste les hooks ouverts).
    pub fn fire_hook(&self, hook: &str, args: Value) -> Result<(), String> {
        if !self.config.hooks.iter().any(|h| h == hook) {
            return Err(format!(
                "hook « {hook} » non ouvert aux mods ; hooks ouverts : {}",
                self.config.hooks.join(", ")
            ));
        }
        lock(&self.shared).hook_queue.push((hook.to_owned(), args));
        Ok(())
    }

    /// État des mods, dans l'ordre de chargement.
    #[must_use]
    pub fn status(&self) -> Vec<ModStatus> {
        self.order
            .iter()
            .filter_map(|id| self.mods.get(id).cloned())
            .collect()
    }

    /// Mods actifs (non désactivés), dans l'ordre de chargement.
    #[must_use]
    pub fn active(&self) -> Vec<String> {
        self.status()
            .into_iter()
            .filter(|s| s.disabled.is_none())
            .map(|s| s.id)
            .collect()
    }

    /// `true` si au moins un mod a des scripts chargés.
    #[must_use]
    pub fn has_scripts(&self) -> bool {
        self.mods.values().any(|m| !m.scripts.is_empty())
    }

    /// Journal des scripts des mods (console, `get_logs`).
    #[must_use]
    pub fn logs(&self) -> &ScriptLogs {
        &self.host.logs
    }
}

/// Système à pas fixe : fait tourner le [`ModRuntime`] rangé dans le monde (non-`Send`).
pub fn run_mods(world: &mut World) {
    let Some(mut runtime) = world.remove_non_send::<ModRuntime>() else {
        return;
    };
    let dt = world
        .get_resource::<se_core::FixedStep>()
        .map_or(0.05, |s| s.0);
    runtime.tick(world, dt);
    world.insert_non_send(runtime);
}
