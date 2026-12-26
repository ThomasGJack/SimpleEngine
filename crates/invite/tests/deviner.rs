//! Critère (c) de la phase 215 : un million de codes tapés au hasard n'ouvrent aucune partie.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod monde;

use std::net::IpAddr;
use std::time::Duration;

use monde::{Network, Player, World, ms, table};
use se_invite::peer::{GuestState, Host, HostEvent};
use se_invite::{Invitation, InviteCode, InviteError};

/// Des robots essaient `tries` codes, mille par seconde, depuis `addresses` adresses, pendant que
/// trois cents parties sont ouvertes. Rend les codes lus par le relais, ceux qui existaient, et
/// ceux qui auraient ouvert une partie sans l'accord de l'hôte.
fn robots(addresses: u32, tries: u32) -> (u32, u32, u32) {
    let mut world = World::new(77);
    for _ in 0..300 {
        world.plug(
            Player::Host(Host::new(table("Zoé"), 8, None)),
            Network::Open,
            0,
        );
    }
    world.run(ms(1_000));
    let mut now = world.relay_clock();
    assert_eq!(world.relay.status(now).rooms, 300);
    let (mut read, mut found, mut entered) = (0, 0, 0);
    for n in 0..tries {
        if n % 1_000 == 0 {
            now += Duration::from_secs(1);
        }
        let ip = robot(world.dice.next() as u32 % addresses);
        let before = world.relay.status(now).wrong_codes;
        let ask = world.relay.seek(InviteCode::random(), ip, now);
        read += u32::from(ask.is_some() || world.relay.status(now).wrong_codes > before);
        found += u32::from(ask.is_some());
        entered += u32::from(ask == Some(false));
    }
    (read, found, entered)
}

/// Adresse du robot `n`, chacun dans son réseau.
fn robot(n: u32) -> IpAddr {
    IpAddr::from((0x0B00_0000 + n * 257).to_be_bytes())
}

#[test]
fn a_million_random_codes_open_no_game() {
    for addresses in [1, 100, 20_000] {
        let (read, found, entered) = robots(addresses, 1_000_000);
        println!(
            "{addresses} adresses : {read} codes lus sur 1 000 000, {found} existants, {entered} ouverts"
        );
        assert_eq!(entered, 0, "{addresses} adresses");
    }
}

/// Fait sonner l'alerte du relais : beaucoup de codes faux, d'adresses différentes.
fn alert(world: &mut World) {
    let now = world.relay_clock();
    for n in 0..200 {
        world.relay.seek(InviteCode::random(), robot(n), now);
    }
    assert!(world.relay.status(now).alert);
}

#[test]
fn during_an_attack_a_typed_code_needs_the_host_and_a_link_does_not() {
    let mut world = World::new(21);
    let (host, invitation) = world.open(Network::PortRestricted, None);
    alert(&mut world);
    let by_link = world.invite("Lien", invitation, Network::Open);
    assert!(world.until(ms(5_000), |w| w.is_open(by_link)).is_some());

    let typed = Invitation {
        secret: None,
        ..invitation
    };
    let by_code = world.invite("Code", typed, Network::Open);
    world.run(ms(3_000));
    assert_eq!(world.state(by_code), GuestState::Asking);
    let asking = world.events(host).into_iter().find_map(|e| match e {
        HostEvent::Asking { guest, name } => Some((guest, name)),
        _ => None,
    });
    let (guest, name) = asking.unwrap();
    assert_eq!(name, "Code");
    // Rien ne passe tant que l'hôte n'a pas accepté.
    world.send_from_guest(by_code, 1, b"x");
    world.run(ms(200));
    assert_eq!(world.host(host).next_packet(), None);
    assert!(world.host(host).accept(guest));
    assert!(world.until(ms(1_000), |w| w.is_open(by_code)).is_some());

    let refused = world.invite("Robot", typed, Network::Open);
    world.run(ms(2_000));
    let robot = world
        .host(host)
        .guests()
        .iter()
        .find(|g| g.asking)
        .unwrap()
        .guest;
    world.dismiss(host, robot);
    world.run(ms(500));
    assert_eq!(
        world.state(refused),
        GuestState::Failed(InviteError::Refused)
    );
}

#[test]
fn a_wrong_link_does_not_open_even_with_the_right_code() {
    let mut world = World::new(23);
    let (host, invitation) = world.open(Network::PortRestricted, None);
    let forged = Invitation {
        secret: Some(se_invite::LinkSecret::random()),
        ..invitation
    };
    let robot = world.invite("Robot", forged, Network::Open);
    world.run(ms(14_000));
    assert_eq!(
        world.state(robot),
        GuestState::Failed(InviteError::UnknownCode)
    );
    assert!(world.host(host).guests().is_empty());
}
