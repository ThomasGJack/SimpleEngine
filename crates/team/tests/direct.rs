//! Scènes en direct et réservations, avec de vraies connexions au serveur.
#![allow(clippy::unwrap_used)]

mod commun;

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use commun::{Lab, post, put};
use se_team::TeamError;
use se_team::client::{ServerAddress, TeamClient};
use se_team::room::{LiveEvent, LiveLink, Place};
use serde_json::{Value, json};

const SCENE: &str = "assets/scenes/village.sescene";
const JEU: &str = "/projects/jeu";

/// Un éditeur réduit à sa connexion.
struct Ed {
    link: LiveLink,
    seen: Vec<Value>,
}

impl Ed {
    fn enter(client: &TeamClient, back: Option<(String, u32, u64)>) -> Self {
        let place = Place {
            scene: SCENE.into(),
            back,
        };
        Self::at(client, &place)
    }

    fn at(client: &TeamClient, place: &Place) -> Self {
        let c = client.clone();
        Self {
            link: LiveLink::open(move || Ok(c), "jeu", place).unwrap(),
            seen: Vec::new(),
        }
    }

    /// Attend le premier message `t` pas encore lu ; les précédents restent dans `seen`.
    fn wait(&mut self, t: &str) -> Value {
        self.wait_for(|m| m["t"] == t).unwrap_or_else(|| {
            panic!("« {t} » n'est pas arrivé ; reçu : {:#?}", self.seen);
        })
    }

    fn wait_for(&mut self, ok: impl Fn(&Value) -> bool) -> Option<Value> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            match self.link.poll() {
                Some(LiveEvent::Message(m)) => {
                    self.seen.push(m.clone());
                    if ok(&m) {
                        return Some(m);
                    }
                }
                Some(LiveEvent::Refused(e) | LiveEvent::Lost(e)) => {
                    self.seen.push(json!({ "t": "perdu", "why": e }));
                    if ok(self.seen.last().unwrap()) {
                        return self.seen.last().cloned();
                    }
                }
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        }
        None
    }

    fn color(&self, first: u64, ai: bool, id: u64) {
        self.link.edit(first, vec![item(ai, set(id, first))]);
    }
}

fn set(id: u64, n: u64) -> Value {
    json!({ "type": "set_component", "id": id, "name": "Color", "value": { "n": n } })
}

fn item(ai: bool, command: Value) -> Value {
    json!({ "ai": ai, "command": command })
}

fn entities() -> Value {
    json!([
        [1, { "Name": "tour", "Transform3d": { "translation": [0.0, 0.0, 0.0] } }],
        [2, { "Name": "lampe", "Parent": { "id": 1 } }],
        [3, { "Name": "pont", "Transform3d": { "translation": [40.0, 0.0, 0.0] } }],
    ])
}

struct Set {
    lab: Lab,
    thomas: TeamClient,
    lea: TeamClient,
}

fn stage(name: &str) -> Set {
    let (lab, thomas) = Lab::new(name);
    post(&thomas, "/projects", json!({ "name": "Jeu" })).unwrap();
    let lea = lab.person(&thomas, "Léa");
    put(
        &thomas,
        "/projects/jeu/members/l%C3%A9a",
        json!({ "role": "developpeur" }),
    )
    .unwrap();
    Set { lab, thomas, lea }
}

