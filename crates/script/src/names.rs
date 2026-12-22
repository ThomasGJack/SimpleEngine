//! Noms qu'un script appelle et qui n'existent pas : `wait(1)`, `entity.gett(…)`,
//! `script.Parent`… Ils sont signalés dès l'écriture, avec ce qu'il faut écrire à la place,
//! au lieu d'attendre une erreur pendant la partie.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::world::World;
use se_compat::{Kind, Replacements};
use serde::Serialize;

use crate::ScriptExtensions;
use crate::completion::KEYWORDS;
use crate::spec::{API_MODULES, api_functions};

/// Un nom inconnu, avec sa ligne (base 1) et le conseil.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnknownName {
    /// Ligne du script.
    pub line: u32,
    /// Nom tel qu'il est écrit (`entity.gett`).
    pub name: String,
    /// Quoi écrire à la place.
    pub message: String,
}

/// Fonctions et modules intégrés de Luau, laissés aux scripts.
const BUILT_IN: &[&str] = &[
    "_G",
    "_VERSION",
    "assert",
    "bit32",
    "buffer",
    "error",
    "gcinfo",
    "getfenv",
    "getmetatable",
    "integer",
    "ipairs",
    "math",
    "newproxy",
    "next",
    "pairs",
    "pcall",
    "print",
    "rawequal",
    "rawget",
    "rawlen",
    "rawset",
    "require",
    "select",
    "setfenv",
    "setmetatable",
    "string",
    "table",
    "tonumber",
    "tostring",
    "type",
    "typeof",
    "unpack",
    "utf8",
    "vector",
    "warn",
    "xpcall",
];

/// Fonctions des fichiers de tests (`*.test.luau`).
const IN_TESTS: &[&str] = &["use_script", "test", "expect", "expect_error"];

/// Habitudes prises ailleurs (Roblox, Lua, LÖVE) et leur équivalent ici.
const ELSEWHERE: &[(&[&str], &str)] = &[
    (
        &["wait", "task", "delay", "spawn", "coroutine", "sleep"],
        "un script n'attend jamais : écrire timer.after(1, \"suite\") pour plus tard, \
         timer.every(1, \"suite\") pour répéter, avec une fonction « suite(self) »",
    ),
    (
        &["script", "workspace", "game", "Instance"],
        "l'objet du script est « self » : lire et changer ses composants avec entity.get(self, …) \
         et entity.set(self, …), créer avec entity.create, chercher avec world.query",
    ),
    (
        &["Vector3", "Vector2", "CFrame", "Color3", "UDim2", "vec3"],
        "une position est une liste : { x, y, z } en 3D, { x, y } en 2D",
    ),
    (
        &["os", "io", "love"],
        "un script n'a pas accès à l'ordinateur ; la durée d'un tick est « dt » dans \
         on_tick(self, dt)",
    ),
];

/// Tout ce qu'un script peut appeler dans ce monde.
#[derive(Debug, Clone, Default)]
pub struct KnownNames {
    modules: BTreeMap<String, BTreeSet<String>>,
}

impl KnownNames {
    /// API du moteur, extensions de l'application et anciens noms encore servis.
    #[must_use]
    pub fn of(world: &World) -> Self {
        let mut known = Self::default();
        for (module, _) in API_MODULES {
            known.modules.entry((*module).to_owned()).or_default();
        }
        for f in api_functions(world) {
            known.add(&f.module, &f.name);
        }
        if let Some(extensions) = world.get_resource::<ScriptExtensions>() {
            for e in extensions.entries() {
                known.add(&e.namespace, &e.function);
            }
        }
        for entry in Replacements::shipped().of(Kind::Luau) {
            if let Some((module, function)) = entry.old.split_once('.') {
                known.add(module, function);
            }
        }
        known
    }

    fn add(&mut self, module: &str, function: &str) {
        self.modules
            .entry(module.to_owned())
            .or_default()
            .insert(function.to_owned());
    }

