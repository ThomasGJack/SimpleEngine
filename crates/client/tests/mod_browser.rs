//! Greffe (reste de la phase 89) : **navigateur de mods en jeu** et **Steam Workshop**.
//!
//! Le joueur ouvre l'écran « Mods » du menu principal (UI maison `se_ui`), filtre, trie,
//! installe puis désinstalle un mod dans son profil en cliquant sur les boutons, comme le
//! ferait l'IA ; un mod natif n'a pas de bouton d'installation. Ensuite un mod publié sur le
//! Workshop (local, sans Steam dans les tests : même API que l'App 480) arrive dans le
//! profil, et un mod non signé y est refusé.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use client::mod_browser::{BROWSER_SCREEN, BrowserSource, ModBrowser, OPEN_ACTION};
use glam::Vec2;
use se_mods::{ModManifest, ModNative, ModRegistry, Profiles};
use se_platform::{Platform, PlatformConfig, WorkshopMeta};
use se_ui::{FlowEvent, Font, Theme, UiFlow, UiInput};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn make_mod(
    root: &Path,
    id: &str,
    name: &str,
    tag: &str,
    secret: Option<&str>,
    native: bool,
) -> PathBuf {
    let dir = root.join("sources").join(id);
    let mut m = ModManifest::new(id, name, "demo");
    m.tags = vec![tag.into()];
    m.description = format!("{name} pour la ville");
    write(
        &dir.join(format!("patches/donnees/{id}.json.patch")),
        r#"{"vehicules": [{"id": "x", "vitesse": 1}]}"#,
    );
    if native {
        let mut libraries = std::collections::BTreeMap::new();
        libraries.insert(se_mods::native_platform(), "natif/lib.bin".to_owned());
        m.native = Some(ModNative { libraries });
        write(&dir.join("natif/lib.bin"), "pas une vraie DLL");
    }
    write(&dir.join("mod.toml"), &m.to_toml());
    if let Some(secret) = secret {
        se_mods::sign_mod(&dir, secret).unwrap();
    }
    let out = root.join("archives").join(format!("{id}.semod"));
    se_mods::write_semod(&dir, &out).unwrap();
    out
}

fn click(flow: &mut UiFlow, browser: &mut ModBrowser, key: &str) {
    let events = flow.click(key).unwrap_or_else(|e| panic!("{key} : {e}"));
    for e in events {
        if let FlowEvent::Action { action, .. } = e {
            assert!(
                browser.apply(flow, &action).unwrap(),
                "action {action} ignorée"
            );
        }
    }
    flow.frame(&UiInput::default(), Vec2::new(1280.0, 720.0))
        .unwrap();
    println!("  clic {key} → {}", browser.status);
}

/// Capture PNG de l'écran (variable `SE_SHOT_DIR`, GPU ou lavapipe) pour la PR.
fn shot(flow: UiFlow, name: &str) -> UiFlow {
    let Some(dir) = std::env::var_os("SE_SHOT_DIR").map(PathBuf::from) else {
        return flow;
    };
    let mut engine = se_core::Engine::new(20.0).unwrap();
    engine.world.insert_non_send(flow);
    let mut capturer = client::capture::Capturer::new(assets(), se_render::TextureFilter::Linear);
    let request = se_mcp::ScreenshotRequest {
        width: 1280,
        height: 720,
        center: None,
        view_height: None,
        eye: None,
        look_at: None,
    };
    let png = capturer.capture(&mut engine, &request).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{name}.png")), png).unwrap();
    engine.world.remove_non_send::<UiFlow>().unwrap()
}

fn has(flow: &UiFlow, key: &str) -> bool {
    flow.top().is_some_and(|ui| ui.find(key).is_some())
}