impl Set {
    fn file_hash(&self) -> String {
        let files = self.thomas.get(&format!("{JEU}/files")).unwrap();
        files["files"][SCENE]["hash"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
}

/// Thomas ouvre la scène, puis Léa l'y rejoint. Renvoie aussi le nom du salon.
fn both(s: &Set) -> (Ed, Ed, String) {
    let mut t = Ed::enter(&s.thomas, None);
    let empty = t.wait("empty");
    assert_eq!(empty["peer"], 1);
    t.link.scene(0, false, &s.file_hash(), entities());
    assert_eq!(t.wait("writer")["you"], true);
    let mut l = Ed::enter(&s.lea, None);
    let scene = l.wait("scene");
    assert_eq!(scene["entities"], entities());
    assert_eq!(
        (&scene["peer"], &scene["room"]),
        (&json!(2), &empty["room"])
    );
    (t, l, scene["room"].as_str().unwrap().to_owned())
}

fn commit(c: &TeamClient, path: &str, text: &str, live: Value) -> Result<Value, TeamError> {
    let hash = se_team::sha256_hex(text.as_bytes());
    let up = format!(
        "{JEU}/uploads/{hash}?offset=0&size={}&named=true",
        text.len()
    );
    c.send_bytes("PUT", &up, text.as_bytes()).unwrap();
    let files = c.get(&format!("{JEU}/files")).unwrap();
    let change = json!({ "from": files["files"][path]["hash"],
        "to": { "hash": hash, "size": text.len() } });
    post(
        c,
        &format!("{JEU}/versions"),
        json!({ "engine": "0.2.2", "live": live, "changes": { path: change } }),
    )
}

#[test]
fn un_seul_ordre_pour_tous() {
    let s = stage("ordre");
    let (mut t, mut l, room) = both(&s);
    t.color(0, false, 1);
    l.color(0, false, 3);
    let order = |e: &mut Ed| -> Vec<Value> { vec![e.wait("do"), e.wait("do")] };
    let (seen_t, seen_l) = (order(&mut t), order(&mut l));
    assert_eq!(seen_t, seen_l);
    // Un envoi refait après une coupure ne compte pas double.
    l.color(0, false, 3);
    l.color(1, false, 3);
    let next = t.wait("do");
    assert_eq!(next["command"]["value"]["n"], 1);
    let seq = next["seq"].as_u64().unwrap();
    // Une commande manquante fait reprendre la connexion, sans rien inventer.
    l.color(9, false, 3);
    l.wait("perdu");
    // Pendant ce temps Thomas continue ; Léa revient et reçoit seulement la suite.
    t.color(1, false, 1);
    t.wait("do");
    let mut l = Ed::enter(&s.lea, Some((room, 2, seq)));
    assert_eq!(l.wait("resume")["taken"], 2);
    let after = l.wait("do");
    assert_eq!(after["seq"], seq + 1);
    assert!(!l.seen.iter().any(|m| m["t"] == "scene"));
    // Écrire un fichier par une scène partagée est refusé, à sa place dans l'ordre.
    let bad = json!({ "type": "write_file", "path": "/etc/passwd", "contents": null });
    l.link
        .edit(2, vec![item(false, bad), item(false, set(3, 7))]);
    assert_eq!(l.wait("no")["seq"], seq + 2);
    assert_eq!(l.wait("do")["seq"], seq + 3);
}

/// Critère de la phase : une IA qui vise une partie réservée est refusée, et sait par qui.
#[test]
fn les_reservations_sont_tenues_par_le_serveur() {
    let s = stage("places");
    let (mut t, mut l, _) = both(&s);
    let hold = |c: &TeamClient, target: Value| {
        post(
            c,
            &format!("{JEU}/work/hold"),
            json!({ "target": target, "note": "je refais la tour" }),
        )
    };
    let ai = s.lea.for_ai();
    let tower = json!({ "path": SCENE, "objects": [1] });
    let id = hold(&ai, tower.clone()).unwrap()["id"].clone();
    // La lampe est attachée à la tour : elle est prise avec.
    for (n, (is_ai, object)) in [(false, 1), (true, 2)].into_iter().enumerate() {
        t.color(n as u64, is_ai, object);
        let why = t.wait("no")["why"].as_str().unwrap().to_owned();
        for part in ["l'IA de Léa", "je refais la tour", "demander la place"] {
            assert!(why.contains(part), "{why}");
        }
    }
    t.color(2, true, 3);
    t.wait("do");
    // Léa passe devant sa propre IA.
    l.color(0, false, 2);
    l.wait_for(|m| m["t"] == "do" && m["peer"] == 2).unwrap();
    // Réserver ce qui est pris, ou une zone qui le contient : refusé aussi.
    let zone = |x: f64| json!({ "path": SCENE, "zone": { "center": [x, 0.0], "radius": 5.0 } });
    for target in [
        tower,
        json!({ "path": SCENE }),
        json!({ "path": "assets/" }),
        zone(1.0),
    ] {
        let r = hold(&s.thomas, target.clone());
        assert!(matches!(r, Err(TeamError::Conflict(_))), "{target} : {r:?}");
    }
    // La zone du pont est libre. Léa ne peut alors plus y entrer un objet.
    hold(&s.thomas, zone(40.0)).unwrap();
    let into = json!({ "type": "set_component", "id": 1, "name": "Transform3d",
        "value": { "translation": [42.0, 0.0, 0.0] } });
    l.link.edit(1, vec![item(true, into)]);
    assert!(l.wait("no")["why"].as_str().unwrap().contains("Thomas"));

    // Tout le monde voit qui fait quoi.
    post(
        &ai,
        &format!("{JEU}/work/note"),
        json!({ "text": "tour : reste le toit" }),
    )
    .unwrap();
    let board = s.thomas.get(&format!("{JEU}/work")).unwrap();
    let people = board["people"].as_array().unwrap();
    let her_ai = people
        .iter()
        .find(|p| p["who"] == "Léa" && p["ai"] == true)
        .unwrap();
    assert_eq!(her_ai["note"], "tour : reste le toit");
    assert_eq!(
        (her_ai["online"].as_bool(), her_ai["mine"].as_bool()),
        (Some(true), Some(false))
    );
    assert_eq!(board["holds"].as_array().unwrap().len(), 2);

    // Seul un compte autorisé libère la place d'un autre.
    let free =
        |c: &TeamClient, id: &Value| post(c, &format!("{JEU}/work/free"), json!({ "id": id }));
    let his = board["holds"][1]["id"].clone();
    assert!(matches!(free(&s.lea, &his), Err(TeamError::Forbidden(_))));
    free(&s.thomas, &id).unwrap();
    // Un objet qui vient de changer reste un instant à son auteur, puis redevient libre.
    t.color(3, false, 2);
    assert!(
        t.wait("no")["why"]
            .as_str()
            .unwrap()
            .contains("en train d'être modifié")
    );
    s.lab.team().advance_clock(6);
    t.color(4, false, 2);
    t.wait_for(|m| m["t"] == "do" && m["peer"] == 1 && m["command"]["id"] == 2)
        .unwrap();
}

/// Critère de la phase : une réservation oubliée se libère seule.
#[test]
fn une_place_oubliee_se_libere() {
    let s = stage("oubli");
    let team = s.lab.team();
    let work = |c: &TeamClient| c.get(&format!("{JEU}/work")).unwrap();
    let on = |c: &TeamClient, what: &str, body: Value| post(c, &format!("{JEU}/work/{what}"), body);
    let script = json!({ "target": { "path": "scripts/porte.luau" }, "note": "la porte" });
    let n = on(&s.lea, "hold", script.clone()).unwrap()["id"].clone();
    // Le fichier est refusé aux autres, par le serveur.
    let r = commit(&s.thomas, "scripts/porte.luau", "x", json!({}));
    assert!(
        matches!(&r, Err(TeamError::Conflict(m)) if m.contains("Léa")),
        "{r:?}"
    );
    let state = s.thomas.get(&format!("{JEU}/state")).unwrap();
    assert!(
        state["closed"]["scripts/porte.luau"]
            .as_str()
            .unwrap()
            .contains("la porte")
    );
    // Travailler dessus la fait durer.
    team.advance_clock(29 * 60);
    commit(&s.lea, "scripts/porte.luau", "a", json!({})).unwrap();
    team.advance_clock(29 * 60);
    assert_eq!(work(&s.lea)["holds"].as_array().unwrap().len(), 1);
    // Demandée, elle se libère après cinq minutes de silence ; une réponse la garde.
    let asked = on(
        &s.thomas,
        "ask",
        json!({ "id": n, "text": "j'en ai besoin" }),
    )
    .unwrap();
    assert_eq!(asked["asked"], "Léa");
    team.advance_clock(50);
    on(
        &s.lea,
        "answer",
        json!({ "id": n, "text": "encore cinq minutes" }),
    )
    .unwrap();
    assert_eq!(work(&s.thomas)["holds"][0]["answer"], "encore cinq minutes");
    team.advance_clock(295);
    assert_eq!(work(&s.thomas)["holds"].as_array().unwrap().len(), 1);
    team.advance_clock(10);
    assert!(work(&s.thomas)["holds"].as_array().unwrap().is_empty());
    commit(&s.thomas, "scripts/porte.luau", "b", json!({})).unwrap();
    // Modifier un fichier le garde un court moment, sans rien demander.
    let r = commit(&s.lea, "scripts/porte.luau", "c", json!({}));
    assert!(
        matches!(&r, Err(TeamError::Conflict(m)) if m.contains("Thomas")),
        "{r:?}"
    );
    team.advance_clock(121);
    commit(&s.lea, "scripts/porte.luau", "c", json!({})).unwrap();
    team.advance_clock(121);
    // Sans activité du tout : trente minutes, ou la durée choisie pour ce projet.
    on(&s.lea, "hold", script.clone()).unwrap();
    team.advance_clock(31 * 60);
    assert!(work(&s.lea)["holds"].as_array().unwrap().is_empty());
    let set = |m: u64| json!({ "name": "Jeu", "hold_minutes": m });
    assert!(s.thomas.call("PATCH", JEU, Some(&set(2))).is_err());
    s.thomas.call("PATCH", JEU, Some(&set(5))).unwrap();
    on(&s.lea, "hold", script).unwrap();
    team.advance_clock(6 * 60);
    assert!(work(&s.lea)["holds"].as_array().unwrap().is_empty());
}

#[test]
fn un_seul_enregistre_pour_tous() {
    let s = stage("redacteur");
    commit(&s.thomas, SCENE, "v1", json!({})).unwrap();
    let (mut t, mut l, _) = both(&s);
    l.color(0, false, 3);
    let seq = t.wait("do")["seq"].as_u64().unwrap();
    // Personne d'autre que le rédacteur n'écrit ce fichier, même en le prétendant.
    for live in [json!({}), json!({ SCENE: seq })] {
        let r = commit(&s.lea, SCENE, "à moi", live);
        assert!(
            matches!(&r, Err(TeamError::Conflict(m)) if m.contains("en direct")),
            "{r:?}"
        );
    }
    let back = json!({ "version": 1, "paths": [SCENE] });
    commit(&s.thomas, "autre.txt", "x", json!({})).unwrap();
    l.link.save();
    t.wait("save");
    commit(&s.thomas, SCENE, "v2", json!({ SCENE: seq })).unwrap();
    assert_eq!(l.wait("saved")["unsaved"], false);
    l.wait("version");
    let versions = s.lea.get(&format!("{JEU}/versions")).unwrap();
    assert_eq!(
        versions["versions"][0]["message"],
        "Modifié en direct par Léa"
    );
    // Revenir en arrière attend que le travail en cours soit enregistré.
    l.color(1, true, 3);
    t.wait("do");
    let restore = || post(&s.thomas, &format!("{JEU}/restore"), back.clone());
    assert!(matches!(restore(), Err(TeamError::Conflict(_))));
    commit(&s.thomas, SCENE, "v3", json!({ SCENE: seq + 1 })).unwrap();
    restore().unwrap();
    t.wait("reset");
    l.wait("reset");
    // Le rédacteur s'en va : un autre prend la suite.
    let (t, mut l, _) = both(&s);
    drop(t);
    l.wait_for(|m| m["t"] == "writer" && m["you"] == true)
        .unwrap();
    // Il ne répond pas : le serveur le redemande, sans jamais perdre le travail.
    l.color(0, false, 3);
    l.wait("do");
    s.lab.team().advance_clock(121);
    l.wait("save");
}

/// Le serveur s'arrête en plein travail : les changements pas encore enregistrés reviennent.
#[test]
fn un_arret_du_serveur_ne_perd_rien() {
    let mut s = stage("arret");
    let (mut t, l, room) = both(&s);
    drop(l);
    for n in 0..5 {
        t.color(n, false, 1);
        t.wait("do");
    }
    let last = t.seen.last().unwrap()["seq"].as_u64().unwrap();
    s.lab.stop();
    t.wait("perdu");
    s.lab.start();
    let thomas = s.lab.sign_in("Thomas");
    // Un autre appareil reçoit la scène et toute la suite.
    let mut other = Ed::enter(&thomas, None);
    let scene = other.wait("scene");
    assert_eq!(
        (scene["unsaved"].as_bool(), scene["room"].as_str()),
        (Some(true), Some(&*room))
    );
    for _ in 0..5 {
        other.wait("do");
    }
    assert_eq!(other.seen.last().unwrap()["seq"], last);
    assert_eq!(other.wait("writer")["you"], true);
    other.wait("save");
}

/// Une scène dépassée ne devient pas celle de l'équipe, et un salon vide se ferme.
#[test]
fn une_scene_depassee_est_refusee() {
    let s = stage("depassee");
    commit(&s.thomas, SCENE, "v1", json!({})).unwrap();
    let old = s.file_hash();
    commit(&s.lea, SCENE, "v2", json!({})).unwrap();
    let mut t = Ed::enter(&s.thomas, None);
    t.wait("empty");
    t.link.scene(0, false, &old, entities());
    assert!(
        t.wait("perdu")["why"]
            .as_str()
            .unwrap()
            .contains("a changé")
    );
    let work = || s.lea.get(&format!("{JEU}/work")).unwrap();
    while !work()["people"].as_array().unwrap().is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }
    let (t, l, room) = both(&s);
    let hold = json!({ "target": { "path": SCENE, "objects": [3] } });
    post(&s.lea, &format!("{JEU}/work/hold"), hold).unwrap();
    drop((t, l));
    let left = |n| {
        let start = Instant::now();
        loop {
            let work = s.lea.get(&format!("{JEU}/work")).unwrap();
            if work["scenes"].as_array().unwrap().is_empty()
                && work["holds"].as_array().unwrap().len() == n
            {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "{work}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    left(1);
    // Une courte coupure : le même salon attend.
    let mut t = Ed::enter(&s.thomas, Some((room, 1, 1)));
    t.wait("resume");
    drop(t);
    left(1);
    s.lab.team().advance_clock(61);
    left(0);
}

/// Le dernier sorti enregistre ce qu'il laisse, et lui seul.
#[test]
fn le_dernier_enregistre_en_partant() {
    let s = stage("dernier");
    let (mut t, l, _) = both(&s);
    t.color(0, false, 1);
    let seq = t.wait("do")["seq"].as_u64().unwrap();
    drop((t, l));
    std::thread::sleep(Duration::from_millis(200));
    for (who, seq) in [(&s.lea, seq - 1), (&s.lea, 0)] {
        let r = commit(who, SCENE, "vieux", json!({ SCENE: seq }));
        assert!(matches!(r, Err(TeamError::Conflict(_))), "{r:?}");
    }
    commit(&s.thomas, SCENE, "complet", json!({ SCENE: seq })).unwrap();
    // Plus rien en cours : le fichier se change de nouveau comme les autres.
    commit(&s.lea, SCENE, "ailleurs", json!({})).unwrap();
}

/// Relais qui retarde chaque paquet, comme un réseau lointain.
fn slow_road(to: &ServerAddress, delay: Duration) -> ServerAddress {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let from = ServerAddress::parse(&listener.local_addr().unwrap().to_string()).unwrap();
    let to = to.to_string();
    std::thread::spawn(move || {
        for a in listener.incoming() {
            let (Ok(a), Ok(b)) = (a, TcpStream::connect(&to)) else {
                return;
            };
            for (mut from, mut to) in [(a.try_clone().unwrap(), b.try_clone().unwrap()), (b, a)] {
                let _ = to.set_nodelay(true);
                let (send, receive) = channel::<(Instant, Vec<u8>)>();
                std::thread::spawn(move || {
                    let mut buffer = vec![0; 64 << 10];
                    while let Ok(n @ 1..) = from.read(&mut buffer) {
                        if send
                            .send((Instant::now() + delay, buffer[..n].to_vec()))
                            .is_err()
                        {
                            break;
                        }
                    }
                });
                std::thread::spawn(move || {
                    for (at, bytes) in receive {
                        std::thread::sleep(at.saturating_duration_since(Instant::now()));
                        if to.write_all(&bytes).is_err() {
                            break;
                        }
                    }
                    let _ = to.shutdown(Shutdown::Both);
                });
            }
        }
    });
    from
}

/// Critère de la phase : moins de 200 ms avec 50 ms de réseau.
#[test]
fn un_changement_arrive_vite() {
    let s = stage("vite");
    // 25 ms dans chaque sens : 50 ms aller et retour, pour chacun des deux.
    let road = slow_road(&s.lab.address(), Duration::from_millis(25));
    let far = |name: &str| {
        let mut c = TeamClient::connect(&road, s.lab.server().fingerprint()).unwrap();
        c.sign_in(name, commun::PASSWORD, "", "loin").unwrap();
        c
    };
    let s = Set {
        thomas: far("Thomas"),
        lea: far("Léa"),
        lab: s.lab,
    };
    let (mut t, mut l, _) = both(&s);
    let mut times = Vec::new();
    // Un objet déplacé à la souris : un changement toutes les 16 ms.
    let mut sent = Vec::new();
    for n in 0..120 {
        sent.push(Instant::now());
        t.color(n, false, 1);
        let until = Instant::now() + Duration::from_millis(16);
        while Instant::now() < until {
            if let Some(LiveEvent::Message(m)) = l.link.poll()
                && m["t"] == "do"
            {
                times.push(sent[times.len()].elapsed());
            }
            std::thread::sleep(Duration::from_micros(300));
        }
    }
    while times.len() < 120 {
        l.wait("do");
        times.push(sent[times.len()].elapsed());
    }
    assert!(t.link.poll().is_some());
    times.sort();
    println!("médiane {:?}, pire {:?}", times[60], times[119]);
    assert!(times[113] < Duration::from_millis(200), "{times:?}");
}
