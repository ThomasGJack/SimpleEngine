//! Phase 102 : lecture directe des composants les plus lus par les scripts.
//!
//! `entity.get(id, "Transform")` passait par le JSON (sérialisation serde, nombres en
//! précision arbitraire, puis conversion en table Luau). Pour `Transform` et `Transform3d`,
//! la table est construite directement depuis le composant. Le résultat est identique au
//! chemin JSON, nombre pour nombre : un `f32` y devient le `f64` de son écriture décimale
//! la plus courte (ce que fait `serde_json`), et un nombre non fini devient `nil`.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use mlua::{Lua, LuaString, Table, Value as LuaValue};
use se_ecs::{Transform, Transform3d};

/// Noms des champs créés une fois par passage de scripts : une chaîne Luau passée par
/// `&str` serait hachée et internée à chaque lecture ou écriture.
pub(crate) struct FastKeys {
    translation: LuaString,
    rotation: LuaString,
    scale: LuaString,
}

impl FastKeys {
    pub(crate) fn new(lua: &Lua) -> mlua::Result<Self> {
        Ok(Self {
            translation: lua.create_string("translation")?,
            rotation: lua.create_string("rotation")?,
            scale: lua.create_string("scale")?,
        })
    }
}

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
    // Entier exact (échelle 1, rotation 0, positions entières) : son écriture la plus
    // courte est l'entier lui-même.
    if v.fract() == 0.0 && v.abs() < 16_777_216.0 {
        return LuaValue::Number(f64::from(v));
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

/// Position d'un `Transform3d` : exacte loin du centre, écrite comme avant ailleurs.
fn position3(lua: &Lua, t: &Transform3d) -> mlua::Result<Table> {
    if !t.is_fine() {
        return seq(lua, &t.translation.to_array());
    }
    lua.create_sequence_from(t.position().to_array())
}

/// Table du composant `name` de `entity` si un chemin direct existe (`None` sinon :
/// passer par le JSON). `Some(Ok(Nil))` si l'entité n'a pas ce composant.
pub(crate) fn get_fast(
    lua: &Lua,
    keys: &FastKeys,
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
                    table.raw_set(&keys.translation, seq(lua, &t.translation.to_array())?)?;
                    table.raw_set(&keys.rotation, json_number(t.rotation))?;
                    table.raw_set(&keys.scale, seq(lua, &t.scale.to_array())?)?;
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
                    table.raw_set(&keys.translation, position3(lua, t)?)?;
                    table.raw_set(&keys.rotation, seq(lua, &t.rotation.to_array())?)?;
                    table.raw_set(&keys.scale, seq(lua, &t.scale.to_array())?)?;
                    Ok(LuaValue::Table(table))
                })(),
            })
        }
        _ => None,
    }
}

/// Nombre d'une table Luau tel que le chemin JSON le donnerait à un champ `f32` : un
/// entier passe par `i64`, un flottant par `f64` (même arrondi final). `None` pour tout
/// le reste (nil, texte, NaN, infini…) : le chemin JSON se charge de l'erreur lisible.
fn number_f32(v: &LuaValue) -> Option<f32> {
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    match v {
        LuaValue::Integer(i) => Some(*i as f32),
        LuaValue::Number(n) if n.is_finite() => Some(*n as f32),
        _ => None,
    }
}

/// Comme [`number_f32`], en `f64` (positions exactes loin du centre).
fn number_f64(v: &LuaValue) -> Option<f64> {
    #[allow(clippy::cast_precision_loss)]
    match v {
        LuaValue::Integer(i) => Some(*i as f64),
        LuaValue::Number(n) if n.is_finite() => Some(*n),
        _ => None,
    }
}

/// Nombre de clés d'une table. Clés et valeurs lues comme booléens : rien n'est copié
/// hors de la pile Luau (`pairs` crée une référence par valeur, dix fois plus cher).
fn key_count(t: &Table) -> Option<usize> {
    let mut n = 0usize;
    t.for_each::<bool, bool>(|_, _| {
        n += 1;
        Ok(())
    })
    .ok()?;
    Some(n)
}

