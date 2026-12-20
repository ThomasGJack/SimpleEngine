//! Phase 58 : débogueur Luau (points d'arrêt, pas à pas, pile, évaluation).
//!
//! Luau n'offre pas de « hook » de ligne dans la sandbox : un script en mode débogage est
//! **instrumenté** au chargement. Devant chaque ligne qui commence une instruction, on insère
//! `__se_dbg(fichier, ligne);` sur la même ligne (les numéros de ligne ne bougent pas). Pour
//! une ligne d'en-tête de fonction (`function on_tick(self, dt)`), l'appel est placé juste
//! après les paramètres : le point d'arrêt se déclenche à l'entrée de la fonction.
//!
//! `__se_dbg` interroge l'état partagé [`DebugState`] ; s'il faut s'arrêter, il relève la pile
//! (`debug.info`) puis fait `coroutine.yield`. Les appels des scripts en mode débogage sont
//! lancés dans une coroutine : l'hôte récupère la main, le script reste figé au point
//! d'arrêt (son état ECS est intact) jusqu'à `continue` ou `step`.

use std::collections::{BTreeMap, BTreeSet};

use se_command::EntityId;
use serde::Serialize;

/// Nom de la fonction insérée devant les lignes instrumentées.
pub(crate) const DBG_FN: &str = "__se_dbg";

/// Code Luau de `__se_dbg`, compilé avant la sandbox avec `coroutine.yield` et `debug.info`
/// en paramètres (les scripts n'y ont pas accès directement).
pub(crate) const DBG_HELPER: &str = r#"
local hit, yield, info = ...
return function(f: number, l: number)
    if hit(f, l) then
        local stack = {}
        for level = 2, 24 do
            local source, line, name = info(level, "sln")
            if source == nil then
                break
            end
            stack[#stack + 1] = { source, line, name or "" }
        end
        yield(stack)
    end
end
"#;

/// Une ligne de la pile d'appels au moment de l'arrêt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StackFrame {
    /// Script (nom donné au chargement).
    pub source: String,
    /// Fonction (vide pour le corps du script ou une fonction anonyme).
    pub function: String,
    /// Ligne en cours dans ce cadre.
    pub line: u32,
}

/// Où un script est arrêté.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DebugPause {
    /// Script arrêté.
    pub file: String,
    /// Ligne (avant exécution de cette ligne).
    pub line: u32,
    /// Raison : `breakpoint` ou `step`.
    pub reason: &'static str,
    /// Entité dont le `on_tick` est arrêté (absent pour un script global).
    pub entity: Option<EntityId>,
    /// Pile d'appels, du cadre courant vers l'appelant.
    pub stack: Vec<StackFrame>,
}

/// État partagé entre l'hôte et la fonction `__se_dbg` (appelée depuis Luau).
#[derive(Debug, Default)]
pub(crate) struct DebugState {
    /// Fichiers instrumentés, par index (l'index est écrit dans le code instrumenté).
    pub files: Vec<String>,
    /// Points d'arrêt par fichier.
    pub breakpoints: BTreeMap<String, BTreeSet<u32>>,
    /// S'arrêter à la prochaine ligne instrumentée (pas à pas).
    pub step: bool,
    /// Raison du dernier arrêt décidé par `hit`.
    pub last_reason: &'static str,
}

impl DebugState {
    /// Index d'un fichier (ajouté s'il est nouveau).
    pub fn file_index(&mut self, name: &str) -> usize {
        if let Some(i) = self.files.iter().position(|f| f == name) {
            return i;
        }
        self.files.push(name.to_owned());
        self.files.len() - 1
    }

    /// Décide si le script doit s'arrêter à `line` du fichier n° `file`.
    pub fn hit(&mut self, file: usize, line: u32) -> bool {
        if self.step {
            self.step = false;
            self.last_reason = "step";
            return true;
        }
        let hit = self
            .files
            .get(file)
            .and_then(|f| self.breakpoints.get(f))
            .is_some_and(|lines| lines.contains(&line));
        if hit {
            self.last_reason = "breakpoint";
        }
        hit
    }
}

