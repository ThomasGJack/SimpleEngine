//! Phase 58 : auto-complétion Luau (éditeur de code, outil MCP `complete_script`).
//!
//! Les propositions viennent de la source unique de l'API ([`crate::spec`]).

use serde::Serialize;

use crate::spec::{API_EVENTS, API_TYPES, ApiFunction, module_doc};

/// Nature d'une proposition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionKind {
    /// Mot-clé Luau (`local`, `function`…).
    Keyword,
    /// Fonction de l'API ou de la bibliothèque standard.
    Function,
    /// Champ d'un module (`entity.get`) ou nom de composant.
    Field,
    /// Variable ou fonction locale du fichier.
    Local,
    /// Module global (`entity`, `math`…).
    Global,
}

/// Une proposition d'auto-complétion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Completion {
    /// Texte affiché.
    pub label: String,
    /// Nature.
    pub kind: CompletionKind,
    /// Signature ou description courte.
    pub detail: String,
    /// Texte qui remplace le mot en cours.
    pub insert: String,
}

/// Mots-clés Luau.
pub const KEYWORDS: &[&str] = &[
    "and", "break", "continue", "do", "else", "elseif", "end", "false", "for", "function", "if",
    "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "type", "until",
    "while", "export",
];

/// Décalage (en octets) du curseur `line`/`column` (base 1, colonne en caractères).
fn offset_of(source: &str, line: u32, column: u32) -> usize {
    let mut offset = 0;
    for (i, l) in source.split_inclusive('\n').enumerate() {
        if i + 1 == line as usize {
            let col = column.saturating_sub(1) as usize;
            let within: usize = l
                .trim_end_matches('\n')
                .chars()
                .take(col)
                .map(char::len_utf8)
                .sum();
            return offset + within;
        }
        offset += l.len();
    }
    source.len()
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Noms déclarés dans le fichier : `local x`, `local function f`, `function f`, paramètres.
#[must_use]
pub fn declared_names(source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let tokens: Vec<&str> = source
        .split(|c: char| !is_ident(c) && c != ',')
        .flat_map(|t| t.split(','))
        .filter(|t| !t.is_empty())
        .collect();
    for (i, t) in tokens.iter().enumerate() {
        if (*t == "local" || *t == "function" || *t == "for")
            && let Some(next) = tokens.get(i + 1)
        {
            let next = if *next == "function" {
                tokens.get(i + 2).copied().unwrap_or("")
            } else {
                next
            };
            if !next.is_empty()
                && !KEYWORDS.contains(&next)
                && next.chars().next().is_some_and(|c| !c.is_ascii_digit())
            {
                names.push(next.to_owned());
            }
        }
    }
    // Paramètres : function f(a, b: number)
    for part in source.split("function").skip(1) {
        if let (Some(open), Some(close)) = (part.find('('), part.find(')'))
            && open < close
        {
            for p in part[open + 1..close].split(',') {
                let name = p.split(':').next().unwrap_or("").trim();
                if !name.is_empty() && name.chars().all(is_ident) && name != "..." {
                    names.push(name.to_owned());
                }
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

/// Propositions pour le curseur `line`/`column` (base 1). `components` : noms du registre,
/// proposés dans la chaîne d'un `entity.get/set/patch/remove` ou `world.query`. `functions` :
/// API disponible ([`crate::api_functions`]).
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn complete(
    source: &str,
    line: u32,
    column: u32,
    components: &[String],
    functions: &[ApiFunction],
) -> Vec<Completion> {
    let cursor = offset_of(source, line, column);
    let before = &source[..cursor];
    let line_before = before.rsplit('\n').next().unwrap_or("");

    // Dans une chaîne d'un appel qui attend un composant ?
    let quotes = line_before.matches('"').count();
    if quotes % 2 == 1 {
        let open = line_before.rfind('"').unwrap_or(0);
        let prefix = &line_before[open + 1..];
        let call = &line_before[..open];
        let wants_component = [
            "entity.get(",
            "entity.set(",
            "entity.patch(",
            "entity.remove(",
            "world.query(",
        ]
        .iter()
        .any(|c| call.contains(c));
        if !wants_component {
            return Vec::new();
        }
        return components
            .iter()
            .filter(|c| c.starts_with(prefix))
            .map(|c| Completion {
                label: c.clone(),
                kind: CompletionKind::Field,
                detail: "composant du registre".to_owned(),
                insert: c.clone(),
            })
            .collect();
    }

    let word_start = line_before
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_ident(*c))
        .last()
        .map_or(line_before.len(), |(i, _)| i);
    let prefix = &line_before[word_start..];
    let head = &line_before[..word_start];

    // Après `module.` ou `module:`
    if let Some(rest) = head.strip_suffix('.').or_else(|| head.strip_suffix(':')) {
        let module: String = rest
            .chars()
            .rev()
            .take_while(|c| is_ident(*c))
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let module = if head.ends_with(':') {
            "string"
        } else {
            module.as_str()
        };
        return functions
            .iter()
            .filter(|f| !module.is_empty() && f.module == module && f.name.starts_with(prefix))
            .map(|f| Completion {
                label: f.name.clone(),
                kind: if f.params.is_some() {
                    CompletionKind::Function
                } else {
                    CompletionKind::Field
                },
                detail: format!("{} — {}", f.signature(), f.doc),
                insert: f.name.clone(),
            })
            .collect();
    }

    let mut out: Vec<Completion> = Vec::new();
    let mut push = |label: &str, kind, detail: String| {
        if label.starts_with(prefix)
            && label != prefix
            && !out.iter().any(|c: &Completion| c.label == label)
        {
            out.push(Completion {
                label: label.to_owned(),
                kind,
                detail,
                insert: label.to_owned(),
            });
        }
    };
    for name in declared_names(source) {
        push(
            &name,
            CompletionKind::Local,
            "déclaré dans ce fichier".to_owned(),
        );
    }
    for f in functions {
        if f.module.is_empty() {
            let detail = format!("{} — {}", f.signature(), f.doc);
            push(&f.name, CompletionKind::Function, detail);
        } else {
            push(
                &f.module,
                CompletionKind::Global,
                module_doc(&f.module).to_owned(),
            );
        }
    }
    // Annotation de type : `local cible: V` propose `Vec3`.
    if head.trim_end().ends_with(':') {
        for t in API_TYPES {
            push(t.name, CompletionKind::Global, t.doc.to_owned());
        }
    }
    for k in KEYWORDS {
        push(k, CompletionKind::Keyword, "mot-clé".to_owned());
    }
    // Événements du moteur : la fonction entière, prête à remplir.
    let after_function = head.trim_end().ends_with("function");
    if (after_function || head.trim().is_empty()) && !prefix.is_empty() {
        for e in API_EVENTS.iter().filter(|e| e.name.starts_with(prefix)) {
            let signature = e.signature();
            let header = if after_function {
                signature.trim_start_matches("function ")
            } else {
                &signature
            };
            out.push(Completion {
                label: e.name.to_owned(),
                kind: CompletionKind::Function,
                detail: format!("{signature} — {}", e.doc),
                insert: format!("{header}\n    \nend"),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn complete(source: &str, line: u32, column: u32, components: &[String]) -> Vec<Completion> {
        let api: Vec<ApiFunction> = crate::base_api().map(ApiFunction::from).collect();
        super::complete(source, line, column, components, &api)
    }

    fn labels(c: &[Completion]) -> Vec<&str> {
        c.iter().map(|c| c.label.as_str()).collect()
    }

    #[test]
    fn module_fields() {
        let src = "local t = entity.g";
        let c = complete(src, 1, 19, &[]);
        assert_eq!(labels(&c), vec!["get"]);
        assert!(c[0].detail.contains("composant"));
        let all = complete("entity.", 1, 8, &[]);
        assert_eq!(all.len(), 12);
    }

    #[test]
    fn components_in_strings() {
        let comps = vec![
            "Transform".to_owned(),
            "Sprite".to_owned(),
            "Name".to_owned(),
        ];
        let c = complete("entity.get(self, \"Tr", 1, 21, &comps);
        assert_eq!(labels(&c), vec!["Transform"]);
        assert!(complete("log.info(\"Tr", 1, 13, &comps).is_empty());
    }

    #[test]
    fn locals_keywords_and_globals() {
        let src =
            "local SPEED = 2\nfunction on_tick(self, dt)\n  sp\nend\nlocal function helper() end\n";
        let c = complete(src, 3, 5, &[]);
        assert!(labels(&c).is_empty(), "sensible à la casse : {c:?}");
        let c = complete("local SPEED = 2\nSP", 2, 3, &[]);
        assert_eq!(labels(&c), vec!["SPEED"]);
        let c = complete("function on_tick(self, dt)\n  d\nend", 2, 4, &[]);
        assert!(labels(&c).contains(&"dt"));
        assert!(labels(&c).contains(&"do"));
        let c = complete("en", 1, 3, &[]);
        assert!(labels(&c).contains(&"entity"));
        assert!(labels(&c).contains(&"end"));
        assert!(declared_names(src).contains(&"helper".to_owned()));
    }

    #[test]
    fn events_and_types() {
        let c = complete("on_cl", 1, 6, &[]);
        assert_eq!(labels(&c), vec!["on_click"]);
        assert!(c[0].insert.starts_with("function on_click(self: EntityId"));
        let c = complete("function on_en", 1, 15, &[]);
        assert!(c[0].insert.starts_with("on_enter(self"));
        let c = complete("local cible: Ve", 1, 16, &[]);
        assert_eq!(labels(&c), vec!["Vec2", "Vec3"]);
    }

    #[test]
    fn method_call_on_string() {
        let c = complete("local s = name:up", 1, 18, &[]);
        assert_eq!(labels(&c), vec!["upper"]);
    }
}