/// Tableau Luau d'exactement `N` nombres (`{x, y}`), sans autre clé.
fn array_f32<const N: usize>(v: &LuaValue) -> Option<[f32; N]> {
    array_of(v, number_f32)
}

/// Comme [`array_f32`], en `f64`.
fn array_f64<const N: usize>(v: &LuaValue) -> Option<[f64; N]> {
    array_of(v, number_f64)
}

fn array_of<T: Copy + Default, const N: usize>(
    v: &LuaValue,
    number: impl Fn(&LuaValue) -> Option<T>,
) -> Option<[T; N]> {
    let LuaValue::Table(t) = v else { return None };
    if t.raw_len() != N {
        return None;
    }
    let mut out = [T::default(); N];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = number(&t.raw_get::<LuaValue>(i + 1).ok()?)?;
    }
    // Une clé en plus (texte, trou…) : laisser le chemin JSON trancher.
    (key_count(t)? == N).then_some(out)
}

/// Champs d'une table de transformation : `translation` obligatoire, `rotation` et
/// `scale` facultatifs, aucune autre clé (`deny_unknown_fields`).
fn transform_fields(keys: &FastKeys, value: &LuaValue) -> Option<(LuaValue, LuaValue, LuaValue)> {
    let LuaValue::Table(t) = value else {
        return None;
    };
    let translation: LuaValue = t.raw_get(&keys.translation).ok()?;
    let rotation: LuaValue = t.raw_get(&keys.rotation).ok()?;
    let scale: LuaValue = t.raw_get(&keys.scale).ok()?;
    let expected = 1 + usize::from(!rotation.is_nil()) + usize::from(!scale.is_nil());
    (key_count(t)? == expected).then_some((translation, rotation, scale))
}

