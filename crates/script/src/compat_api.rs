//! Phase 157 : fonctions Luau dépassées, encore servies pendant leur période d'annonce.
//!
//! La table vient de `se_compat` : l'ancienne fonction appelle la nouvelle et le journal donne
//! la nouvelle écriture, une fois par ligne de script. Une fonction retirée explique quoi
//! écrire au lieu de « attempt to call a nil value ».

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use mlua::{Function, IntoLuaMulti as _, Lua, MultiValue, Scope, Table, Value as LuaValue};
use se_compat::{Kind, Replacements, Version, engine_version};

use crate::LogLevel;
use crate::api::{ApiContext, runtime};

/// Table des remplacements utilisée par un [`crate::ScriptHost`].
pub(crate) struct Compat {
    table: Replacements,
    engine: Version,
    /// Avertissements déjà donnés : script, ligne, fonction.
    warned: RefCell<BTreeSet<(String, u32, String)>>,
    /// Adaptateurs d'arguments déjà compilés, par ancienne fonction.
    adapters: RefCell<BTreeMap<String, Function>>,
}

impl Default for Compat {
    fn default() -> Self {
        Self::new(Replacements::shipped().clone(), engine_version())
    }
}

impl Compat {
    pub(crate) fn new(table: Replacements, engine: Version) -> Self {
        Self {
            table,
            engine,
            warned: RefCell::default(),
            adapters: RefCell::default(),
        }
    }

    /// Oublie les avertissements d'un script rechargé : ils reviennent s'il n'est pas corrigé.
    pub(crate) fn forget(&self, script: &str) {
        self.warned
            .borrow_mut()
            .retain(|(file, _, _)| file != script);
    }

    fn adapter(&self, lua: &Lua, name: &str, source: &str) -> mlua::Result<Function> {
        if let Some(f) = self.adapters.borrow().get(name) {
            return Ok(f.clone());
        }
        let f: Function = lua
            .load(format!("return {source}"))
            .set_name(format!("=remplacement de {name}"))
            .eval()?;
        self.adapters
            .borrow_mut()
            .insert(name.to_owned(), f.clone());
        Ok(f)
    }
}

/// Ajoute à `api` (modifiable) les anciennes fonctions de la table.
pub(crate) fn install<'scope, 'env>(
    lua: &Lua,
    scope: &'scope Scope<'scope, 'env>,
    api: &Table,
    ctx: &'env ApiContext<'_>,
) -> mlua::Result<()> {
    let compat = ctx.compat;
    for entry in compat.table.of(Kind::Luau) {
        let Some((module, function)) = entry.old.split_once('.') else {
            continue;
        };
        let table: Table = match api.raw_get(module)? {
            LuaValue::Table(t) => t,
            LuaValue::Nil => lua.create_table()?,
            _ => continue,
        };
        // Le nom a repris du service avec un autre sens : la vraie fonction passe devant.
        if table.contains_key(function)? {
            continue;
        }
        let new = entry
            .new
            .split_once('.')
            .and_then(|(m, f)| api.raw_get::<Option<Table>>(m).ok()??.raw_get(f).ok());
        let served = entry.served_by(compat.engine);
        let target: Option<Function> = if served { new } else { None };
        // Le remplaçant n'est pas chargé ici (client, serveur) : l'ancien ne l'était pas non plus.
        if served && target.is_none() {
            continue;
        }
        let adapter = match (&target, &entry.adapter) {
            (Some(_), Some(source)) => Some(compat.adapter(lua, &entry.old, source)?),
            _ => None,
        };
        let old = entry.old.clone();
        let message = entry.message(compat.engine);
        let call = scope.create_function(move |lua, args: MultiValue| {
            let Some(target) = &target else {
                return Err(runtime(&message));
            };
            let file = ctx.current.borrow().clone();
            let line = lua
                .inspect_stack(1, |d| d.current_line())
                .flatten()
                .and_then(|l| u32::try_from(l).ok());
            let key = (file.clone(), line.unwrap_or(0), old.clone());
            if compat.warned.borrow_mut().insert(key) {
                ctx.logs
                    .borrow_mut()
                    .push(LogLevel::Warn, &file, line, message.clone());
            }
            match &adapter {
                Some(adapter) => {
                    let mut all = (target.clone(),).into_lua_multi(lua)?;
                    all.extend(args);
                    adapter.call::<MultiValue>(all)
                }
                None => target.call::<MultiValue>(args),
            }
        })?;
        table.set_readonly(false);
        table.raw_set(function, call)?;
        table.set_readonly(true);
        api.raw_set(module, table)?;
    }
    Ok(())
}