    /// Noms appelés par `source` et qui n'existent pas, un par ligne et par nom. Dans le
    /// doute (nom défini dans le script, fonction rangée dans une variable), rien n'est dit.
    #[must_use]
    pub fn unknown_in(&self, source: &str) -> Vec<UnknownName> {
        let tokens = tokens(source);
        let text = |i: usize| tokens.get(i).map_or("", |t| t.1);
        let declared = declared(&tokens);
        let mut found = Vec::new();
        for (i, &(line, name)) in tokens.iter().enumerate() {
            if !is_name(name)
                || KEYWORDS.contains(&name)
                || declared.contains(name)
                || (i > 0 && matches!(text(i - 1), "." | ":" | "::"))
            {
                continue;
            }
            let next = text(i + 1);
            let message = if let Some(functions) = self.modules.get(name) {
                let function = text(i + 2);
                if next != "." || text(i + 3) != "(" || BUILT_IN.contains(&name) {
                    continue;
                }
                // Module d'un autre programme (serveur, client) : ses fonctions ne sont pas ici.
                if functions.is_empty() || functions.contains(function) {
                    continue;
                }
                let list = close_to(function, functions.iter().map(String::as_str));
                (
                    format!("{name}.{function}"),
                    format!("fonctions de « {name} » : {list}"),
                )
            } else if (matches!(next, "(" | ".") || (next == ":" && text(i + 3) == "("))
                && !BUILT_IN.contains(&name)
                && !IN_TESTS.contains(&name)
                && !self.modules.get("").is_some_and(|f| f.contains(name))
            {
                let hint = ELSEWHERE.iter().find(|(names, _)| names.contains(&name));
                let hint = hint.map_or_else(
                    || {
                        let all = self.modules.keys().map(String::as_str);
                        let list = close_to(name, all.filter(|m| !m.is_empty()));
                        format!("modules du moteur : {list} (outil script_api, page API Luau)")
                    },
                    |(_, hint)| (*hint).to_owned(),
                );
                (name.to_owned(), hint)
            } else {
                continue;
            };
            let (name, hint) = message;
            if !found
                .iter()
                .any(|u: &UnknownName| u.line == line && u.name == name)
            {
                found.push(UnknownName {
                    line,
                    message: format!("« {name} » n'existe pas ; {hint}"),
                    name,
                });
            }
        }
        found
    }
}

/// Huit noms au plus, les plus proches de `wanted` d'abord.
fn close_to<'a>(wanted: &str, names: impl Iterator<Item = &'a str>) -> String {
    // `down` : `key_down` d'abord, puis les fautes de frappe.
    let wanted = wanted.to_lowercase();
    let mut names: Vec<(usize, &str)> = names
        .map(|n| match n.contains(&wanted) || wanted.contains(n) {
            true => (0, n),
            false => (distance(&wanted, n), n),
        })
        .collect();
    names.sort_unstable();
    let more = names.len() > 8;
    names.truncate(8);
    let mut list = names.iter().map(|(_, n)| *n).collect::<Vec<_>>().join(", ");
    if more {
        list.push('…');
    }
    list
}

/// Nombre de lettres à changer pour passer d'un mot à l'autre (Levenshtein).
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.to_lowercase().chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.to_lowercase().chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let change = diagonal + usize::from(ca != *cb);
            diagonal = row[j + 1];
            row[j + 1] = change.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

fn is_name(token: &str) -> bool {
    token
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
}

/// Noms que le script définit quelque part : variables, paramètres, boucles, fonctions, types.
fn declared<'a>(tokens: &[(u32, &'a str)]) -> BTreeSet<&'a str> {
    let mut names = BTreeSet::new();
    let text = |i: usize| tokens.get(i).map_or("", |t| t.1);
    for (i, &(_, token)) in tokens.iter().enumerate() {
        match token {
            // `local a, b = …`, `for i, v in …`
            "local" | "for" => {
                let mut k = i + 1;
                while is_name(text(k)) && text(k) != "function" {
                    names.insert(text(k));
                    k += 1;
                    // Type annoté : `a: number`.
                    if text(k) == ":" {
                        while !matches!(text(k), "" | "," | "=" | "in" | "local") {
                            k += 1;
                        }
                    }
                    if text(k) != "," {
                        break;
                    }
                    k += 1;
                }
            }
            // `function nom(a: T, b)` : le nom et les paramètres.
            "function" => {
                let mut k = i + 1;
                if is_name(text(k)) {
                    names.insert(text(k));
                }
                while !matches!(text(k), "" | "(") {
                    k += 1;
                }
                let mut depth = 0;
                while k < tokens.len() {
                    match text(k) {
                        "(" | "{" => depth += 1,
                        ")" | "}" => depth -= 1,
                        name if depth == 1 && is_name(name) => {
                            names.insert(name);
                        }
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                    k += 1;
                }
            }
            "type" if is_name(text(i + 1)) => {
                names.insert(text(i + 1));
            }
            // Variable globale : une autre erreur l'explique déjà.
            _ if is_name(token)
                && text(i + 1) == "="
                && !(i > 0 && matches!(text(i - 1), "." | "{" | ",")) =>
            {
                names.insert(token);
            }
            _ => {}
        }
    }
    names
}

