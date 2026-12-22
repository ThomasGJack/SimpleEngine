//! Phase 148 (tout Rust) : aucune brique non Rust n'entre dans le moteur sans être inscrite,
//! avec sa raison, dans `docs/briques-non-rust.toml`.
//!
//! Le test lit l'arbre complet des dépendances (toutes plateformes, toutes features) avec
//! `cargo metadata`. Une brique est « non Rust » quand elle :
//! - compile du C, du C++ ou de l'assembleur pendant le build (`cc`, `cmake`…) ;
//! - se lie à une bibliothèque extérieure (`links`, `pkg-config`, nom en `-sys`) ;
//! - livre les sources d'une bibliothèque à compiler (nom en `-src`) ;
//! - livre des binaires déjà compilés (`.lib`, `.a`, `.dll`, `.so`…).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde_json::{Value, json};

const LIST: &str = "docs/briques-non-rust.toml";

/// Outils de build qui compilent un autre langage que Rust.
const COMPILERS: [&str; 9] = [
    "autotools",
    "cc",
    "cmake",
    "cpp_build",
    "cxx-build",
    "embed-resource",
    "meson",
    "nasm-rs",
    "winresource",
];
/// Outils de build qui cherchent une bibliothèque installée sur la machine.
const FINDERS: [&str; 4] = ["bindgen", "pkg-config", "system-deps", "vcpkg"];
/// Bibliothèques et objets déjà compilés.
const BINARIES: [&str; 8] = ["a", "dll", "dylib", "lib", "o", "obj", "so", "wasm"];

const CATEGORIES: [&str; 6] = [
    "script",
    "chiffrement",
    "option",
    "système",
    "outil",
    "rust",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Allowed {
    version: u32,
    #[serde(rename = "brique")]
    bricks: Vec<Brick>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Brick {
    nom: String,
    categorie: String,
    raison: String,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Arbre des dépendances résolu. D'abord sans réseau ; sinon cargo télécharge les paquets des
/// autres plateformes, qu'un build normal ne prend pas.
fn metadata() -> Value {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let run = |offline: bool| {
        let mut command = Command::new(&cargo);
        command.current_dir(root()).args([
            "metadata",
            "--format-version=1",
            "--all-features",
            "--locked",
        ]);
        if offline {
            command.arg("--offline");
        }
        command.output().expect("cargo metadata ne se lance pas")
    };
    let mut output = run(true);
    if !output.status.success() {
        output = run(false);
    }
    assert!(
        output.status.success(),
        "cargo metadata a échoué :\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("cargo metadata : JSON illisible")
}

fn has_binary(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let path = entry.path();
            if path.is_dir() {
                return entry.file_name() != "target" && has_binary(&path);
            }
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| BINARIES.contains(&e))
        })
    })
}

/// Briques non Rust de l'arbre : nom → ce qui les trahit.
fn native_bricks(metadata: &Value) -> BTreeMap<String, BTreeSet<String>> {
    let packages: BTreeMap<&str, &Value> = metadata["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .map(|p| (p["id"].as_str().expect("id"), p))
        .collect();
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for node in metadata["resolve"]["nodes"].as_array().expect("nodes") {
        let package = packages[node["id"].as_str().expect("id")];
        let name = package["name"].as_str().expect("name");
        let mut why = BTreeSet::new();
        // Seulement les dépendances de build vraiment activées par les features.
        for dep in node["deps"].as_array().expect("deps") {
            let is_build = dep["dep_kinds"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|k| k["kind"] == "build"));
            let dep_name = packages[dep["pkg"].as_str().expect("pkg")]["name"]
                .as_str()
                .expect("name");
            if is_build && COMPILERS.contains(&dep_name) {
                why.insert(format!("compile avec `{dep_name}`"));
            } else if is_build && FINDERS.contains(&dep_name) {
                why.insert(format!("cherche une bibliothèque avec `{dep_name}`"));
            }
        }
        if let Some(library) = package["links"].as_str() {
            why.insert(format!("se lie à `{library}`"));
        }
        if name.ends_with("-sys") {
            why.insert("liaison brute (nom en `-sys`)".to_owned());
        }
        if name.ends_with("-src") {
            why.insert("livre des sources à compiler (nom en `-src`)".to_owned());
        }
        let manifest = Path::new(package["manifest_path"].as_str().expect("manifest_path"));
        // Nos propres crates peuvent contenir du wasm ou des DLL produits par un build.
        if !package["source"].is_null() && manifest.parent().is_some_and(has_binary) {
            why.insert("livre des binaires compilés".to_owned());
        }
        if !why.is_empty() {
            found.entry(name.to_owned()).or_default().extend(why);
        }
    }
    found
}

