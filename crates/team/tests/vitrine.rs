//! Validation phase 225, côté serveur : images, démos publiques et bugs signalés.
//! Le jeu qui tourne et la page dans un vrai navigateur sont essayés dans
//! `crates/server/tests/essais_equipe.rs` et à la main.
#![allow(clippy::unwrap_used)]

mod commun;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use commun::{Browser, Lab, post, put, web_client};
use se_team::TeamError;
use se_team::client::TeamClient;
use se_team::sync::{Options, Shared};
use serde_json::{Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n une image";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Dir {
    fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
}

fn options(stop: &AtomicBool) -> Options<'_> {
    static NONE: BTreeSet<String> = BTreeSet::new();
    static LIVE: BTreeMap<String, se_team::sync::Live> = BTreeMap::new();
    Options {
        engine: "",
        me: "Thomas",
        message: "",
        hold: &NONE,
        live: &LIVE,
        stop,
        progress: &|_| {},
    }
}

/// Un programme présent sur toute machine, à la place du serveur de jeu : il s'arrête aussitôt.
fn some_program() -> String {
    match std::env::var("SystemRoot") {
        Ok(windows) => format!("{windows}\\System32\\where.exe"),
        Err(_) => "/bin/sh".to_owned(),
    }
}

/// Un jeu en ligne, partagé dans le projet « jeu ».
fn game(admin: &TeamClient, online: bool) -> (Dir, Shared) {
    let dir = Dir(commun::folder("jeu"));
    let server = "[multiplayer]\nserver = \"serveur.seserver\"\n";
    let seproj = format!(
        "name = \"Jeu\"\nstart_scene = \"scenes/un.sescene\"\n{}",
        if online { server } else { "" }
    );
    dir.write("jeu.seproj", seproj);
    dir.write("assets/serveur.seserver", "scene = \"scenes/un.sescene\"\n");
    dir.write("assets/scenes/un.sescene", "{}");
    dir.write("assets/images/bois.png", PNG);
    dir.write("assets/ui/menu.seui", "{}");
    dir.write("assets/resources/jeu/server/main.luau", "-- secret");
    let made = post(admin, "/projects", json!({ "name": "Jeu" })).unwrap();
    assert_eq!(made["id"], "jeu");
    let mut shared = Shared::send(&dir.0, admin, "jeu", "Jeu").unwrap();
    let stop = AtomicBool::new(false);
    shared.sync(admin, &options(&stop)).unwrap();
    (dir, shared)
}

fn send(shared: &Shared, client: &TeamClient, path: &Path) -> Result<String, TeamError> {
    let stop = AtomicBool::new(false);
    Ok(shared.send_file(client, &options(&stop), path)?.hash)
}

fn bug(text: &str, more: Value) -> Vec<u8> {
    let mut v = json!({ "text": text });
    for (k, x) in more.as_object().into_iter().flatten() {
        v[k] = x.clone();
    }
    let mut bytes = v.to_string().into_bytes();
    bytes.push(b'\n');
    bytes
}

