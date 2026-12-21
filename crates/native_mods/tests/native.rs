//! Validation phase 90 (partie code natif) : **une DLL native ne se charge qu'après
//! confirmation du joueur.** (Le refus par un serveur avec anti-triche est testé dans
//! `crates/server/tests/native_refused.rs`.)
//!
//! La bibliothèque de test (`se_native_fixture`) est compilée par ce test avec le `cargo`
//! qui le lance.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use se_mods::{ModManifest, ModNative, ModPackage};
use se_native_mods::{NativeConsent, NativeError, load_native};

fn fixture_library() -> PathBuf {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| workspace.join("target"), PathBuf::from);
    let status = Command::new(env!("CARGO"))
        .args(["build", "-q", "-p", "se_native_fixture"])
        .current_dir(&workspace)
        .status()
        .unwrap();
    assert!(status.success(), "compilation du mod natif de test");
    target.join("debug").join(format!(
        "{}se_native_fixture{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    ))
}

fn make_native_mod(root: &Path, lib: &Path) -> PathBuf {
    let dir = root.join("thomas.natif");
    std::fs::create_dir_all(dir.join("natif")).unwrap();
    let file = lib.file_name().unwrap().to_string_lossy().into_owned();
    std::fs::copy(lib, dir.join("natif").join(&file)).unwrap();
    let mut m = ModManifest::new("thomas.natif", "Accélérateur natif", "demo");
    let mut native = ModNative::default();
    native
        .libraries
        .insert(se_mods::native_platform(), format!("natif/{file}"));
    m.native = Some(native);
    std::fs::write(dir.join("mod.toml"), m.to_toml()).unwrap();
    let (secret, _) = se_mods::generate_key().unwrap();
    se_mods::sign_mod(&dir, &secret).unwrap();
    dir
}

#[test]
fn native_library_loads_only_after_the_player_confirms() {
    let root = std::env::temp_dir().join(format!("se_native_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let lib = fixture_library();
    let dir = make_native_mod(&root, &lib);
    let pkg = ModPackage::open(&dir, &root.join("cache")).unwrap();
    assert!(pkg.manifest.is_native());
    let mut consent = NativeConsent::open(&root.join("profil"));

    // 1. Le joueur refuse : rien n'est chargé.
    let mut shown = Vec::new();
    let refused = load_native(&pkg, &mut consent, &mut |w| {
        shown.push(w.text.clone());
        false
    })
    .unwrap_err();
    assert!(matches!(refused, NativeError::Declined(_)), "{refused}");
    assert!(shown[0].contains("tous les droits"), "{}", shown[0]);
    assert!(!consent.is_granted("thomas.natif", &pkg.files_hash));

    // 2. Le joueur accepte : la bibliothèque se charge et répond.
    let loaded = load_native(&pkg, &mut consent, &mut |_| true).unwrap();
    assert_eq!(loaded.api_version, se_native_mods::NATIVE_API_VERSION);
    assert_eq!(loaded.call(20).unwrap(), 41);
    drop(loaded);

    // 3. Accord gardé pour cette empreinte : plus de question.
    let mut consent = NativeConsent::open(&root.join("profil"));
    let again = load_native(&pkg, &mut consent, &mut |_| {
        panic!("ne doit pas redemander")
    });
    assert!(again.is_ok());

    // 4. Un mod natif ne s'installe pas en un clic depuis un dépôt.
    let mut depot = se_mods::ModRegistry::open(&root.join("depot")).unwrap();
    depot.publish(&dir, &root.join("cache"), "v1").unwrap();
    let profile = se_mods::Profiles::new(&root).get("joueur").unwrap();
    let e = depot.install("thomas.natif", None, &profile).unwrap_err();
    assert!(e.to_string().contains("à la main"), "{e}");
    println!("refus en un clic : {e}");

    let _ = std::fs::remove_dir_all(&root);
}
