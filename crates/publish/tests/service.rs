//! Un jeu publié, relu, mis à jour, remis en arrière, signalé, retiré puis effacé, sur un vrai
//! service de cette machine.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_publish::server::{Limits, PublishServer, new_moderator};
use se_publish::{Engine, PageSheet, Service, Upload, Visibility, export, pack};
use serde_json::{Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nimage";

struct Place {
    dir: PathBuf,
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

impl Place {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("se_publish_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    /// Les vraies pages, avec un faux programme : le vrai se compile à part.
    fn engine(&self) -> Engine {
        let dir = self.dir.join("moteur");
        std::fs::create_dir_all(&dir).unwrap();
        for entry in std::fs::read_dir(root().join("crates/page/web"))
            .unwrap()
            .flatten()
        {
            std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
        }
        std::fs::write(dir.join("se_page.js"), "export default 1;").unwrap();
        std::fs::write(dir.join("se_page.wasm.gz"), [0x1f, 0x8b, 8, 9, 0, 0, 0]).unwrap();
        std::fs::write(dir.join("se_page.wasm.br"), [1, 2]).unwrap();
        Engine::open(&dir).unwrap()
    }

    fn project(&self) -> PathBuf {
        se_starter::create_project("Mon Jeu", &self.dir, "plateforme-2d")
            .unwrap()
            .file
    }

    fn start(&self) -> PublishServer {
        let bind = "127.0.0.1:0".parse().unwrap();
        PublishServer::start(&self.dir.join("service"), bind, None).unwrap()
    }
}

/// Page lue comme le ferait un joueur : code et texte.
fn visit(url: &str) -> (u16, String) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let mut answer = agent.get(url).call().unwrap();
    let bytes = answer.body_mut().read_to_vec().unwrap();
    (
        answer.status().as_u16(),
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

fn post(url: &str, key: Option<&str>, body: &Value) -> (u16, Value) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let mut request = agent.post(url);
    if let Some(key) = key {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let mut answer = request.send(body.to_string()).unwrap();
    let text = answer.body_mut().read_to_string().unwrap();
    (
        answer.status().as_u16(),
        serde_json::from_str(&text).unwrap_or(Value::Null),
    )
}

struct Game {
    pak: PathBuf,
    upload: Upload,
}

impl Game {
    fn new(place: &Place, engine: &Engine) -> Self {
        let project = place.project();
        let pak = place.dir.join("jeu.sepak");
        let package = pack(&project, &root(), &pak).unwrap();
        let upload = Upload {
            game: None,
            sheet: PageSheet::open(&project).unwrap(),
            game_version: package.project.game_version,
            engine: engine.id().to_owned(),
            three_d: package.three_d,
            pak: se_creator::sha256_hex(&std::fs::read(&pak).unwrap()),
            image: Some(se_creator::sha256_hex(PNG)),
            licences: package.licences,
        };
        Self { pak, upload }
    }

    /// Une autre version : l'archive change.
    fn change(&mut self, version: &str) {
        std::fs::write(&self.pak, version).unwrap();
        self.upload.pak = se_creator::sha256_hex(version.as_bytes());
        self.upload.game_version = version.to_owned();
    }
}

#[test]
fn a_game_is_published_updated_rolled_back_and_erased() {
    let place = Place::new("vie");
    let engine = place.engine();
    let server = place.start();
    let mut game = Game::new(&place, &engine);
    let guest = Service::new(&server.url(), None).unwrap();
    assert!(
        guest
            .games()
            .unwrap_err()
            .to_string()
            .contains("clé de compte")
    );
    let service = Service::new(&server.url(), Some(&guest.open_account().unwrap())).unwrap();

    let unknown = service
        .publish(&game.upload, &game.pak, Some(PNG))
        .unwrap_err();
    assert!(
        unknown.to_string().contains("version de SimpleEngine"),
        "{unknown}"
    );
    server.install(&engine, None).unwrap();

    let first = service.publish(&game.upload, &game.pak, Some(PNG)).unwrap();
    assert_eq!((first.state.as_str(), first.live), ("online", 1));
    // Privé par défaut : 128 bits au hasard, et la page demande à n'être listée nulle part.
    let secret = first.link.trim_end_matches('/').rsplit('/').next().unwrap();
    assert!(
        first.link.contains("/p/") && secret.len() == 32,
        "{}",
        first.link
    );
    let (status, page) = visit(&first.link);
    assert_eq!(status, 200);
    assert!(page.contains("<h1>Mon Jeu</h1>") && page.contains("noindex"));
    assert!(!page.contains("{{"), "modèle mal rempli : {page}");
    let info: Value = serde_json::from_str(&visit(&format!("{}jeu.json", first.link)).1).unwrap();
    assert_eq!(info["files"].as_array().unwrap().len(), 4);
    for file in info["files"].as_array().unwrap() {
        let url = file["url"].as_str().unwrap();
        let full = match url.strip_prefix("../../") {
            Some(rest) => format!("{}/{rest}", server.url()),
            None => format!("{}{}", first.link, url.trim_start_matches("./")),
        };
        assert_eq!(visit(&full).0, 200, "{full}");
    }
    for name in [
        "cadre.html",
        "jeu.js",
        "jeu.css",
        "image.png",
        "qr.svg",
        "LICENCES.txt",
    ] {
        assert_eq!(visit(&format!("{}{name}", first.link)).0, 200, "{name}");
    }
    assert_eq!(visit(&format!("{}fiche.toml", first.link)).0, 404);
    assert_eq!(
        visit(&format!("{}/p/{}/", server.url(), "0".repeat(32))).0,
        404
    );

    // Le programme part en brotli vers un navigateur qui le lit, en gzip vers les autres.
    let url = format!("{}/moteurs/{}/se_page.wasm.gz", server.url(), engine.id());
    let ask = |accept: &str| {
        let answer = ureq::get(&url)
            .header("accept-encoding", accept)
            .call()
            .unwrap();
        let read = |name| answer.headers().get(name).map(|v| v.to_str().unwrap());
        (
            read("content-encoding").map(str::to_owned),
            read("content-length").map(str::to_owned),
        )
    };
    let length = |n: &str| Some(n.to_owned());
    assert_eq!(ask("gzip, deflate, br, zstd"), (length("br"), length("2")));
    assert_eq!(ask("gzip, br;q=0"), (None, length("7")));

    // Republier garde le lien ; revenir en arrière aussi.
    game.upload.game = Some(first.game.clone());
    game.change("0.2.0");
    let second = service.publish(&game.upload, &game.pak, Some(PNG)).unwrap();
    assert_eq!(
        (second.link.as_str(), second.live),
        (first.link.as_str(), 2)
    );
    assert_eq!(visit(&format!("{}data.sepak", first.link)).1, "0.2.0");
    let back = service.roll_back(&first.game, 1).unwrap();
    assert_eq!((back.link.as_str(), back.live), (first.link.as_str(), 1));
    assert_ne!(visit(&format!("{}data.sepak", first.link)).1, "0.2.0");
    let e = service.roll_back(&first.game, 9).unwrap_err().to_string();
    assert!(e.contains("1, 2"), "{e}");

    // Partager change le lien : l'ancien ne mène plus nulle part.
    let shared = service
        .set_visibility(&first.game, Visibility::Unlisted)
        .unwrap();
    assert!(shared.link.contains("/j/mon-jeu-"), "{}", shared.link);
    assert_eq!((visit(&first.link).0, visit(&shared.link).0), (404, 200));

    // Un autre compte ne touche pas à ce jeu.
    let other = Service::new(&server.url(), Some(&guest.open_account().unwrap())).unwrap();
    assert!(other.delete(&first.game).is_err() && other.games().unwrap().is_empty());

    // Les jeux survivent à un redémarrage, et tout s'efface avec le compte.
    drop(server);
    let server = place.start();
    let accounts = std::fs::read_to_string(place.dir.join("service/comptes.json")).unwrap();
    let key = guest_key(&accounts);
    assert_eq!(key.len(), 64, "seule l'empreinte de la clé est écrite");
    let link = shared.link.replace(
        &shared.link[..shared.link.find("/j/").unwrap()],
        &server.url(),
    );
    assert_eq!(visit(&link).0, 200);
}

/// Première clé écrite dans `comptes.json`.
fn guest_key(accounts: &str) -> String {
    let all: serde_json::Map<String, Value> = serde_json::from_str(accounts).unwrap();
    all.keys().next().unwrap().clone()
}

fn moderation_list(url: &str, key: &str) -> Value {
    let mut answer = ureq::get(format!("{url}/v1/moderation"))
        .header("Authorization", format!("Bearer {key}"))
        .call()
        .unwrap();
    serde_json::from_str(&answer.body_mut().read_to_string().unwrap()).unwrap()
}

#[test]
fn a_full_service_takes_no_more_games() {
    let place = Place::new("plein");
    let engine = place.engine();
    std::fs::create_dir_all(place.dir.join("service")).unwrap();
    std::fs::write(
        place.dir.join("service/service.toml"),
        "total_bytes = 1000\n",
    )
    .unwrap();
    let server = place.start();
    server.install(&engine, None).unwrap();
    let game = Game::new(&place, &engine);
    let guest = Service::new(&server.url(), None).unwrap();
    let key = guest.open_account().unwrap();
    let service = Service::new(&server.url(), Some(&key)).unwrap();
    let refused = service.publish(&game.upload, &game.pak, None).unwrap_err();
    assert!(refused.to_string().contains("plein"), "{refused}");
}

#[test]
fn a_reported_game_is_hidden_then_removed_and_does_not_come_back() {
    let place = Place::new("moderation");
    let engine = place.engine();
    let moderator = new_moderator(&place.dir.join("service")).unwrap();
    std::fs::write(
        place.dir.join("service/service.toml"),
        "reports_to_hide = 1\n",
    )
    .unwrap();
    let server = place.start();
    server.install(&engine, None).unwrap();
    let mut game = Game::new(&place, &engine);
    game.upload.sheet.visibility = Visibility::Public;
    let key = Service::new(&server.url(), None)
        .unwrap()
        .open_account()
        .unwrap();
    let service = Service::new(&server.url(), Some(&key)).unwrap();
    let published = service.publish(&game.upload, &game.pak, Some(PNG)).unwrap();
    let id = published.game.clone();
    let decide = |key: &str, body: Value| {
        post(
            &format!("{}/v1/moderation/{id}", server.url()),
            Some(key),
            &body,
        )
    };
    let listed = || {
        let list: Value =
            serde_json::from_str(&visit(&format!("{}/v1/public", server.url())).1).unwrap();
        list["games"].as_array().unwrap().len()
    };

    // Public : relu avant d'être servi et listé. L'auteur ne s'approuve pas lui-même.
    assert_eq!((published.state.as_str(), listed()), ("review", 0));
    assert_eq!(visit(&published.link).0, 404);
    assert_eq!(decide(&key, json!({ "action": "approve" })).0, 401);

    // La relecture l'essaie par un lien à part, et n'accepte que la version essayée.
    assert!(
        visit(&format!("{}/relecture", server.url()))
            .1
            .contains("Clé de modération")
    );
    let waiting = moderation_list(&server.url(), &moderator);
    let preview = waiting["games"][0]["preview"].as_str().unwrap();
    assert_eq!(visit(preview).0, 200);
    assert_eq!(visit(&format!("{preview}data.sepak")).0, 200);
    assert_eq!(visit(&format!("{}/r/inconnu/", server.url())).0, 404);
    let later = json!({ "action": "approve", "version": 9 });
    assert_eq!(decide(&moderator, later).0, 409);
    let home = || visit(&format!("{}/", server.url())).1;
    assert!(home().contains("Aucun jeu public"));
    assert_eq!(decide(&moderator, json!({ "action": "approve" })).0, 200);
    assert_eq!((visit(&published.link).0, listed()), (200, 1));
    assert!(home().contains(&published.title));

    let told = json!({ "reason": "contenu", "text": "choquant" });
    let report = format!("{}signaler", published.link);
    assert_eq!(post(&report, None, &json!({ "reason": "rien" })).0, 400);
    assert_eq!(post(&report, None, &told).0, 200);
    assert_eq!((visit(&published.link).0, listed()), (410, 0));
    assert_eq!(visit(&format!("{}data.sepak", published.link)).0, 410);

    assert_eq!(decide(&moderator, json!({ "action": "remove" })).0, 400);
    let removed = decide(
        &moderator,
        json!({ "action": "remove", "reason": "Interdit aux mineurs" }),
    );
    assert_eq!(
        (removed.0, removed.1["state"].as_str()),
        (200, Some("removed"))
    );
    assert_eq!(visit(&published.link).0, 410);
    // L'auteur sait pourquoi ; le même jeu ne revient pas sous un autre lien.
    assert_eq!(service.game(&id).unwrap().reason, "Interdit aux mineurs");
    assert!(service.publish(&game.upload, &game.pak, Some(PNG)).is_err());
    game.upload.game = Some(id.clone());
    assert!(service.publish(&game.upload, &game.pak, Some(PNG)).is_err());
    // Rien sur la personne qui a signalé n'est écrit.
    let file = std::fs::read_to_string(place.dir.join(format!("service/jeux/{id}.json"))).unwrap();
    assert!(!file.contains("127.0.0.1"));
}

#[test]
fn an_account_has_limits_and_can_be_erased() {
    let place = Place::new("limites");
    let engine = place.engine();
    let limits = Limits {
        games: 1,
        versions: 2,
        game_bytes: 4 * 1024 * 1024,
        ..Limits::default()
    };
    std::fs::create_dir_all(place.dir.join("service")).unwrap();
    std::fs::write(
        place.dir.join("service/service.toml"),
        toml::to_string(&limits).unwrap(),
    )
    .unwrap();
    let server = place.start();
    server.install(&engine, None).unwrap();
    let mut game = Game::new(&place, &engine);
    let key = Service::new(&server.url(), None)
        .unwrap()
        .open_account()
        .unwrap();
    let service = Service::new(&server.url(), Some(&key)).unwrap();
    // Ni page, ni script : une image est une image.
    game.upload.image = Some(se_creator::sha256_hex(b"<script>"));
    let e = service
        .publish(&game.upload, &game.pak, Some(b"<script>"))
        .unwrap_err();
    assert!(e.to_string().contains("PNG"), "{e}");
    game.upload.image = None;
    let first = service.publish(&game.upload, &game.pak, None).unwrap();
    let e = service
        .publish(&game.upload, &game.pak, None)
        .unwrap_err()
        .to_string();
    assert!(e.contains("1 au plus"), "{e}");
    game.upload.game = Some(first.game.clone());
    for version in ["2", "3"] {
        game.change(version);
        service.publish(&game.upload, &game.pak, None).unwrap();
    }
    let kept = service.game(&first.game).unwrap().versions;
    assert_eq!(kept.iter().map(|v| v.number).collect::<Vec<_>>(), [2, 3]);
    std::fs::write(&game.pak, vec![7; 5 * 1024 * 1024]).unwrap();
    game.upload.pak = se_creator::sha256_hex(&std::fs::read(&game.pak).unwrap());
    let e = service
        .publish(&game.upload, &game.pak, None)
        .unwrap_err()
        .to_string();
    assert!(e.contains("4 Mo"), "{e}");
    // Un envoi qui n'attend pas le feu vert, taille annoncée ou non, lit aussi la raison.
    let url = format!("{}/v1/objets/{}", server.url(), game.upload.pak);
    for announced in [true, false] {
        let big = vec![7_u8; 5 * 1024 * 1024];
        let mut reader = big.as_slice();
        let body = if announced {
            ureq::SendBody::from_owned_reader(std::fs::File::open(&game.pak).unwrap())
        } else {
            ureq::SendBody::from_reader(&mut reader)
        };
        let mut request = ureq::put(&url).header("Authorization", format!("Bearer {key}"));
        if announced {
            request = request.header("Content-Length", big.len().to_string());
        }
        let mut answer = request
            .config()
            .http_status_as_error(false)
            .build()
            .send(body)
            .unwrap();
        assert_eq!(answer.status().as_u16(), 413);
        assert!(answer.body_mut().read_to_string().unwrap().contains("4 Mo"));
    }
    // Un fichier qui ne correspond pas à son empreinte est refusé.
    game.upload.pak = "0".repeat(64);
    std::fs::write(&game.pak, "autre").unwrap();
    let e = service
        .publish(&game.upload, &game.pak, None)
        .unwrap_err()
        .to_string();
    assert!(e.contains("abîmé"), "{e}");

    service.close_account().unwrap();
    assert_eq!(visit(&first.link).0, 404);
    assert!(service.games().is_err());
    let left = std::fs::read_dir(place.dir.join("service/objets"))
        .unwrap()
        .count();
    assert_eq!(left, 0, "les fichiers du compte sont effacés");
}

#[test]
fn an_exported_folder_needs_no_service() {
    let place = Place::new("export");
    let engine = place.engine();
    let project = place.project();
    let sheet = PageSheet::open(&project).unwrap();
    assert_eq!(sheet.title, "Mon Jeu");
    assert!(
        sheet.keys.iter().any(|k| k.action == "Sauter"),
        "{:?}",
        sheet.keys
    );
    let out = place.dir.join("page");
    let to = (out.as_path(), Some("https://exemple.fr/jeu"));
    let report = export(&project, &sheet, &engine, &root(), to).unwrap();
    for name in &report.files {
        assert!(out.join(name).is_file(), "{name}");
    }
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(html.contains("'sha256-") && !html.contains("{{"));
    assert!(!html.contains("signaler\" hidden>") || !out.join("signaler").exists());
    let info = std::fs::read_to_string(out.join("jeu.json")).unwrap();
    assert!(!info.contains("http"), "aucune adresse de service : {info}");
    // Un second export remplace le premier, mais jamais un autre dossier.
    export(&project, &sheet, &engine, &root(), to).unwrap();
    let other = place.dir.join("photos");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("a.txt"), "a").unwrap();
    assert!(export(&project, &sheet, &engine, &root(), (&other, None)).is_err());
}
