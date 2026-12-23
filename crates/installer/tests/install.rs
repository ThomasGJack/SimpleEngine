//! Empaquetage → installation → vérification → réparation → versions côte à côte →
//! désinstallation, sur de vrais fichiers dans un dossier temporaire.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use installer::SetupError;
use installer::install::{self, InstallRequest, Progress};
use installer::pack::{self, PackRequest};
use installer::payload::{Payload, program_len};
use installer::state::InstallState;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("se-setup-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write(p: &Path, content: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, content).unwrap();
}

/// Une fausse distribution Windows + un faux binaire d'installeur, empaquetés.
fn packed(base: &Path, version: &str) -> pack::PackOutput {
    let dist = base.join(format!("dist-{version}"));
    write(
        &dist.join("bin/editor.exe"),
        format!("editor {version}").as_bytes(),
    );
    write(&dist.join("bin/client.exe"), b"client");
    write(&dist.join("bin/server.exe"), &vec![7u8; 300_000]);
    write(&dist.join("assets/fonts/Manrope.ttf"), b"font");
    write(&dist.join("examples/pong/pong.seproj"), b"version = 1");
    write(&dist.join("LICENSE"), b"GPL");
    let setup = base.join("setup-bin");
    if !setup.exists() {
        write(&setup, b"MZ-fake-installer-program");
    }
    pack::pack(&PackRequest {
        dist,
        version: version.into(),
        target: "windows-x64".into(),
        out_dir: base.join("out"),
        setup_exe: setup,
    })
    .unwrap()
}