/// Composant `Transform` / `Transform3d` lu directement dans une table Luau, si la table
/// a exactement la forme attendue. `None` sinon (autre composant, champ manquant, clé en
/// trop, valeur non numérique) : le chemin JSON s'en charge et produit l'erreur lisible.
///
/// Le résultat est identique au chemin JSON : `lua_to_json` puis serde arrondissent le
/// même nombre vers `f32` (vérifié par le test `fast_set_matches_json_path_exactly`).
pub(crate) fn set_fast(
    keys: &FastKeys,
    world: &mut World,
    entity: Entity,
    name: &str,
    value: &LuaValue,
) -> Option<()> {
    match name {
        "Transform" => {
            let (translation, rotation, scale) = transform_fields(keys, value)?;
            let component = Transform {
                translation: array_f32::<2>(&translation)?.into(),
                rotation: if rotation.is_nil() {
                    0.0
                } else {
                    number_f32(&rotation)?
                },
                scale: if scale.is_nil() {
                    Transform::default().scale
                } else {
                    array_f32::<2>(&scale)?.into()
                },
            };
            world.get_entity_mut(entity).ok()?.insert(component);
            Some(())
        }
        "Transform3d" => {
            let (translation, rotation, scale) = transform_fields(keys, value)?;
            let (translation, fine) = se_ecs::split_position(array_f64::<3>(&translation)?.into());
            let component = Transform3d {
                translation,
                fine,
                rotation: if rotation.is_nil() {
                    Transform3d::default().rotation
                } else {
                    array_f32::<3>(&rotation)?.into()
                },
                scale: if scale.is_nil() {
                    Transform3d::default().scale
                } else {
                    array_f32::<3>(&scale)?.into()
                },
            };
            world.get_entity_mut(entity).ok()?.insert(component);
            Some(())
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
        let keys = FastKeys::new(&lua).unwrap();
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
                    ..Transform3d::IDENTITY
                })
                .id();
            for (e, name) in [(e2, "Transform"), (e3, "Transform3d")] {
                let json = registry.get(&world, e, name).unwrap().unwrap();
                let slow = lua_to_json(&json_to_lua(&lua, &json).unwrap(), 0).unwrap();
                let fast = get_fast(&lua, &keys, &world, e, name).unwrap().unwrap();
                let fast = lua_to_json(&fast, 0).unwrap();
                assert_eq!(fast, slow, "{name} {a} {b} {c}");
            }
        }
        let empty = world.spawn_empty().id();
        assert!(matches!(
            get_fast(&lua, &keys, &world, empty, "Transform")
                .unwrap()
                .unwrap(),
            LuaValue::Nil
        ));
        assert!(get_fast(&lua, &keys, &world, empty, "Sprite").is_none());
    }

    /// Écriture directe = écriture par le JSON, bit pour bit, et repli sur le JSON pour
    /// toute table de forme inattendue.
    #[test]
    fn fast_set_matches_json_path_exactly() {
        let lua = Lua::new();
        let keys = FastKeys::new(&lua).unwrap();
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        let mut x = 0x9e37_79b9u32;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            // Flottants variés : grandeurs, signes, entiers, décimaux courts.
            let r = f64::from(x) / f64::from(u32::MAX);
            match x % 5 {
                0 => (r - 0.5) * 2000.0,
                1 => (r * 1e6).round() - 5e5,
                2 => r * 1e-6,
                3 => f64::from((x >> 9) as f32 * 1e-3),
                _ => (r - 0.5) * 1e12,
            }
        };
        for _ in 0..400 {
            let v: Vec<f64> = (0..9).map(|_| next()).collect();
            let code2 = format!(
                "return {{translation = {{{:?}, {:?}}}, rotation = {:?}, scale = {{{:?}, {:?}}}}}",
                v[0], v[1], v[2], v[3], v[4]
            );
            let code3 = format!(
                "return {{translation = {{{:?}, {:?}, {:?}}}, rotation = {{{:?}, {:?}, {:?}}}, scale = {{{:?}, {:?}, {:?}}}}}",
                v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8]
            );
            for (name, code) in [("Transform", code2), ("Transform3d", code3)] {
                let table: LuaValue = lua.load(&code).eval().unwrap();
                let a = world.spawn_empty().id();
                let b = world.spawn_empty().id();
                assert!(
                    set_fast(&keys, &mut world, a, name, &table).is_some(),
                    "{code}"
                );
                let json = lua_to_json(&table, 0).unwrap();
                registry
                    .insert(&mut world.entity_mut(b), name, json)
                    .unwrap();
                let fa = registry.get(&world, a, name).unwrap();
                let fb = registry.get(&world, b, name).unwrap();
                assert_eq!(fa, fb, "{code}");
            }
        }
        // Champs facultatifs absents : mêmes valeurs par défaut que serde.
        for (name, code) in [
            ("Transform", "return {translation = {1, 2}}"),
            ("Transform3d", "return {translation = {1, 2, 3}}"),
        ] {
            let table: LuaValue = lua.load(code).eval().unwrap();
            let a = world.spawn_empty().id();
            let b = world.spawn_empty().id();
            assert!(set_fast(&keys, &mut world, a, name, &table).is_some());
            registry
                .insert(
                    &mut world.entity_mut(b),
                    name,
                    lua_to_json(&table, 0).unwrap(),
                )
                .unwrap();
            assert_eq!(
                registry.get(&world, a, name).unwrap(),
                registry.get(&world, b, name).unwrap()
            );
        }
        // Formes inattendues : repli sur le chemin JSON (qui donne l'erreur lisible).
        let e = world.spawn_empty().id();
        for code in [
            "return {translation = {1, 2}, extra = 1}",
            "return {translation = {1, 2, 3}}",
            "return {translation = {1, 'a'}}",
            "return {rotation = 1}",
            "return {translation = {1, 0/0}}",
            "return {translation = {1, 2, x = 3}}",
            "return 5",
        ] {
            let table: LuaValue = lua.load(code).eval().unwrap();
            assert!(
                set_fast(&keys, &mut world, e, "Transform", &table).is_none(),
                "{code}"
            );
        }
        let table: LuaValue = lua.load("return {translation = {1, 2}}").eval().unwrap();
        assert!(set_fast(&keys, &mut world, e, "Sprite", &table).is_none());
    }
}
