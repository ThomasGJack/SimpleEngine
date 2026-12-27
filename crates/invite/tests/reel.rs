//! Vrais paquets, vrais programmes : le relais, l'hôte, l'invité et un faux serveur de jeu.
#![cfg(feature = "relay")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use se_invite::crypto::KeyPair;
use se_invite::peer::{GuestState, Table};
use se_invite::relay::RelaySettings;
use se_invite::server::RelayServer;
use se_invite::service::{GuestService, HostService, Settings};
use se_invite::{GuestPipe, HostPipe, Invitation, InviteError, RelayAddress, RoomKind};

/// Les essais partagent les ports de la maison.
static ALONE: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Relais dans un fil. `udp` : faux, il n'est joignable que par le web.
fn relay(udp: bool) -> RelayAddress {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let keys = KeyPair::random();
            let key = keys.public();
            let local = Some([127, 0, 0, 1].into());
            let server = RelayServer::bind(local, 0, keys, RelaySettings::default());
            let server = server.await.unwrap();
            send.send((server.port(), key)).unwrap();
            server.run(|_| {}).await;
        });
    });
    let (port, key) = receive.recv().unwrap();
    // Port UDP où personne n'écoute.
    let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
    let silent = silent.local_addr().unwrap().port();
    RelayAddress {
        host: "127.0.0.1".to_owned(),
        port: if udp { port } else { silent },
        key,
        web: Some(format!("ws://127.0.0.1:{port}/")),
    }
}

/// Faux serveur de jeu : renvoie chaque paquet à l'envers.
fn game() -> SocketAddr {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let address = socket.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut buffer = [0; 2_048];
        while let Ok((size, from)) = socket.recv_from(&mut buffer) {
            buffer[..size].reverse();
            let _ = socket.send_to(&buffer[..size], from);
        }
    });
    address
}

fn settings(name: &str, relay: Option<&RelayAddress>, hide_address: bool) -> Settings {
    with_copy(name, relay, hide_address, None)
}

fn with_copy(
    name: &str,
    relay: Option<&RelayAddress>,
    hide_address: bool,
    copy: Option<PathBuf>,
) -> Settings {
    Settings {
        table: Table {
            kind: RoomKind::Game,
            app: "essai 1".to_owned(),
            name: name.to_owned(),
            hide_address,
            can_host: copy.is_some(),
        },
        relay: relay.cloned(),
        copy,
    }
}

fn until(limit: u64, what: &str, mut done: impl FnMut() -> bool) -> Duration {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(limit), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
    start.elapsed()
}

fn host(relay: Option<&RelayAddress>) -> (HostService, Invitation) {
    let host = HostService::open(settings("Zoé", relay, false), 4, game(), None).unwrap();
    until(8, "pas de code", || host.status().invitation.is_some());
    let invitation = host.status().invitation.unwrap();
    (host, invitation)
}

/// Aller-retour du jeu à travers la partie, le meilleur de vingt.
fn play(guest: &GuestService) -> Duration {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let wait = Some(Duration::from_millis(500));
    socket.set_read_timeout(wait).unwrap();
    let mut best = Duration::MAX;
    let mut buffer = [0; 2_048];
    for n in 0..20 {
        let mut packet = vec![n; 1_200];
        packet[0] = 255;
        let start = Instant::now();
        socket.send_to(&packet, guest.address()).unwrap();
        if let Ok((size, _)) = socket.recv_from(&mut buffer) {
            assert_eq!((size, buffer[1_199]), (1_200, 255));
            best = best.min(start.elapsed());
        }
    }
    assert!(best < Duration::from_secs(1), "aucun paquet revenu");
    best
}

fn is_open(guest: &GuestService) -> bool {
    matches!(guest.status().state, GuestState::Open(_))
}

#[test]
fn a_friend_joins_through_a_real_relay() {
    let _alone = alone();
    let relay = relay(true);
    let (host, invitation) = host(Some(&relay));
    assert!(host.status().online);
    // Le code tel qu'un ami le tape.
    let typed: Invitation = invitation.code.spaced().to_lowercase().parse().unwrap();
    let guest = GuestService::join(settings("Ali", Some(&relay), true), typed).unwrap();
    let took = until(5, "pas entré", || is_open(&guest));
    let trip = play(&guest);
    println!("entrée en {took:?}, aller-retour par le relais {trip:?}");
    assert!(trip < Duration::from_millis(20), "{trip:?}");
    assert_eq!(guest.status().host, "Zoé");
    assert!(!guest.status().direct);
    let guests = host.status().guests;
    assert_eq!((guests.len(), guests[0].name.as_str()), (1, "Ali"));
    drop(guest);
    until(3, "l'hôte n'a pas vu le départ", || {
        host.status().guests.is_empty()
    });
}