#[test]
fn pack_install_verify_repair_uninstall() {
    let base = tmp("full");
    let out = packed(&base, "0.1.0");
    assert!(out.zip.ends_with("SimpleEngine-0.1.0-windows-x64.zip"));
    assert!(
        out.setup
            .ends_with("SimpleEngine-Setup-0.1.0-windows-x64.exe")
    );
    let comps: Vec<_> = out
        .manifest
        .components
        .iter()
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(comps, ["editor", "client", "server", "examples"]);

    // Le programme d'origine est intact devant la charge utile.
    let prog = b"MZ-fake-installer-program".len() as u64;
    assert_eq!(program_len(&out.setup).unwrap(), prog);

    let mut payload = Payload::from_exe(&out.setup).unwrap();
    assert_eq!(payload.manifest.engine_version, "0.1.0");
    let root = base.join("root");
    let mut events = Vec::new();
    let report = install::install(
        &mut payload,
        &InstallRequest {
            root: root.clone(),
            components: vec!["server".into()],
            make_current: true,
        },
        &mut |p| events.push(p),
        &AtomicBool::new(false),
    )
    .unwrap();
    // Obligatoires + server ; pas les exemples.
    assert_eq!(
        report.state.versions[0].components,
        ["editor", "client", "server"]
    );
    assert!(root.join("versions/0.1.0/bin/server.exe").is_file());
    assert!(!root.join("versions/0.1.0/examples").exists());
    assert!(!root.join("versions/0.1.0.partial").exists());
    assert!(matches!(events.first(), Some(Progress::Start { .. })));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Progress::Verified { path } if path == "bin/server.exe"))
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Progress::ComponentDone { .. }))
            .count(),
        3
    );
    let state = InstallState::load(&root).unwrap().unwrap();
    assert_eq!(state.current.as_deref(), Some("0.1.0"));
    assert_eq!(
        state.current_exe(&root).unwrap(),
        root.join("versions/0.1.0/bin/editor.exe")
    );

    // Vérification puis réparation d'un fichier abîmé.
    assert!(install::verify(&root, "0.1.0").unwrap().is_empty());
    std::fs::write(root.join("versions/0.1.0/bin/client.exe"), b"virus").unwrap();
    assert_eq!(install::verify(&root, "0.1.0").unwrap(), ["bin/client.exe"]);
    let fixed = install::repair(&root, "0.1.0", &mut payload).unwrap();
    assert_eq!(fixed, ["bin/client.exe"]);
    assert_eq!(
        std::fs::read(root.join("versions/0.1.0/bin/client.exe")).unwrap(),
        b"client"
    );

    // Une deuxième version côte à côte, depuis l'archive portable, sans changer la courante.
    let out2 = packed(&base, "0.2.0");
    let mut p2 = Payload::from_zip(&out2.zip).unwrap();
    let r2 = install::install(
        &mut p2,
        &InstallRequest {
            root: root.clone(),
            components: vec![],
            make_current: false,
        },
        &mut |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(r2.state.current.as_deref(), Some("0.1.0"));
    assert_eq!(
        r2.state.versions[0].version, "0.2.0",
        "triées de la plus récente à la plus ancienne"
    );
    let after = install::remove_version(&root, "0.1.0").unwrap();
    assert_eq!(after.current.as_deref(), Some("0.2.0"));
    assert!(!root.join("versions/0.1.0").exists());
    let err = install::remove_version(&root, "0.1.0")
        .unwrap_err()
        .to_string();
    assert!(err.contains("versions installées : 0.2.0"), "{err}");

    // Le hub copié dans l'installation ne garde pas la charge utile.
    let hub = root.join(installer::setup_exe_name());
    pack::copy_program(&out.setup, &hub).unwrap();
    assert_eq!(std::fs::read(&hub).unwrap(), b"MZ-fake-installer-program");
    assert!(Payload::from_exe(&hub).is_err());

    write(&root.join(installer::system::ICON_FILE), b"icone");
    install::remove_all_files(&root).unwrap();
    assert!(!root.exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn corrupted_payload_is_refused_and_nothing_is_left() {
    let base = tmp("corrupt");
    let out = packed(&base, "0.1.0");
    // Change l'empreinte attendue d'un fichier dans le manifeste.
    let mut payload = Payload::from_exe(&out.setup).unwrap();
    let f = payload
        .manifest
        .files
        .iter_mut()
        .find(|f| f.path == "bin/editor.exe")
        .unwrap();
    f.sha256 = "0".repeat(64);
    let root = base.join("root");
    let err = install::install(
        &mut payload,
        &InstallRequest {
            root: root.clone(),
            components: vec![],
            make_current: true,
        },
        &mut |_| {},
        &AtomicBool::new(false),
    )
    .unwrap_err();
    assert!(
        matches!(err, SetupError::Integrity { ref path, .. } if path == "bin/editor.exe"),
        "{err}"
    );
    assert!(!root.join("versions/0.1.0").exists());
    assert!(!root.join("versions/0.1.0.partial").exists());
    assert!(InstallState::load(&root).unwrap().is_none());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn cancel_and_unknown_component() {
    let base = tmp("cancel");
    let out = packed(&base, "0.1.0");
    let mut payload = Payload::from_exe(&out.setup).unwrap();
    let root = base.join("root");
    let req = |c: Vec<String>| InstallRequest {
        root: root.clone(),
        components: c,
        make_current: true,
    };
    let err = install::install(
        &mut payload,
        &req(vec![]),
        &mut |_| {},
        &AtomicBool::new(true),
    )
    .unwrap_err();
    assert!(matches!(err, SetupError::Cancelled));
    assert!(!root.join("versions/0.1.0.partial").exists());

    let err = install::install(
        &mut payload,
        &req(vec!["moteur".into()]),
        &mut |_| {},
        &AtomicBool::new(false),
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("« moteur »") && err.contains("editor, client, server, examples"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn not_a_setup_and_missing_editor() {
    let base = tmp("bad");
    let plain = base.join("plain.exe");
    write(&plain, b"just a program");
    let err = Payload::from_exe(&plain).unwrap_err().to_string();
    assert!(err.contains("--pack"), "{err}");

    let dist = base.join("dist");
    write(&dist.join("README.md"), b"x");
    let err = pack::build_manifest(&dist, "0.1.0", "windows-x64")
        .unwrap_err()
        .to_string();
    assert!(err.contains("bin/editor.exe"), "{err}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn reinstalling_a_version_replaces_it_whole() {
    let base = tmp("again");
    let out = packed(&base, "0.1.0");
    let root = base.join("root");
    let req = InstallRequest {
        root: root.clone(),
        components: vec![],
        make_current: true,
    };
    let mut install = || {
        let mut payload = Payload::from_exe(&out.setup).unwrap();
        install::install(&mut payload, &req, &mut |_| {}, &AtomicBool::new(false)).unwrap();
    };
    install();
    // Reste d'un retrait interrompu, et fichier d'une ancienne installation.
    write(&root.join("versions/0.1.0.ancien/bin/vieux.exe"), b"vieux");
    write(&root.join("versions/0.1.0/bin/vieux.exe"), b"vieux");
    install();
    assert!(root.join("versions/0.1.0/bin/editor.exe").is_file());
    assert!(!root.join("versions/0.1.0/bin/vieux.exe").exists());
    let left: Vec<_> = std::fs::read_dir(root.join("versions"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(left, ["0.1.0"]);
    std::fs::remove_dir_all(&base).unwrap();
}

/// Le vrai programme, empaqueté puis installé sans fenêtre dans un faux dossier personnel.
#[cfg(target_os = "linux")]
#[test]
fn projects_open_with_a_double_click_on_linux() {
    use std::process::Command;
    let base = tmp("assoc");
    let dist = base.join("dist");
    write(&dist.join("bin/editor"), b"#!/bin/sh\n");
    let setup = Path::new(env!("CARGO_BIN_EXE_simpleengine-setup"));
    let out = pack::pack(&PackRequest {
        dist,
        version: "0.1.0".into(),
        target: "linux-x64".into(),
        out_dir: base.join("out"),
        setup_exe: setup.into(),
    })
    .unwrap();
    let data = base.join("data");
    let run = |args: &[&str]| {
        let done = Command::new(&out.setup)
            .args(args)
            .env("HOME", &base)
            .env("XDG_DATA_HOME", &data)
            .env("XDG_CONFIG_HOME", base.join("config"))
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "{}",
            String::from_utf8_lossy(&done.stderr)
        );
    };
    let types = data.join("mime/packages/simpleengine.xml");
    let opener = data.join("applications/simpleengine-projet.desktop");
    run(&["--silent"]);
    assert!(
        std::fs::read_to_string(&types)
            .unwrap()
            .contains("*.seproj")
    );
    let entry = std::fs::read_to_string(&opener).unwrap();
    assert!(entry.contains("--open %f") && entry.contains("application/x-simpleengine-project"));
    // Case « Ouvrir les .seproj » décochée.
    run(&["--silent", "--no-shortcuts"]);
    assert!(!types.exists() && !opener.exists());
    run(&["--silent"]);
    run(&["--uninstall", "--silent"]);
    assert!(!types.exists() && !opener.exists());
    std::fs::remove_dir_all(&base).unwrap();
}
