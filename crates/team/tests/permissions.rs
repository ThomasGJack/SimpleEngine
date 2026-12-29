//! Chaque case du tableau des permissions, demandée au serveur **sans passer par le panneau**.
#![allow(clippy::unwrap_used)]

mod commun;

use commun::{Lab, post, put};
use se_team::TeamError;
use se_team::client::TeamClient;
use serde_json::{Value, json};

/// Tableau attendu, écrit ici une seconde fois exprès : changer un rôle dans le code doit
/// faire échouer ce test. Colonnes : administrateur, chef de projet, développeur, testeur,
/// lecteur, compte étranger au projet.
const TABLE: [(&str, [bool; 6]); 10] = [
    ("view", [true, true, true, false, true, false]),
    ("media", [true, true, true, true, true, false]),
    ("play", [true, true, true, true, false, false]),
    ("report", [true, true, true, true, false, false]),
    ("edit", [true, true, true, false, false, false]),
    ("test_server", [true, true, false, false, false, false]),
    ("demo", [true, true, false, false, false, false]),
    ("free_locks", [true, true, false, false, false, false]),
    ("restore", [true, true, false, false, false, false]),
    ("members", [true, true, false, false, false, false]),
];

fn allowed(r: &Result<Value, TeamError>) -> bool {
    match r {
        Ok(_) => true,
        Err(TeamError::Forbidden(_) | TeamError::NotFound(_)) => false,
        Err(e) => panic!("réponse inattendue : {e}"),
    }
}