#[test]
fn a_network_without_udp_goes_through_the_web() {
    let _alone = alone();
    let (udp, web) = {
        let udp = relay(true);
        let mut web = udp.clone();
        let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
        web.port = silent.local_addr().unwrap().port();
        (udp, web)
    };
    let (_host, invitation) = host(Some(&udp));
    let guest = GuestService::join(settings("Ali", Some(&web), true), invitation).unwrap();
    let took = until(5, "pas entré", || is_open(&guest));
    let trip = play(&guest);
    println!("entrée en {took:?}, aller-retour par le web {trip:?}");
    assert!(trip < Duration::from_millis(30), "{trip:?}");
}

/// Essai d'un relais en ligne, une fois installé : par UDP, puis par le web (`wss`).
///
/// `SE_RELAY=serelais://… cargo test -p se_invite --features relay --test reel -- --ignored
/// --nocapture an_online_relay`
#[test]
#[ignore = "demande un relais en ligne : SE_RELAY"]
fn an_online_relay_carries_a_game() {
    let _alone = alone();
    let relay: RelayAddress = std::env::var("SE_RELAY").unwrap().parse().unwrap();
    let mut by_web = relay.clone();
    let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
    by_web.port = silent.local_addr().unwrap().port();
    let (host, invitation) = host(Some(&relay));
    assert!(host.status().online, "relais injoignable par UDP");
    for (way, relay) in [("UDP", &relay), ("web", &by_web)] {
        let table = settings("Ali", Some(relay), true);
        let guest = GuestService::join(table, invitation).unwrap();
        let took = until(10, "pas entré", || is_open(&guest));
        let trip = play(&guest);
        assert!(!guest.status().direct);
        // Quatre trajets : ami, relais, hôte, puis retour.
        println!("{way} : entrée en {took:?}, aller-retour {trip:?}");
        drop(guest);
        until(5, "l'hôte n'a pas vu le départ", || {
            host.status().guests.is_empty()
        });
    }
}

#[test]
fn two_machines_find_the_direct_path() {
    let _alone = alone();
    let relay = relay(true);
    let (_host, invitation) = host(Some(&relay));
    let guest = GuestService::join(settings("Ali", Some(&relay), false), invitation).unwrap();
    until(5, "pas entré", || is_open(&guest));
    // Sans carte réseau, il n'y a que la machine locale, que l'on n'essaie jamais.
    if se_invite::service::has_network() {
        until(6, "pas de direct", || guest.status().direct);
        println!("aller-retour en direct {:?}", play(&guest));
    }
}

#[test]
fn a_home_without_internet_plays_with_the_same_code() {
    let _alone = alone();
    let (host, invitation) = host(None);
    assert!(!host.status().online);
    let typed = Invitation {
        secret: None,
        ..invitation
    };
    let guest = GuestService::join(settings("Ali", None, false), typed).unwrap();
    let took = until(5, "pas entré", || is_open(&guest));
    println!("entrée sans internet en {took:?}");
    play(&guest);
}

#[test]
fn a_hidden_address_never_goes_through_the_home_network() {
    let _alone = alone();
    let online = relay(true);
    let (_host, invitation) = host(Some(&online));
    // Relais en panne pour l'ami : il ne lui reste que le réseau de la maison.
    let mut dead = online.clone();
    let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
    dead.port = silent.local_addr().unwrap().port();
    dead.web = None;
    let hidden = GuestService::join(settings("Bob", Some(&dead), true), invitation).unwrap();
    let shown = GuestService::join(settings("Ali", Some(&dead), false), invitation).unwrap();
    until(8, "la maison ne répond pas", || is_open(&shown));
    std::thread::sleep(Duration::from_secs(2));
    assert!(
        !is_open(&hidden),
        "adresse donnée sur le réseau de la maison"
    );
}