#[test]
fn une_demo_se_publie_par_une_personne_seulement() {
    let (lab, thomas) = Lab::with_game("publier", &some_program());
    let (_dir, _shared) = game(&thomas, true);
    let made = post(
        &thomas.for_ai(),
        "/projects/jeu/demos",
        json!({ "title": "Vendredi", "text": "Jouez cinq minutes." }),
    );
    let n = made.unwrap()["id"].as_u64().unwrap();
    let publish = format!("/projects/jeu/demos/{n}/publish");
    // Ni une IA, ni l'éditeur, même avec tous les droits.
    for client in [&thomas.for_ai(), &thomas] {
        let e = post(client, &publish, json!({})).unwrap_err().to_string();
        assert!(
            e.contains("oui d'une personne") && e.contains("Publier"),
            "{e}"
        );
    }
    // Brouillon : aucun lien, même pour l'équipe.
    let seen = thomas.get("/projects/jeu/showcase").unwrap();
    assert_eq!(seen["demos"][0]["state"], "draft");
    assert!(seen["demos"][0]["key"].is_null() && seen["demos"][0]["link"].is_null());

    let panel = Browser::panel(&lab, "Thomas");
    let publish = format!("/v1{publish}");
    let (status, e) = panel.post(&publish, b"{}");
    assert_eq!(status, 400);
    assert!(e.to_string().contains("client navigateur n'est pas"), "{e}");
    web_client(&lab);
    let (status, done) = panel.post(&publish, b"{}");
    assert_eq!(status, 200, "{done}");
    let link = done["link"].as_str().unwrap().to_owned();
    assert!(
        thomas
            .get("/projects/jeu/journal")
            .unwrap()
            .to_string()
            .contains("publiée")
    );

    // Publiée, elle ne change plus que par une personne, au panneau ; l'IA peut la fermer.
    let change = json!({ "title": "Autre" });
    let path = format!("/projects/jeu/demos/{n}");
    for client in [&thomas.for_ai(), &thomas] {
        let r = client.call("PATCH", &path, Some(&change));
        assert!(matches!(r, Err(TeamError::Forbidden(_))), "{r:?}");
    }
    let r = thomas.for_ai().call("DELETE", &path, None);
    assert!(matches!(r, Err(TeamError::Forbidden(_))), "{r:?}");
    let page = link.split_once("/demo/").unwrap().1.to_owned();
    let stranger = Browser::stranger(&lab);
    assert_eq!(stranger.text(&format!("/demo/{page}fiche")).0, 200);
    post(&thomas.for_ai(), &format!("{path}/close"), json!({})).unwrap();
    let (status, e) = stranger.text(&format!("/demo/{page}fiche"));
    assert_eq!(status, 404);
    assert!(e.contains("n'est plus ouverte"), "{e}");
}

