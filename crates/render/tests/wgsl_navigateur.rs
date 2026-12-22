//! Les programmes de dessin restent acceptés par les navigateurs.
//!
//! La norme WGSL interdit de mélanger `^`, `&`, `|` ou un décalage avec un autre calcul sans
//! parenthèses. Le lecteur du PC l'accepte, Chromium refuse alors tout le programme : l'image du
//! joueur ne vient jamais.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

fn shaders(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            shaders(&path, found);
        } else if path.extension().is_some_and(|e| e == "wgsl") {
            found.push(path);
        }
    }
}

/// Opérateurs déjà vus au même niveau de parenthèses.
#[derive(Clone, Copy, Default)]
struct Level {
    bitwise: Option<char>,
    shift: bool,
    arithmetic: bool,
}

impl Level {
    fn is_mixed(self) -> bool {
        usize::from(self.bitwise.is_some()) + usize::from(self.shift) + usize::from(self.arithmetic)
            > 1
    }
}

/// Lignes où un calcul binaire est mélangé sans parenthèses.
fn mixed_lines(source: &str) -> Vec<usize> {
    let mut lines = Vec::new();
    let mut levels = vec![Level::default()];
    for (index, line) in source.lines().enumerate() {
        let code: Vec<char> = line
            .split("//")
            .next()
            .unwrap_or_default()
            .chars()
            .collect();
        let mut previous = ' ';
        let mut i = 0;
        while i < code.len() {
            let c = code[i];
            let next = code.get(i + 1).copied().unwrap_or(' ');
            // Un signe devant une valeur (`-x`, `&x`, `*p`) n'est pas un calcul à deux.
            let binary = previous.is_alphanumeric() || matches!(previous, '_' | ')' | ']');
            let mut width = 1;
            let level = levels.last_mut().unwrap();
            match c {
                '(' | '[' => levels.push(Level::default()),
                ')' | ']' => {
                    if levels.len() > 1 {
                        levels.pop();
                    }
                }
                '{' | '}' | ';' | ',' | ':' => *level = Level::default(),
                '&' | '|' if next == c => {
                    *level = Level::default();
                    width = 2;
                }
                '<' | '>' if next == c && code.get(i + 2) == Some(&' ') => {
                    level.shift = true;
                    width = 2;
                }
                '=' | '<' | '>' | '!' => *level = Level::default(),
                '^' | '&' | '|' if binary && next != '=' => {
                    if level.bitwise.is_some_and(|seen| seen != c) {
                        lines.push(index + 1);
                    }
                    level.bitwise = Some(c);
                }
                '+' | '-' | '*' | '/' | '%' if binary && next != '=' && next != '>' => {
                    level.arithmetic = true;
                }
                _ => {}
            }
            if levels.last().unwrap().is_mixed() {
                lines.push(index + 1);
                *levels.last_mut().unwrap() = Level::default();
            }
            if !c.is_whitespace() {
                previous = c;
            }
            i += width;
        }
    }
    lines.dedup();
    lines
}

#[test]
fn the_check_sees_a_mix_and_accepts_parentheses() {
    assert_eq!(mixed_lines("let h = a * 3u ^ b;"), [1]);
    assert_eq!(mixed_lines("let h = a + b << 2u;"), [1]);
    assert_eq!(mixed_lines("let h = a & b | c;"), [1]);
    assert!(mixed_lines("let h = (a * 3u) ^ (b << 2u); let p = &q; let c = -a * 2.0;").is_empty());
    assert!(mixed_lines("if (a & 1u) != 0u && b + 1u > 2u { return a ^ b ^ c; }").is_empty());
}

#[test]
fn browsers_accept_every_shader() {
    let mut files = Vec::new();
    shaders(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(files.len() > 20, "programmes de dessin introuvables");
    let mut wrong = Vec::new();
    for file in files {
        let source = std::fs::read_to_string(&file).unwrap();
        for line in mixed_lines(&source) {
            wrong.push(format!("{}:{line}", file.display()));
        }
    }
    assert!(
        wrong.is_empty(),
        "calculs refusés par les navigateurs, à entourer de parenthèses :\n{}",
        wrong.join("\n")
    );
}