/// Écarts entre l'arbre et la liste, prêts à lire.
fn check(found: &BTreeMap<String, BTreeSet<String>>, allowed: &Allowed) -> Vec<String> {
    let listed: BTreeSet<&str> = allowed.bricks.iter().map(|b| b.nom.as_str()).collect();
    let mut problems: Vec<String> = found
        .iter()
        .filter(|(name, _)| !listed.contains(name.as_str()))
        .map(|(name, why)| {
            let why: Vec<&str> = why.iter().map(String::as_str).collect();
            format!(
                "« {name} » n'est pas en Rust ({}) et n'est pas autorisée. Prendre un équivalent \
                 en Rust ou couper la feature qui l'amène (`cargo tree --all-features --target \
                 all -i {name}`) ; à défaut, l'inscrire dans {LIST} avec sa raison.",
                why.join(", ")
            )
        })
        .collect();
    for brick in &allowed.bricks {
        if !found.contains_key(&brick.nom) {
            problems.push(format!(
                "« {} » n'est plus dans l'arbre : la retirer de {LIST}.",
                brick.nom
            ));
        }
        if !CATEGORIES.contains(&brick.categorie.as_str()) {
            problems.push(format!(
                "« {} » : catégorie « {} » inconnue ; acceptées : {}.",
                brick.nom,
                brick.categorie,
                CATEGORIES.join(", ")
            ));
        }
        if brick.raison.trim().len() < 15 {
            problems.push(format!(
                "« {} » : raison absente ou trop courte.",
                brick.nom
            ));
        }
    }
    if listed.len() != allowed.bricks.len() {
        problems.push(format!("{LIST} : une brique est inscrite deux fois."));
    }
    problems
}

fn allowed() -> Allowed {
    let text = std::fs::read_to_string(root().join(LIST)).expect("liste lisible");
    let allowed: Allowed = toml::from_str(&text).expect("liste valide");
    assert_eq!(allowed.version, 1);
    allowed
}

#[test]
fn every_native_brick_is_allowed() {
    let problems = check(&native_bricks(&metadata()), &allowed());
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

#[test]
fn a_new_native_brick_is_refused() {
    let package = |name: &str, links: Value| {
        json!({ "id": name, "name": name, "links": links, "source": "registry",
                "manifest_path": "/absent/Cargo.toml" })
    };
    let dep = |name: &str, kind: Value| json!({ "pkg": name, "dep_kinds": [{ "kind": kind }] });
    let tree = json!({
        "packages": [
            package("pure", Value::Null), package("cc", Value::Null),
            package("codec-c", Value::Null), package("libfoo-sys", json!("foo")),
        ],
        "resolve": { "nodes": [
            { "id": "pure", "deps": [dep("codec-c", Value::Null)] },
            { "id": "cc", "deps": [] },
            { "id": "codec-c", "deps": [dep("cc", json!("build"))] },
            { "id": "libfoo-sys", "deps": [] },
        ] }
    });
    let found = native_bricks(&tree);
    assert_eq!(
        found.keys().collect::<Vec<_>>(),
        ["codec-c", "libfoo-sys"],
        "{found:?}"
    );
    let mut list = Allowed {
        version: 1,
        bricks: vec![Brick {
            nom: "libfoo-sys".into(),
            categorie: "système".into(),
            raison: "bibliothèque du système".into(),
        }],
    };
    let problems = check(&found, &list);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("codec-c") && problems[0].contains("compile avec `cc`"));
    // Une brique partie doit quitter la liste.
    list.bricks[0].nom = "partie-sys".into();
    assert_eq!(check(&found, &list).len(), 3);
}