#[test]
fn player_browses_installs_and_gets_workshop_mods() {
    let root = std::env::temp_dir().join(format!("se_navigateur_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (secret, _) = se_mods::generate_key().unwrap();

    // Dépôt : deux mods signés et un mod natif.
    let mut depot = ModRegistry::open(&root.join("depot")).unwrap();
    let cache = root.join("cache");
    for (id, name, tag, native) in [
        ("thomas.taxi", "Taxi jaune", "vehicules", false),
        ("thomas.neige", "Hiver", "meteo", false),
        ("thomas.natif", "Physique native", "vehicules", true),
    ] {
        let a = make_mod(&root, id, name, tag, Some(&secret), native);
        depot.publish(&a, &cache, "première version").unwrap();
    }
    let profile = Profiles::new(&root.join("joueur")).active().unwrap();

    // Le menu principal du jeu propose « Mods » ; son action ouvre le navigateur.
    let font = Font::from_file(assets().join("fonts/Manrope.ttf")).unwrap();
    let mut flow = UiFlow::new(assets().join("ui"), font, Theme::forge_doux()).unwrap();
    flow.reset("main").unwrap();
    flow.frame(&UiInput::default(), Vec2::new(1280.0, 720.0))
        .unwrap();
    let events = flow.click("main.mods").unwrap();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, FlowEvent::Action { action, .. } if action == OPEN_ACTION)),
        "{events:?}"
    );
    let mut browser = ModBrowser::new(
        BrowserSource::Depot(root.join("depot")),
        profile.clone(),
        "demo",
    )
    .unwrap();
    browser.open(&mut flow).unwrap();
    flow.frame(&UiInput::default(), Vec2::new(1280.0, 720.0))
        .unwrap();
    assert_eq!(flow.current(), Some(BROWSER_SCREEN));
    assert_eq!(browser.cards().len(), 3);
    assert_eq!(browser.tags(), vec!["meteo", "vehicules"]);
    assert!(has(&flow, "mods.install.thomas.taxi"));
    assert!(
        has(&flow, "mods.native.thomas.natif"),
        "le mod natif est signalé"
    );
    assert!(
        !has(&flow, "mods.install.thomas.natif"),
        "pas de bouton pour un mod natif"
    );

    // Filtre par tag, tri par nom.
    click(&mut flow, &mut browser, "mods.tag.meteo");
    assert!(has(&flow, "mods.install.thomas.neige"));
    assert!(!has(&flow, "mods.install.thomas.taxi"));
    click(&mut flow, &mut browser, "mods.tag.tous");
    click(&mut flow, &mut browser, "mods.sort.name");
    let names: Vec<_> = browser.filtered().iter().map(|c| c.name.clone()).collect();
    assert_eq!(names, vec!["Hiver", "Physique native", "Taxi jaune"]);

    // Installer : le profil change, le bouton devient « Désinstaller ».
    click(&mut flow, &mut browser, "mods.install.thomas.taxi");
    assert!(
        browser.status.contains("prochain lancement"),
        "{}",
        browser.status
    );
    assert!(browser.changed);
    assert!(
        profile
            .installed()
            .iter()
            .any(|(id, _, _)| id == "thomas.taxi")
    );
    assert!(has(&flow, "mods.uninstall.thomas.taxi"));
    flow = shot(flow, "navigateur_mods");
    assert_eq!(
        ModRegistry::open(&root.join("depot"))
            .unwrap()
            .get("thomas.taxi")
            .unwrap()
            .downloads,
        1
    );

    // Un mod natif ne s'installe jamais depuis le navigateur, même par une action forgée.
    assert!(
        browser
            .apply(&mut flow, "mods.install:thomas.natif")
            .unwrap()
    );
    assert!(browser.status.contains("natif"), "{}", browser.status);
    assert!(
        !profile
            .installed()
            .iter()
            .any(|(id, _, _)| id == "thomas.natif")
    );

    // Désinstaller.
    click(&mut flow, &mut browser, "mods.uninstall.thomas.taxi");
    assert!(profile.installed().is_empty());
    assert!(has(&flow, "mods.install.thomas.taxi"));

    // Retour : l'écran se ferme, on revient au menu.
    flow.click("mods.close").unwrap();
    assert_eq!(flow.current(), Some("main"));

    // Steam Workshop (local : pas de client Steam dans les tests, App 480 sinon).
    let (platform, _) = Platform::init(&PlatformConfig {
        game: "demo".into(),
        steam_app_id: Some(480),
        require_steam: false,
        local_dir: Some(root.join("plateforme")),
    });
    assert!(!platform.workshop_is_steam());
    let signed = make_mod(
        &root,
        "thomas.bus",
        "Bus de nuit",
        "vehicules",
        Some(&secret),
        false,
    );
    let unsigned = make_mod(
        &root,
        "thomas.brut",
        "Sans signature",
        "vehicules",
        None,
        false,
    );
    for (archive, title) in [(&signed, "Bus de nuit"), (&unsigned, "Sans signature")] {
        let content = root.join("envoi").join(title);
        std::fs::create_dir_all(&content).unwrap();
        std::fs::copy(archive, content.join(archive.file_name().unwrap())).unwrap();
        let meta = WorkshopMeta {
            title: title.into(),
            ..WorkshopMeta::default()
        };
        platform.workshop_publish(&content, &meta, None).unwrap();
    }
    let items: Vec<(u64, PathBuf)> = platform
        .workshop_items()
        .into_iter()
        .map(|i| (i.id, i.folder))
        .collect();
    assert_eq!(items.len(), 2);
    let journal = profile.sync_workshop(&items);
    println!("  Workshop : {journal:?}");
    assert!(
        journal
            .iter()
            .any(|l| l.contains("thomas.bus 0.1.0 installé")),
        "{journal:?}"
    );
    assert!(
        journal
            .iter()
            .any(|l| l.contains("refusé") && l.contains("signé")),
        "{journal:?}"
    );
    let ids: Vec<String> = profile
        .installed()
        .into_iter()
        .map(|(id, _, _)| id)
        .collect();
    assert_eq!(ids, vec!["thomas.bus"]);
    assert!(
        profile
            .sync_workshop(&items)
            .iter()
            .all(|l| !l.contains("installé")),
        "déjà à jour"
    );
    let _ = std::fs::remove_dir_all(&root);
}
