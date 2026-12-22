//! Réécriture des appels Luau dépassés : seuls les noms changent, jamais la mise en forme, les
//! commentaires ni les textes entre guillemets.

use std::ops::Range;

use crate::{Kind, Replacements};

/// Un appel que l'outil ne peut pas réécrire seul.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualFix {
    /// Ligne, à partir de 1.
    pub line: usize,
    /// Ce qu'il faut écrire.
    pub message: String,
}

/// Résultat de [`rewrite_luau`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rewrite {
    /// Nouveau texte.
    pub text: String,
    /// Appels réécrits : ligne, ancien nom, nouveau nom.
    pub changed: Vec<(usize, String, String)>,
    /// Appels laissés à la main (arguments différents, nom masqué par une variable).
    pub manual: Vec<ManualFix>,
}

/// Réécrit les fonctions dépassées de `source`.
#[must_use]
pub fn rewrite_luau(source: &str, table: &Replacements) -> Rewrite {
    let mut out = Rewrite::default();
    if table.of(Kind::Luau).next().is_none() {
        source.clone_into(&mut out.text);
        return out;
    }
    let words = words(source);
    let text = |w: &Range<usize>| &source[w.clone()];
    // Modules masqués par une variable, un paramètre ou une fonction du script.
    let shadowed = |module: &str| {
        words.iter().enumerate().any(|(i, w)| {
            text(w) == module
                && words[..i]
                    .last()
                    .is_some_and(|p| matches!(text(p), "local" | "function" | "for"))
        })
    };
    let mut copied = 0;
    for pair in words.windows(2) {
        let [module, function] = pair else { continue };
        let between = &source[module.end..function.start];
        if between.trim() != "." || follows_access(source, module.start) {
            continue;
        }
        let name = format!("{}.{}", text(module), text(function));
        let Some(entry) = table.find(Kind::Luau, &name) else {
            continue;
        };
        let line = source[..module.start].matches('\n').count() + 1;
        let new_module = entry.new.split('.').next().unwrap_or_default();
        if shadowed(text(module)) {
            continue;
        }
        if !entry.is_rename() || shadowed(new_module) {
            out.manual.push(ManualFix {
                line,
                message: format!("« {name} » : écrire {}", entry.writing()),
            });
            continue;
        }
        out.text.push_str(&source[copied..module.start]);
        out.text.push_str(&entry.new);
        copied = function.end;
        out.changed.push((line, name, entry.new.clone()));
    }
    out.text.push_str(&source[copied..]);
    out
}

/// `true` si le mot qui commence en `start` est lui-même un champ (`a.entity`, `a:entity`).
fn follows_access(source: &str, start: usize) -> bool {
    let before = source[..start].trim_end();
    (before.ends_with('.') && !before.ends_with("..")) || before.ends_with(':')
}

/// Identifiants du script, hors commentaires et textes.
fn words(source: &str) -> Vec<Range<usize>> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'-' if bytes.get(i + 1) == Some(&b'-') => {
                i = match long_bracket(source, i + 2) {
                    Some(end) => end,
                    None => source[i..].find('\n').map_or(bytes.len(), |n| i + n),
                };
            }
            b'[' => i = long_bracket(source, i).unwrap_or(i + 1),
            quote @ (b'"' | b'\'' | b'`') => {
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                out.push(start..i);
            }
            // Un nombre (`0x1F`, `1e5`) n'est pas un identifiant.
            c if c.is_ascii_digit() => {
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    out
}

/// Fin du bloc `[[…]]` ou `[=[…]=]` qui commence en `start`, s'il y en a un.
fn long_bracket(source: &str, start: usize) -> Option<usize> {
    let rest = source.get(start..)?.strip_prefix('[')?;
    let level = rest.len() - rest.trim_start_matches('=').len();
    if !rest[level..].starts_with('[') {
        return None;
    }
    let close = format!("]{}]", "=".repeat(level));
    Some(
        rest.find(&close)
            .map_or(source.len(), |n| start + 1 + n + close.len()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Replacements {
        Replacements::from_toml(
            r#"
[[replaced]]
kind = "luau"
old = "entity.find"
new = "world.find"
since = "0.3.0"
removed_in = "0.5.0"
[[replaced]]
kind = "luau"
old = "entity.move"
new = "entity.patch"
write = "entity.patch(id, \"Transform\", { translation = { x, y } })"
adapter = "function(new, id, x, y) return new(id, 'Transform', { translation = { x, y } }) end"
since = "0.3.0"
removed_in = "0.5.0"
"#,
            "t",
        )
        .unwrap()
    }

    #[test]
    fn only_calls_are_rewritten() {
        let source = "-- entity.find reste\nlocal a = entity.find(\"entity.find é\")\n--[[ entity.find\n]] entity . find(1)\nlocal t = autre.entity.find .. [[entity.find]]\nentity.finder()\n";
        let out = rewrite_luau(source, &table());
        assert_eq!(
            out.text,
            "-- entity.find reste\nlocal a = world.find(\"entity.find é\")\n--[[ entity.find\n]] world.find(1)\nlocal t = autre.entity.find .. [[entity.find]]\nentity.finder()\n"
        );
        assert_eq!(out.changed.len(), 2);
        assert_eq!(out.changed[0].0, 2);
        assert!(out.manual.is_empty());
        // Une seconde passe ne change plus rien.
        assert!(rewrite_luau(&out.text, &table()).changed.is_empty());
    }

    #[test]
    fn changed_arguments_are_left_to_the_author() {
        let out = rewrite_luau("\nentity.move(self, 1, 2)", &table());
        assert!(out.changed.is_empty());
        assert_eq!(out.manual[0].line, 2);
        assert!(out.manual[0].message.contains("entity.patch(id"));
    }

    #[test]
    fn a_local_with_the_same_name_is_not_the_api() {
        let source = "local entity = {}\nentity.find()";
        assert_eq!(rewrite_luau(source, &table()).text, source);
        // Le nouveau module est masqué : à corriger à la main.
        let out = rewrite_luau("local world = 1\nentity.find()", &table());
        assert_eq!(out.manual.len(), 1);
    }
}
