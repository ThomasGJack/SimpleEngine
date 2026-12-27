//! Réseau de la maison : sans internet, l'invité demande « qui a une partie ? » à tout le
//! réseau local, et la partie répond avec la clé de son relais embarqué. Le code n'est jamais
//! crié : il ne sort que scellé pour ce relais.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

use crate::crypto::PublicKey;
use crate::wire::INVITE_VERSION;

/// Ports essayés par une partie hébergée, dans l'ordre : plusieurs parties sur un même PC.
pub(crate) const LAN_PORTS: std::ops::Range<u16> = 47_150..47_154;

const WHO: u8 = 9;
const HERE: u8 = 10;
/// Une demande est plus grosse que sa réponse.
const WHO_BYTES: usize = 40;

/// Adresse d'un réseau privé, ou de cette machine : le relais embarqué ne sert que la maison.
pub(crate) fn is_home(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

/// Prise du relais embarqué.
pub(crate) fn bind_relay() -> std::io::Result<UdpSocket> {
    let mut last = None;
    for port in LAN_PORTS {
        match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)) {
            Ok(socket) => return Ok(socket),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("aucun port")))
}

/// Demande à crier, et où.
pub(crate) fn questions(own: &[SocketAddr]) -> Vec<(SocketAddr, Vec<u8>)> {
    let mut question = vec![0; WHO_BYTES];
    question[0] = WHO;
    question[1] = INVITE_VERSION;
    let mut to = vec![Ipv4Addr::LOCALHOST, Ipv4Addr::BROADCAST];
    for place in own {
        if let IpAddr::V4(ip) = place.ip()
            && is_home(IpAddr::V4(ip))
        {
            // Windows n'envoie l'adresse générale que par une seule carte réseau.
            let [a, b, c, _] = ip.octets();
            to.push(Ipv4Addr::new(a, b, c, 255));
        }
    }
    to.into_iter()
        .flat_map(|ip| LAN_PORTS.map(move |port| SocketAddr::from((ip, port))))
        .map(|addr| (addr, question.clone()))
        .collect()
}

/// Réponse à une demande.
pub(crate) fn answer(packet: &[u8], key: PublicKey) -> Option<Vec<u8>> {
    let asked = packet.len() == WHO_BYTES && packet[..2] == [WHO, INVITE_VERSION];
    asked.then(|| {
        let mut answer = vec![HERE, INVITE_VERSION];
        answer.extend_from_slice(&key.0);
        answer
    })
}

/// Clé contenue dans une réponse.
pub(crate) fn heard(packet: &[u8]) -> Option<PublicKey> {
    match packet {
        [HERE, INVITE_VERSION, key @ ..] if key.len() == 32 => {
            key.first_chunk::<32>().map(|key| PublicKey(*key))
        }
        _ => None,
    }
}

/// Adresses de cette machine : on « connecte » une prise, aucun paquet ne part.
pub(crate) fn own_addresses(v4: u16, v6: Option<u16>) -> Vec<SocketAddr> {
    let probe = |bind: &str, to: &str, port: u16| {
        let socket = UdpSocket::bind(bind).ok()?;
        socket.connect(to).ok()?;
        let ip = socket.local_addr().ok()?.ip();
        (!ip.is_unspecified() && !ip.is_loopback()).then_some(SocketAddr::new(ip, port))
    };
    let mut found = Vec::new();
    for to in ["192.0.2.1:9", "192.168.1.1:9", "10.0.0.1:9", "172.16.0.1:9"] {
        found.extend(probe("0.0.0.0:0", to, v4));
    }
    if let Some(v6) = v6 {
        found.extend(probe("[::]:0", "[2001:db8::1]:9", v6));
    }
    let mut kept: Vec<SocketAddr> = Vec::new();
    for place in found {
        if !kept.contains(&place) {
            kept.push(place);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_is_answered_and_nothing_else() {
        let key = PublicKey([7; 32]);
        let (_, question) = questions(&[]).remove(0);
        let reply = answer(&question, key).unwrap();
        assert!(reply.len() < question.len());
        assert_eq!(heard(&reply), Some(key));
        assert_eq!(answer(&reply, key), None);
        assert_eq!(heard(&question), None);
    }

    #[test]
    fn only_the_home_network_is_served() {
        for home in [
            "192.168.1.4",
            "10.1.2.3",
            "127.0.0.1",
            "fd00::1",
            "169.254.1.1",
        ] {
            assert!(is_home(home.parse().unwrap()), "{home}");
        }
        for away in ["8.8.8.8", "2001:db8::1", "100.64.0.1"] {
            assert!(!is_home(away.parse().unwrap()), "{away}");
        }
    }
}
