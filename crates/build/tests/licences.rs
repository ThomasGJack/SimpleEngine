//! Licences des briques embarquées dans ce que nous distribuons, et dans ce que distribuent les
//! créateurs de jeux.
//!
//! Le test relit l'arbre des dépendances de chaque programme livré (jeux par plateforme, serveur,
//! navigateur, éditeur et installeur) avec `cargo tree`, retrouve le texte de chaque licence et
//! compare le tout à `data/licences/tiers.json`. Il échoue si une brique manque à la liste, si sa
//! licence n'est pas acceptée par `data/licences/regles.toml`, ou si son texte est introuvable.
//!
//! Après un changement de dépendance :
//! `SE_UPDATE_LICENCES=1 cargo test -p se_build --test licences`

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use se_build::licences::{Component, ThirdParty};
use serde::Deserialize;
use serde_json::Value;

const RULES: &str = "crates/build/data/licences/regles.toml";
const LIST: &str = "crates/build/data/licences/tiers.json";
const UPDATE: &str = "SE_UPDATE_LICENCES=1 cargo test -p se_build --test licences";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    version: u32,
    #[serde(rename = "licence")]
    licences: Vec<Accepted>,
    #[serde(rename = "oubli")]
    missing: Vec<Missing>,
    #[serde(rename = "interne")]
    nested: Vec<Nested>,
    rust: RustLibrary,
    #[serde(rename = "piece")]
    pieces: Vec<Piece>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Accepted {
    id: String,
    raison: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Missing {
    /// Noms, avec `*` final possible.
    paquets: Vec<String>,
    texte: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nested {
    paquet: String,
    #[serde(default)]
    joindre: Vec<String>,
    #[serde(default)]
    ignorer: Vec<String>,
    #[serde(default)]
    raison: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RustLibrary {
    paquets: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Piece {
    nom: String,
    #[serde(rename = "crate")]
    package: String,
    licence: String,
    source: String,
    textes: Vec<String>,
    /// Livrée seulement avec les programmes de ce système (`windows`).
    #[serde(default)]
    systeme: Option<String>,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rules() -> Rules {
    let text = std::fs::read_to_string(root().join(RULES)).expect("règles lisibles");
    let rules: Rules = toml::from_str(&text).expect("règles valides");
    assert_eq!(rules.version, 1);
    rules
}

/// Lance cargo, d'abord sans réseau ; sinon il télécharge les paquets des autres plateformes.
fn cargo(args: &[&str]) -> String {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let run = |offline: Option<&str>| {
        Command::new(&cargo)
            .current_dir(root())
            .args(args)
            .arg("--locked")
            .args(offline)
            .output()
            .expect("cargo ne se lance pas")
    };
    let mut output = run(Some("--offline"));
    if !output.status.success() {
        output = run(None);
    }
    assert!(
        output.status.success(),
        "cargo {} a échoué :\n{}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("sortie de cargo en UTF-8")
}

/// Processeurs des trois systèmes de bureau.
const DESKTOPS: [(&str, [&str; 2]); 3] = [
    (
        "windows",
        ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"],
    ),
    (
        "linux",
        ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"],
    ),
    ("macos", ["x86_64-apple-darwin", "aarch64-apple-darwin"]),
];
const GAME: &[&str] = &["-p", "client", "--no-default-features"];
const PAGE: &[&str] = &["-p", "client", "--no-default-features", "--features=page"];
const STEAM: &[&str] = &["-p", "client", "--no-default-features", "--features=steam"];
const SERVER: &[&str] = &["-p", "server"];
const ENGINE: &[&str] = &["-p", "editor", "-p", "client", "-p", "server"];
const TEAM: &[&str] = &["-p", "se_team", "--features=server"];
const TEAM_TARGET: [&str; 1] = ["x86_64-unknown-linux-musl"];
const INSTALLER: &[&str] = &["-p", "installer"];
const ANDROID: &[&str] = &["-p", "se_android"];
const ANDROID_TARGETS: [&str; 2] = ["aarch64-linux-android", "x86_64-linux-android"];
const BROWSER: [&str; 1] = ["wasm32-unknown-unknown"];

/// Paquet dans un programme : nom et version.
type Package = (String, String);

/// Paquets liés dans ce que compile `cargo build <args>` : ni outils de build, ni macros.
fn linked(args: &[&str], targets: &[&str]) -> BTreeSet<Package> {
    let mut found = BTreeSet::new();
    for target in targets {
        let mut all = vec!["tree", "--edges=normal,no-proc-macro", "--prefix=none"];
        all.extend(["--format={p}", "--target", target]);
        all.extend(args);
        for line in cargo(&all).lines().filter(|l| !l.trim().is_empty()) {
            let mut words = line.split(' ');
            let name = words.next().expect("nom").to_owned();
            let version = words.next().and_then(|v| v.strip_prefix('v'));
            found.insert((name, version.expect("version").to_owned()));
        }
    }
    found
}

/// Programmes distribués, par `Program::id`.
fn programs() -> BTreeMap<String, BTreeSet<Package>> {
    let android = linked(ANDROID, &ANDROID_TARGETS);
    let mut all = BTreeMap::from([
        ("web".to_owned(), linked(&["-p", "se_web"], &BROWSER)),
        ("page".to_owned(), linked(PAGE, &["wasm32-wasip1"])),
        ("demos".to_owned(), linked(&["-p", "se_demos"], &BROWSER)),
        ("equipe".to_owned(), linked(TEAM, &TEAM_TARGET)),
    ]);
    for (system, targets) in DESKTOPS {
        let game = linked(GAME, &targets);
        // L'installation contient aussi l'installeur et les runtimes copiés dans les jeux.
        let mut engine = linked(ENGINE, &targets);
        engine.extend(linked(INSTALLER, &targets));
        engine.extend(game.iter().chain(&android).cloned());
        all.insert(format!("editeur-{system}"), engine);
        all.insert(format!("jeu-{system}"), game);
        all.insert(format!("steam-{system}"), linked(STEAM, &targets));
        all.insert(format!("serveur-{system}"), linked(SERVER, &targets));
    }
    all.insert("jeu-android".to_owned(), android);
    all
}

/// Licences possibles d'une expression SPDX : chaque choix est la liste des licences à respecter
/// ensemble. Les anciennes écritures (`MIT/Apache-2.0`) sont lues comme `OR`.
fn choices(expression: &str) -> Result<Vec<Vec<String>>, String> {
    let spaced = expression
        .replace('/', " OR ")
        .replace('(', " ( ")
        .replace(')', " ) ");
    let words: Vec<&str> = spaced.split_whitespace().collect();
    let mut at = 0;
    let found = any_of(&words, &mut at)?;
    if at == words.len() {
        Ok(found)
    } else {
        Err(format!("expression « {expression} » illisible"))
    }
}

fn any_of(words: &[&str], at: &mut usize) -> Result<Vec<Vec<String>>, String> {
    let mut found = all_of(words, at)?;
    while words.get(*at) == Some(&"OR") {
        *at += 1;
        found.extend(all_of(words, at)?);
    }
    Ok(found)
}

fn all_of(words: &[&str], at: &mut usize) -> Result<Vec<Vec<String>>, String> {
    let mut found = one(words, at)?;
    while words.get(*at) == Some(&"AND") {
        *at += 1;
        let right = one(words, at)?;
        found = found
            .iter()
            .flat_map(|left| right.iter().map(move |r| [left.as_slice(), r].concat()))
            .collect();
    }
    Ok(found)
}

fn one(words: &[&str], at: &mut usize) -> Result<Vec<Vec<String>>, String> {
    let word = *words.get(*at).ok_or("licence vide ou incomplète")?;
    *at += 1;
    match word {
        "(" => {
            let inner = any_of(words, at)?;
            if words.get(*at) != Some(&")") {
                return Err("parenthèse non fermée".to_owned());
            }
            *at += 1;
            Ok(inner)
        }
        ")" | "OR" | "AND" | "WITH" => Err(format!("« {word} » mal placé")),
        id if words.get(*at) == Some(&"WITH") => {
            let exception = words.get(*at + 1).ok_or("exception absente")?;
            *at += 2;
            Ok(vec![vec![format!("{id} WITH {exception}")]])
        }
        id => Ok(vec![vec![id.to_owned()]]),
    }
}

/// Phrase qui trahit chaque licence dans son texte.
fn is_text_of(id: &str, text: &str) -> bool {
    let has = |words: &str| text.contains(words);
    match id {
        "MIT" => has("Permission is hereby granted, free of charge") && has("shall be included"),
        "MIT-0" => has("Permission is hereby granted, free of charge") && !has("shall be included"),
        "Apache-2.0" => has("Apache License") && has("TERMS AND CONDITIONS"),
        "Apache-2.0 WITH LLVM-exception" => {
            has("Apache License") && has("TERMS AND CONDITIONS") && has("LLVM Exceptions")
        }
        "BSD-2-Clause" => has("Redistribution and use in source and binary") && !has("Neither the"),
        "BSD-3-Clause" => {
            has("Redistribution and use in source and binary")
                && (has("Neither the") || has("may not be used to endorse"))
        }
        "NCSA" => has("University of Illinois/NCSA") && has("deal with"),
        "ISC" => has("purpose with or without fee is hereby granted, provided that the above"),
        "0BSD" => has("purpose with or without fee is hereby granted.") || has("Zero"),
        "Zlib" => has("'as-is', without any express or implied") || has("“as-is”"),
        "BSL-1.0" => has("Boost Software License") || has("machine-executable object code"),
        "Unlicense" => has("free and unencumbered software"),
        "CC0-1.0" => has("CC0 1.0 Universal"),
        "Unicode-3.0" => has("UNICODE LICENSE V3"),
        "CDLA-Permissive-2.0" => has("Community Data License Agreement"),
        "MPL-2.0" => has("Mozilla Public License Version 2.0"),
        _ => false,
    }
}

fn normalized(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn read_text(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{} : {e}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes).replace('\r', "");
    let lines: Vec<&str> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim_end)
        .collect();
    Ok(lines.join("\n").trim_matches('\n').to_owned())
}

fn is_licence_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let source = [".rs", ".py", ".c", ".h", ".js", ".go"];
    [
        "license",
        "licence",
        "copying",
        "copyright",
        "notice",
        "unlicense",
        "ofl",
    ]
    .iter()
    .any(|p| name.starts_with(p))
        && !source.iter().any(|s| name.ends_with(s))
}

/// Fichiers de licence sous `dir`, chemins relatifs avec `/`, triés.
fn licence_files(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let (path, name) = (entry.path(), entry.file_name());
            let name = name.to_string_lossy();
            if path.is_dir() {
                // `patched` : paquets de Cargo.lock recopiés le temps d'une compilation.
                if !["target", ".git", "patched"].contains(&&*name) {
                    walk(base, &path, out);
                }
            } else if is_licence_file(&name) {
                let relative = path.strip_prefix(base).expect("sous le dossier");
                out.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn matches(pattern: &str, name: &str) -> bool {
    pattern
        .strip_suffix('*')
        .map_or(pattern == name, |start| name.starts_with(start))
}

/// Licence retenue et textes à joindre.
type Choice = (String, Vec<String>);

/// Premier choix accepté dont les textes sont fournis.
fn choose(expression: &str, files: &[String], rules: &Rules) -> Result<Choice, String> {
    let rank = |id: &String| rules.licences.iter().position(|l| l.id == *id);
    let mut accepted: Vec<(Vec<usize>, Vec<String>)> = choices(expression)?
        .into_iter()
        .filter_map(|mut ids| {
            ids.sort_by_key(rank);
            ids.dedup();
            let mut ranks = ids.iter().map(rank).collect::<Option<Vec<_>>>()?;
            ranks.reverse();
            Some((ranks, ids))
        })
        .collect();
    if accepted.is_empty() {
        return Err(format!(
            "licence « {expression} » inconnue ou incompatible. Changer de brique ; si elle va \
             avec la GPL v3 et avec un jeu fermé, l'ajouter à {RULES} avec sa raison"
        ));
    }
    accepted.sort();
    accepted.dedup();
    let clean: Vec<String> = files.iter().map(|f| normalized(f)).collect();
    for (_, ids) in &accepted {
        let mut kept = BTreeSet::new();
        let complete = ids.iter().all(|id| {
            let found: Vec<usize> = (0..files.len())
                .filter(|i| is_text_of(id, &clean[*i]))
                .collect();
            kept.extend(&found);
            !found.is_empty()
        });
        if complete {
            // Un fichier qu'on ne reconnaît pas (NOTICE, liste d'auteurs) est joint aussi.
            let unknown = (0..files.len())
                .filter(|i| !rules.licences.iter().any(|l| is_text_of(&l.id, &clean[*i])));
            kept.extend(unknown);
            let texts = kept.into_iter().map(|i| files[i].clone()).collect();
            return Ok((ids.join(" et "), texts));
        }
    }
    Err(format!(
        "texte de la licence « {expression} » introuvable dans le paquet : le prendre dans le \
         dépôt de l'auteur, dans crates/build/data/licences/textes, et l'inscrire en [[oubli]] \
         dans {RULES}"
    ))
}

/// Liste en construction, avec tous les problèmes rencontrés.
#[derive(Default)]
struct Builder {
    components: Vec<(Component, Vec<String>)>,
    problems: Vec<String>,
    /// Règles qui ont servi : les autres sont à retirer.
    used: BTreeSet<String>,
}

impl Builder {
    fn package(&mut self, package: &Value, programs: &str, rules: &Rules) {
        let name = package["name"].as_str().expect("name");
        let version = package["version"].as_str().expect("version");
        let manifest = Path::new(package["manifest_path"].as_str().expect("manifest_path"));
        let dir = manifest.parent().expect("dossier du paquet");
        let vendored = package["source"].is_null();
        let mut texts = Vec::new();
        let files = licence_files(dir);
        let (top, deep): (Vec<&String>, Vec<&String>) =
            files.iter().partition(|f| !f.contains('/'));
        let mut read = |path: PathBuf, problems: &mut Vec<String>| match read_text(&path) {
            Ok(text) => texts.push(text),
            Err(e) => problems.push(format!("« {name} » : {e}")),
        };
        for file in top {
            read(dir.join(file), &mut self.problems);
        }
        // Convention REUSE : `LICENSES/MIT.txt`.
        let reuse = std::fs::read_dir(dir.join("LICENSES"));
        let mut reuse: Vec<PathBuf> = reuse
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect();
        reuse.sort();
        for path in reuse {
            read(path, &mut self.problems);
        }
        // Texte oublié par l'auteur : seulement quand le paquet n'en a aucun.
        if texts.is_empty()
            && let Some(rule) = rules
                .missing
                .iter()
                .find(|m| m.paquets.iter().any(|p| matches(p, name)))
        {
            for pattern in rule.paquets.iter().filter(|p| matches(p, name)) {
                self.used.insert(format!("oubli {pattern}"));
            }
            let path = root().join("crates/build/data/licences/textes");
            match read_text(&path.join(&rule.texte)) {
                Ok(text) => texts.push(text),
                Err(e) => self.problems.push(format!("« {name} » : {e}")),
            }
        }
        let expression = package["license"].as_str().unwrap_or_default();
        let (licence, mut texts) = match choose(expression, &texts, rules) {
            Ok(choice) => choice,
            Err(e) => {
                self.problems.push(format!("« {name} {version} » : {e}."));
                return;
            }
        };
        let nested = rules.nested.iter().find(|n| n.paquet == name);
        for file in deep {
            if nested.is_some_and(|n| n.joindre.contains(file)) {
                self.used.insert(format!("interne {name} {file}"));
                match read_text(&dir.join(file)) {
                    Ok(text) => texts.push(text),
                    Err(e) => self.problems.push(format!("« {name} » : {e}")),
                }
            } else if let Some(rule) =
                nested.and_then(|n| n.ignorer.iter().find(|i| file.starts_with(i.as_str())))
            {
                self.used.insert(format!("interne {name} {rule}"));
            } else {
                self.problems.push(format!(
                    "« {name} {version} » contient {file} : le joindre ou l'ignorer avec sa \
                     raison, en [[interne]] dans {RULES}."
                ));
            }
        }
        let source = if vendored {
            "https://github.com/ThomasGJack/SimpleEngine/tree/main/vendor (copie modifiée pour \
             SimpleEngine)"
                .to_owned()
        } else {
            format!("https://crates.io/crates/{name}/{version}")
        };
        self.add(name, version, &licence, source, programs, texts);
    }

    fn add(
        &mut self,
        name: &str,
        version: &str,
        licence: &str,
        source: String,
        programs: &str,
        texts: Vec<String>,
    ) {
        let component = Component {
            name: name.to_owned(),
            version: version.to_owned(),
            licence: licence.to_owned(),
            source,
            programs: programs.to_owned(),
            texts: Vec::new(),
        };
        self.components.push((component, texts));
    }

    /// Range les textes sans doublon, dans l'ordre des briques.
    fn finish(mut self, rules: &Rules) -> (ThirdParty, Vec<String>) {
        let written = rules
            .missing
            .iter()
            .flat_map(|m| m.paquets.iter().map(|p| format!("oubli {p}")))
            .chain(rules.nested.iter().flat_map(|n| {
                let files = n.joindre.iter().chain(&n.ignorer);
                files.map(|f| format!("interne {} {f}", n.paquet))
            }));
        for rule in written.filter(|r| !self.used.contains(r)) {
            self.problems
                .push(format!("règle « {rule} » inutile : la retirer de {RULES}."));
        }
        self.components.sort();
        let mut texts = Vec::new();
        let mut known: BTreeMap<String, usize> = BTreeMap::new();
        let components = self
            .components
            .into_iter()
            .map(|(mut component, files)| {
                for file in files {
                    let index = *known.entry(normalized(&file)).or_insert_with(|| {
                        texts.push(file);
                        texts.len() - 1
                    });
                    if !component.texts.contains(&index) {
                        component.texts.push(index);
                    }
                }
                component
            })
            .collect();
        let list = ThirdParty {
            version: 1,
            components,
            texts,
        };
        (list, self.problems)
    }
}

fn unescaped(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        rest = rest[start..]
            .find('>')
            .map_or("", |end| &rest[start + end + 1..]);
    }
    text.push_str(rest);
    [
        ("&#60;", "<"),
        ("&#62;", ">"),
        ("&#34;", "\""),
        ("&#39;", "'"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#38;", "&"),
        ("&amp;", "&"),
    ]
    .iter()
    .fold(text, |t, (from, to)| t.replace(from, to))
}

/// Bibliothèque standard de Rust et ses paquets, depuis le fichier de mentions de la toolchain.
fn rust_library(builder: &mut Builder, every: &str, rules: &Rules) {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());
    let output = Command::new(rustc)
        .current_dir(root())
        .args(["--print", "sysroot"])
        .output()
        .expect("rustc ne se lance pas");
    let sysroot = String::from_utf8(output.stdout).expect("chemin en UTF-8");
    let path = Path::new(sysroot.trim()).join("share/doc/rust/COPYRIGHT-library.html");
    let html = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{} : {e} (installer Rust avec rustup)", path.display()))
        .replace('\r', "");
    let toolchain: toml::Table = std::fs::read_to_string(root().join("rust-toolchain.toml"))
        .expect("rust-toolchain.toml")
        .parse()
        .expect("rust-toolchain.toml valide");
    let version = toolchain["toolchain"]["channel"].as_str().expect("channel");
    let mut parts = html.split("<h3>📦 ");
    let own = parts.next().expect("début du fichier");
    let own = &own[own
        .find("<h2 id=\"short-version\">")
        .expect("mentions de Rust")..];
    let own: Vec<String> = unescaped(own)
        .lines()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect();
    // Les textes MIT et Unicode cités par ces mentions sont ceux de la toolchain.
    let licences = path.parent().expect("dossier").join("licenses");
    let mut texts = vec![own.join("\n")];
    for name in ["MIT.txt", "Unicode-3.0.txt"] {
        texts.push(read_text(&licences.join(name)).expect("texte de la toolchain"));
    }
    builder.add(
        "Bibliothèque standard de Rust",
        version,
        "MIT et Unicode-3.0",
        "https://github.com/rust-lang/rust".to_owned(),
        every,
        texts,
    );
    let mut found = BTreeSet::new();
    for part in parts {
        let title = part.split('<').next().unwrap_or_default();
        let (name, version) = title.rsplit_once('-').expect("nom-version");
        if !rules.rust.paquets.iter().any(|p| p == name) {
            continue;
        }
        found.insert(name.to_owned());
        let licence = part
            .split("<b>License:</b>")
            .nth(1)
            .and_then(|l| l.split("</p>").next())
            .map(unescaped)
            .expect("licence");
        let texts: Vec<String> = part
            .split("<pre>")
            .skip(1)
            .filter_map(|t| t.split("</pre>").next())
            .map(|t| unescaped(t).trim_matches('\n').to_owned())
            .collect();
        match choose(licence.trim(), &texts, rules) {
            Ok((licence, texts)) => builder.add(
                &format!("{name} (bibliothèque standard de Rust)"),
                version,
                &licence,
                format!("https://crates.io/crates/{name}/{version}"),
                every,
                texts,
            ),
            Err(e) => builder.problems.push(format!("Rust, « {title} » : {e}.")),
        }
    }
    for name in rules.rust.paquets.iter().filter(|p| !found.contains(*p)) {
        builder.problems.push(format!(
            "« {name} » n'est plus dans la bibliothèque standard de Rust : le retirer de {RULES}."
        ));
    }
}

/// Liste complète, et ce qui l'empêche d'être juste.
fn collect(rules: &Rules) -> (ThirdParty, Vec<String>) {
    let metadata: Value = serde_json::from_str(&cargo(&[
        "metadata",
        "--format-version=1",
        "--all-features",
    ]))
    .expect("cargo metadata : JSON illisible");
    let packages: BTreeMap<Package, &Value> = metadata["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .map(|p| {
            let text = |key: &str| p[key].as_str().expect("texte").to_owned();
            ((text("name"), text("version")), p)
        })
        .collect();
    let programs = programs();
    let every = programs.keys().cloned().collect::<Vec<_>>().join(" ");
    let mut users: BTreeMap<Package, BTreeSet<&str>> = BTreeMap::new();
    for (program, linked) in &programs {
        for package in linked {
            users.entry(package.clone()).or_default().insert(program);
            // Sources C ou C++ compilées par un script de build (Luau) : elles sont dans le
            // programme, mais `cargo tree` les compte comme des outils.
            for dep in packages[package]["dependencies"].as_array().expect("deps") {
                let name = dep["name"].as_str().expect("name");
                if dep["kind"] == "build" && name.ends_with("-src") {
                    for key in packages.keys().filter(|k| k.0 == name) {
                        users.entry(key.clone()).or_default().insert(program);
                    }
                }
            }
        }
    }
    let ours = root().join("crates").canonicalize().expect("crates/");
    let mut builder = Builder::default();
    for (key, programs) in &users {
        let package = packages[key];
        let manifest = Path::new(package["manifest_path"].as_str().expect("manifest_path"));
        let local = package["source"].is_null()
            && manifest.canonicalize().is_ok_and(|m| m.starts_with(&ours));
        if !local {
            let programs: Vec<&str> = programs.iter().copied().collect();
            builder.package(package, &programs.join(" "), rules);
        }
    }
    rust_library(&mut builder, &every, rules);
    for piece in &rules.pieces {
        let programs: BTreeSet<&str> = users
            .iter()
            .filter(|(key, _)| key.0 == piece.package)
            .flat_map(|(_, programs)| programs.iter().copied())
            .filter(|program| {
                piece
                    .systeme
                    .as_ref()
                    .is_none_or(|system| program.ends_with(&format!("-{system}")))
            })
            .collect();
        if programs.is_empty() {
            builder.problems.push(format!(
                "pièce « {} » : aucun programme livré ne contient {}.",
                piece.nom, piece.package
            ));
        }
        let mut texts = Vec::new();
        for path in &piece.textes {
            match read_text(&root().join(path)) {
                Ok(text) => texts.push(text),
                Err(e) => builder
                    .problems
                    .push(format!("pièce « {} » : {e}", piece.nom)),
            }
        }
        let programs: Vec<&str> = programs.into_iter().collect();
        builder.add(
            &piece.nom,
            "",
            &piece.licence,
            piece.source.clone(),
            &programs.join(" "),
            texts,
        );
    }
    builder.finish(rules)
}

#[test]
fn every_shipped_brick_has_its_licence() {
    let rules = rules();
    let (list, problems) = collect(&rules);
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
    let path = root().join(LIST);
    if std::env::var_os("SE_UPDATE_LICENCES").is_some() {
        let text = serde_json::to_string_pretty(&list).expect("JSON");
        std::fs::write(&path, text + "\n").expect("liste écrite");
        return;
    }
    let text = std::fs::read_to_string(&path).expect("liste lisible");
    let written: ThirdParty = serde_json::from_str(&text).expect("liste valide");
    let names = |list: &ThirdParty| -> BTreeSet<String> {
        let line =
            |c: &Component| format!("{} {} : {} [{}]", c.name, c.version, c.licence, c.programs);
        list.components.iter().map(line).collect()
    };
    let (new, old) = (names(&list), names(&written));
    let missing: Vec<&String> = new.difference(&old).collect();
    let extra: Vec<&String> = old.difference(&new).collect();
    assert!(
        list == written,
        "{LIST} n'est plus à jour.\nManquent : {missing:#?}\nEn trop : {extra:#?}\nLa refaire : \
         {UPDATE}"
    );
}

/// Une licence posée à côté d'un code ou d'une police du dépôt doit suivre les programmes.
#[test]
fn every_licence_file_of_the_repository_is_shipped() {
    let rules = rules();
    let known: BTreeSet<&str> = rules
        .pieces
        .iter()
        .flat_map(|p| p.textes.iter().map(String::as_str))
        .collect();
    for folder in ["assets", "crates"] {
        for file in licence_files(&root().join(folder)) {
            let path = format!("{folder}/{file}");
            assert!(
                known.contains(path.as_str()),
                "{path} : déclarer ce code ou cette police en [[piece]] dans {RULES}"
            );
        }
    }
}

#[test]
fn an_unknown_or_missing_licence_is_refused() {
    let rules = rules();
    assert!(rules.licences.iter().all(|l| l.raison.len() > 12));
    assert!(
        rules
            .nested
            .iter()
            .all(|n| n.ignorer.is_empty() || n.raison.len() > 12)
    );
    let mit = "Permission is hereby granted, free of charge, … shall be included".to_owned();
    let refused =
        |expression: &str, texts: &[String]| choose(expression, texts, &rules).unwrap_err();
    for expression in ["GPL-2.0-only", "SSPL-1.0", "MIT AND CC-BY-NC-4.0", "Maison"] {
        let error = refused(expression, std::slice::from_ref(&mit));
        assert!(error.contains("inconnue ou incompatible"), "{error}");
    }
    assert!(refused("", std::slice::from_ref(&mit)).contains("licence vide"));
    assert!(refused("MIT", &[]).contains("introuvable"));
    // Au choix : la licence acceptée dont le texte est là.
    let texts = [mit.clone(), "Avis de l'auteur".to_owned()];
    let (licence, kept) = choose("GPL-2.0-only OR (MIT/Apache-2.0)", &texts, &rules).unwrap();
    assert_eq!((licence.as_str(), kept.len()), ("MIT", 2));
    assert_eq!(
        choices("(MIT OR Zlib) AND Unicode-3.0").unwrap(),
        [["MIT", "Unicode-3.0"], ["Zlib", "Unicode-3.0"]]
    );
}
