//! Critère (a) de la phase 215 : sur huit réseaux simulés, dont deux qui interdisent la
//! connexion directe, la partie s'ouvre cent fois sur cent.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod monde;

use monde::{NETWORKS, Network, World, ms};
use se_invite::peer::{GuestState, HostEvent};
use se_invite::{Invitation, InviteError};

fn typed(invitation: Invitation) -> Invitation {
    Invitation {
        secret: None,
        ..invitation
    }
}

#[test]
fn a_game_opens_a_hundred_times_out_of_a_hundred_on_eight_networks() {
    for network in NETWORKS {
        let mut slowest = 0;
        let mut directs = 0;
        for seed in 0..100 {
            let mut world = World::new(seed * 8 + network as u64 + 1);
            let (host, invitation) = world.open(Network::PortRestricted, None);
            world.machines[host].loss = 2.0;
            // Une fois sur deux par le lien, une fois sur deux par le code tapé.
            let invitation = if seed % 2 == 0 {
                invitation
            } else {
                typed(invitation)
            };
            let friend = world.invite("Ali", invitation, network);
            world.machines[friend].loss = 2.0;
            let half = world.dice.between(5, 60);
            world.machines[friend].half = half;
            let took = world.until(ms(5_000), |w| w.is_open(friend));
            let Some(took) = took else {
                panic!("{network:?}, partie {seed} : {:?}", world.state(friend));
            };
            slowest = slowest.max(took.as_millis());
            world.run(ms(3_000));
            assert!(world.is_open(friend), "{network:?}, partie {seed} refermée");
            directs += u32::from(world.guest(friend).is_direct());

            // Et la partie passe bien dans les deux sens.
            for n in 0..20u8 {
                world.send_from_guest(friend, 7, &[n]);
                world.send_from_host(host, 1, 7, &[n]);
                world.run(ms(20));
            }
            world.run(ms(500));
            let up = std::iter::from_fn(|| world.host(host).next_packet()).count();
            let down = std::iter::from_fn(|| world.guest(friend).next_packet()).count();
            assert!(
                up >= 15 && down >= 15,
                "{network:?} : {up} et {down} sur 20"
            );
        }
        println!("{network:?} : 100/100, au pire {slowest} ms, {directs} en direct");
        let closed = matches!(network, Network::PerDestination | Network::WebOnly);
        assert_eq!(directs, if closed { 0 } else { 100 }, "{network:?}");
    }
}

#[test]
fn direct_adds_no_delay_and_the_relay_stays_under_thirty_milliseconds() {
    // Deux amis à 20 ms de box à box, un relais en Europe à 12 ms de chacun.
    for (network, most) in [(Network::PortRestricted, 0), (Network::PerDestination, 30)] {
        let mut world = World::new(3);
        let (host, invitation) = world.open(Network::PortRestricted, None);
        let friend = world.invite("Ali", invitation, network);
        world.until(ms(5_000), |w| w.is_open(friend)).unwrap();
        world.run(ms(4_000));
        while world.host(host).next_packet().is_some() {}
        let (mut total, count) = (0, 50);
        for _ in 0..count {
            world.send_from_guest(friend, 1, b"x");
            let took = world.until(ms(500), |w| w.host(host).next_packet().is_some());
            total += took.unwrap().as_millis();
        }
        // Trajet nu : 10 ms de chaque côté, 0 à 4 ms de hasard, un pas de 5 ms.
        let extra = (total / count) as i64 - 24;
        assert!(extra <= most, "{network:?} ajoute {extra} ms");
    }
}

#[test]
fn a_hidden_address_is_never_given_nor_used() {
    let mut world = World::new(5);
    let (_, invitation) = world.open(Network::Open, None);
    let mut table = monde::table("Ali");
    table.hide_address = true;
    let guest = se_invite::peer::Guest::new(table, invitation);
    let friend = world.plug(monde::Player::Guest(guest), Network::Open, 0);
    world.until(ms(5_000), |w| w.is_open(friend)).unwrap();
    world.run(ms(10_000));
    assert!(!world.guest(friend).is_direct());
    assert!(world.is_open(friend));
}

