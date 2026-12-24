//! Phase 147 : un APK complet et signé, sans kit Android ni compilation du runtime.

#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::{Path, PathBuf};

use se_build::{BuildError, BuildOptions, BuildReport, DistPlatform, build};

fn temp(name: &str) -> PathBuf {
    // Les clés de signature d'essai ne vont pas dans le dossier de l'utilisateur.
    let base = std::env::temp_dir().join(format!("se_apk_{}", std::process::id()));
    se_platform::paths::set_base_dir(base.join("utilisateur"));
    let dir = base.join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("assets/scenes")).unwrap();
    dir
}

fn build_apk(root: &Path, extra: &str, target: Option<&str>) -> Result<BuildReport, BuildError> {
    std::fs::write(root.join("assets/scenes/main.sescene"), "{\"version\":1}").unwrap();
    let project = root.join("jeu.seproj");
    std::fs::write(
        &project,
        format!(
            "version = 1\nname = \"Été 3000\"\nexecutable = \"Ete\"\ngame_version = \"1.2.3\"\n\
             start_scene = \"scenes/main.sescene\"\n{extra}"
        ),
    )
    .unwrap();
    let runtime = root.join("libfausse.so");
    std::fs::write(&runtime, b"bibliotheque").unwrap();
    build(&BuildOptions {
        project,
        out: root.join("dist"),
        steam: false,
        target: target.map(str::to_owned),
        platform: Some(DistPlatform::Android),
        runtime: Some(runtime),
        workspace: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
        optimize: false,
    })
}

#[test]
fn apk_holds_the_game_aligned_and_signed() {
    let root = temp("complet");
    let report = build_apk(&root, "", None).unwrap();
    assert_eq!(report.executable, root.join("dist/game/Ete.apk"));
    assert!(!root.join("dist/data.sepak").exists());
    let apk = std::fs::read(&report.executable).unwrap();
    assert!(apk.windows(16).any(|w| w == b"APK Sig Block 42"));

    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(apk)).unwrap();
    let mut read = |name: &str, alignment: Option<u64>| {
        let mut file = zip.by_name(name).unwrap();
        if let Some(alignment) = alignment {
            // Lus en place par Android : non compressés et alignés.
            assert_eq!(file.compression(), zip::CompressionMethod::Stored, "{name}");
            assert_eq!(file.data_start().unwrap() % alignment, 0, "{name}");
        }
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        data
    };
    let library = read("lib/arm64-v8a/libsimpleengine.so", Some(16384));
    assert_eq!(library, b"bibliotheque");
    assert_eq!(
        read("assets/data.hash", Some(4)),
        report.pak.hash.as_bytes()
    );
    read("resources.arsc", Some(4));
    let pak = root.join("copie.sepak");
    std::fs::write(&pak, read("assets/data.sepak", Some(4))).unwrap();
    let mounted = se_build::mount_pak(&pak, &root.join("cache")).unwrap();
    assert_eq!(mounted.hash, report.pak.hash);
    assert_eq!(mounted.project.name, "Été 3000");
    let licences = read("assets/LICENCES.txt", None);
    assert_eq!(
        licences,
        se_build::licences_text(
            &root,
            se_build::Program::Game {
                platform: DistPlatform::Android,
                steam: false
            }
        )
        .unwrap()
        .as_bytes()
    );
    let manifest = read("AndroidManifest.xml", None);
    for text in ["fr.simplegames.ete", "Été 3000", "simpleengine", "1.2.3"] {
        let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(
            manifest.windows(utf16.len()).any(|w| w == utf16),
            "« {text} » absent du manifeste"
        );
    }
    let summary = report.summary();
    assert!(summary.contains("fr.simplegames.ete (version 1002003)"));
    assert!(summary.contains("clé de signature créée"), "{summary}");
    // Second build : même clé, sinon le téléphone refuserait la mise à jour.
    let again = build_apk(&root, "", Some("x86_64-linux-android")).unwrap();
    assert!(!again.signing_key.as_ref().unwrap().1);
    assert_eq!(
        report.signing_key.as_ref().unwrap().0,
        again.signing_key.as_ref().unwrap().0
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn mistakes_are_explained() {
    let root = temp("erreurs");
    let error = |extra: &str, target| build_apk(&root, extra, target).unwrap_err().to_string();
    assert!(error("[mobile]\napplication_id = \"mon jeu\"\n", None).contains("com.monstudio"));
    assert!(error("[mobile]\nicon = \"absente.png\"\n", None).contains("mobile.icon"));
    assert!(error("[mobile]\nversion_code = 0\n", None).contains("1 à"));
    assert!(
        error("[multiplayer]\nserver = \"s.seserver\"\n", None).contains("192.168.1.20"),
        "le téléphone ne trouverait pas de serveur chez lui"
    );
    assert!(error("", Some("i686-linux-android")).contains("aarch64-linux-android"));
    let _ = std::fs::remove_dir_all(&root);
}