/// Mots et signes du script, sans les commentaires ni les textes (remplacés par `""`).
fn tokens(source: &str) -> Vec<(u32, &str)> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let (mut i, mut line) = (0, 1_u32);
    while i < bytes.len() {
        let start = i;
        let c = bytes[i];
        let comment = source[i..].starts_with("--");
        let long = long_bracket(&bytes[if comment { i + 2 } else { i }..]);
        if let Some(level) = long {
            let close = format!("]{}]", "=".repeat(level));
            i = source[i..]
                .find(&close)
                .map_or(bytes.len(), |at| i + at + close.len());
            if !comment {
                out.push((line, "\"\""));
            }
        } else if comment {
            i = source[i..].find('\n').map_or(bytes.len(), |at| i + at);
        } else if matches!(c, b'"' | b'\'' | b'`') {
            i += 1;
            while i < bytes.len() && bytes[i] != c && (c == b'`' || bytes[i] != b'\n') {
                i += if bytes[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(bytes.len());
            out.push((line, "\"\""));
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push((line, &source[start..i]));
        } else if c.is_ascii_digit() {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.') {
                // `1..x` : la suite de points n'appartient pas au nombre.
                if source[i..].starts_with("..") {
                    break;
                }
                i += 1;
            }
            out.push((line, &source[start..i]));
        } else {
            i += 1;
            // Signes doubles, à ne pas confondre avec `.`, `:` et `=`.
            for sign in ["...", "..", "::", "==", "~=", "<=", ">="] {
                if source[start..].starts_with(sign) {
                    i = start + sign.len();
                    break;
                }
            }
            while !source.is_char_boundary(i) {
                i += 1;
            }
            if !c.is_ascii_whitespace() {
                out.push((line, &source[start..i]));
            }
        }
        while !source.is_char_boundary(i) {
            i += 1;
        }
        line += u32::try_from(source[start..i].matches('\n').count()).unwrap_or(0);
    }
    out
}

/// `[[` ou `[==[` : nombre de `=`.
fn long_bracket(bytes: &[u8]) -> Option<usize> {
    let rest = bytes.strip_prefix(b"[")?;
    let level = rest.iter().take_while(|c| **c == b'=').count();
    (rest.get(level) == Some(&b'[')).then_some(level)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(source: &str) -> Vec<(u32, String)> {
        KnownNames::of(&World::new())
            .unknown_in(source)
            .into_iter()
            .map(|u| (u.line, u.name))
            .collect()
    }

    #[test]
    fn habits_from_elsewhere_are_reported() {
        let source = "-- wait(1)\nfunction on_start(self)\n  wait(1)\n  entity.gett(self, \"Data\")\n  \
                      script.Parent.Position = Vector3.new(0, 1, 0)\nend\n";
        assert_eq!(
            names(source),
            [
                (3, "wait".to_owned()),
                (4, "entity.gett".to_owned()),
                (5, "script".to_owned()),
                (5, "Vector3".to_owned())
            ]
        );
        let unknown = KnownNames::of(&World::new()).unknown_in(source);
        assert!(unknown[0].message.contains("timer.after"), "{unknown:?}");
        assert!(unknown[1].message.contains(": get, "), "{unknown:?}");
        let down = KnownNames::of(&World::new()).unknown_in("if input.down(\"a\") then end\n");
        assert!(down[0].message.contains("key_down"), "{down:?}");
    }

    #[test]
    fn names_of_the_script_are_left_alone() {
        let source = "--!strict\ntype Etat = { vies: number }\nlocal a, b: number = 1, 2\n\
            local function tir(cible: EntityId, suite: (number) -> ()) suite(1) cible.x() end\n\
            local M = {}\nfunction M.aide(k) return k.f() end\n\
            for nom, f in pairs({ x = tir }) do f(nom) end\n\
            local t = [[ wait(1) ]] .. `{a} wait(2)` .. 'é wait(3)'\n\
            log.info(t:upper(), math.floor(1.5), b.c(), M.aide(a))\nlocal g = function(z) z() end\n";
        assert_eq!(names(source), []);
    }
}
