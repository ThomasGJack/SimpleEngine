//! Petits outils de lecture du GLSL : parenthèses, déclarations, fonctions d'un nœud.

/// Position de la parenthèse qui ferme celle placée en `start`.
#[must_use]
pub fn matching(text: &str, start: usize, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in text.bytes().enumerate().skip(start) {
        if c == open {
            depth += 1;
        } else if c == close {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Lettre d'un nom de variable (`?` compris, pour `$?1`).
#[must_use]
pub const fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'?'
}

/// Longueur du mot au début de `text`.
#[must_use]
pub fn word_length(text: &str) -> usize {
    text.bytes().take_while(|c| is_word(*c)).count()
}

/// Découpe `(a, f(b, c))` en `a` et `f(b, c)`.
#[must_use]
pub fn split_arguments(text: &str) -> Vec<String> {
    let inner = text
        .strip_prefix('(')
        .and_then(|t| t.strip_suffix(')'))
        .unwrap_or(text);
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in inner.bytes().enumerate() {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b',' if depth == 0 => {
                out.push(inner[start..i].trim().to_owned());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(inner[start..].trim().to_owned());
    out
}

/// Retire les commentaires.
#[must_use]
pub fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('/') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if rest.starts_with("//") {
            rest = rest.find('\n').map_or("", |end| &rest[end..]);
        } else if let Some(body) = rest.strip_prefix("/*") {
            rest = body.find("*/").map_or("", |end| &body[end + 2..]);
        } else {
            out.push('/');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// Découpe du GLSL en déclarations (fonctions, constantes, `#define`).
#[must_use]
pub fn split_declarations(text: &str) -> Vec<String> {
    let text = without_comments(text);
    let mut rest = text.trim();
    let mut out = Vec::new();
    while !rest.is_empty() {
        if rest.starts_with('#') {
            let end = rest.find('\n').unwrap_or(rest.len());
            out.push(rest[..end].trim_end().to_owned());
            rest = rest[end..].trim_start();
            continue;
        }
        let semicolon = rest.find(';');
        let brace = rest.find('{');
        let end = match (semicolon, brace) {
            (Some(s), b) if b.is_none_or(|b| s < b) => s + 1,
            (_, Some(b)) => {
                let close = matching(rest, b, b'{', b'}').map_or(rest.len(), |c| c + 1);
                let after = rest[close..].trim_start();
                if after.starts_with(';') {
                    rest.len() - after.len() + 1
                } else {
                    close
                }
            }
            _ => rest.len(),
        };
        out.push(rest[..end].to_owned());
        rest = rest[end..].trim_start();
    }
    out
}

/// Nom déclaré (fonction ou constante), vide si on ne sait pas : la déclaration est alors gardée.
#[must_use]
pub fn declaration_name(declaration: &str) -> &str {
    let mut words = declaration
        .split([' ', '\t', '\n'])
        .filter(|w| !w.is_empty());
    let name = match words.next() {
        Some("const" | "uniform" | "varying") => words.nth(1),
        Some(first) if !first.starts_with('#') => words.next().filter(|w| {
            w.contains('(')
                || declaration
                    .find(w)
                    .is_some_and(|at| declaration[at + w.len()..].trim_start().starts_with('('))
        }),
        _ => None,
    };
    let name = name.unwrap_or("");
    &name[..word_length(name)]
}

/// Paramètres ajoutés à chaque fonction d'un nœud, pour les variations.
const EXTRA_DEFINITION: &str = ", float _seed_variation_, vec4 _controlled_variation_";
/// Les mêmes, dans les appels.
const EXTRA_CALL: &str = ", _seed_variation_, _controlled_variation_";

/// Noms (avec leur `$name`) des fonctions définies par un nœud.
#[must_use]
pub fn instance_functions(code: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in dollar_names(code) {
        let after = name.1;
        let Some(open) = next_code(code, after).filter(|p| code.as_bytes()[*p] == b'(') else {
            continue;
        };
        let Some(close) = matching(code, open, b'(', b')') else {
            continue;
        };
        let defined = next_code(code, close + 1).is_some_and(|p| code.as_bytes()[p] == b'{');
        let text = &code[name.0..name.1];
        if defined && !out.iter().any(|n| n == text) {
            out.push(text.to_owned());
        }
    }
    out
}

/// Étendue de chaque nom qui contient `$name` ou `$(name)`.
fn dollar_names(code: &str) -> Vec<(usize, usize)> {
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(found) = code[from..].find('$') {
        let at = from + found;
        from = at + 1;
        let end = if code[at..].starts_with("$(name)") {
            at + 7 + word_length(&code[at + 7..])
        } else if word_length(&code[at + 1..]) == 4 && code[at + 1..].starts_with("name") {
            at + 5
        } else {
            continue;
        };
        let start = (0..at)
            .rev()
            .take_while(|i| is_word(bytes[*i]))
            .last()
            .unwrap_or(at);
        out.push((start, end));
    }
    out
}

/// Première position qui n'est pas un espace.
fn next_code(code: &str, from: usize) -> Option<usize> {
    code.bytes()
        .enumerate()
        .skip(from)
        .find(|(_, c)| !c.is_ascii_whitespace())
        .map(|(i, _)| i)
}

/// Fait suivre la graine et les variations à toutes les fonctions propres au nœud (définitions et
/// appels).
#[must_use]
pub fn pass_variations(code: &str, functions: &[String]) -> String {
    // (position de la parenthèse fermante, texte à insérer)
    let mut inserts: Vec<(usize, &str)> = Vec::new();
    for (start, end) in dollar_names(code) {
        if !functions.iter().any(|f| *f == code[start..end]) {
            continue;
        }
        let Some(open) = next_code(code, end).filter(|p| code.as_bytes()[*p] == b'(') else {
            continue;
        };
        let Some(close) = matching(code, open, b'(', b')') else {
            continue;
        };
        let defined = next_code(code, close + 1).is_some_and(|p| code.as_bytes()[p] == b'{');
        let empty = code[open + 1..close].trim().is_empty();
        let text = if defined {
            EXTRA_DEFINITION
        } else {
            EXTRA_CALL
        };
        inserts.push((close, if empty { &text[2..] } else { text }));
    }
    inserts.sort_unstable_by_key(|(at, _)| *at);
    let mut out = String::with_capacity(code.len());
    let mut from = 0;
    for (at, text) in inserts {
        out.push_str(&code[from..at]);
        out.push_str(text);
        from = at;
    }
    out.push_str(&code[from..]);
    out
}

/// Répète les blocs `#for … #end` pour un nœud à nombre d'entrées variable.
#[must_use]
pub fn expand_generic(code: &str, size: usize) -> String {
    let code = code.replace("#count", &size.to_string());
    let mut out = String::new();
    let mut rest = code.as_str();
    while let Some(at) = rest.find("#for") {
        out.push_str(&rest[..at]);
        let body = &rest[at + 4..];
        let end = body.find("#end");
        for i in 1..=size {
            out.push_str(&body[..end.unwrap_or(body.len())].replace('#', &i.to_string()));
        }
        rest = end.map_or("", |e| &body[e + 4..]);
    }
    out.push_str(rest);
    out
}

/// Écrit la taille et le constructeur des tableaux : `vec2 v[] = {a, b}` devient
/// `vec2 v[2] = vec2[2](a, b)`. `sizes` donne la taille des tableaux de réglages.
#[must_use]
pub fn sized_arrays(code: &str, sizes: impl Fn(&str) -> Option<usize>) -> String {
    let mut out = String::with_capacity(code.len());
    let mut rest = code;
    while let Some(at) = rest.find("[]") {
        let (head, after) = (&rest[..at], &rest[at + 2..]);
        out.push_str(head);
        rest = after;
        let value = after.trim_start().strip_prefix('=').map(str::trim_start);
        let Some(value) = value else {
            out.push_str("[]");
            continue;
        };
        let start = after.len() - value.len();
        if value.starts_with('{') {
            let Some(close) = matching(value, 0, b'{', b'}') else {
                out.push_str("[]");
                continue;
            };
            let mut items = split_arguments(value[1..close].trim());
            items.retain(|i| !i.is_empty());
            let words: Vec<&str> = head.split_whitespace().rev().take(2).collect();
            let kind = words.get(1).copied().unwrap_or("float");
            out.push_str(&format!(
                "[{0}] = {kind}[{0}]({1})",
                items.len(),
                items.join(", ")
            ));
            rest = &after[start + close + 1..];
        } else if let Some(size) = sizes(&value[..word_length(value)]) {
            out.push_str(&format!("[{size}]"));
        } else {
            out.push_str("[]");
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn functions_receive_the_variations() {
        let code = "float $(name)_d(vec2 uv) {\n return 1.0;\n}\nfloat $(name)_e(vec2 uv) { return $(name)_d(f(uv)); }";
        let names = instance_functions(code);
        assert_eq!(names, ["$(name)_d", "$(name)_e"]);
        let fixed = pass_variations(code, &names);
        assert!(fixed.contains("$(name)_d(vec2 uv, float _seed_variation_, vec4"));
        assert!(fixed.contains("$(name)_d(f(uv), _seed_variation_, _controlled_variation_)"));
    }

    #[test]
    fn declarations_are_split_and_named() {
        let list = split_declarations(
            "// note\nconst float K = 2.0; /* x */\nvec2 turn(vec2 a) { if (a.x>0.) { return a; } return -a; }\n#define X 1\nfloat last (vec2 a) { return 0.; }",
        );
        let names: Vec<&str> = list.iter().map(|d| declaration_name(d)).collect();
        assert_eq!(names, ["K", "turn", "", "last"]);
    }

    #[test]
    fn arrays_get_their_size() {
        let sizes = |name: &str| (name == "p_pos").then_some(5);
        assert_eq!(
            sized_arrays(
                "vec2 v[] = p_pos;\nconst int n[] = { 4, f(1, 2),\n 3 };",
                sizes
            ),
            "vec2 v[5] = p_pos;\nconst int n[3] = int[3](4, f(1, 2), 3);"
        );
    }

    #[test]
    fn arguments_and_generic_blocks() {
        assert_eq!(split_arguments("(a, f(b, c[1]))"), ["a", "f(b, c[1])"]);
        assert_eq!(
            expand_generic("n=#count; #for a#;#end z", 2),
            "n=2;  a1; a2; z"
        );
    }
}
