//! Phase 102 : lecture directe des composants les plus lus par les scripts.
//!
//! `entity.get(id, "Transform")` passait par le JSON (sérialisation serde, nombres en
//! précision arbitraire, puis conversion en table Luau). Pour `Transform` et `Transform3d`,
//! la table est construite directement depuis le composant. Le résultat est identique au
//! chemin JSON, nombre pour nombre : un `f32` y devient le `f64` de son écriture décimale
//! la plus courte (ce que fait `serde_json`), et un nombre non fini devient `nil`.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use mlua::{Lua, Table, Value as LuaValue};
use se_ecs::{Transform, Transform3d};

/// Tampon d'écriture sur la pile (pas d'allocation).
struct Buf {
    data: [u8; 48],
    len: usize,
}

impl std::fmt::Write for Buf {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let end = self.len + s.len();
        if end > self.data.len() {
            return Err(std::fmt::Error);
        }
        self.data[self.len..end].copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// `f32` vu par un script, comme après un passage par le JSON.
pub(crate) fn json_number(v: f32) -> LuaValue {
    use std::fmt::Write as _;
    if !v.is_finite() {
        return LuaValue::Nil;
    }
    let mut buf = Buf {
        data: [0; 48],
        len: 0,
    };
    // `Display` d'un f32 = écriture la plus courte qui redonne le même f32 (comme ryu).
    if write!(buf, "{v}").is_err() {
        return LuaValue::Number(f64::from(v));
    }
    let parsed = std::str::from_utf8(&buf.data[..buf.len])
        .ok()
        .and_then(|s| s.parse::<f64>().ok());
    LuaValue::Number(parsed.unwrap_or_else(|| f64::from(v)))
}

fn seq(lua: &Lua, values: &[f32]) -> mlua::Result<Table> {
    let t = lua.create_table_with_capacity(values.len(), 0)?;
    for (i, v) in values.iter().enumerate() {
        t.raw_set(i + 1, json_number(*v))?;
    }
    Ok(t)
}

/// Table du composant `name` de `entity` si un chemin direct existe (`None` sinon :
/// passer par le JSON). `Some(Ok(Nil))` si l'entité n'a pas ce composant.
pub(crate) fn get_fast(
    lua: &Lua,
    world: &World,
    entity: Entity,
    name: &str,
) -> Option<mlua::Result<LuaValue>> {
    match name {
        "Transform" => {
            let t = world.get_entity(entity).ok()?;
            Some(match t.get::<Transform>() {
                None => Ok(LuaValue::Nil),
                Some(t) => (|| {
                    let table = lua.create_table_with_capacity(0, 3)?;
                    table.raw_set("translation", seq(lua, &t.translation.to_array())?)?;
                    table.raw_set("rotation", json_number(t.rotation))?;
                    table.raw_set("scale", seq(lua, &t.scale.to_array())?)?;
                    Ok(LuaValue::Table(table))
                })(),
            })
        }
        "Transform3d" => {
            let t = world.get_entity(entity).ok()?;
            Some(match t.get::<Transform3d>() {
                None => Ok(LuaValue::Nil),
                Some(t) => (|| {
                    let table = lua.create_table_with_capacity(0, 3)?;
                    table.raw_set("translation", seq(lua, &t.translation.to_array())?)?;
                    table.raw_set("rotation", seq(lua, &t.rotation.to_array())?)?;
                    table.raw_set("scale", seq(lua, &t.scale.to_array())?)?;
                    Ok(LuaValue::Table(table))
                })(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::convert::{json_to_lua, lua_to_json};
    use se_ecs::ComponentRegistry;

    /// Chemin direct = chemin JSON, pour des valeurs piégeuses.
    #[test]
    fn fast_get_matches_json_path_exactly() {
        let lua = Lua::new();
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        let mut values = vec![
            0.0f32,
            -0.0,
            0.1,
            1.0 / 3.0,
            1e-8,
            123_456.79,
            -7.25,
            f32::MAX,
            f32::MIN_POSITIVE,
            1e20,
        ];
        // Suite pseudo-aléatoire déterministe.
        let mut x = 0x1234_5678u32;
        for _ in 0..500 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let v = f32::from_bits(x);
            if v.is_finite() {
                values.push(v);
            }
        }
        for chunk in values.chunks(3) {
            let a = chunk[0];
            let b = *chunk.get(1).unwrap_or(&1.0);
            let c = *chunk.get(2).unwrap_or(&2.0);
            let e2 = world
                .spawn(Transform {
                    translation: glam::Vec2::new(a, b),
                    rotation: c,
                    scale: glam::Vec2::new(b, a),
                })
                .id();
            let e3 = world
                .spawn(Transform3d {
                    translation: glam::Vec3::new(a, b, c),
                    rotation: glam::Vec3::new(c, a, b),
                    scale: glam::Vec3::new(b, c, a),
                })
                .id();
            for (e, name) in [(e2, "Transform"), (e3, "Transform3d")] {
                let json = registry.get(&world, e, name).unwrap().unwrap();
                let slow = lua_to_json(&json_to_lua(&lua, &json).unwrap(), 0).unwrap();
                let fast = get_fast(&lua, &world, e, name).unwrap().unwrap();
                let fast = lua_to_json(&fast, 0).unwrap();
                assert_eq!(fast, slow, "{name} {a} {b} {c}");
            }
        }
        let empty = world.spawn_empty().id();
        assert!(matches!(
            get_fast(&lua, &world, empty, "Transform").unwrap().unwrap(),
            LuaValue::Nil
        ));
        assert!(get_fast(&lua, &world, empty, "Sprite").is_none());
    }
}