/// Résultat de l'instrumentation d'un script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Instrumented {
    /// Source modifiée (mêmes numéros de ligne).
    pub source: String,
    /// Lignes où un point d'arrêt est possible.
    pub lines: BTreeSet<u32>,
}

/// Mots-clés qui ne commencent jamais une instruction.
const NOT_START: &[&str] = &[
    "end", "else", "elseif", "until", "then", "do", "and", "or", "not", "in",
];

/// Lignes où un point d'arrêt est possible (instructions), sans modifier la source.
#[must_use]
pub fn breakable_lines(source: &str) -> BTreeSet<u32> {
    instrument(source, 0).lines
}

/// Lignes possibles les plus proches de `line` (pour un message d'erreur).
#[must_use]
pub fn nearest_lines(lines: &BTreeSet<u32>, line: u32) -> String {
    let before = lines.range(..line).next_back();
    let after = lines.range(line..).next();
    let near: Vec<String> = before
        .into_iter()
        .chain(after)
        .map(ToString::to_string)
        .collect();
    if near.is_empty() {
        "aucune (pas d'instruction dans ce script)".to_owned()
    } else {
        near.join(", ")
    }
}

/// Contexte d'ouverture pendant l'analyse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Open {
    /// `(`, `{` ou `[` : on est dans une expression.
    Bracket,
    /// Bloc (`function`, `if`, `do`, `repeat`) : on est entre des instructions.
    Block,
}

/// Résumé lexical d'une ligne.
#[derive(Debug, Default)]
struct LineScan {
    /// Premier mot (ou caractère) significatif de la ligne, hors commentaire.
    first: String,
    /// Dernier lexème significatif de la ligne.
    last: String,
    /// Octet où commence un commentaire de fin de ligne (ou longueur de la ligne).
    code_end: usize,
    /// La ligne a ouvert une fonction dont les paramètres sont fermés à la fin de la ligne
    /// (corps sur les lignes suivantes).
    opens_function_body: bool,
}

/// Lexeur ligne par ligne minimal : chaînes, commentaires, crochets longs, profondeur.
struct Scanner {
    stack: Vec<Open>,
    /// Niveau `=` d'une chaîne ou d'un commentaire long ouvert sur une ligne précédente.
    long: Option<usize>,
    /// Profondeur de parenthèses dans laquelle une fonction a été déclarée (pour savoir
    /// quand ses paramètres sont fermés).
    pending_function: Option<usize>,
}

fn long_open(bytes: &[u8], i: usize) -> Option<usize> {
    // `[` suivi de `=`* puis `[`.
    if bytes.get(i) != Some(&b'[') {
        return None;
    }
    let mut j = i + 1;
    while bytes.get(j) == Some(&b'=') {
        j += 1;
    }
    (bytes.get(j) == Some(&b'[')).then_some(j - i - 1)
}

fn long_close(bytes: &[u8], from: usize, level: usize) -> Option<usize> {
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b']' {
            let mut j = i + 1;
            while bytes.get(j) == Some(&b'=') {
                j += 1;
            }
            if bytes.get(j) == Some(&b']') && j - i - 1 == level {
                return Some(j + 1);
            }
        }
        i += 1;
    }
    None
}

impl Scanner {
    fn new() -> Self {
        Self {
            stack: Vec::new(),
            long: None,
            pending_function: None,
        }
    }

    fn in_statement_context(&self) -> bool {
        self.long.is_none() && self.stack.last().is_none_or(|o| *o == Open::Block)
    }

