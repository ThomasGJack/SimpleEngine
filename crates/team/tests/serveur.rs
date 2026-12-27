//! Installation, connexion, sécurité et sauvegardes, par de vraies connexions chiffrées.
#![allow(clippy::unwrap_used)]

mod commun;

use commun::{Lab, PASSWORD, post, put};
use se_team::client::{Invitation, TeamClient, probe};
use se_team::{BackupInfo, INVITATION_SECONDS, SETUP_SECONDS, Team, TeamError, totp_code_at};
use serde_json::json;

fn signed_out<T: std::fmt::Debug>(r: Result<T, TeamError>) -> bool {
    matches!(r, Err(TeamError::SignedOut(_)))
}

#[test]
fn installation_avec_un_code_a_usage_unique() {
    let lab = Lab::empty("installation");
    let c = lab.client();
    assert_eq!(c.get("/info").unwrap()["needs_setup"], true);
    let setup = |code: &str, password: &str| {
        let body =
            json!({ "code": code, "team": "Studio", "name": "Thomas", "password": password });
        lab.client().call("POST", "/setup", Some(&body))
    };
    assert!(signed_out(setup("AAAA-BBBB-CCCC", PASSWORD)));
    let old = lab.team().new_setup_code().unwrap();
    lab.team().advance_clock(SETUP_SECONDS + 1);
    assert!(signed_out(setup(&old, PASSWORD)));
    let code = lab.team().new_setup_code().unwrap();
    assert!(matches!(setup(&code, "court"), Err(TeamError::Invalid(_))));
    // Le code se recopie en minuscules et sans tirets.
    setup(&code.to_lowercase().replace('-', " "), PASSWORD).unwrap();
    // Il ne sert qu'une fois, et personne ne peut réinstaller.
    assert!(matches!(
        setup(&code, PASSWORD),
        Err(TeamError::Forbidden(_))
    ));
    assert!(lab.team().new_setup_code().is_err());
}

#[test]
fn aucun_secret_en_clair_sur_le_disque() {
    let (lab, admin) = Lab::new("secrets");
    let code = post(&admin, "/accounts", json!({ "name": "Léa" })).unwrap()["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let (_, saved) = lab.sign_in_saved("thomas");
    for file in ["equipe.json", "sessions.json", "journal.jsonl"] {
        let path = lab.root.join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        for secret in [
            PASSWORD,
            code.as_str(),
            &code.replace('-', ""),
            &saved.token,
        ] {
            assert!(!text.contains(secret), "{file} contient un secret");
        }
        #[cfg(unix)]
        if file != "journal.jsonl" {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "{file}");
        }
    }
}

#[test]
fn invitation_unique_et_limitee_dans_le_temps() {
    let (lab, admin) = Lab::new("invitation");
    let made = post(&admin, "/accounts", json!({ "name": "Léa" })).unwrap();
    // Le lien porte tout : adresse, code et empreinte.
    let invitation = Invitation::parse(made["link"].as_str().unwrap()).unwrap();
    assert_eq!(invitation.fingerprint, lab.server().fingerprint());
    let mut lea = lab.client();
    assert!(matches!(
        lea.accept(&invitation.code, "motdepasse", ""),
        Err(TeamError::Invalid(_))
    ));
    lea.accept(&invitation.code, PASSWORD, "Éditeur").unwrap();
    assert_eq!(lea.get("/me").unwrap()["name"], "Léa");
    assert!(signed_out(lab.client().accept(
        &invitation.code,
        PASSWORD,
        ""
    )));

    let late = post(&admin, "/accounts", json!({ "name": "Marc" })).unwrap();
    lab.team().advance_clock(INVITATION_SECONDS + 1);
    let r = lab
        .client()
        .accept(late["code"].as_str().unwrap(), PASSWORD, "");
    assert!(signed_out(r));
}

#[test]
fn un_faux_serveur_est_refuse() {
    let (lab, _admin) = Lab::new("faux");
    let other = Lab::empty("faux2");
    assert_eq!(probe(&lab.address()).unwrap(), lab.server().fingerprint());
    let r = TeamClient::connect(&other.address(), lab.server().fingerprint());
    assert!(matches!(r, Err(TeamError::WrongServer { .. })), "{r:?}");
}

