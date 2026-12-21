//! Validation phase 63 : une panique simulée produit un rapport `.secrash` lisible.

use se_debug::crash;

#[test]
fn simulated_crash_writes_readable_report() {
    let dir = std::env::temp_dir().join(format!("se_crash_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    crash::install("client", "0.1.0", &dir);
    crash::note("scène chargée : village");
    crash::note("tick 42");
    crash::set_scene(Some("scenes/village.sescene"));
    assert!(crash::list_crashes(&dir).is_empty());

    let result = std::thread::Builder::new()
        .name("logique".into())
        .spawn(|| panic!("entité 42 introuvable ; IDs existants : 1, 2, 7"))
        .unwrap()
        .join();
    assert!(result.is_err());

    let list = crash::list_crashes(&dir);
    assert_eq!(list.len(), 1, "{list:?}");
    let summary = &list[0];
    assert_eq!(summary.app, "client");
    assert!(summary.file.ends_with(".secrash"));
    let report = crash::read_crash(&dir, &summary.file).unwrap();
    assert_eq!(report.version, se_debug::CRASH_VERSION);
    assert!(report.message.contains("entité 42 introuvable"));
    assert_eq!(report.thread, "logique");
    assert!(
        report
            .location
            .as_deref()
            .is_some_and(|l| l.contains("crash_report.rs"))
    );
    assert_eq!(report.scene.as_deref(), Some("scenes/village.sescene"));
    assert_eq!(report.recent_logs, ["scène chargée : village", "tick 42"]);
    assert!(!report.backtrace.is_empty());
    assert_eq!(report.os, std::env::consts::OS);

    let e = crash::read_crash(&dir, "absent.secrash")
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("introuvable") && e.contains(&summary.file),
        "{e}"
    );
    assert!(crash::read_crash(&dir, "../x.secrash").is_err());
    let _ = std::fs::remove_dir_all(dir);
}
