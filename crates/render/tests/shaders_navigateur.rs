//! Règles que les navigateurs vérifient dans les shaders et que le moteur, hors navigateur,
//! laisse passer : un shader refusé rend le jeu en ligne tout gris.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

fn shaders(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            shaders(&path, out);
        } else if path.extension().is_some_and(|e| e == "wgsl") {
            out.push(path);
        }
    }
}

/// Lignes où `^` côtoie une autre opération sans parenthèses, ce que WGSL interdit.
fn mixed_xor(source: &str) -> Vec<usize> {
    let mut bad = Vec::new();
    // Pour chaque parenthèse ouverte : (`^` vu, autre opération vue).
    let mut stack = vec![(false, false)];
    for (number, line) in source.lines().enumerate() {
        let code = line.split("//").next().unwrap_or_default().as_bytes();
        let mut i = 0;
        while let Some(&c) = code.get(i) {
            let next = code.get(i + 1).copied().unwrap_or(b' ');
            let depth = stack.len();
            let top = stack.last_mut().unwrap();
            match c {
                b'(' | b'[' => stack.push((false, false)),
                b')' | b']' if depth > 1 => {
                    stack.pop();
                }
                b',' | b';' | b'{' | b'}' | b'=' => *top = (false, false),
                b'^' if next != b'=' => top.0 = true,
                b'*' | b'/' | b'%' | b'+' => top.1 = true,
                b'<' | b'>' if next == c => {
                    top.1 = true;
                    i += 1;
                }
                _ => {}
            }
            if stack.last().is_some_and(|t| t.0 && t.1) {
                bad.push(number + 1);
                stack.last_mut().unwrap().1 = false;
            }
            i += 1;
        }
    }
    bad.dedup();
    bad
}

#[test]
fn xor_is_never_mixed_without_parentheses() {
    assert_eq!(mixed_xor("let h = a * 3u ^ b;"), [1]);
    assert_eq!(
        mixed_xor("let h = (a * 3u) ^ (b >> 2u);\nh ^= h >> 3u;"),
        []
    );
    let mut files = Vec::new();
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for name in ["render", "render2d", "client"] {
        shaders(&crates.join(name).join("src"), &mut files);
    }
    assert!(files.len() > 30);
    for file in files {
        let lines = mixed_xor(&std::fs::read_to_string(&file).unwrap());
        assert_eq!(lines, [], "{} : `^` sans parenthèses", file.display());
    }
}