/// Derrière un serveur web, le blocage vise la personne et non le serveur web, et une adresse
/// inventée par elle ne sert à rien.
#[test]
fn behind_a_web_server_only_the_guilty_address_is_blocked() {
    let (mut lab, _) = Lab::new("proxy");
    let code = |lab: &Lab, from: &str| {
        let b = commun::Browser::stranger(lab);
        let body = json!({ "name": "Thomas", "password": "mauvais-mot-de-passe" });
        let url = format!("{}/v1/session", b.base);
        let r = b.agent.post(url).header("x-forwarded-for", from);
        r.send_json(&body).unwrap().status().as_u16()
    };
    // Sans ce réglage, l'en-tête ne compte pas.
    let blocked = (0..40).any(|i| code(&lab, &format!("198.51.100.{i}")) == 429);
    assert!(blocked);
    lab.stop();
    lab.behind_proxy = true;
    lab.start();
    let blocked = (0..40).any(|i| code(&lab, &format!("10.0.0.{i}, 203.0.113.7")) == 429);
    assert!(blocked);
    assert_ne!(code(&lab, "203.0.113.8"), 429);
}

#[test]
fn blocage_apres_des_essais_rates() {
    let (lab, admin) = Lab::new("blocage");
    let try_in = |name: &str, password: &str| lab.client().sign_in(name, password, "", "");
    for _ in 0..5 {
        assert!(signed_out(try_in("Thomas", "faux-mot-de-passe")));
    }
    // Même le bon mot de passe attend ; la session ouverte, elle, continue.
    let Err(TeamError::TooMany { seconds }) = try_in("Thomas", PASSWORD) else {
        panic!("pas de blocage");
    };
    admin.get("/me").unwrap();
    lab.team().advance_clock(seconds + 1);
    try_in("Thomas", PASSWORD).unwrap();
    // Un compte inconnu répond comme un compte connu.
    let known = try_in("Thomas", "faux-mot-de-passe")
        .unwrap_err()
        .to_string();
    assert_eq!(
        try_in("Personne", "faux-mot-de-passe")
            .unwrap_err()
            .to_string(),
        known
    );
}

#[test]
fn double_authentification() {
    let (lab, admin) = Lab::new("totp");
    let secret = post(&admin, "/me/totp", json!({})).unwrap();
    assert!(secret["qr"].as_array().unwrap().len() > 20);
    let secret = secret["secret"].as_str().unwrap().to_owned();
    let code = |ahead: u64| totp_code_at(&secret, lab.team().now() + ahead);
    assert!(post(&admin, "/me/totp/confirm", json!({ "code": "000000" })).is_err());
    let recovery = post(&admin, "/me/totp/confirm", json!({ "code": code(0) })).unwrap();
    let recovery = recovery["recovery"][0].as_str().unwrap().to_owned();

    let try_in = |code: &str| lab.client().sign_in("Thomas", PASSWORD, code, "");
    assert!(TeamClient::needs_code(&try_in("").unwrap_err()));
    // Le code déjà utilisé ne ressert pas ; le suivant, si, une fois.
    assert!(signed_out(try_in(&code(0))));
    lab.team().advance_clock(60);
    let next = code(0);
    try_in(&next).unwrap();
    assert!(signed_out(try_in(&next)));
    try_in(&recovery).unwrap();
    assert!(signed_out(try_in(&recovery)));

    // Deviner le code reste bloqué, même en redemandant une connexion sans code entre deux.
    let mut blocked = false;
    for _ in 0..12 {
        let _ = try_in("");
        blocked |= matches!(try_in("123456"), Err(TeamError::TooMany { .. }));
    }
    assert!(blocked);
}

#[test]
fn suspendre_et_supprimer_coupe_tout_de_suite() {
    let (lab, admin) = Lab::new("suspendre");
    let lea = lab.person(&admin, "Léa");
    lea.get("/me").unwrap();
    let key = "/accounts/l%C3%A9a";
    admin
        .call("PATCH", key, Some(&json!({ "disabled": true })))
        .unwrap();
    assert!(signed_out(lea.get("/me")));
    assert!(lab.client().sign_in("Léa", PASSWORD, "", "").is_err());
    admin
        .call("PATCH", key, Some(&json!({ "disabled": false })))
        .unwrap();
    let lea = lab.sign_in("Léa");
    admin.call("DELETE", key, None).unwrap();
    assert!(signed_out(lea.get("/me")));
    // Le dernier administrateur ne peut ni partir, ni se retirer ses droits.
    for body in [json!({ "admin": false }), json!({ "disabled": true })] {
        assert!(
            admin
                .call("PATCH", "/accounts/thomas", Some(&body))
                .is_err()
        );
    }
    assert!(admin.call("DELETE", "/accounts/thomas", None).is_err());
}