/// L'hôte s'en va (`polite`) ou disparaît ; Ali, qui a la copie, reprend ; Bob suit.
fn handed_over(relay: Option<&RelayAddress>, polite: bool) {
    let dir = std::env::temp_dir().join(format!("se-reprise-{}-{polite}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (kept, copy) = (dir.join("hote.partie"), dir.join("ali.partie"));
    let world = |tick: u32, last: bool| {
        let text = format!("H\t{{\"tick\":{tick},\"last\":{last}}}\nE1\t{{\"x\":{tick}}}\n");
        std::fs::write(&kept, &text).unwrap();
        text
    };
    world(1, false);
    let settings_host = with_copy("Zoé", relay, false, Some(kept.clone()));
    let host = HostService::open(settings_host, 4, game(), None).unwrap();
    until(8, "pas de code", || host.status().invitation.is_some());
    let invitation = host.status().invitation.unwrap();
    let ali = with_copy("Ali", relay, false, Some(copy.clone()));
    let bob = GuestService::join(settings("Bob", relay, false), invitation).unwrap();
    until(5, "Bob", || is_open(&bob));
    let ali = GuestService::join(ali, invitation).unwrap();
    until(5, "Ali n'a pas la copie", || host.status().heir.is_some());
    let mut text = world(2, false);
    until(3, "copie en retard", || {
        std::fs::read_to_string(&copy).is_ok_and(|t| t == text)
    });
    let start = Instant::now();
    if polite {
        host.freeze();
        text = world(3, true);
        host.leave();
    } else {
        host.vanish();
    }
    let mut offer = None;
    until(12, "personne ne reprend", || {
        if let GuestState::TakeOver(handover) = ali.status().state {
            offer = Some(handover);
        }
        offer.is_some()
    });
    println!("reprise proposée après {:?}", start.elapsed());
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), text);
    drop(ali);
    // Le temps que son serveur démarre.
    std::thread::sleep(Duration::from_millis(2_500));
    let settings_ali = with_copy("Ali", relay, false, Some(copy));
    let new = HostService::open(settings_ali, 4, game(), offer).unwrap();
    until(10, "Bob n'est pas revenu", || {
        is_open(&bob) && bob.status().host == "Ali"
    });
    println!("partie reprise après {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(10));
    assert_eq!(new.status().invitation, Some(invitation));
    play(&bob);
    drop((bob, new));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_game_survives_its_host_through_the_relay() {
    let _alone = alone();
    let relay = relay(true);
    handed_over(Some(&relay), false);
    handed_over(Some(&relay), true);
}

#[test]
fn the_game_survives_its_host_without_internet() {
    let _alone = alone();
    handed_over(None, false);
    handed_over(None, true);
}

/// Édition à deux : ce qui part en TCP d'un côté arrive entier et dans l'ordre de l'autre.
#[test]
fn the_shared_editor_goes_through_the_same_code() {
    use std::io::{Read, Write};
    let _alone = alone();
    let relay = relay(true);
    let session = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let pipe = HostPipe::open(session.local_addr().unwrap(), "jeton-secret").unwrap();
    let editor = |name: &str| {
        let mut settings = settings(name, Some(&relay), true);
        settings.table.kind = RoomKind::Editor;
        settings
    };
    let host = HostService::open(editor("Zoé"), 4, pipe.address(), None).unwrap();
    until(8, "pas de code", || host.status().invitation.is_some());
    let invitation = host.status().invitation.unwrap();
    let guest = GuestService::join(editor("Ali"), invitation).unwrap();
    let mine = GuestPipe::open(guest.address()).unwrap();
    until(8, "pas de jeton", || mine.session().is_some());
    let (address, token) = mine.session().unwrap();
    assert_eq!(token, "jeton-secret");
    let mut ali = std::net::TcpStream::connect(address).unwrap();
    let (mut zoe, _) = session.accept().unwrap();
    let scene: Vec<u8> = (0..900_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let start = Instant::now();
    ali.write_all(b"bonjour").unwrap();
    let mut hello = [0; 7];
    zoe.read_exact(&mut hello).unwrap();
    assert_eq!(&hello, b"bonjour");
    println!("aller en {:?}", start.elapsed());
    let sent = scene.clone();
    let writer = std::thread::spawn(move || {
        zoe.write_all(&sent).unwrap();
        zoe
    });
    let mut got = vec![0; scene.len()];
    ali.read_exact(&mut got).unwrap();
    println!("scène de 900 Ko en {:?}", start.elapsed());
    assert!(got == scene);
    // L'hôte ferme : l'ami le voit.
    drop(writer.join().unwrap());
    assert_eq!(ali.read(&mut hello).unwrap(), 0);
}

#[test]
fn a_wrong_code_and_a_dead_relay_say_so() {
    let _alone = alone();
    let up = relay(true);
    let wrong: Invitation = "ABC DEF".parse().unwrap();
    let guest = GuestService::join(settings("Ali", Some(&up), false), wrong).unwrap();
    let error = guest.wait_found(Duration::from_secs(5)).unwrap_err();
    assert_eq!(error, InviteError::UnknownCode);

    let dead = RelayAddress {
        port: 9,
        web: Some("ws://127.0.0.1:9/".to_owned()),
        ..up
    };
    let guest = GuestService::join(settings("Ali", Some(&dead), false), wrong).unwrap();
    let error = guest.wait_found(Duration::from_secs(20)).unwrap_err();
    assert_eq!(error, InviteError::Unreachable);
}

#[test]
fn a_relay_listens_on_both_families() {
    if UdpSocket::bind("[::1]:0").is_err() {
        println!("pas d'IPv6 sur cette machine");
        return;
    }
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _inside = runtime.enter();
    let server = RelayServer::bind(None, 0, KeyPair::random(), RelaySettings::default());
    let server = runtime.block_on(server).unwrap();
    for home in ["127.0.0.1", "::1"] {
        let home: std::net::IpAddr = home.parse().unwrap();
        std::net::TcpStream::connect((home, server.port())).unwrap();
        let taken = UdpSocket::bind((home, server.port()));
        assert!(taken.is_err(), "rien n'écoute sur {home}");
    }
}
