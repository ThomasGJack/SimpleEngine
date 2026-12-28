//! Projets partagés : envoi, réception, coupures, versions qui se croisent, historique.
#![allow(clippy::unwrap_used)]

mod commun;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use commun::{Lab, folder, post, put};
use se_team::client::TeamClient;
use se_team::share::{CHUNK, Change, Commit, FileRef};
use se_team::sync::{Options, Outcome, Progress, Shared, Step, examine, linked};
use se_team::{Team, TeamError, sha256_hex};
use serde_json::{Value, json};

const ENGINE: &str = "0.3.0";

/// Dossier d'essai effacé à la fin.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = folder(name);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, path: &str, bytes: impl AsRef<[u8]>) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.0.join(path)).unwrap()
    }

    fn remove(&self, path: &str) {
        std::fs::remove_file(self.0.join(path)).unwrap();
    }

    /// Tous les fichiers visibles, avec leur contenu.
    fn all(&self) -> BTreeMap<String, String> {
        fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let path = e.unwrap().path();
                let rel = path.strip_prefix(root).unwrap().to_str().unwrap();
                if rel.starts_with('.') {
                    continue;
                }
                if path.is_dir() {
                    walk(root, &path, out);
                } else {
                    let bytes = std::fs::read(&path).unwrap();
                    out.insert(rel.replace('\\', "/"), sha256_hex(&bytes));
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.0, &self.0, &mut out);
        out
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn noise(size: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    let mut out = Vec::with_capacity(size + 8);
    while out.len() < size {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.truncate(size);
    out
}

fn run(shared: &mut Shared, client: &TeamClient, me: &str) -> Result<Outcome, TeamError> {
    run_with(
        shared,
        client,
        me,
        &BTreeSet::new(),
        &AtomicBool::new(false),
        &|_| {},
    )
}

fn run_with(
    shared: &mut Shared,
    client: &TeamClient,
    me: &str,
    hold: &BTreeSet<String>,
    stop: &AtomicBool,
    progress: &dyn Fn(Progress),
) -> Result<Outcome, TeamError> {
    shared.sync(
        client,
        &Options {
            engine: ENGINE,
            me,
            message: "",
            hold,
            live: &BTreeMap::new(),
            stop,
            progress,
        },
    )
}

fn sync(dir: &Dir, client: &TeamClient, me: &str) -> Outcome {
    run(&mut Shared::open(&dir.0).unwrap(), client, me).unwrap()
}

/// Projet « jeu » avec Léa (développeuse), et le même projet chez chacun.
struct Pair {
    lab: Lab,
    thomas: TeamClient,
    lea: TeamClient,
    a: Dir,
    b: Dir,
}

fn new_project(admin: &TeamClient, name: &str) -> String {
    post(admin, "/projects", json!({ "name": name })).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn pair(name: &str, fill: impl Fn(&Dir)) -> Pair {
    let (lab, thomas) = Lab::new(name);
    new_project(&thomas, "Jeu");
    let lea = lab.person(&thomas, "lea");
    put(
        &thomas,
        "/projects/jeu/members/lea",
        json!({ "role": "developpeur" }),
    )
    .unwrap();
    let (a, b) = (Dir::new("a"), Dir::new("b"));
    fill(&a);
    run(
        &mut Shared::send(&a.0, &thomas, "jeu", "Jeu").unwrap(),
        &thomas,
        "Thomas",
    )
    .unwrap();
    run(
        &mut Shared::receive(&b.0, &lea, "jeu", "Jeu").unwrap(),
        &lea,
        "Léa",
    )
    .unwrap();
    assert_eq!(a.all(), b.all());
    Pair {
        lab,
        thomas,
        lea,
        a,
        b,
    }
}

fn small_game(d: &Dir) {
    d.write("jeu.seproj", "name = \"Jeu\"");
    d.write("assets/scenes/un.sescene", "{}");
    d.write("assets/vide.txt", "");
    d.write("assets/bois.png", noise(3000, 1));
    d.write("assets/bois_copie.png", noise(3000, 1));
    d.write("assets/grand.glb", noise(CHUNK + 12_345, 2));
}

fn files(c: &TeamClient, id: &str) -> Value {
    c.get(&format!("/projects/{id}/files")).unwrap()["files"].clone()
}

/// Critère de la phase : importé par le panneau ou par l'éditeur, le projet est le même.
#[test]
fn panneau_et_editeur_donnent_la_meme_copie() {
    let (_lab, admin) = Lab::new("memes");
    let game = Dir::new("jeu");
    small_game(&game);
    game.write("target/debug/x.o", "à refaire");
    game.write("dist/jeu.exe", "export");
    game.write(".git/config", "git");
    game.write(".simpleengine/note.json", "{}");
    let before = game.all();

    let editor = new_project(&admin, "Par l'éditeur");
    let mut shared = Shared::send(&game.0, &admin, &editor, "Par l'éditeur").unwrap();
    run(&mut shared, &admin, "Thomas").unwrap();
    // Le dossier d'origine n'a pas bougé.
    assert_eq!(game.all(), before);

    // Panneau : un .zip envoyé par morceaux, sous un nom choisi par le navigateur.
    let panel = new_project(&admin, "Par le panneau");
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for path in before.keys().map(String::as_str).chain([".git/config"]) {
        zip.start_file(format!("MonJeu/{path}"), options).unwrap();
        zip.write_all(&std::fs::read(game.0.join(path)).unwrap())
            .unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let key = "ab".repeat(32);
    let mut sent = 0;
    let mut hash = String::new();
    for piece in bytes.chunks(CHUNK) {
        let path = format!(
            "/projects/{panel}/uploads/{key}?offset={sent}&size={}",
            bytes.len()
        );
        let r = admin.send_bytes("PUT", &path, piece).unwrap();
        sent += piece.len();
        hash = r["hash"].as_str().unwrap_or_default().to_owned();
    }
    assert_eq!(hash, sha256_hex(&bytes));
    let found = post(
        &admin,
        &format!("/projects/{panel}/archive"),
        json!({ "hash": hash }),
    )
    .unwrap();
    // Rien n'est encore dans le projet : la personne vérifie d'abord.
    assert!(files(&admin, &panel).as_object().unwrap().is_empty());
    assert!(found["ignored"].as_array().unwrap().len() == 3);
    let changes: serde_json::Map<String, Value> = found["files"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(p, f)| (p.clone(), json!({ "from": null, "to": f })))
        .collect();
    post(
        &admin,
        &format!("/projects/{panel}/versions"),
        json!({ "engine": ENGINE, "changes": changes }),
    )
    .unwrap();

    let list = files(&admin, &editor);
    assert_eq!(list, files(&admin, &panel));
    assert_eq!(
        list.as_object().unwrap().keys().collect::<Vec<_>>(),
        [
            "assets/bois.png",
            "assets/bois_copie.png",
            "assets/grand.glb",
            "assets/scenes/un.sescene",
            "assets/vide.txt",
            "jeu.seproj"
        ]
    );
}

#[test]
fn les_changements_passent_dans_les_deux_sens() {
    let p = pair("sens", small_game);
    p.a.write("assets/scenes/un.sescene", "{ \"v\": 2 }");
    p.a.remove("assets/bois.png");
    std::fs::rename(
        p.a.0.join("assets/grand.glb"),
        p.a.0.join("assets/Grand.glb"),
    )
    .unwrap();
    let o = sync(&p.a, &p.thomas, "Thomas");
    assert_eq!(o.sent.len(), 4, "{o:?}");
    p.b.write("scripts/nouveau.luau", "print(1)");
    let o = sync(&p.b, &p.lea, "Léa");
    assert_eq!((o.sent.len(), o.received.len()), (1, 4), "{o:?}");
    assert!(o.conflicts.is_empty());
    sync(&p.a, &p.thomas, "Thomas");
    assert_eq!(p.a.all(), p.b.all());
    assert!(p.b.0.join("assets/Grand.glb").exists());
    // Un dossier vidé chez l'un disparaît chez l'autre, une fois passé le moment où ce fichier
    // tout juste changé reste à Léa.
    p.a.remove("scripts/nouveau.luau");
    let o = sync(&p.a, &p.thomas, "Thomas");
    assert!(o.kept_here[0].why.contains("lea"), "{o:?}");
    p.lab.team().advance_clock(121);
    sync(&p.a, &p.thomas, "Thomas");
    sync(&p.b, &p.lea, "Léa");
    assert!(!p.b.0.join("scripts").exists());
    // Rien de neuf : pas de version pour rien.
    let v = sync(&p.a, &p.thomas, "Thomas").version;
    assert_eq!(sync(&p.b, &p.lea, "Léa").version, v);
    assert_eq!(linked(&p.b.0).unwrap().unwrap().version, v);
}

/// Critère de la phase : deux PC changent le même fichier hors ligne, aucune version perdue.
#[test]
fn deux_versions_qui_se_croisent_sont_gardees() {
    let p = pair("croise", small_game);
    let scene = "assets/scenes/un.sescene";
    p.a.write(scene, "version de Thomas");
    p.b.write(scene, "version de Léa");
    // Supprimé d'un côté, modifié de l'autre : la modification reste.
    p.a.remove("assets/vide.txt");
    p.b.write("assets/vide.txt", "plus vide");
    p.a.write("jeu.seproj", "name = \"Jeu 2\"");
    p.b.remove("jeu.seproj");
    // Même nouveau fichier des deux côtés, puis le même contenu.
    p.a.write("notes.txt", "notes de Thomas");
    p.b.write("notes.txt", "notes de Léa");
    p.a.write("pareil.txt", "pareil");
    p.b.write("pareil.txt", "pareil");
    sync(&p.a, &p.thomas, "Thomas");
    let o = sync(&p.b, &p.lea, "Léa");
    assert_eq!(o.conflicts.len(), 2, "{o:?}");
    sync(&p.a, &p.thomas, "Thomas");
    assert_eq!(p.a.all(), p.b.all());
    assert_eq!(p.a.read(scene), "version de Thomas");
    assert_eq!(p.a.read("notes.txt"), "notes de Thomas");
    let copy = |path: &str| {
        let (_, copy) = o.conflicts.iter().find(|(from, _)| from == path).unwrap();
        assert!(
            copy.starts_with("conflits/") && copy.contains("Léa"),
            "{copy}"
        );
        p.a.read(copy)
    };
    assert_eq!(copy(scene), "version de Léa");
    assert_eq!(copy("notes.txt"), "notes de Léa");
    assert_eq!(p.a.read("assets/vide.txt"), "plus vide");
    assert_eq!(p.b.read("jeu.seproj"), "name = \"Jeu 2\"");
}

/// Critère de la phase : une coupure reprend sans recommencer ni abîmer un fichier.
#[test]
fn une_coupure_reprend_ou_elle_en_etait() {
    let (_lab, admin) = Lab::new("coupure");
    let id = new_project(&admin, "Gros");
    let a = Dir::new("a");
    let big = noise(CHUNK * 3 + 777, 5);
    a.write("assets/gros.glb", &big);
    a.write("assets/petit.png", noise(5000, 6));

    let cut = |step: Step, at: u64| {
        let stop = AtomicBool::new(false);
        let from = Cell::new(None);
        move |shared: &mut Shared, client: &TeamClient| {
            let r = run_with(shared, client, "x", &BTreeSet::new(), &stop, &|p| {
                if p.step == step {
                    from.set(from.get().or(Some(p.done)));
                    if p.done >= at {
                        stop.store(true, Ordering::Relaxed);
                    }
                }
            });
            assert!(matches!(r, Err(TeamError::Network(_))), "{r:?}");
        }
    };
    let mut shared = Shared::send(&a.0, &admin, &id, "Gros").unwrap();
    cut(Step::Sending, CHUNK as u64)(&mut shared, &admin);
    drop(shared);
    // Rien n'apparaît chez les autres tant que tout n'est pas arrivé.
    assert!(files(&admin, &id).as_object().unwrap().is_empty());
    let hash = sha256_hex(&big);
    let there = post(
        &admin,
        &format!("/projects/{id}/uploads"),
        json!({ "names": [hash] }),
    )
    .unwrap();
    let have = there[&hash]["have"].as_u64().unwrap();
    assert!(have >= CHUNK as u64, "{there}");
    // Éditeur rouvert : la suite part, pas le début.
    let first = Cell::new(None);
    let mut shared = Shared::send(&a.0, &admin, &id, "Gros").unwrap();
    run_with(
        &mut shared,
        &admin,
        "x",
        &BTreeSet::new(),
        &AtomicBool::new(false),
        &|p| {
            if p.step == Step::Sending && p.done > 5000 {
                first.set(first.get().or(Some(p.done)));
            }
        },
    )
    .unwrap();
    assert!(first.get().unwrap() >= have);

    let b = Dir::new("b");
    let mut shared = Shared::receive(&b.0, &admin, &id, "Gros").unwrap();
    cut(Step::Receiving, CHUNK as u64)(&mut shared, &admin);
    drop(shared);
    // Aucun fichier à moitié écrit dans le projet.
    assert!(!b.0.join("assets/gros.glb").exists());
    let part = b.0.join(format!(".simpleengine/recu/{hash}.part"));
    assert!(part.metadata().unwrap().len() >= CHUNK as u64);
    let mut shared = Shared::receive(&b.0, &admin, &id, "Gros").unwrap();
    run(&mut shared, &admin, "x").unwrap();
    assert_eq!(a.all(), b.all());
}

/// Un morceau abîmé pendant une coupure est repéré : le fichier repart de zéro et arrive juste.
#[test]
fn un_morceau_abime_ne_passe_jamais() {
    let p = pair("abime", |d| d.write("jeu.seproj", ""));
    let big = noise(CHUNK * 2, 9);
    p.a.write("gros.bin", &big);
    let hash = sha256_hex(&big);
    // Le serveur a déjà un début, faux.
    let dir = p.lab.root.join("envois/jeu");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{hash}.part")), vec![7u8; CHUNK]).unwrap();
    for _ in 0..3 {
        if run(&mut Shared::open(&p.a.0).unwrap(), &p.thomas, "T").is_ok() {
            break;
        }
    }
    // Ce PC aussi.
    let part = p.b.0.join(format!(".simpleengine/recu/{hash}.part"));
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    std::fs::write(&part, vec![7u8; CHUNK]).unwrap();
    sync(&p.b, &p.lea, "Léa");
    assert_eq!(p.a.all(), p.b.all());
}

#[test]
fn un_fichier_ouvert_avec_des_changements_attend() {
    let p = pair("ouvert", small_game);
    let scene = "assets/scenes/un.sescene";
    p.a.write(scene, "neuve");
    sync(&p.a, &p.thomas, "Thomas");
    let hold = BTreeSet::from([scene.to_owned()]);
    let mut shared = Shared::open(&p.b.0).unwrap();
    let go = AtomicBool::new(false);
    let o = run_with(&mut shared, &p.lea, "Léa", &hold, &go, &|_| {}).unwrap();
    assert_eq!((o.waiting.len(), o.received.len()), (1, 0), "{o:?}");
    assert_eq!(p.b.read(scene), "{}");
    // Deux éditeurs sur le même dossier : le second attend son tour.
    assert!(matches!(Shared::open(&p.b.0), Err(TeamError::Conflict(_))));
    let o = run(&mut shared, &p.lea, "Léa").unwrap();
    assert_eq!(o.received, [scene]);
    assert_eq!(p.b.read(scene), "neuve");
}

#[test]
fn secrets_et_droits_restent_ici() {
    let p = pair("droits", small_game);
    p.a.write("cle.pem", "x");
    p.a.write("serveur.txt", "-----BEGIN PRIVATE KEY-----\nabc");
    let report = examine(&p.a.0, &AtomicBool::new(false), &|_| {}).unwrap();
    assert_eq!(report.suspects.len(), 2, "{report:?}");
    let mut shared = Shared::open(&p.a.0).unwrap();
    let o = run(&mut shared, &p.thomas, "Thomas").unwrap();
    assert_eq!((o.sent.len(), o.kept_here.len()), (0, 2), "{o:?}");
    shared.accept(["cle.pem".to_owned()]).unwrap();
    let o = run(&mut shared, &p.thomas, "Thomas").unwrap();
    assert_eq!((o.sent.len(), o.kept_here.len()), (1, 1), "{o:?}");
    drop(shared);
    p.a.remove("serveur.txt");

    // Léa ne modifie plus que les sons.
    let role = json!({ "name": "Son", "permissions": ["view", "edit"], "only": ["*.ogg"] });
    let id = post(&p.thomas, "/roles", role).unwrap()["id"].clone();
    put(
        &p.thomas,
        "/projects/jeu/members/lea",
        json!({ "role": id }),
    )
    .unwrap();
    p.b.write("pas.ogg", "son");
    p.b.write("jeu.seproj", "piraté");
    let o = sync(&p.b, &p.lea, "Léa");
    assert_eq!((o.sent.len(), o.kept_here.len()), (1, 1), "{o:?}");
    // Le même changement, demandé au serveur sans l'éditeur.
    let evil = |path: &str, to: Option<FileRef>| {
        let list = files(&p.thomas, "jeu");
        let c = Commit {
            engine: ENGINE.into(),
            changes: BTreeMap::from([(
                path.to_owned(),
                Change {
                    from: list[path]["hash"].as_str().map(str::to_owned),
                    to,
                },
            )]),
            ..Commit::default()
        };
        post(
            &p.lea,
            "/projects/jeu/versions",
            serde_json::to_value(c).unwrap(),
        )
    };
    assert!(matches!(
        evil("jeu.seproj", None),
        Err(TeamError::Forbidden(_))
    ));
    for path in [
        "../x.ogg",
        "/x.ogg",
        "a/../../x.ogg",
        ".git/hooks/x.ogg",
        "CON.ogg",
        "a:b.ogg",
    ] {
        assert!(
            matches!(evil(path, None), Err(TeamError::Invalid(_))),
            "{path}"
        );
    }
    // Un contenu jamais reçu par ce projet ne se devine pas par son empreinte.
    let other = new_project(&p.thomas, "Secret");
    let d = Dir::new("secret");
    d.write("plan.txt", "plan secret");
    run(
        &mut Shared::send(&d.0, &p.thomas, &other, "Secret").unwrap(),
        &p.thomas,
        "T",
    )
    .unwrap();
    let hash = sha256_hex(b"plan secret");
    let size = 11;
    let stolen = evil(
        "vol.ogg",
        Some(FileRef {
            hash: hash.clone(),
            size,
        }),
    );
    assert!(matches!(stolen, Err(TeamError::Invalid(_))), "{stolen:?}");
    assert!(p.lea.get(&format!("/projects/jeu/objects/{hash}")).is_err());

    // Un lecteur reçoit, sans rien envoyer.
    put(
        &p.thomas,
        "/projects/jeu/members/lea",
        json!({ "role": "lecteur" }),
    )
    .unwrap();
    p.a.write("neuf.txt", "neuf");
    sync(&p.a, &p.thomas, "Thomas");
    let o = sync(&p.b, &p.lea, "Léa");
    assert!(
        o.sent.is_empty() && p.b.0.join("neuf.txt").exists(),
        "{o:?}"
    );
}

#[test]
fn rien_n_est_jamais_ecrase() {
    let p = pair("ecrase", small_game);
    let other = Dir::new("autre");
    other.write("a.txt", "à moi");
    // Ni un projet du serveur, ni un dossier d'ici, ni une copie d'un autre projet.
    assert!(Shared::send(&other.0, &p.thomas, "jeu", "Jeu").is_err());
    assert!(Shared::receive(&other.0, &p.thomas, "jeu", "Jeu").is_err());
    let id = new_project(&p.thomas, "Deux");
    assert!(Shared::send(&p.a.0, &p.thomas, &id, "Deux").is_err());
    assert_eq!(other.all().len(), 1);
    let same = post(&p.thomas, "/projects", json!({ "name": "jeu" }));
    assert!(matches!(same, Err(TeamError::Invalid(_))), "{same:?}");
    // Une autre version du moteur n'ouvre pas le projet.
    let mut shared = Shared::open(&p.b.0).unwrap();
    let r = shared.sync(
        &p.lea,
        &Options {
            engine: "0.2.9",
            me: "Léa",
            message: "",
            hold: &BTreeSet::new(),
            live: &BTreeMap::new(),
            stop: &AtomicBool::new(false),
            progress: &|_| {},
        },
    );
    let text = r.unwrap_err().to_string();
    assert!(text.contains("0.3.0") && text.contains("0.2.9"), "{text}");
}

#[test]
fn historique_versions_nommees_et_retour() {
    let p = pair("historique", small_game);
    let scene = "assets/scenes/un.sescene";
    p.a.write(scene, "deux");
    sync(&p.a, &p.thomas, "Thomas");
    p.a.write(scene, "trois");
    p.a.write("neuf.txt", "neuf");
    sync(&p.a, &p.thomas, "Thomas");
    post(
        &p.lea,
        "/projects/jeu/versions/2/label",
        json!({ "label": "Démo du lundi" }),
    )
    .unwrap();
    let list = p
        .lea
        .get(&format!("/projects/jeu/versions?path={scene}"))
        .unwrap();
    assert_eq!(list["versions"].as_array().unwrap().len(), 3);
    assert_eq!(list["versions"][1]["label"], "Démo du lundi");
    assert_eq!(list["versions"][1]["who"], "Thomas");
    // Un développeur ne revient pas en arrière pour tout le monde ; l'administrateur, si.
    let back = |c: &TeamClient, body: Value| post(c, "/projects/jeu/restore", body);
    assert!(back(&p.lea, json!({ "version": 1 })).is_err());
    back(&p.thomas, json!({ "version": 2, "paths": [scene] })).unwrap();
    sync(&p.b, &p.lea, "Léa");
    assert_eq!(
        (p.b.read(scene).as_str(), p.b.read("neuf.txt").as_str()),
        ("deux", "neuf")
    );
    let r = back(&p.thomas, json!({ "version": 1 })).unwrap();
    assert_eq!(r["version"], 5);
    sync(&p.b, &p.lea, "Léa");
    assert!(!p.b.0.join("neuf.txt").exists());
    // Et on peut revenir du retour.
    back(&p.thomas, json!({ "version": 3 })).unwrap();
    sync(&p.b, &p.lea, "Léa");
    assert_eq!(p.b.read(scene), "trois");
    assert!(back(&p.thomas, json!({ "version": 99 })).is_err());
}

/// Courant coupé pendant l'écriture d'une version : elle n'a pas eu lieu, le reste est intact.
#[test]
fn historique_coupe_au_milieu_d_une_ligne() {
    let mut p = pair("ligne", small_game);
    p.lab.stop();
    let path = p.lab.root.join("projets/jeu/historique.jsonl");
    let whole = std::fs::read(&path).unwrap();
    let mut torn = whole.clone();
    torn.extend_from_slice(b"{\"n\":2,\"time\":1,\"wh");
    std::fs::write(&path, torn).unwrap();
    p.lab.start();
    let admin = p.lab.sign_in("Thomas");
    assert_eq!(admin.get("/projects/jeu/state").unwrap()["version"], 1);
    assert_eq!(std::fs::read(&path).unwrap(), whole);
}

/// Un serveur perdu se remonte ailleurs avec la seule sauvegarde téléchargée, et les copies des
/// PC se remettent d'accord même si l'historique a changé sous elles.
#[test]
fn sauvegarde_complete_puis_autre_histoire() {
    let mut p = pair("complete", small_game);
    let old = Dir::new("sauvegarde");
    let made = post(&p.thomas, "/backups", json!({})).unwrap();
    let name = made["backup"]["name"].as_str().unwrap().to_owned();
    let light = p.lab.root.join("sauvegardes").join(&name);
    let light_size = light.metadata().unwrap().len();
    assert!(
        light_size < 1 << 20,
        "sauvegarde du jour : {light_size} octets"
    );
    std::fs::copy(&light, old.0.join("legere.zip")).unwrap();
    let mut whole = Vec::new();
    let mut stream = p.thomas.open_stream(&format!("/backups/{name}")).unwrap();
    std::io::Read::read_to_end(&mut stream, &mut whole).unwrap();
    std::fs::write(old.0.join("complete.zip"), &whole).unwrap();
    assert!(whole.len() > CHUNK);

    p.a.write("apres.txt", "après la sauvegarde");
    sync(&p.a, &p.thomas, "Thomas");
    let addr = p.lab.address();
    p.lab.stop();
    std::fs::remove_dir_all(&p.lab.root).unwrap();
    let team = Team::open(&p.lab.root).unwrap();
    // Sans les fichiers, la sauvegarde légère est refusée au lieu de rendre un projet vide.
    let e = team.restore_archive(&old.0.join("legere.zip")).unwrap_err();
    assert!(e.to_string().contains("manque"), "{e}");
    team.restore_archive(&old.0.join("complete.zip")).unwrap();
    drop(team);
    p.lab.start();
    // L'essai rouvre sur un autre port : le lien suit, comme le ferait la même adresse.
    let new = p.lab.address().to_string();
    for d in [&p.a, &p.b] {
        let link = d.read(".simpleengine/equipe.json");
        d.write(
            ".simpleengine/equipe.json",
            link.replace(&addr.to_string(), &new),
        );
    }
    let (thomas, lea) = (p.lab.sign_in("Thomas"), p.lab.sign_in("lea"));
    p.b.write("de_lea.txt", "léa");
    sync(&p.b, &lea, "Léa");
    // Version 2 existe des deux côtés, mais ce n'est pas la même.
    p.a.write("jeu.seproj", "changé hors ligne");
    sync(&p.a, &thomas, "Thomas");
    sync(&p.b, &lea, "Léa");
    assert_eq!(p.a.all(), p.b.all());
    assert_eq!(p.a.read("de_lea.txt"), "léa");
    assert_eq!(p.b.read("jeu.seproj"), "changé hors ligne");
}

#[test]
fn zip_hostile_et_menage() {
    let (lab, admin) = Lab::new("zip");
    let id = new_project(&admin, "Zip");
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for name in [
        "../../pirate.txt",
        "/etc/x",
        "ok/bon.txt",
        "NUL.txt",
        ".env",
        "ok/.git/x",
    ] {
        zip.start_file(name, options).unwrap();
        zip.write_all(name.as_bytes()).unwrap();
    }
    zip.add_symlink("ok/lien", "/etc/passwd", options).unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let send = |bytes: &[u8]| {
        let hash = sha256_hex(bytes);
        let path = format!(
            "/projects/{id}/uploads/{hash}?offset=0&size={}&named=true",
            bytes.len()
        );
        admin.send_bytes("PUT", &path, bytes).unwrap();
        post(
            &admin,
            &format!("/projects/{id}/archive"),
            json!({ "hash": hash }),
        )
    };
    let found = send(&bytes).unwrap();
    let list: Vec<&String> = found["files"].as_object().unwrap().keys().collect();
    assert_eq!(list, ["ok/bon.txt"], "{found}");
    assert!(!lab.root.parent().unwrap().join("pirate.txt").exists());
    assert!(matches!(send(b"pas un zip"), Err(TeamError::Invalid(_))));

    // Rien n'a été validé : après une semaine, ces contenus partent, pas ceux des projets.
    let d = Dir::new("garde");
    d.write("garde.txt", "gardé");
    run(
        &mut Shared::send(&d.0, &admin, &id, "Zip").unwrap(),
        &admin,
        "T",
    )
    .unwrap();
    assert_eq!(lab.team().clean_objects().unwrap(), 0);
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(8 * 86_400);
    let mut stack = vec![lab.root.join("objets")];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let f = std::fs::OpenOptions::new().append(true).open(path).unwrap();
                f.set_modified(old).unwrap();
            }
        }
    }
    assert_eq!(lab.team().clean_objects().unwrap(), 3);
    let hash = sha256_hex("gardé".as_bytes());
    admin
        .get(&format!("/projects/{id}/objects/{hash}"))
        .unwrap();
}

/// Critère de la phase : un projet de 5 Go s'ouvre sur un second PC, identique fichier par
/// fichier. Long et gourmand : `SE_ESSAI_GO=5 cargo test --release -p se_team --features server
/// --test projets gros_projet -- --ignored --nocapture`.
#[test]
#[ignore = "écrit trois fois SE_ESSAI_GO gigaoctets sur le disque"]
fn gros_projet() {
    use std::time::Instant;
    let gb: usize = std::env::var("SE_ESSAI_GO").map_or(1, |v| v.parse().unwrap());
    let (lab, admin) = Lab::new("gros");
    let id = new_project(&admin, "Gros");
    let a = Dir::new("a");
    // Un quart en petits fichiers (50 Ko), le reste en gros (100 Mo).
    let small = gb * 5_000;
    for i in 0..small {
        a.write(
            &format!("assets/petits/{}/{i}.png", i % 100),
            noise(50_000, i as u64 * 7 + 3),
        );
    }
    for i in 0..gb * 15 / 2 {
        a.write(
            &format!("assets/gros/{i}.glb"),
            noise(100_000_000, i as u64 * 11 + 5),
        );
    }
    let time =
        |what: &str, start: Instant| println!("{what} : {:.1} s", start.elapsed().as_secs_f32());
    let start = Instant::now();
    let mut shared = Shared::send(&a.0, &admin, &id, "Gros").unwrap();
    // Trois coupures en route, à l'aller comme au retour.
    let cuts = |shared: &mut Shared, step: Step| {
        for part in 1..=3u64 {
            let stop = AtomicBool::new(false);
            let r = run_with(shared, &admin, "x", &BTreeSet::new(), &stop, &|p| {
                if p.step == step && p.done * 4 >= p.total * part {
                    stop.store(true, Ordering::Relaxed);
                }
            });
            assert!(r.is_err(), "{r:?}");
        }
    };
    cuts(&mut shared, Step::Sending);
    let o = run(&mut shared, &admin, "x").unwrap();
    time("envoi avec trois coupures", start);
    let start = Instant::now();
    run(&mut shared, &admin, "x").unwrap();
    time("échange sans changement", start);
    let b = Dir::new("b");
    let start = Instant::now();
    let mut there = Shared::receive(&b.0, &admin, &id, "Gros").unwrap();
    cuts(&mut there, Step::Receiving);
    run(&mut there, &admin, "x").unwrap();
    time("réception avec trois coupures", start);
    let all = a.all();
    assert_eq!(all.len(), o.sent.len());
    assert!(all == b.all(), "les deux copies diffèrent");
    let bytes = files(&admin, &id)
        .as_object()
        .unwrap()
        .values()
        .map(|f| f["size"].as_u64().unwrap())
        .sum::<u64>();
    println!("{} fichiers, {bytes} octets, identiques", all.len());
    drop(lab);
}
