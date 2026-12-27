//! L'hôte coupe, s'en va ou redémarre : la partie passe à un ami en moins de dix secondes, ou
//! attend.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod monde;

use monde::{Network, Player, World, ms, table};
use se_invite::Invitation;
use se_invite::peer::{GuestState, Handover, Host, HostEvent};

struct Party {
    world: World,
    host: usize,
    friends: Vec<usize>,
    invitation: Invitation,
}

/// Une partie à quatre : 4G, web et box courantes.
fn party(seed: u64) -> Party {
    let mut world = World::new(seed);
    let (host, invitation) = world.open(Network::PortRestricted, None);
    let networks = [
        Network::PortRestricted,
        Network::PerDestination,
        Network::WebOnly,
    ];
    // L'un après l'autre : l'ami numéro 1 est le premier.
    let mut friends = Vec::new();
    for network in networks {
        let friend = world.invite("Ami", invitation, network);
        world.machines[friend].loss = 2.0;
        let opened = world.until(ms(5_000), |w| w.is_open(friend));
        assert!(opened.is_some());
        friends.push(friend);
    }
    world.run(ms(1_000));
    Party {
        world,
        host,
        friends,
        invitation,
    }
}

/// Attend qu'un ami soit désigné et lui fait reprendre la partie.
fn taken_over(party: &mut Party) -> (usize, usize) {
    let friends = party.friends.clone();
    let mut heir = None;
    party.world.until(ms(9_000), |w| {
        heir = friends.iter().copied().find_map(|f| match w.state(f) {
            GuestState::TakeOver(handover) => Some((f, handover)),
            _ => None,
        });
        heir.is_some()
    });
    let (heir, handover) = heir.expect("personne n'est désigné");
    let new = resume(&mut party.world, handover);
    (heir, new)
}

fn resume(world: &mut World, handover: Handover) -> usize {
    let host = Host::new(table("Ami"), 8, Some(handover));
    world.plug(Player::Host(host), Network::PortRestricted, 0)
}

#[test]
fn the_game_passes_to_a_friend_in_less_than_ten_seconds() {
    for seed in 1..=20 {
        let mut party = party(seed);
        let (host, friends) = (party.host, party.friends.clone());
        party.world.host(host).set_heirs(&[1, 2]);
        party.world.run(ms(500));
        let start = party.world.now;
        party.world.machines[host].cut = true;
        let (heir, new) = taken_over(&mut party);
        assert_eq!(heir, friends[0], "le premier désigné");
        let world = &mut party.world;
        let others = &friends[1..];
        let done = world.until(ms(9_000), |w| {
            others.iter().all(|f| w.state(*f) == GuestState::Open(1))
        });
        let took = world.now - start;
        assert!(done.is_some(), "partie {seed} non reprise");
        assert!(took < ms(7_000), "partie {seed} : {took:?}");
        // Le code des amis n'a pas changé, et un nouveau venu peut encore entrer.
        let invitation = world.host(new).invitation().unwrap();
        assert_eq!(invitation, party.invitation);
        let late = world.invite("Retard", invitation, Network::Open);
        assert!(world.until(ms(5_000), |w| w.is_open(late)).is_some());
    }
}

#[test]
fn a_host_who_leaves_politely_does_not_make_anyone_wait() {
    let mut party = party(40);
    let host = party.host;
    party.world.host(host).set_heirs(&[2]);
    party.world.run(ms(300));
    let start = party.world.now;
    party.world.host(host).leave();
    party.world.run(ms(100));
    party.world.machines[host].player = None;
    let (heir, _) = taken_over(&mut party);
    assert_eq!(heir, party.friends[1]);
    assert!(party.world.now - start < ms(4_000));
}

#[test]
fn the_next_friend_is_asked_when_the_first_does_not_answer() {
    let mut party = party(50);
    let (host, friends) = (party.host, party.friends.clone());
    party.world.host(host).set_heirs(&[1, 2]);
    party.world.run(ms(500));
    party.world.machines[host].cut = true;
    party.world.machines[friends[0]].cut = true;
    let world = &mut party.world;
    let asked = world.until(ms(40_000), |w| {
        matches!(w.state(friends[1]), GuestState::TakeOver(_))
    });
    assert!(asked.is_some());
}

#[test]
fn without_an_heir_the_game_waits_and_the_host_comes_back() {
    let mut party = party(60);
    let (host, friends) = (party.host, party.friends.clone());
    let handover = party.world.host(host).handover().unwrap();
    party.world.machines[host].cut = true;
    party.world.run(ms(60_000));
    for friend in &friends {
        assert_eq!(party.world.state(*friend), GuestState::Paused);
    }
    // Le programme de l'hôte a redémarré.
    party.world.machines[host].player = None;
    let new = resume(&mut party.world, handover);
    let back = party
        .world
        .until(ms(8_000), |w| friends.iter().all(|f| w.is_open(*f)));
    assert!(back.is_some());
    let kept = party.world.host(new).invitation();
    assert_eq!(kept, Some(party.invitation));
}

#[test]
fn a_host_replaced_during_its_cut_is_told() {
    let mut party = party(70);
    let host = party.host;
    party.world.host(host).set_heirs(&[1]);
    party.world.run(ms(500));
    party.world.machines[host].cut = true;
    taken_over(&mut party);
    party.world.run(ms(3_000));
    party.world.machines[host].cut = false;
    party.world.run(ms(8_000));
    let events = party.world.events(host);
    assert!(events.contains(&HostEvent::Replaced), "{events:?}");
    // Et les amis restent chez le nouvel hôte.
    for friend in &party.friends[1..] {
        assert_eq!(party.world.state(*friend), GuestState::Open(1));
    }
}

#[test]
fn a_short_cut_changes_nothing() {
    let mut party = party(80);
    let (host, friends) = (party.host, party.friends.clone());
    party.world.host(host).set_heirs(&[1]);
    party.world.run(ms(500));
    party.world.machines[host].cut = true;
    party.world.run(ms(2_000));
    party.world.machines[host].cut = false;
    party.world.run(ms(3_000));
    for friend in &friends {
        assert_eq!(party.world.state(*friend), GuestState::Open(0));
    }
}

#[test]
fn a_relay_that_restarts_does_not_end_the_games() {
    let mut party = party(90);
    let (host, friends) = (party.host, party.friends.clone());
    party.world.restart_relay(ms(4_000));
    let back = party.world.until(ms(30_000), |w| {
        w.host(host).is_online() && friends.iter().all(|f| w.is_open(*f))
    });
    assert!(back.is_some());
    party.world.run(ms(3_000));
    assert_eq!(party.world.host(host).guests().len(), 3);
    // Le même code marche encore.
    let late = party
        .world
        .invite("Retard", party.invitation, Network::Open);
    assert!(party.world.until(ms(5_000), |w| w.is_open(late)).is_some());
}
