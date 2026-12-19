//! Conversion JSON (composants) ↔ valeurs Luau.
//!
//! Fait à la main : `serde_json` est compilé avec `arbitrary_precision`, dont les nombres
//! ne passent pas par les conversions serde de `mlua`.

use mlua::{Lua, Table, Value as LuaValue};
use serde_json::{Map, Number, Value};

/// JSON → Luau. Les tableaux deviennent des séquences (indice 1), les objets des tables.
pub(crate) fn json_to_lua(lua: &Lua, value: &Value) -> mlua::Result<LuaValue> {
    Ok(match value {
        Value::Null => LuaValue::Nil,
        Value::Bool(b) => LuaValue::Boolean(*b),
        Value::Number(n) => LuaValue::Number(n.as_f64().unwrap_or(0.0)),
        Value::String(s) => LuaValue::String(lua.create_string(s)?),
        Value::Array(items) => {
            let table = lua.create_table_with_capacity(items.len(), 0)?;
            for (i, item) in items.iter().enumerate() {
                table.raw_set(i + 1, json_to_lua(lua, item)?)?;
            }
            LuaValue::Table(table)
        }
        Value::Object(map) => {
            let table = lua.create_table_with_capacity(0, map.len())?;
            for (k, v) in map {
                table.raw_set(k.as_str(), json_to_lua(lua, v)?)?;
            }
            LuaValue::Table(table)
        }
    })
}

fn number(n: f64) -> mlua::Result<Value> {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        #[allow(clippy::cast_possible_truncation)]
        return Ok(Value::Number(Number::from(n as i64)));
    }
    Number::from_f64(n)
        .map(Value::Number)
        .ok_or_else(|| mlua::Error::runtime(format!("nombre invalide : {n} (NaN ou infini)")))
}

/// Luau → JSON. Une table dont les clés sont 1..n devient un tableau, sinon un objet
/// (clés texte uniquement). Une table vide devient un tableau vide.
pub(crate) fn lua_to_json(value: &LuaValue, depth: usize) -> mlua::Result<Value> {
    if depth > 32 {
        return Err(mlua::Error::runtime(
            "table trop profonde (plus de 32 niveaux) ou cyclique",
        ));
    }
    Ok(match value {
        LuaValue::Nil => Value::Null,
        LuaValue::Boolean(b) => Value::Bool(*b),
        LuaValue::Integer(i) => Value::Number(Number::from(*i)),
        LuaValue::Number(n) => number(*n)?,
        LuaValue::String(s) => Value::String(s.to_str()?.to_owned()),
        LuaValue::Table(t) => table_to_json(t, depth)?,
        other => {
            return Err(mlua::Error::runtime(format!(
                "valeur de type « {} » non convertible en JSON (attendu : nombre, texte, booléen, table)",
                other.type_name()
            )));
        }
    })
}

fn table_to_json(table: &Table, depth: usize) -> mlua::Result<Value> {
    let len = table.raw_len();
    let mut count = 0usize;
    let mut is_sequence = true;
    for pair in table.pairs::<LuaValue, LuaValue>() {
        let (k, _) = pair?;
        count += 1;
        let ok = match k {
            LuaValue::Integer(i) => i >= 1 && usize::try_from(i).is_ok_and(|i| i <= len),
            LuaValue::Number(n) => n.fract() == 0.0 && n >= 1.0 && n <= len as f64,
            _ => false,
        };
        is_sequence &= ok;
    }
    if is_sequence && count == len {
        let mut items = Vec::with_capacity(len);
        for i in 1..=len {
            items.push(lua_to_json(&table.raw_get::<LuaValue>(i)?, depth + 1)?);
        }
        return Ok(Value::Array(items));
    }
    let mut map = Map::new();
    for pair in table.pairs::<LuaValue, LuaValue>() {
        let (k, v) = pair?;
        let key = match k {
            LuaValue::String(s) => s.to_str()?.to_owned(),
            other => {
                return Err(mlua::Error::runtime(format!(
                    "clé de table de type « {} » : un objet JSON n'accepte que des clés texte",
                    other.type_name()
                )));
            }
        };
        map.insert(key, lua_to_json(&v, depth + 1)?);
    }
    Ok(Value::Object(map))
}