#[test]
fn losing_the_direct_path_goes_unnoticed() {
    let mut world = World::new(9);
    let (host, invitation) = world.open(Network::PortRestricted, None);
    let friend = world.invite("Ali", invitation, Network::Open);
    world.until(ms(5_000), |w| w.is_open(friend)).unwrap();
    world
        .until(ms(5_000), |w| w.guest(friend).is_direct())
        .unwrap();
    // La box oublie tout sauf le relais : plus aucun paquet direct n'arrive.
    world.no_direct = true;
    while world.host(host).next_packet().is_some() {}
    let mut longest = 0;
    let mut quiet = 0;
    for _ in 0..400 {
        world.send_from_guest(friend, 1, b"x");
        world.run(ms(20));
        let mut some = false;
        while world.host(host).next_packet().is_some() {
            some = true;
        }
        quiet = if some { 0 } else { quiet + 20 };
        longest = longest.max(quiet);
        assert!(world.is_open(friend));
    }
    assert!(longest <= 900, "silence de {longest} ms");
}

#[test]
fn a_phone_that_changes_network_keeps_playing() {
    let mut world = World::new(11);
    let (host, invitation) = world.open(Network::PortRestricted, None);
    let friend = world.invite("Ali", invitation, Network::PortRestricted);
    world.until(ms(5_000), |w| w.is_open(friend)).unwrap();
    world.run(ms(3_000));
    world.move_to(friend, Network::PerDestination);
    world.run(ms(3_000));
    while world.host(host).next_packet().is_some() {}
    world.send_from_guest(friend, 1, b"toujours la");
    world.run(ms(500));
    let packet = world.host(host).next_packet();
    assert_eq!(packet, Some((1, 1, b"toujours la".to_vec())));
    assert!(world.is_open(friend));
}

#[test]
fn a_wrong_code_a_revoked_code_and_a_renewed_code() {
    let mut world = World::new(13);
    let (host, first) = world.open(Network::PortRestricted, None);
    let friend = world.invite("Ali", first, Network::Open);
    world.until(ms(5_000), |w| w.is_open(friend)).unwrap();

    world.host(host).renew();
    world.run(ms(1_000));
    let second = world.host(host).invitation().unwrap();
    assert_ne!(first.code, second.code);
    assert_ne!(first.secret, second.secret);
    let late = world.invite("Bob", first, Network::Open);
    world.run(ms(3_000));
    assert_eq!(
        world.state(late),
        GuestState::Failed(InviteError::UnknownCode)
    );
    assert!(world.is_open(friend), "l'ami déjà là reste");
    // Lui aussi peut inviter, avec le lien à jour.
    let from_friend = world.guest(friend).invitation();
    assert_eq!(from_friend.secret, second.secret);

    world.host(host).revoke();
    world.run(ms(1_000));
    assert_eq!(world.host(host).invitation(), None);
    let later = world.invite("Bob", second, Network::Open);
    world.run(ms(3_000));
    assert_eq!(
        world.state(later),
        GuestState::Failed(InviteError::UnknownCode)
    );
}

#[test]
fn a_dismissed_friend_does_not_come_back_with_the_same_code() {
    let mut world = World::new(17);
    let (host, invitation) = world.open(Network::PortRestricted, None);
    let friend = world.invite("Ali", invitation, Network::Open);
    world.until(ms(5_000), |w| w.is_open(friend)).unwrap();
    world.run(ms(500));
    world.dismiss(host, 1);
    world.run(ms(1_000));
    assert_eq!(world.state(friend), GuestState::Failed(InviteError::Closed));
    let again = world.invite("Ali", invitation, Network::Open);
    world.run(ms(3_000));
    assert_eq!(
        world.state(again),
        GuestState::Failed(InviteError::UnknownCode)
    );
    let events = world.events(host);
    assert!(events.contains(&HostEvent::Left { guest: 1 }));
}

#[test]
fn no_one_is_told_the_address_of_another() {
    // Tout ce que l'hôte et l'invité peuvent afficher ou journaliser.
    let mut world = World::new(19);
    let (host, invitation) = world.open(Network::PortRestricted, None);
    let friend = world.invite("Ali", invitation, Network::PortRestricted);
    world.until(ms(5_000), |w| w.is_open(friend)).unwrap();
    world.run(ms(2_000));
    let shown = format!(
        "{:?} {:?} {:?} {:?}",
        world.events(host),
        world.host(host).guests(),
        world.guest(friend).host_name().to_owned(),
        world.state(friend)
    );
    assert!(
        !shown.contains("198.5") && !shown.contains("192.168"),
        "{shown}"
    );
}