#[test]
fn un_inconnu_ne_voit_que_la_demo() {
    let (lab, thomas) = Lab::with_game("inconnu", &some_program());
    let (dir, shared) = game(&thomas, true);
    web_client(&lab);
    dir.write("captures/a.png", PNG);
    dir.write("captures/video.mp4", b"\0\0\0\x20ftypisom0123456789");
    dir.write("captures/page.png", "<script>alert(1)</script>");
    let add = |file: &str, title: &str| {
        let hash = send(&shared, &thomas, &dir.0.join("captures").join(file)).unwrap();
        let body = json!({ "hash": hash, "title": title });
        post(&thomas, "/projects/jeu/media", body).map(|m| m["id"].as_u64().unwrap())
    };
    let shown = add("a.png", "Le bois").unwrap();
    let video = add("video.mp4", "Le film").unwrap();
    // Le contenu compte, pas le nom.
    assert!(add("page.png", "Piège").is_err());
    let body = json!({ "title": "Vendredi", "media": [video] });
    let n = post(&thomas, "/projects/jeu/demos", body).unwrap()["id"].clone();
    let panel = Browser::panel(&lab, "Thomas");
    let (_, done) = panel.post(&format!("/v1/projects/jeu/demos/{n}/publish"), b"{}");
    let link = done["link"].as_str().unwrap();
    let demo = format!("/demo/{}", link.split_once("/demo/").unwrap().1);

    let who = Browser::stranger(&lab);
    let page = who.get(&demo);
    assert_eq!(page.status(), 200);
    let csp = page.headers()["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("wasm-unsafe-eval") && !csp.contains("unsafe-inline"));
    assert_eq!(page.headers()["x-robots-tag"], "noindex");
    let (_, sheet) = who.text(&format!("{demo}fiche"));
    assert!(sheet.contains("Vendredi") && sheet.contains("Le film"));
    // Ni l'équipe, ni le projet, ni les comptes.
    for private in ["Thomas", "Studio", "\"jeu\"", "Le bois"] {
        assert!(!sheet.contains(private), "{private} : {sheet}");
    }
    let ok = [
        "assets/images/bois.png",
        "assets/ui/ecrans.json",
        "assets/ui/menu.seui",
        "assets/fonts/Inter.ttf",
        "client/se_web.js",
        "client/se_web_bg.wasm",
    ];
    for path in ok {
        assert_eq!(who.text(&format!("{demo}{path}")).0, 200, "{path}");
    }
    let (_, screens) = who.text(&format!("{demo}assets/ui/ecrans.json"));
    assert!(screens.contains("ui/menu.seui"), "{screens}");
    let hidden = [
        "assets/serveur.seserver",
        "assets/resources/jeu/server/main.luau",
        "assets/scenes/un.sescene",
        "assets/../jeu.seproj",
        "assets/%2e%2e/jeu.seproj",
        "assets/fonts/..%2f..%2f..%2fequipe.json.ttf",
        "client/..%2f..%2fequipe.json",
        "telecharger",
    ];
    for path in hidden {
        let (status, text) = who.text(&format!("{demo}{path}"));
        assert!((400..500).contains(&status), "{path} : {status}");
        assert!(!text.contains("secret"), "{path} : {text}");
    }
    assert_eq!(who.text(&format!("{demo}media/{shown}")).0, 404);
    // Un morceau de vidéo, comme le demande un téléphone.
    let part = (who.agent.get(format!("{}{demo}media/{video}", who.base)))
        .header("range", "bytes=4-7")
        .call()
        .unwrap();
    assert_eq!(part.status(), 206);
    assert_eq!(part.headers()["content-range"], "bytes 4-7/22");
    assert_eq!(part.into_body().read_to_string().unwrap(), "ftyp");
    // Rien d'autre du serveur ne s'ouvre avec ce lien.
    assert_eq!(who.text("/v1/projects/jeu/showcase").0, 401);
    assert_eq!(who.text("/demo/000000000000000000000000/fiche").0, 404);
    assert_eq!(who.text("/v1/projects/jeu/bugs").0, 401);
}

#[test]
fn un_testeur_signale_et_l_equipe_reprend() {
    let (lab, thomas) = Lab::with_game("signaler", &some_program());
    let (dir, shared) = game(&thomas, true);
    web_client(&lab);
    let n = post(
        &thomas,
        "/projects/jeu/demos",
        json!({ "title": "Vendredi" }),
    )
    .unwrap()["id"]
        .clone();
    let panel = Browser::panel(&lab, "Thomas");
    let (_, done) = panel.post(&format!("/v1/projects/jeu/demos/{n}/publish"), b"{}");
    let demo = done["link"].as_str().unwrap().split_once("/demo/").unwrap();
    let to = format!("/demo/{}bug", demo.1);
    let who = Browser::stranger(&lab);

    let view = json!({ "eye": [1, 2, 3], "target": [0, 0.5, 0], "fov_y": 0.9 });
    let mut sent = bug(
        "La porte se referme sur moi.",
        json!({ "name": "Inès\n<b>", "place": [4, 0, 2.5], "view": view, "version": 999 }),
    );
    sent.extend(PNG);
    let (status, made) = who.post(&to, &sent);
    assert_eq!(status, 200, "{made}");
    let id = made["id"].as_u64().unwrap();
    let seen = thomas.get(&format!("/projects/jeu/bugs/{id}")).unwrap();
    assert_eq!(seen["who"], "Inès <b>");
    // La version est celle de la démo, quoi que dise la page.
    assert_eq!(seen["game"], 1);
    assert_eq!(seen["scene"], "assets/scenes/un.sescene");
    assert_eq!(seen["place"], json!([4.0, 0.0, 2.5]));
    assert_eq!(seen["view"]["target"], json!([0.0, 0.5, 0.0]));
    assert_eq!(seen["image"], true);
    let image = thomas.get_bytes(&format!("/projects/jeu/bugs/{id}/image"));
    assert_eq!(image.unwrap(), PNG);

    // Un point de vue absurde ne fait pas perdre le texte ; une fausse image est refusée.
    let odd = json!({ "view": { "eye": "là" }, "place": [1e300, 0, 0] });
    let (status, _) = who.post(&to, &bug("Le son se coupe.", odd));
    assert_eq!(status, 200);
    let mut fake = bug("Avec une page en guise d'image.", json!({}));
    fake.extend(b"<html>");
    assert_eq!(who.post(&to, &fake).0, 400);
    assert_eq!(who.post(&to, &bug("", json!({}))).0, 400);
    assert_eq!(who.post(&to, b"n'importe quoi").0, 400);
    // Un inconnu ne remplit pas la liste.
    let many = (0..30).find(|_| who.post(&to, &bug("Encore un.", json!({}))).0 != 200);
    assert!(many.is_some_and(|n| n < 20), "{many:?}");
    assert_eq!(who.post(&to, &bug("Encore un.", json!({}))).0, 429);

    // Un testeur de l'équipe signale ; seul qui modifie le projet change un bug.
    let nina = lab.person(&thomas, "Nina");
    let member = json!({ "role": "testeur" });
    put(&thomas, "/projects/jeu/members/nina", member).unwrap();
    let r = nina
        .send_bytes(
            "POST",
            "/projects/jeu/bugs",
            &bug("Le pont tremble.", json!({})),
        )
        .unwrap();
    let mine = format!("/projects/jeu/bugs/{}", r["id"]);
    let fixed = json!({ "state": "fixed", "note": "Corrigé en version 2" });
    assert!(nina.call("PATCH", &mine, Some(&fixed)).is_err());
    let ai = thomas.for_ai();
    ai.call("PATCH", &mine, Some(&json!({ "state": "taken" })))
        .unwrap();
    assert_eq!(thomas.get(&mine).unwrap()["owner"], "IA de Thomas");
    let r = ai.call("DELETE", &mine, None);
    assert!(matches!(r, Err(TeamError::Forbidden(_))), "{r:?}");
    let e = ai.call("PATCH", &mine, Some(&json!({ "state": "fini" })));
    assert!(e.unwrap_err().to_string().contains("dropped (sans suite)"));
    thomas.call("PATCH", &mine, Some(&fixed)).unwrap();
    assert_eq!(thomas.get(&mine).unwrap()["state"], "fixed");

    // Une sauvegarde complète garde les images et les bugs.
    dir.write("captures/a.png", [PNG, b" bis"].concat());
    let hash = send(&shared, &thomas, &dir.0.join("captures/a.png")).unwrap();
    post(&thomas, "/projects/jeu/media", json!({ "hash": hash })).unwrap();
    let name = post(&thomas, "/backups", json!({})).unwrap()["backup"]["name"].clone();
    let path = format!("/projects/jeu/bugs/{id}");
    thomas.call("DELETE", &path, None).unwrap();
    assert!(thomas.get(&path).is_err());
    post(
        &thomas,
        &format!("/backups/{}/restore", name.as_str().unwrap()),
        json!({ "project": "jeu" }),
    )
    .unwrap();
    assert_eq!(
        thomas.get(&path).unwrap()["text"],
        "La porte se referme sur moi."
    );
    let image = thomas.get_bytes(&format!("{path}/image"));
    assert_eq!(image.unwrap(), PNG);
}

#[test]
fn un_jeu_seul_se_telecharge() {
    let (lab, thomas) = Lab::with_game("seul", &some_program());
    let (dir, shared) = game(&thomas, false);
    let e = post(&thomas, "/projects/jeu/demos", json!({ "title": "Solo" })).unwrap_err();
    assert!(e.to_string().contains("ne marche pas dans une page"), "{e}");
    dir.write("export/jeu.zip", b"PK\x03\x04 le jeu");
    let hash = send(&shared, &thomas, &dir.0.join("export/jeu.zip")).unwrap();
    let made = post(
        &thomas,
        "/projects/jeu/demos",
        json!({ "title": "Solo", "file": [hash, "Mon jeu à moi.zip"] }),
    );
    let n = made.unwrap()["id"].clone();
    let panel = Browser::panel(&lab, "Thomas");
    let (status, done) = panel.post(&format!("/v1/projects/jeu/demos/{n}/publish"), b"{}");
    assert_eq!(status, 200, "{done}");
    let demo = done["link"].as_str().unwrap().split_once("/demo/").unwrap();
    let who = Browser::stranger(&lab);
    let mut file = who.get(&format!("/demo/{}telecharger", demo.1));
    let name = file.headers()["content-disposition"].to_str().unwrap();
    assert!(name.starts_with("attachment;") && name.contains("%C3%A0"));
    let bytes = file.body_mut().read_to_vec().unwrap();
    assert_eq!(bytes, b"PK\x03\x04 le jeu");
    assert_eq!(who.post(&format!("/demo/{}jouer", demo.1), b"").0, 400);
}
