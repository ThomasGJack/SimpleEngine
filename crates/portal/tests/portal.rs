//! Validation phase 90 (partie portail) : **un mod publié sur le portail s'installe en
//! jeu.** Le parcours complet passe par le HTTP du portail : inscription, publication,
//! analyse, revue humaine, commentaires, notes, bugs, jam, signalements, filtre adulte,
//! mod payant refusé, auteur banni, mod natif jamais installé en un clic.

#![allow(clippy::unwrap_used)]

use std::net::SocketAddr;
use std::path::Path;

use se_mods::{GameInfo, LoadPolicy, ModManifest, ModNative, Profiles};
use se_portal::{GamePolicy, PortalConfig, PortalServer};
use serde_json::{Value, json};

struct Http {
    agent: ureq::Agent,
    base: String,
}

impl Http {
    fn send(&self, method: &str, path: &str, token: Option<&str>, body: Vec<u8>) -> (u16, Value) {
        let url = format!("{}{path}", self.base);
        let auth = token.map(|t| format!("Bearer {t}"));
        let result = match method {
            "GET" => {
                let mut r = self.agent.get(&url);
                if let Some(a) = &auth {
                    r = r.header("Authorization", a);
                }
                r.call()
            }
            _ => {
                let mut r = self.agent.post(&url);
                if let Some(a) = &auth {
                    r = r.header("Authorization", a);
                }
                r.send(&body[..])
            }
        };
        let mut response = result.unwrap();
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string().unwrap_or_default();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    fn get(&self, path: &str, token: Option<&str>) -> (u16, Value) {
        self.send("GET", path, token, Vec::new())
    }

    fn post(&self, path: &str, token: Option<&str>, body: &Value) -> (u16, Value) {
        self.send("POST", path, token, body.to_string().into_bytes())
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Mod signé, empaqueté en `.semod` ; renvoie ses octets.
fn make_mod(
    root: &Path,
    id: &str,
    secret: &str,
    extra: impl Fn(&Path, &mut ModManifest),
) -> Vec<u8> {
    let dir = root.join("sources").join(id);
    let mut m = ModManifest::new(id, id, "demo");
    m.tags = vec!["vehicules".into()];
    write(
        &dir.join("patches/donnees/vehicules.json.patch"),
        r#"{"vehicules": [{"id": "taxi", "vitesse": 14}]}"#,
    );
    extra(&dir, &mut m);
    write(&dir.join("mod.toml"), &m.to_toml());
    se_mods::sign_mod(&dir, secret).unwrap();
    let out = root.join("archives").join(format!("{id}.semod"));
    se_mods::write_semod(&dir, &out).unwrap();
    std::fs::read(out).unwrap()
}

#[test]
fn a_mod_published_on_the_portal_installs_in_game() {
    let root = std::env::temp_dir().join(format!("se_portal_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut games = std::collections::BTreeMap::new();
    games.insert("demo".to_owned(), GamePolicy { paid_mods: false });
    let config = PortalConfig {
        admin_token: "jeton-admin".into(),
        games,
        report_threshold: 3,
    };
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    // Outils pour les créateurs, ajoutés parce que leur dossier existe (phase 164).
    let creators = root.join("portail").join(se_portal::CREATORS_DIR);
    let token = se_creator::server::register_game(&creators, "coffres").unwrap();
    let portal = PortalServer::start(&root.join("portail"), config, bind).unwrap();
    let api = se_creator::CreatorApi::new(&portal.url(), "coffres", Some(&token)).unwrap();
    assert_eq!(api.dashboard(30, 7).unwrap()["players"], 0);
    let http = Http {
        agent: ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .build()
            .into(),
        base: portal.url(),
    };
    let admin = Some("jeton-admin");

    // Inscription des moddeurs.
    let token = |name: &str| -> String {
        let (s, v) = http.post("/v1/moddeurs", None, &json!({ "name": name }));
        assert_eq!(s, 200, "{v}");
        v["token"].as_str().unwrap().to_owned()
    };
    let thomas = token("thomas");
    let (s, _) = http.post("/v1/moddeurs", None, &json!({ "name": "thomas" }));
    assert_eq!(s, 409);
    let (secret, _) = se_mods::generate_key().unwrap();

    // Publication : analyse puis revue humaine (invisible en attendant).
    let taxis = make_mod(&root, "thomas.taxis", &secret, |_, _| {});
    let (s, v) = http.send(
        "POST",
        "/v1/publier?changelog=premiers+taxis&age=7",
        Some(&thomas),
        taxis,
    );
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["status"], "en_revue");
    assert_eq!(v["commission_percent"], 0);
    assert_eq!(http.get("/v1/mods", None).1["mods"], json!([]));
    let (_, queue) = http.get("/v1/moderation", admin);
    assert_eq!(queue["queue"][0]["id"], "thomas.taxis");
    assert_eq!(http.get("/v1/moderation", Some(&thomas)).0, 403);
    let (s, _) = http.post(
        "/v1/moderation/thomas.taxis",
        admin,
        &json!({ "action": "approve" }),
    );
    assert_eq!(s, 200);

    // Communauté : commentaire, note, bug, jam, badges.
    let lea = token("lea");
    assert_eq!(
        http.post(
            "/v1/mods/thomas.taxis/commentaires",
            Some(&lea),
            &json!({ "text": "Super !" })
        )
        .0,
        200
    );
    assert_eq!(
        http.post(
            "/v1/mods/thomas.taxis/notes",
            Some(&lea),
            &json!({ "stars": 5 })
        )
        .1["rating"],
        5.0
    );
    assert_eq!(
        http.post(
            "/v1/mods/thomas.taxis/bugs",
            Some(&lea),
            &json!({ "title": "Le taxi traverse les murs" })
        )
        .1["bug"],
        1
    );
    assert_eq!(
        http.send(
            "POST",
            "/v1/mods/thomas.taxis/bugs/1/fermer",
            Some(&lea),
            Vec::new()
        )
        .0,
        403
    );
    assert_eq!(
        http.send(
            "POST",
            "/v1/mods/thomas.taxis/bugs/1/fermer",
            Some(&thomas),
            Vec::new()
        )
        .0,
        200
    );
    assert_eq!(
        http.post(
            "/v1/jams",
            admin,
            &json!({ "name": "hiver-2026", "theme": "La neige" })
        )
        .0,
        200
    );
    assert_eq!(
        http.post(
            "/v1/jams/hiver-2026/mods",
            Some(&thomas),
            &json!({ "id": "thomas.taxis" })
        )
        .0,
        200
    );
    let (_, profile) = http.get("/v1/moddeurs/thomas", None);
    assert_eq!(profile["badges"], json!(["premier_mod", "jam"]));
    let (_, list) = http.get("/v1/mods?q=taxi&tags=vehicules", None);
    let card = &list["mods"][0];
    assert_eq!(card["comments"][0][1], "Super !");
    assert_eq!(card["age"], 7);

    // Le joueur installe le mod depuis le portail, et il se pose sur le jeu.
    let profiles = Profiles::new(&root.join("joueur"));
    let player = profiles.get("defaut").unwrap();
    let found = se_mods::portal_search(&portal.url(), "taxi", &[], "demo").unwrap();
    assert_eq!(found.len(), 1);
    let installed = se_mods::portal_install(&portal.url(), "thomas.taxis", &player).unwrap();
    println!("installé : {}", installed.display());
    let assets = root.join("jeu/assets");
    write(
        &assets.join("donnees/vehicules.json"),
        r#"{"version": 1, "vehicules": [{"id": "bus", "vitesse": 8}]}"#,
    );
    let settings = se_build::ModsSettings {
        enabled: true,
        data: vec!["donnees/vehicules.json".into()],
        ..se_build::ModsSettings::default()
    };
    let game = GameInfo {
        game_id: "demo".into(),
        game_version: "0.1.0".into(),
        mods: settings,
    };
    let activation = se_mods::activate(
        &assets,
        &game,
        &player.mods_dir(),
        &root.join("jeu/cache"),
        LoadPolicy {
            allow_unsigned: false,
        },
    )
    .unwrap();
    assert_eq!(
        activation.active[0].id, "thomas.taxis",
        "{:?}",
        activation.refused
    );
    let data = std::fs::read_to_string(activation.assets.join("donnees/vehicules.json")).unwrap();
    assert!(data.contains("taxi") && data.contains("bus"), "{data}");
    let (_, card) = http.get("/v1/mods/thomas.taxis", None);
    assert_eq!(card["downloads"], 1);

    // Mod payant refusé : le créateur du jeu ne l'autorise pas.
    let payant = make_mod(&root, "thomas.payant", &secret, |_, _| {});
    let (s, v) = http.send("POST", "/v1/publier?price_cents=500", Some(&thomas), payant);
    assert_eq!(s, 403);
    assert!(v["error"].as_str().unwrap().contains("payants"), "{v}");

    // Exécutable caché : refusé par l'analyse.
    let piege = make_mod(&root, "thomas.piege", &secret, |dir, _| {
        write(&dir.join("assets/outil.exe"), "MZ");
    });
    let (s, v) = http.send("POST", "/v1/publier", Some(&thomas), piege);
    assert_eq!(s, 400);
    assert!(v["error"].as_str().unwrap().contains("exécutable"), "{v}");

    // Mod natif : publié après revue, mais jamais installé en un clic.
    let natif = make_mod(&root, "thomas.natif", &secret, |dir, m| {
        write(&dir.join("natif/libnatif.so"), "ELF");
        let mut n = ModNative::default();
        n.libraries
            .insert(se_mods::native_platform(), "natif/libnatif.so".into());
        m.native = Some(n);
    });
    let (s, v) = http.send("POST", "/v1/publier", Some(&thomas), natif);
    assert_eq!(s, 200, "{v}");
    assert!(
        v["analysis"][0]["message"]
            .as_str()
            .unwrap()
            .contains("code natif")
    );
    http.post(
        "/v1/moderation/thomas.natif",
        admin,
        &json!({ "action": "approve" }),
    );
    let e = se_mods::portal_install(&portal.url(), "thomas.natif", &player).unwrap_err();
    assert!(e.to_string().contains("à la main"), "{e}");

    // Contenu adulte caché par défaut.
    let adulte = make_mod(&root, "thomas.adulte", &secret, |_, _| {});
    http.send("POST", "/v1/publier?adult=1", Some(&thomas), adulte);
    http.post(
        "/v1/moderation/thomas.adulte",
        admin,
        &json!({ "action": "approve" }),
    );
    let ids = |v: &Value| -> Vec<String> {
        v["mods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert!(!ids(&http.get("/v1/mods", None).1).contains(&"thomas.adulte".to_owned()));
    let (_, all) = http.get("/v1/mods?adult=1", None);
    assert!(ids(&all).contains(&"thomas.adulte".to_owned()));
    assert_eq!(
        all["mods"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == "thomas.adulte")
            .unwrap()["age"],
        18
    );

    // Signalements : au troisième, le mod repart en revue.
    for who in ["a1", "a2", "a3"] {
        let t = token(who);
        http.post(
            "/v1/mods/thomas.taxis/signalements",
            Some(&t),
            &json!({ "reason": "triche" }),
        );
    }
    assert!(!ids(&http.get("/v1/mods", None).1).contains(&"thomas.taxis".to_owned()));

    // Auteur banni : ses mods sont retirés et il ne publie plus.
    let spam = token("spammeur");
    let pub_spam = make_mod(&root, "spammeur.pub", &secret, |_, _| {});
    http.send("POST", "/v1/publier", Some(&spam), pub_spam.clone());
    assert_eq!(
        http.post(
            "/v1/moderation/spammeur.pub",
            admin,
            &json!({ "action": "ban_author", "reason": "spam" })
        )
        .0,
        200
    );
    assert_eq!(
        http.send("POST", "/v1/publier", Some(&spam), pub_spam).0,
        403
    );

    drop(portal);
    let _ = std::fs::remove_dir_all(&root);
}