struct Cast {
    lab: Lab,
    people: Vec<(&'static str, TeamClient)>,
}

fn cast(name: &str) -> Cast {
    let (lab, admin) = Lab::new(name);
    post(&admin, "/projects", json!({ "name": "Arène" })).unwrap();
    post(&admin, "/projects", json!({ "name": "Secret" })).unwrap();
    let mut people = vec![("Thomas", admin)];
    for (person, role) in [
        ("chef", Some("chef_de_projet")),
        ("dev", Some("developpeur")),
        ("testeur", Some("testeur")),
        ("lecteur", Some("lecteur")),
        ("autre", None),
    ] {
        let c = lab.person(&people[0].1, person);
        if let Some(role) = role {
            put(
                &people[0].1,
                &format!("/projects/ar-ne/members/{person}"),
                json!({ "role": role }),
            )
            .unwrap();
        }
        people.push((person, c));
    }
    Cast { lab, people }
}

#[test]
fn chaque_case_du_tableau() {
    let c = cast("table");
    for (permission, row) in TABLE {
        for ((name, client), expected) in c.people.iter().zip(row) {
            let r = client.get(&format!("/projects/ar-ne/can?permission={permission}"));
            assert_eq!(allowed(&r), expected, "{name} / {permission} : {r:?}");
        }
    }
    // Sans compte : rien, même pas l'existence du projet.
    let nobody = c.lab.client();
    for (permission, _) in TABLE {
        let r = nobody.get(&format!("/projects/ar-ne/can?permission={permission}"));
        assert!(matches!(r, Err(TeamError::SignedOut(_))), "{permission}");
    }
}

/// Les actions du serveur elles-mêmes, pas seulement la question « ai-je le droit ? ».
#[test]
fn chaque_route_verifie_les_droits() {
    let c = cast("routes");
    // Administrateurs seulement.
    let admin_only: [(&str, &str, Option<Value>); 17] = [
        ("GET", "/accounts", None),
        ("POST", "/accounts", Some(json!({ "name": "intrus" }))),
        ("PATCH", "/accounts/dev", Some(json!({ "admin": true }))),
        ("DELETE", "/accounts/lecteur", None),
        ("POST", "/accounts/thomas/invitation", Some(json!({}))),
        (
            "POST",
            "/roles",
            Some(json!({ "name": "Roi", "permissions": ["view"] })),
        ),
        (
            "PUT",
            "/roles/developpeur",
            Some(json!({ "name": "Roi", "permissions": ["view"] })),
        ),
        ("DELETE", "/roles/developpeur", None),
        ("POST", "/projects", Some(json!({ "name": "Pirate" }))),
        (
            "DELETE",
            "/projects/ar-ne",
            Some(json!({ "name": "Arène" })),
        ),
        ("GET", "/journal", None),
        ("GET", "/server", None),
        ("PATCH", "/server", Some(json!({ "name": "Pirate" }))),
        ("GET", "/server/release", None),
        ("GET", "/backups", None),
        ("POST", "/backups", Some(json!({}))),
        ("POST", "/backups/x.zip/restore", Some(json!({}))),
    ];
    for (name, client) in &c.people[1..] {
        for (method, path, body) in &admin_only {
            let r = client.call(method, path, body.as_ref());
            assert!(
                matches!(r, Err(TeamError::Forbidden(_))),
                "{name} : {method} {path} : {r:?}"
            );
        }
        let r = client.get("/backups/x.zip");
        assert!(matches!(r, Err(TeamError::Forbidden(_))), "{name} : {r:?}");
    }
    // Dans le projet.
    for ((name, client), manages) in c
        .people
        .iter()
        .zip([true, true, false, false, false, false])
    {
        for (method, path, body) in [
            ("PATCH", "/projects/ar-ne", Some(json!({ "name": "Arène" }))),
            (
                "PUT",
                "/projects/ar-ne/members/autre",
                Some(json!({ "role": "lecteur" })),
            ),
            ("DELETE", "/projects/ar-ne/members/autre", None),
        ] {
            let r = client.call(method, path, body.as_ref());
            assert_eq!(allowed(&r), manages, "{name} : {method} {path} : {r:?}");
        }
        let sees = *name != "autre";
        assert_eq!(allowed(&client.get("/projects/ar-ne")), sees, "{name}");
        let journal = client.get("/projects/ar-ne/journal");
        assert_eq!(allowed(&journal), sees && *name != "testeur", "{name}");
        // Fichiers : qui lit, qui écrit, qui revient en arrière.
        let nothing = json!({ "names": [] });
        let hash = "0".repeat(64);
        let reads = matches!(*name, "Thomas" | "chef" | "dev" | "lecteur");
        let writes = matches!(*name, "Thomas" | "chef" | "dev");
        for (method, path, body, expected) in [
            ("GET", "state".to_owned(), None, reads),
            ("GET", "files".to_owned(), None, reads),
            ("GET", "versions".to_owned(), None, reads),
            ("POST", "objects".to_owned(), Some(nothing.clone()), reads),
            ("POST", "check".to_owned(), Some(nothing.clone()), writes),
            ("POST", "uploads".to_owned(), Some(nothing), writes),
            ("POST", "versions".to_owned(), Some(json!({})), writes),
        ] {
            let r = client.call(method, &format!("/projects/ar-ne/{path}"), body.as_ref());
            assert_eq!(allowed(&r), expected, "{name} : {method} {path} : {r:?}");
        }
        for (method, path, body, may) in [
            ("GET", format!("objects/{hash}"), None, reads),
            (
                "PUT",
                format!("uploads/{hash}?offset=0&size=0"),
                None,
                writes,
            ),
            (
                "POST",
                "archive".to_owned(),
                Some(json!({ "hash": hash })),
                writes,
            ),
            (
                "POST",
                "versions/9/label".to_owned(),
                Some(json!({ "label": "x" })),
                writes,
            ),
            (
                "POST",
                "restore".to_owned(),
                Some(json!({ "version": 9 })),
                manages,
            ),
        ] {
            let path = format!("/projects/ar-ne/{path}");
            let r = client.call(method, &path, body.as_ref());
            // Permis, l'appel échoue plus loin : rien de tel n'existe.
            let refused = matches!(&r, Err(TeamError::Forbidden(_)))
                || (*name == "autre" && matches!(&r, Err(TeamError::NotFound(_))));
            assert_eq!(refused, !may, "{name} : {method} {path} : {r:?}");
            let r = c.lab.client().call(method, &path, body.as_ref());
            assert!(matches!(r, Err(TeamError::SignedOut(_))), "{path} : {r:?}");
        }
        // Images, démos et bugs.
        let shows = matches!(*name, "Thomas" | "chef");
        for (method, path, may) in [
            ("GET", "showcase", sees),
            ("GET", "media/9", sees),
            ("POST", "media", writes),
            ("DELETE", "media/9", writes),
            ("POST", "demos", shows),
            ("PATCH", "demos/9", shows),
            ("DELETE", "demos/9", shows),
            ("POST", "demos/9/close", shows),
            ("GET", "bugs", sees),
            ("GET", "bugs/9", sees),
            ("GET", "bugs/9/image", sees),
            (
                "POST",
                "bugs",
                matches!(*name, "Thomas" | "chef" | "dev" | "testeur"),
            ),
            ("PATCH", "bugs/9", writes),
            ("DELETE", "bugs/9", writes),
        ] {
            let path = format!("/projects/ar-ne/{path}");
            let body = json!({ "hash": hash });
            let body = (method != "GET").then_some(&body).filter(|_| {
                // Un texte refusé plus loin que les droits.
                path.ends_with("media") || path.ends_with("bugs")
            });
            let empty = json!({});
            let body = body.or((method != "GET").then_some(&empty));
            let r = client.call(method, &path, body);
            let refused = matches!(&r, Err(TeamError::Forbidden(_)))
                || (*name == "autre" && matches!(&r, Err(TeamError::NotFound(_))));
            assert_eq!(refused, !may, "{name} : {method} {path} : {r:?}");
            let r = c.lab.client().call(method, &path, body);
            assert!(matches!(r, Err(TeamError::SignedOut(_))), "{path} : {r:?}");
        }
        // Travail en direct : voir, puis réserver, noter et modifier.
        let place = json!({ "target": { "path": format!("notes/{name}.txt") }, "text": "essai" });
        for (path, may) in [
            ("work/hold", writes),
            ("work/note", writes),
            ("work/free", reads),
            ("work/ask", writes),
            ("work/answer", writes),
            ("live/scene", reads),
            ("live/edit", reads),
            ("live/select", reads),
            ("live/save", reads),
            ("live/leave", reads),
        ] {
            let path = format!("/projects/ar-ne/{path}");
            let mut body = place.clone();
            if path.contains("/live/") {
                // Sans connexion ouverte, personne n'entre par là.
                body = json!({ "link": "x", "first": 0, "items": [], "entities": [] });
                let r = client.call("POST", &path, Some(&body));
                assert!(
                    matches!(r, Err(TeamError::Conflict(_))),
                    "{name} {path} : {r:?}"
                );
            } else {
                if !path.ends_with("free") {
                    body["id"] = json!(999);
                }
                let r = client.call("POST", &path, Some(&body));
                let refused = matches!(&r, Err(TeamError::Forbidden(_)))
                    || (*name == "autre" && matches!(&r, Err(TeamError::NotFound(_))));
                assert_eq!(refused, !may, "{name} : {path} : {r:?}");
            }
            let r = c.lab.client().call("POST", &path, Some(&body));
            assert!(matches!(r, Err(TeamError::SignedOut(_))), "{path} : {r:?}");
        }
        assert_eq!(
            allowed(&client.get("/projects/ar-ne/work")),
            reads,
            "{name}"
        );
        assert_eq!(
            client.open_stream("/projects/ar-ne/live").is_ok(),
            reads,
            "{name}"
        );
        // Un projet non partagé répond comme un projet qui n'existe pas.
        if *name != "Thomas" {
            let hidden = client.get("/projects/secret").unwrap_err().to_string();
            let absent = client.get("/projects/absent").unwrap_err().to_string();
            assert_eq!(hidden.replace("secret", "absent"), absent);
        }
        let list = client.get("/projects").unwrap();
        let n = list["projects"].as_array().unwrap().len();
        assert_eq!(
            n,
            if *name == "Thomas" {
                2
            } else {
                usize::from(sees)
            },
            "{name}"
        );
    }
    // Toutes les adresses privées refusent une demande sans compte.
    let nobody = c.lab.client();
    for (method, path, body) in &admin_only {
        let r = nobody.call(method, path, body.as_ref());
        assert!(
            matches!(r, Err(TeamError::SignedOut(_))),
            "{method} {path} : {r:?}"
        );
    }
}

#[test]
fn permissions_ajoutees_et_roles_sur_mesure() {
    let c = cast("mesure");
    let admin = &c.people[0].1;
    let dev = &c.people[2].1;
    // « si autorisé » : deux cases que l'on ajoute à un développeur.
    put(
        admin,
        "/projects/ar-ne/members/dev",
        json!({ "role": "developpeur", "extra": ["test_server", "demo"] }),
    )
    .unwrap();
    for (permission, ok) in [("test_server", true), ("demo", true), ("restore", false)] {
        let r = dev.get(&format!("/projects/ar-ne/can?permission={permission}"));
        assert_eq!(allowed(&r), ok, "{permission}");
    }
    // Un rôle limité aux sons ne modifie que les sons.
    let role = post(
        admin,
        "/roles",
        json!({ "name": "Son", "permissions": ["view", "edit"], "only": ["*.ogg", "audio/"] }),
    )
    .unwrap();
    let id = role["id"].as_str().unwrap();
    put(admin, "/projects/ar-ne/members/dev", json!({ "role": id })).unwrap();
    for (path, ok) in [
        ("pas.ogg", true),
        ("audio/a.wav", true),
        ("main.luau", false),
    ] {
        let r = dev.get(&format!("/projects/ar-ne/can?permission=edit&path={path}"));
        assert_eq!(allowed(&r), ok, "{path}");
    }
    let r = dev.get("/projects/ar-ne/can?permission=edit&path=audio/../main.luau");
    assert!(
        matches!(r, Err(TeamError::Invalid(_) | TeamError::Forbidden(_))),
        "{r:?}"
    );
    // Un rôle utilisé ne se supprime pas.
    assert!(admin.call("DELETE", &format!("/roles/{id}"), None).is_err());
}

#[test]
fn personne_ne_donne_plus_que_ses_droits() {
    let c = cast("escalade");
    let admin = &c.people[0].1;
    // Quelqu'un qui gère les membres sans pouvoir modifier.
    let role = post(
        admin,
        "/roles",
        json!({ "name": "Accueil", "permissions": ["view", "members"] }),
    )
    .unwrap();
    put(
        admin,
        "/projects/ar-ne/members/autre",
        json!({ "role": role["id"] }),
    )
    .unwrap();
    let host = &c.people[5].1;
    // Se donner plus, donner plus, toucher à plus fort : refusé.
    for (who, role) in [("autre", "chef_de_projet"), ("lecteur", "developpeur")] {
        let r = put(
            host,
            &format!("/projects/ar-ne/members/{who}"),
            json!({ "role": role }),
        );
        assert!(
            matches!(r, Err(TeamError::Forbidden(_))),
            "{who} {role} : {r:?}"
        );
    }
    for who in ["chef", "dev"] {
        let r = host.call("DELETE", &format!("/projects/ar-ne/members/{who}"), None);
        assert!(matches!(r, Err(TeamError::Forbidden(_))), "{who} : {r:?}");
    }
}

#[test]
fn l_ia_a_au_plus_les_droits_de_sa_personne() {
    let c = cast("ia");
    let admin = &c.people[0].1;
    let ai = admin.for_ai();
    // L'IA d'un administrateur travaille dans les projets…
    ai.get("/projects/ar-ne/can?permission=edit").unwrap();
    // … mais ne touche ni aux comptes, ni à la sécurité, ni au serveur.
    for (method, path, body) in [
        ("GET", "/accounts", None),
        ("POST", "/accounts", Some(json!({ "name": "robot" }))),
        ("PATCH", "/accounts/dev", Some(json!({ "admin": true }))),
        ("DELETE", "/accounts/dev", None),
        ("POST", "/accounts/dev/invitation", Some(json!({}))),
        (
            "POST",
            "/roles",
            Some(json!({ "name": "Roi", "permissions": ["view"] })),
        ),
        (
            "DELETE",
            "/projects/ar-ne",
            Some(json!({ "name": "Arène" })),
        ),
        ("PATCH", "/server", Some(json!({ "name": "x" }))),
        ("GET", "/backups/x.zip", None),
        ("POST", "/backups/x.zip/restore", Some(json!({}))),
        ("POST", "/me/ai", Some(json!({ "ai": "full" }))),
        ("POST", "/me/totp", Some(json!({}))),
        (
            "POST",
            "/me/password",
            Some(json!({ "old": "a", "new": "b" })),
        ),
        ("DELETE", "/session", None),
    ] {
        let r = ai.call(method, path, body.as_ref());
        assert!(
            matches!(r, Err(TeamError::Forbidden(_))),
            "{method} {path} : {r:?}"
        );
    }
    let dev = &c.people[2].1;
    post(dev, "/me/ai", json!({ "ai": "read" })).unwrap();
    let ai = dev.for_ai();
    assert!(allowed(&ai.get("/projects/ar-ne/can?permission=view")));
    assert!(!allowed(&ai.get("/projects/ar-ne/can?permission=edit")));
    post(dev, "/me/ai", json!({ "ai": "none" })).unwrap();
    assert!(matches!(ai.get("/projects"), Err(TeamError::Forbidden(_))));
    dev.get("/projects").unwrap();
}

/// Un envoi refusé dit pourquoi, même gros : le serveur le lit avant de fermer, sinon la connexion
/// se coupe et l'auteur ne voit qu'une erreur de réseau (surtout sous Windows).
#[test]
fn un_gros_envoi_refuse_dit_pourquoi() {
    let c = cast("envoi");
    let path = format!("/projects/ar-ne/uploads/{}?offset=0&size=0", "0".repeat(64));
    let reader = &c.people[4].1;
    for size in [1, 300 << 10, 8 << 20, 20 << 20] {
        let bytes = vec![7u8; size];
        for _ in 0..4 {
            let r = c.lab.client().send_bytes("PUT", &path, &bytes);
            assert!(matches!(r, Err(TeamError::SignedOut(_))), "{size} : {r:?}");
            let r = reader.send_bytes("PUT", &path, &bytes);
            assert!(
                !matches!(r, Ok(_) | Err(TeamError::Network(_))),
                "{size} : {r:?}"
            );
        }
    }
    reader.get("/projects").unwrap();
}
