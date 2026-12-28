//! Essai d'un vrai serveur d'équipe par Internet : deux éditeurs dans la même scène, puis deux
//! joueurs dans un serveur de test. À lancer sur une équipe d'essai, avec un compte administrateur.
//!
//! ```text
//! SE_EQUIPE_MDP=... cargo run --release -p server --example equipe_internet -- \
//!     equipe.exemple.fr:443 Thomas dossier_de_travail
//! ```

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail};
use editor::headless::HeadlessEditor;
use editor::state::EditorState;
use editor::team::Entry;
use se_net::{ClientOptions, ClientState, MoveInput, NetClient};
use se_team::client::{ServerAddress, TeamClient, probe};
use serde_json::{Value, json};

type Res<T> = anyhow::Result<T>;

fn copy(from: &Path, to: &Path) -> Res<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

fn until(
    editors: &mut [&mut HeadlessEditor],
    what: &str,
    mut done: impl FnMut(&mut [&mut HeadlessEditor]) -> bool,
) -> Res<f64> {
    let start = Instant::now();
    while !done(editors) {
        if start.elapsed() > Duration::from_secs(60) {
            let state: Vec<_> = (editors.iter())
                .map(|e| (&e.state.team.error, e.state.team.live.json()))
                .collect();
            bail!("délai dépassé : {what} ; {state:?}");
        }
        for e in editors.iter_mut() {
            e.frame().map_err(anyhow::Error::msg)?;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(start.elapsed().as_secs_f64() * 1000.0)
}

fn at_home(
    dir: &Path,
    server: (&ServerAddress, &str),
    game: Option<&Path>,
    who: (&str, &str),
) -> Res<HeadlessEditor> {
    let mut state = EditorState::new(dir.join("assets"), dir.join("mcp.toml"))?;
    state.recent_file = dir.join("projets.json");
    state.projects_dir = dir.join("projets");
    let mut e = HeadlessEditor::new(state, (1280, 800))?;
    if let Some(game) = game {
        e.state.open_project(game).map_err(anyhow::Error::msg)?;
    }
    let entry = Entry::Account(who.0.into(), who.1.into(), String::new());
    e.state
        .team
        .enter(server.0.clone(), server.1.to_owned(), entry);
    let ms = until(&mut [&mut e], "connexion", |e| {
        e[0].state.team.view().is_some()
    })?;
    println!("{} : éditeur connecté en {ms:.0} ms", who.0);
    Ok(e)
}

fn has(e: &mut HeadlessEditor, name: &str) -> bool {
    let engine = &mut e.state.engine;
    se_core::scene_to_string(&mut engine.world, &engine.registry).is_ok_and(|s| s.contains(name))
}

fn main() -> Res<()> {
    let mut args = std::env::args().skip(1);
    let mut next = |what: &str| args.next().with_context(|| format!("{what} manquant"));
    let address = ServerAddress::parse(&next("adresse")?)?;
    let name = next("compte")?;
    let work = PathBuf::from(next("dossier de travail")?);
    let password = std::env::var("SE_EQUIPE_MDP").context("SE_EQUIPE_MDP manquant")?;
    if work.exists() {
        bail!("{} existe déjà : donner un dossier neuf", work.display());
    }

    let start = Instant::now();
    let print = probe(&address)?;
    println!("empreinte {print}, en {} ms", start.elapsed().as_millis());
    let mut admin = TeamClient::connect(&address, &print)?;
    admin.sign_in(&name, &password, "", "essai")?;
    let mut trips: Vec<f64> = (0..20)
        .map(|_| {
            let start = Instant::now();
            admin
                .get("/projects")
                .map(|_| start.elapsed().as_secs_f64() * 1000.0)
        })
        .collect::<Result<_, _>>()?;
    trips.sort_by(f64::total_cmp);
    println!("demande au serveur : {:.0} ms (médiane de 20)", trips[10]);

    let friend = format!("Lea{}", std::process::id());
    let made = admin.call("POST", "/accounts", Some(&json!({ "name": friend })))?;
    let code = made["code"].as_str().context("invitation sans code")?;
    TeamClient::connect(&address, &print)?.accept(code, &password, "essai")?;

    let game = work.join("pc-a/Essai Internet");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/loup"),
        &game,
    )?;
    let server = (&address, print.as_str());
    let mut a = at_home(&work.join("pc-a"), server, Some(&game), (&name, &password))?;
    a.state
        .run_tool("team_project_send", json!({}))
        .map_err(anyhow::Error::msg)?;
    until(&mut [&mut a], "examen du projet", |e| {
        e[0].state.team.files.report.is_some()
    })?;
    let title = format!("Essai Internet {}", std::process::id());
    a.state
        .team_send(&title, Vec::new(), false, None)
        .map_err(anyhow::Error::msg)?;
    let ms = until(&mut [&mut a], "scène en direct", |e| {
        e[0].state.team.live.scene().is_some()
    })?;
    println!("projet envoyé et scène ouverte en direct en {ms:.0} ms");
    let projects = admin.get("/projects")?;
    let id = (projects["projects"].as_array().into_iter().flatten())
        .find(|p| p["name"] == title.as_str())
        .and_then(|p| p["id"].as_str())
        .context("projet absent du serveur")?
        .to_owned();
    let path = format!("/projects/{id}/members/{}", friend.to_lowercase());
    admin.call("PUT", &path, Some(&json!({ "role": "developpeur" })))?;

    let mut b = at_home(&work.join("pc-b"), server, None, (&friend, &password))?;
    let parent = b.state.projects_dir.clone();
    b.state
        .team_open(&id, &parent, false, None)
        .map_err(anyhow::Error::msg)?;
    let ms = until(&mut [&mut b], "projet reçu", |e| {
        e[0].state.team.live.scene().is_some()
    })?;
    println!("projet reçu par la deuxième personne en {ms:.0} ms");
    let mut delays = Vec::new();
    for n in 0..20 {
        let object = format!("Objet {n} en direct");
        let from_a = n % 2 == 0;
        let author = if from_a { &mut a } else { &mut b };
        author
            .state
            .run_tool("create_entity", json!({ "name": object }))
            .map_err(anyhow::Error::msg)?;
        delays.push(until(&mut [&mut a, &mut b], "objet vu", |e| {
            has(e[usize::from(from_a)], &object)
        })?);
    }
    delays.sort_by(f64::total_cmp);
    println!(
        "un objet posé chez l'un apparaît chez l'autre en {:.0} ms (médiane de 20), {:.0} ms au pire",
        delays[10], delays[19]
    );
    a.save_screenshot(&work.join("editeur.png"))
        .map_err(anyhow::Error::msg)?;

    let made = admin.call(
        "POST",
        &format!("/projects/{id}/trials"),
        Some(&json!({ "version": Value::Null })),
    )?;
    let path = format!("/projects/{id}/trials/{}", made["id"]);
    let start = Instant::now();
    let trial = loop {
        let t = admin.get(&path)?;
        if t["phase"] == "open" {
            break t;
        }
        if start.elapsed() > Duration::from_secs(60) {
            bail!("serveur de test pas ouvert : {t}");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    println!(
        "serveur de test ouvert en {} ms",
        start.elapsed().as_millis()
    );
    let place = trial["address"].as_str().context("adresse absente")?;
    let place = std::net::ToSocketAddrs::to_socket_addrs(place)?
        .next()
        .with_context(|| format!("adresse « {place} » introuvable"))?;
    let mut players = Vec::new();
    for player in ["Thomas", "Léa"] {
        let mut options = ClientOptions::new(place, player);
        options.password = trial["password"].as_str().map(str::to_owned);
        players.push(NetClient::connect(options)?);
    }
    let start = Instant::now();
    let mut inside = None;
    while start.elapsed() < Duration::from_secs(20) {
        for p in &mut players {
            p.update(Duration::from_millis(10), MoveInput::default());
        }
        let all = (players.iter())
            .all(|p| matches!(p.state(), ClientState::Connected) && p.player().is_some());
        if all && inside.is_none() {
            inside = Some(start.elapsed());
        }
        // Dix secondes de partie, pour voir si la liaison tient.
        if inside.is_some_and(|at| start.elapsed() > at + Duration::from_secs(10)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let Some(inside) = inside else {
        let states: Vec<_> = players.iter().map(NetClient::state).collect();
        bail!("les joueurs n'entrent pas (port UDP fermé ?) : {states:?}");
    };
    println!("deux joueurs entrés en {} ms", inside.as_millis());
    for p in &players {
        if !matches!(p.state(), ClientState::Connected) {
            bail!("joueur perdu en route : {:?}", p.state());
        }
    }
    println!("serveur de test vu du panneau : {}", {
        let t = admin.get(&path)?;
        json!({ "players": t["players"], "memory_mb": t["memory_mb"], "limit": t["memory_limit_mb"] })
    });
    admin.call("DELETE", &path, None)?;
    println!("ESSAI RÉUSSI");
    Ok(())
}