    fn pop_block(&mut self) {
        // `end` / `until` ferment le dernier bloc (les crochets mal fermés sont ignorés).
        while let Some(open) = self.stack.pop() {
            if open == Open::Block {
                break;
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn scan(&mut self, line: &str) -> LineScan {
        let bytes = line.as_bytes();
        let mut out = LineScan {
            code_end: bytes.len(),
            ..LineScan::default()
        };
        let mut i = 0;
        if let Some(level) = self.long {
            match long_close(bytes, 0, level) {
                Some(end) => {
                    self.long = None;
                    i = end;
                }
                None => return out,
            }
        }
        let mut function_opened_here = false;
        while i < bytes.len() {
            let c = bytes[i];
            match c {
                b' ' | b'\t' | b'\r' => i += 1,
                b'-' if bytes.get(i + 1) == Some(&b'-') => {
                    out.code_end = out.code_end.min(i);
                    if let Some(level) = long_open(bytes, i + 2) {
                        match long_close(bytes, i + 2 + level + 2, level) {
                            Some(end) => {
                                i = end;
                                out.code_end = bytes.len();
                                continue;
                            }
                            None => {
                                self.long = Some(level);
                                return out;
                            }
                        }
                    }
                    return out;
                }
                b'"' | b'\'' | b'`' => {
                    let quote = c;
                    let mut j = i + 1;
                    while j < bytes.len() && bytes[j] != quote {
                        if bytes[j] == b'\\' {
                            j += 1;
                        }
                        j += 1;
                    }
                    if out.first.is_empty() {
                        out.first = "\"".to_owned();
                    }
                    out.last = "\"".to_owned();
                    i = (j + 1).min(bytes.len());
                }
                b'[' if long_open(bytes, i).is_some() => {
                    let level = long_open(bytes, i).unwrap_or(0);
                    if out.first.is_empty() {
                        out.first = "\"".to_owned();
                    }
                    out.last = "\"".to_owned();
                    match long_close(bytes, i + level + 2, level) {
                        Some(end) => i = end,
                        None => {
                            self.long = Some(level);
                            return out;
                        }
                    }
                }
                b'(' | b'{' | b'[' => {
                    self.stack.push(Open::Bracket);
                    if out.first.is_empty() {
                        out.first = (c as char).to_string();
                    }
                    out.last = (c as char).to_string();
                    i += 1;
                }
                b')' | b'}' | b']' => {
                    if self.stack.last() == Some(&Open::Bracket) {
                        self.stack.pop();
                    }
                    if out.first.is_empty() {
                        out.first = (c as char).to_string();
                    }
                    out.last = (c as char).to_string();
                    if c == b')'
                        && let Some(depth) = self.pending_function
                        && self.stack.len() == depth
                    {
                        // Paramètres d'une fonction fermés : son corps commence.
                        self.pending_function = None;
                        self.stack.push(Open::Block);
                        function_opened_here = true;
                    }
                    i += 1;
                }
                c if c.is_ascii_alphabetic() || c == b'_' => {
                    let start = i;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_')
                    {
                        i += 1;
                    }
                    let word = &line[start..i];
                    if out.first.is_empty() {
                        out.first = word.to_owned();
                    }
                    out.last = word.to_owned();
                    // `.end` ou `:do` seraient des champs, pas des mots-clés.
                    let is_field = start > 0 && matches!(bytes[start - 1], b'.' | b':');
                    if is_field {
                        continue;
                    }
                    match word {
                        "function" => self.pending_function = Some(self.stack.len()),
                        "if" | "do" | "repeat" => self.stack.push(Open::Block),
                        "end" | "until" => self.pop_block(),
                        _ => {}
                    }
                    function_opened_here &= word != "end";
                }
                c if c.is_ascii_digit() => {
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.')
                    {
                        i += 1;
                    }
                    if out.first.is_empty() {
                        out.first = "0".to_owned();
                    }
                    out.last = "0".to_owned();
                }
                _ => {
                    // Opérateurs : on garde 1 ou 2 caractères (`..`, `==`, `+=`…).
                    let mut j = i + 1;
                    if j < bytes.len()
                        && b"=.<>~/".contains(&bytes[j])
                        && !bytes[j].is_ascii_alphanumeric()
                    {
                        j += 1;
                    }
                    let op = &line[i..j];
                    if out.first.is_empty() {
                        out.first = op.to_owned();
                    }
                    out.last = op.to_owned();
                    i = j;
                }
            }
        }
        out.opens_function_body = function_opened_here;
        out
    }
}

/// La ligne précédente laisse-t-elle une expression ouverte ?
fn continues(last: &str) -> bool {
    matches!(
        last,
        "," | "="
            | "+"
            | "-"
            | "*"
            | "/"
            | "//"
            | "%"
            | "^"
            | ".."
            | "=="
            | "~="
            | "<"
            | "<="
            | ">"
            | ">="
            | "and"
            | "or"
            | "not"
            | "."
            | ":"
            | "+="
            | "-="
            | "*="
            | "/="
            | "..="
            | "local"
            | "return"
            | "in"
            | "#"
    )
}

/// Instrumente `source` (fichier n° `file`) pour le débogueur.
pub(crate) fn instrument(source: &str, file: usize) -> Instrumented {
    let mut scanner = Scanner::new();
    let mut lines = BTreeSet::new();
    let mut out = String::with_capacity(source.len() + source.len() / 4);
    let mut prev_last = String::new();
    for (index, line) in source.split('\n').enumerate() {
        let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
        if index > 0 {
            out.push('\n');
        }
        let context = scanner.in_statement_context();
        let scan = scanner.scan(line);
        let starts_statement = context
            && !continues(&prev_last)
            && !scan.first.is_empty()
            && scan
                .first
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && !NOT_START.contains(&scan.first.as_str());
        if starts_statement {
            lines.insert(number);
            let call = format!("{DBG_FN}({file}, {number});");
            let is_header =
                scan.opens_function_body && (scan.first == "function" || scan.first == "local");
            if is_header {
                // Après les paramètres : déclenché à l'entrée de la fonction.
                let (code, comment) = line.split_at(scan.code_end.min(line.len()));
                out.push_str(code.trim_end_matches([' ', '\t', '\r']));
                out.push(' ');
                out.push_str(&call);
                out.push(' ');
                out.push_str(comment);
            } else {
                let indent = line.len() - line.trim_start().len();
                out.push_str(&line[..indent]);
                out.push_str(&call);
                out.push(' ');
                out.push_str(&line[indent..]);
            }
        } else {
            out.push_str(line);
        }
        if !scan.last.is_empty() {
            prev_last = scan.last;
        }
    }
    Instrumented { source: out, lines }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = r#"--!strict
local SPEED: number = 2

local t = {
    a = 1,
    b = "x",
}

function on_tick(self: number, dt: number)
    local tr = entity.get(self, "Transform")
    if tr.translation[1] > 10 then
        tr.translation[1] = 0
    else
        tr.translation[1] += SPEED
            * dt
    end
    world.query("Name", function(id)
        log.info("vu " .. id)
    end)
    entity.set(self, "Transform", tr) -- commentaire
end
--[[ long
commentaire ]]
local s = [[
texte
]]
"#;

    #[test]
    fn statement_lines_only() {
        let lines: Vec<u32> = breakable_lines(SCRIPT).into_iter().collect();
        assert_eq!(lines, vec![2, 4, 9, 10, 11, 12, 14, 17, 18, 20, 24]);
    }

    #[test]
    fn instrumented_source_keeps_line_numbers() {
        let inst = instrument(SCRIPT, 3);
        assert_eq!(inst.source.lines().count(), SCRIPT.lines().count());
        let header = inst.source.lines().nth(8).unwrap();
        assert_eq!(
            header,
            "function on_tick(self: number, dt: number) __se_dbg(3, 9); "
        );
        let body = inst.source.lines().nth(9).unwrap();
        assert!(body.starts_with("    __se_dbg(3, 10); local tr"));
        // Le code instrumenté compile.
        let lua = mlua::Lua::new();
        lua.load(&inst.source).into_function().unwrap();
    }

    #[test]
    fn nearest_lines_are_listed() {
        let lines = breakable_lines(SCRIPT);
        assert_eq!(nearest_lines(&lines, 7), "4, 9");
        assert_eq!(
            nearest_lines(&BTreeSet::new(), 3),
            "aucune (pas d'instruction dans ce script)"
        );
    }

    #[test]
    fn hit_logic() {
        let mut state = DebugState::default();
        let f = state.file_index("a.luau");
        state
            .breakpoints
            .entry("a.luau".into())
            .or_default()
            .insert(4);
        assert!(!state.hit(f, 3));
        assert!(state.hit(f, 4));
        assert_eq!(state.last_reason, "breakpoint");
        state.step = true;
        assert!(state.hit(f, 9));
        assert_eq!(state.last_reason, "step");
        assert!(!state.hit(f, 9));
    }
}
