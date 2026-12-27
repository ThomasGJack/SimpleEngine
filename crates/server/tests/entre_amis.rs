//! Jouer entre amis avec un code (phase 215), avec le vrai programme `server` et de vrais
//! clients : entrée par le code, départ de l'hôte, partie reprise chez un ami.
//!
//! Lancer seul : les délais sont ceux du temps réel.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use client::online_menu::Hosting;
use se_net::{ClientState, MoveInput};

fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn free_port() -> u16 {
    let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

struct Table {
    root: PathBuf,
    project: PathBuf,
    port: u16,
}

impl Table {
    /// Jeu du modèle « Arène multijoueur », comme à sa création.
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("se_amis_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let created =
            se_starter::create_project("Arène d'essai", &root, "arene-multijoueur").unwrap();
        let project = created.file;
        // Rien ne part sur internet : le relais du projet est retiré.
        let text = std::fs::read_to_string(&project).unwrap();
        let kept = text.lines().filter(|l| !l.starts_with("relay = "));
        std::fs::write(&project, kept.collect::<Vec<_>>().join("\n") + "\n").unwrap();
        let config = project.parent().unwrap().join("assets/serveur.seserver");
        let port = free_port();
        let text = std::fs::read_to_string(&config).unwrap();
        let text = text
            .replace("port = 5000", &format!("port = {port}"))
            .replace("0.0.0.0", "127.0.0.1");
        std::fs::write(&config, text).unwrap();
        Self {
            root,
            project,
            port,
        }
    }

    fn options(&self, name: &str, more: &[&str]) -> NetOptions {
        let mut args = vec!["--project", self.project.to_str().unwrap(), "--name", name];
        args.extend(more);
        let mut options = NetOptions::parse(args.into_iter().map(str::to_owned)).unwrap();
        options.user_dir = Some(self.user(name));
        options.resource_cache = Some(self.user(name).join("cache"));
        options.server_program = Some(env!("CARGO_BIN_EXE_server").into());
        options
    }

    fn user(&self, name: &str) -> PathBuf {
        self.root.join(format!("joueur_{name}"))
    }

    /// L'hôte lance son serveur, y entre et invite.
    fn host(&self, name: &str) -> NetSession {
        let assets = self.project.parent().unwrap().join("assets");
        let program = Path::new(env!("CARGO_BIN_EXE_server"));
        let server = Hosting::new(program, &assets.join("serveur.seserver"), &self.user(name))
            .start()
            .unwrap();
        let address = format!("127.0.0.1:{}", self.port);
        let mut session = NetSession::new(self.options(name, &["--connect", &address])).unwrap();
        session.friends.own_server(server);
        session.friends.open().unwrap();
        session
    }

    fn guest(&self, name: &str, code: &str) -> NetSession {
        NetSession::new(self.options(name, &["--invite", code])).unwrap()
    }
}

/// Fait jouer tout le monde jusqu'à `done` ; rend le temps passé.
fn play(
    players: &mut [&mut NetSession],
    seconds: f64,
    what: &str,
    mut done: impl FnMut(&mut [&mut NetSession]) -> bool,
) -> Duration {
    let start = Instant::now();
    while !done(players) {
        assert!(
            start.elapsed().as_secs_f64() < seconds,
            "{what} : {:?}",
            players
                .iter_mut()
                .map(|p| (p.status(), p.friends.status(), p.friends.heir(), scores(p)))
                .collect::<Vec<_>>()
        );
        for (i, player) in players.iter_mut().enumerate() {
            let turn = start.elapsed().as_secs_f32() * 1.5 + i as f32 * 2.0;
            let input = MoveInput {
                x: (turn.cos() * 1.4) as i8,
                y: (turn.sin() * 1.4) as i8,
                ..MoveInput::default()
            };
            player.frame(Duration::from_millis(10), input);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    start.elapsed()
}

fn here(player: &NetSession) -> bool {
    matches!(player.net.state(), ClientState::Connected) && player.net.display_tick().is_some()
}

/// Score de chaque joueur, lu sur le tableau que montre l'écran de `player`.
fn scores(player: &mut NetSession) -> Vec<(String, u32)> {
    let world = &mut player.engine.world;
    let mut list: Vec<(String, u32)> = world
        .query::<&se_ecs::UiLabel>()
        .iter(world)
        .flat_map(|label| label.text.lines())
        .filter_map(|line| {
            let (name, score) = line.split_once(" : ")?;
            Some((name.to_owned(), score.parse().ok()?))
        })
        .collect();
    list.sort();
    list
}

fn handed_over(name: &str, polite: bool) {
    let _alone = alone();
    let table = Table::new(name);
    let mut zoe = table.host("Zoe");
    play(&mut [&mut zoe], 15.0, "code absent", |p| {
        p[0].friends.invitation().is_some() && here(p[0])
    });
    let code = zoe.friends.invitation().unwrap().code.to_string();
    let start = Instant::now();
    let mut ali = table.guest("Ali", &code);
    let mut bob = table.guest("Bob", &code.to_lowercase());
    play(
        &mut [&mut zoe, &mut ali, &mut bob],
        15.0,
        "pas entrés",
        |p| p.iter().all(|p| here(p)),
    );
    println!("code tapé, partie à l'écran en {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(5));

    // Une partie qui compte : des pièces ramassées, un successeur prêt.
    play(
        &mut [&mut zoe, &mut ali, &mut bob],
        60.0,
        "rien ne se passe",
        |p| {
            p[0].friends.heir().is_some()
                && scores(p[0]).iter().map(|s| s.1).sum::<u32>() >= 2
                && scores(p[0]).len() == 3
        },
    );
    // Plus personne ne bouge : une coupure perd au plus la dernière seconde.
    let quiet = Instant::now();
    while quiet.elapsed() < Duration::from_millis(1_500) {
        for player in [&mut zoe, &mut ali, &mut bob] {
            player.frame(Duration::from_millis(10), MoveInput::default());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let before = scores(&mut bob);
    let tick = bob.net.display_tick().unwrap();
    let heir = if polite {
        zoe.friends.leave();
        "leave"
    } else {
        zoe.friends.vanish();
        "vanish"
    };
    drop(zoe);
    let took = play(&mut [&mut ali, &mut bob], 12.0, "partie non reprise", |p| {
        p.iter()
            .all(|p| here(p) && p.net.display_tick().unwrap() > tick)
            && p.iter().any(|p| p.friends.is_host())
            && scores(p[1]).len() >= 2
    });
    println!("{heir} : partie reprise en {took:?}");
    assert!(took < Duration::from_secs(10));
    let after = scores(&mut bob);
    println!("avant {before:?}\naprès {after:?}");
    for name in ["Ali", "Bob"] {
        let find =
            |list: &[(String, u32)]| list.iter().find(|s| s.0.contains(name)).cloned().unwrap();
        let (old, new) = (find(&before), find(&after));
        assert!(new.1 >= old.1, "score perdu : {old:?} puis {new:?}");
    }
    // Le même code mène toujours à la partie ; l'ancien hôte revient en invité.
    let mut back = table.guest("Zoe", &code);
    play(
        &mut [&mut ali, &mut bob, &mut back],
        15.0,
        "pas de retour",
        |p| here(p[2]),
    );
    for player in [&mut ali, &mut bob, &mut back] {
        player.friends.leave();
    }
    std::fs::remove_dir_all(&table.root).unwrap();
}

#[test]
fn the_host_is_cut_and_a_friend_carries_on() {
    handed_over("coupure", false);
}

#[test]
fn the_host_leaves_and_a_friend_carries_on() {
    handed_over("depart", true);
}

#[test]
fn a_new_online_game_has_a_relay() {
    let root = std::env::temp_dir().join(format!("se-relais-neuf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for template in ["arene-multijoueur", "plateforme-2d"] {
        let created = se_starter::create_project(template, &root, template).unwrap();
        let project = se_build::ProjectFile::load(&created.file).unwrap();
        // Un jeu solo n'en a pas.
        let Some(online) = project.multiplayer else {
            assert_eq!(template, "plateforme-2d");
            continue;
        };
        let relay: se_invite::RelayAddress = online.relay.unwrap().parse().unwrap();
        assert_eq!(relay.to_string(), se_starter::PUBLIC_RELAY);
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// Débit reçu et envoyé (Ko/s), délai et attente la plus longue d'un joueur, par minute.
#[derive(Default)]
struct Line {
    received: Vec<f32>,
    sent: Vec<f32>,
    rtt: Vec<f32>,
    still: Duration,
    moved: Option<(Instant, f64)>,
}

impl Line {
    /// À chaque image : temps passé sans que la partie avance à l'écran.
    fn follow(&mut self, player: &NetSession) {
        let tick = player.net.display_tick();
        match (self.moved, tick) {
            (Some((since, last)), Some(tick)) if tick <= last => {
                self.still = self.still.max(since.elapsed());
            }
            (Some((since, _)), None) => self.still = self.still.max(since.elapsed()),
            (_, Some(tick)) => self.moved = Some((Instant::now(), tick)),
            _ => {}
        }
    }

    /// Une fois par seconde.
    fn read(&mut self, player: &NetSession) {
        if let Some(sample) = player.net.monitor().samples().back() {
            self.received.push(sample.received / 1_024.0);
            self.sent.push(sample.sent / 1_024.0);
            self.rtt.push(sample.rtt_ms);
        }
    }

    fn say(&mut self, name: &str) {
        let mean = |list: &[f32]| list.iter().sum::<f32>() / list.len().max(1) as f32;
        self.rtt.sort_by(f32::total_cmp);
        println!(
            "MESURE {name} : reçu {:.2} Ko/s, envoyé {:.2} Ko/s, aller-retour {:.0} ms (pire \
             {:.0}), plus longue attente {} ms",
            mean(&self.received),
            mean(&self.sent),
            self.rtt.get(self.rtt.len() / 2).unwrap_or(&f32::NAN),
            self.rtt.last().unwrap_or(&f32::NAN),
            self.still.as_millis()
        );
        *self = Self::default();
    }
}

/// Joueurs PC de `crates/web/tests/amis.mjs`, qui ajoute un joueur dans un vrai navigateur. Le
/// script donne le relais (`SE_RELAY`) et ses ordres sur l'entrée standard : `coupe`, puis `fin`.
/// Zoé tient la partie, Ali la reprend ; Bob ne passe que par le relais.
#[test]
#[ignore = "lancé par crates/web/tests/amis.mjs"]
fn with_a_friend_in_a_browser() {
    let relay = std::env::var("SE_RELAY").unwrap();
    let table = Table::new("navigateur");
    let text = std::fs::read_to_string(&table.project).unwrap();
    let with_relay = format!("[multiplayer]\nrelay = \"{relay}\"");
    std::fs::write(&table.project, text.replace("[multiplayer]", &with_relay)).unwrap();
    let (say, orders) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if say.send(line).is_err() {
                return;
            }
        }
    });
    let mut zoe = table.host("Zoe");
    play(&mut [&mut zoe], 15.0, "code absent", |p| {
        p[0].friends.invitation().is_some() && here(p[0])
    });
    let link = zoe.friends.link().unwrap();
    let mut ali = table.guest("Ali", &link);
    let mut bob =
        NetSession::new(table.options("Bob", &["--invite", &link, "--hide-address"])).unwrap();
    let ready =
        |p: &mut [&mut NetSession]| p[0].friends.heir().is_some() && here(p[1]) && here(p[2]);
    play(
        &mut [&mut zoe, &mut ali, &mut bob],
        20.0,
        "ami absent",
        ready,
    );
    println!("PROJET {}", table.project.display());
    println!("LIEN {link}");

    // Une ligne par joueur et par minute, jusqu'à l'ordre.
    let turn = |players: &mut [&mut NetSession], names: &[&str], order: &str| {
        let mut lines: Vec<Line> = names.iter().map(|_| Line::default()).collect();
        let (mut read, mut said) = (Instant::now(), Instant::now());
        play(players, 3_600.0, "pas d'ordre", |p| {
            for (line, player) in lines.iter_mut().zip(p.iter()) {
                line.follow(player);
                if read.elapsed() >= Duration::from_secs(1) {
                    line.read(player);
                }
            }
            if read.elapsed() >= Duration::from_secs(1) {
                read = Instant::now();
            }
            let done = orders.try_recv().is_ok_and(|o| o.trim() == order);
            if done || said.elapsed() >= Duration::from_secs(60) {
                said = Instant::now();
                for (line, name) in lines.iter_mut().zip(names) {
                    line.say(name);
                }
                for host in p.iter().filter(|p| p.friends.is_host()) {
                    println!("AMIS {:?}", host.friends.guests());
                }
                println!("SCORES {:?}", scores(p[0]));
            }
            done
        });
    };
    turn(
        &mut [&mut zoe, &mut ali, &mut bob],
        &["Zoe", "Ali", "Bob"],
        "coupe",
    );
    let before = scores(&mut bob);
    let tick = bob.net.display_tick().unwrap();
    zoe.friends.vanish();
    drop(zoe);
    let back = |p: &mut [&mut NetSession]| {
        p[0].friends.is_host()
            && p.iter()
                .all(|p| here(p) && p.net.display_tick().unwrap() > tick)
    };
    let took = play(&mut [&mut ali, &mut bob], 20.0, "partie non reprise", back);
    println!("REPRISE");
    println!("Ali et Bob rejouent après {took:?}");
    println!("avant {before:?}\naprès {:?}", scores(&mut bob));
    turn(&mut [&mut ali, &mut bob], &["Ali", "Bob"], "fin");
    println!("FIN");
    ali.friends.leave();
    std::fs::remove_dir_all(&table.root).unwrap();
}

/// Un joueur sur une autre machine : `SE_LIEN` (le lien ou le code), `SE_MINUTES`.
#[test]
#[ignore = "demande une partie ouverte ailleurs : SE_LIEN"]
fn a_friend_elsewhere() {
    let link = std::env::var("SE_LIEN").unwrap();
    let relay = std::env::var("SE_RELAY").unwrap_or_else(|_| se_starter::PUBLIC_RELAY.to_owned());
    let minutes = std::env::var("SE_MINUTES").map_or(1.0, |m| m.parse().unwrap());
    let table = Table::new("ailleurs");
    let text = std::fs::read_to_string(&table.project).unwrap();
    let with_relay = format!("[multiplayer]\nrelay = \"{relay}\"");
    std::fs::write(&table.project, text.replace("[multiplayer]", &with_relay)).unwrap();
    let start = Instant::now();
    let mut dan = table.guest("Dan", &link);
    play(&mut [&mut dan], 20.0, "pas entré", |p| here(p[0]));
    println!("entré en {:?}", start.elapsed());
    let (mut line, start) = (Line::default(), Instant::now());
    let (mut read, mut said) = (start, start);
    while start.elapsed().as_secs_f64() < minutes * 60.0 && dan.friends.failure().is_none() {
        dan.frame(Duration::from_millis(10), MoveInput::default());
        line.follow(&dan);
        if read.elapsed() >= Duration::from_secs(1) {
            read = Instant::now();
            line.read(&dan);
        }
        if said.elapsed() >= Duration::from_secs(60) {
            said = Instant::now();
            line.say("Dan");
            println!("ÉTAT {}", dan.friends.status());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    line.say("Dan");
    println!(
        "SCORES {:?}, fin : {}",
        scores(&mut dan),
        dan.friends.status()
    );
    dan.friends.leave();
    let _ = std::fs::remove_dir_all(&table.root);
}