#[test]
fn appareils_et_mot_de_passe() {
    let (lab, admin) = Lab::new("appareils");
    let phone = lab.sign_in("Thomas");
    let tablet = lab.sign_in("Thomas");
    let me = admin.get("/me").unwrap();
    assert_eq!(me["devices"].as_array().unwrap().len(), 4);
    let id = phone.get("/me").unwrap()["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["current"] == true)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    admin
        .call("DELETE", &format!("/session?id={id}"), None)
        .unwrap();
    assert!(signed_out(phone.get("/me")));
    // Un nouveau mot de passe déconnecte les autres appareils.
    let new = "girafe-moutarde-77";
    let body = json!({ "old": PASSWORD, "new": new });
    post(&admin, "/me/password", body).unwrap();
    admin.get("/me").unwrap();
    assert!(signed_out(tablet.get("/me")));
    assert!(signed_out(lab.client().sign_in("Thomas", PASSWORD, "", "")));
    lab.client().sign_in("Thomas", new, "", "").unwrap();
}

/// Le cookie du panneau ne suffit pas à agir : un autre site ne peut pas ajouter l'en-tête.
#[test]
fn cookie_du_panneau() {
    let (lab, _admin) = Lab::new("cookie");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .disable_verification(true)
                .build(),
        )
        .proxy(None)
        .http_status_as_error(false)
        .build()
        .into();
    let base = format!("https://127.0.0.1:{}", lab.server().addr().port());
    let page = agent.get(format!("{base}/")).call().unwrap();
    assert_eq!(page.status(), 200);
    let csp = page.headers()["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("frame-ancestors 'none'") && !csp.contains("unsafe"));

    let reply = agent
        .post(format!("{base}/v1/session"))
        .header("x-se-panneau", "1")
        .send_json(json!({ "name": "Thomas", "password": PASSWORD }))
        .unwrap();
    let cookie = reply.headers()["set-cookie"].to_str().unwrap().to_owned();
    for part in ["HttpOnly", "Secure", "SameSite=Strict"] {
        assert!(cookie.contains(part), "{cookie}");
    }
    let cookie = cookie.split(';').next().unwrap();
    let create = |header: bool| {
        let mut r = agent
            .post(format!("{base}/v1/projects"))
            .header("cookie", cookie);
        if header {
            r = r.header("x-se-panneau", "1");
        }
        r.send_json(json!({ "name": "Essai" })).unwrap().status()
    };
    assert_eq!(create(false), 403);
    assert_eq!(create(true), 200);
}

#[test]
fn une_adresse_sans_https_est_redirigee() {
    use std::io::{Read, Write};
    let lab = Lab::empty("redirection");
    let mut s = std::net::TcpStream::connect(lab.server().addr()).unwrap();
    s.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut text = String::new();
    s.read_to_string(&mut text).unwrap();
    assert!(text.starts_with("HTTP/1.1 308") && text.contains("Location: https://127.0.0.1"));
}

/// Critère de la phase : un serveur effacé puis restauré retrouve comptes et projets.
#[test]
fn serveur_efface_puis_restaure() {
    let (mut lab, admin) = Lab::new("restaure");
    let lea = lab.person(&admin, "Léa");
    post(&admin, "/projects", json!({ "name": "Arène" })).unwrap();
    put(
        &admin,
        "/projects/ar-ne/members/l%C3%A9a",
        json!({ "role": "developpeur" }),
    )
    .unwrap();
    let file = lab.root.join("projets/ar-ne/assets/sol.luau");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "print('sol')").unwrap();
    let fingerprint = lab.server().fingerprint().to_owned();
    let made = post(&admin, "/backups", json!({})).unwrap();
    let info: BackupInfo = serde_json::from_value(made["backup"].clone()).unwrap();
    let copy = commun::folder("copie");
    std::fs::create_dir_all(&copy).unwrap();
    let copy = copy.join("sauvegarde.zip");
    std::fs::copy(lab.root.join("sauvegardes").join(&info.name), &copy).unwrap();
    lea.get("/projects/ar-ne").unwrap();

    // La machine est perdue.
    lab.stop();
    std::fs::remove_dir_all(&lab.root).unwrap();
    Team::open(&lab.root)
        .unwrap()
        .restore_archive(&copy)
        .unwrap();
    lab.start();
    // Même certificat : les éditeurs de l'équipe reconnaissent leur serveur.
    assert_eq!(lab.server().fingerprint(), fingerprint);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "print('sol')");
    let admin = lab.sign_in("Thomas");
    let lea = lab.sign_in("Léa");
    assert_eq!(
        admin.get("/accounts").unwrap()["accounts"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    lea.get("/projects/ar-ne/can?permission=edit").unwrap();
    assert!(lea.get("/projects/ar-ne/can?permission=members").is_err());
    assert!(
        !admin.get("/journal").unwrap()["entries"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn restaurer_un_seul_projet() {
    let (lab, admin) = Lab::new("projet");
    for name in ["Un", "Deux"] {
        post(&admin, "/projects", json!({ "name": name })).unwrap();
    }
    let file = |p: &str| lab.root.join("projets").join(p).join("a.txt");
    for p in ["un", "deux"] {
        std::fs::write(file(p), "avant").unwrap();
    }
    let name = post(&admin, "/backups", json!({})).unwrap()["backup"]["name"].clone();
    let name = name.as_str().unwrap();
    for p in ["un", "deux"] {
        std::fs::write(file(p), "après").unwrap();
    }
    let restore = |p: &str| {
        post(
            &admin,
            &format!("/backups/{name}/restore"),
            json!({ "project": p }),
        )
    };
    restore("un").unwrap();
    assert_eq!(std::fs::read_to_string(file("un")).unwrap(), "avant");
    assert_eq!(std::fs::read_to_string(file("deux")).unwrap(), "après");
    // Un projet supprimé revient aussi, et la suppression demande son nom exact.
    let delete = |n: &str| admin.call("DELETE", "/projects/deux", Some(&json!({ "name": n })));
    assert!(delete("deux").is_err());
    delete("Deux").unwrap();
    assert!(!file("deux").exists());
    restore("deux").unwrap();
    assert_eq!(std::fs::read_to_string(file("deux")).unwrap(), "avant");
    admin.get("/projects/deux").unwrap();
    assert!(restore("absent").is_err());
}

#[test]
fn restauration_coupee_ou_archive_hostile() {
    use std::io::Write;
    let (mut lab, admin) = Lab::new("coupee");
    post(&admin, "/projects", json!({ "name": "Un" })).unwrap();
    std::fs::write(lab.root.join("projets/un/a.txt"), "a").unwrap();
    let good = post(&admin, "/backups", json!({})).unwrap()["backup"]["name"].clone();
    let good = lab.root.join("sauvegardes").join(good.as_str().unwrap());

    // Archive qui voudrait écrire hors du dossier : refusée, rien n'a changé.
    let evil = lab.root.join("evil.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&evil).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    let mut from = zip::ZipArchive::new(std::fs::File::open(&good).unwrap()).unwrap();
    for name in ["sauvegarde.json", "equipe.json"] {
        zip.start_file(name, options).unwrap();
        std::io::copy(&mut from.by_name(name).unwrap(), &mut zip).unwrap();
    }
    zip.start_file("save/../../../pirate.txt", options).unwrap();
    zip.write_all(b"x").unwrap();
    zip.finish().unwrap();
    assert!(lab.team().restore_archive(&evil).is_err());
    // Archive tronquée.
    let bytes = std::fs::read(&good).unwrap();
    std::fs::write(&evil, &bytes[..bytes.len() / 2]).unwrap();
    assert!(lab.team().restore_archive(&evil).is_err());
    admin.get("/projects/un").unwrap();

    // Coupure pendant la restauration d'un projet : l'ancien dossier revient au démarrage.
    lab.stop();
    let work = lab.root.join("restauration.tmp/ancien");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::rename(lab.root.join("projets/un"), work.join("un")).unwrap();
    lab.start();
    assert_eq!(
        std::fs::read_to_string(lab.root.join("projets/un/a.txt")).unwrap(),
        "a"
    );
    assert!(!lab.root.join("restauration.tmp").exists());
}

#[test]
fn sauvegarde_quotidienne_et_menage() {
    let (lab, _admin) = Lab::new("quotidienne");
    let team = lab.team();
    if team.daily_backup_due() {
        team.backup_now("quotidienne").unwrap();
    }
    assert!(!team.daily_backup_due());
    for _ in 0..20 {
        team.advance_clock(86_400);
        assert!(team.daily_backup_due());
        team.backup_now("quotidienne").unwrap();
        assert!(!team.daily_backup_due());
    }
    let n = team.list_backups().len();
    assert!((14..=16).contains(&n), "{n} sauvegardes gardées");
}
