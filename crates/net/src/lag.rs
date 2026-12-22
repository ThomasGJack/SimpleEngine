//! Latence, gigue et pertes simulées côté client (tests et démo « 100 ms »).
//!
//! [`LaggySocket`] enveloppe la socket UDP du client : chaque paquet, envoyé ou reçu, est
//! retenu `latency ± jitter` avant d'être transmis. La latence s'applique donc dans les
//! deux sens (aller-retour = 2 × `latency`).

use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use renet2_netcode::{ClientSocket, NativeSocket, NetcodeError, NetcodeTransportError};

/// Réglages de la simulation.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LagSettings {
    /// Retard ajouté à chaque paquet, dans chaque sens.
    pub latency: Duration,
    /// Variation aléatoire maximale du retard (±).
    pub jitter: Duration,
    /// Probabilité de perdre un paquet (0 à 1), dans chaque sens.
    pub loss: f32,
}

impl LagSettings {
    /// `true` si aucune perturbation n'est demandée.
    #[must_use]
    pub fn is_none(&self) -> bool {
        self.latency.is_zero() && self.jitter.is_zero() && self.loss <= 0.0
    }
}

/// Interrupteur de la liaison d'un client (tests, essais d'endurance) : coupée, plus aucun
/// paquet ne passe, comme un câble débranché. Les copies partagent le même état.
#[derive(Debug, Clone, Default)]
pub struct LinkSwitch(Arc<AtomicBool>);

impl LinkSwitch {
    /// Rétablit (`true`) ou coupe (`false`) la liaison.
    pub fn set_up(&self, up: bool) {
        self.0.store(!up, Ordering::Relaxed);
    }

    /// `true` si la liaison passe.
    #[must_use]
    pub fn is_up(&self) -> bool {
        !self.0.load(Ordering::Relaxed)
    }
}

#[derive(Debug)]
struct Delayed {
    due: Instant,
    addr: SocketAddr,
    data: Vec<u8>,
}

/// Socket client qui retarde / perd des paquets.
#[derive(Debug)]
pub struct LaggySocket {
    inner: NativeSocket,
    settings: LagSettings,
    link: LinkSwitch,
    outgoing: Vec<Delayed>,
    incoming: Vec<Delayed>,
    rng: u64,
    buffer: Vec<u8>,
}

impl LaggySocket {
    /// Enveloppe `socket` (passée en non bloquant).
    ///
    /// # Errors
    /// Si la socket ne peut pas passer en mode non bloquant.
    pub fn new(
        socket: UdpSocket,
        settings: LagSettings,
        link: LinkSwitch,
    ) -> Result<Self, NetcodeError> {
        let seed = socket
            .local_addr()
            .map_or(0x9E37_79B9, |a| u64::from(a.port()));
        Ok(Self {
            inner: NativeSocket::new(socket)?,
            settings,
            link,
            outgoing: Vec::new(),
            incoming: Vec::new(),
            rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            buffer: vec![0; 2048],
        })
    }

    fn random(&mut self) -> f32 {
        // xorshift64* : suffisant pour simuler des pertes, sans dépendance.
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        let value = self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D);
        (value >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Retard du paquet, `None` s'il est perdu.
    fn delay(&mut self) -> Option<Duration> {
        if !self.link.is_up() {
            return None;
        }
        if self.settings.loss > 0.0 && self.random() < self.settings.loss {
            return None;
        }
        let jitter = self.settings.jitter.as_secs_f32() * (self.random() * 2.0 - 1.0);
        Some(Duration::from_secs_f32(
            (self.settings.latency.as_secs_f32() + jitter).max(0.0),
        ))
    }

    fn pop_due(queue: &mut Vec<Delayed>, now: Instant) -> Option<Delayed> {
        let index = queue
            .iter()
            .enumerate()
            .filter(|(_, p)| p.due <= now)
            .min_by_key(|(_, p)| p.due)
            .map(|(i, _)| i)?;
        Some(queue.remove(index))
    }

    fn flush_outgoing(&mut self) {
        let now = Instant::now();
        while let Some(packet) = Self::pop_due(&mut self.outgoing, now) {
            // Une erreur d'envoi UDP équivaut à une perte : on l'ignore comme le réseau.
            let _ = ClientSocket::send(&mut self.inner, packet.addr, &packet.data);
        }
    }
}

/// Fermer ne rattrape pas les paquets déjà en route : l'adieu du joueur arrive au serveur, qui
/// libère sa place sans attendre l'expiration de la connexion.
impl Drop for LaggySocket {
    fn drop(&mut self) {
        if !self.link.is_up() {
            return;
        }
        self.outgoing.sort_by_key(|p| p.due);
        for packet in std::mem::take(&mut self.outgoing) {
            let _ = ClientSocket::send(&mut self.inner, packet.addr, &packet.data);
        }
    }
}

impl ClientSocket for LaggySocket {
    fn is_encrypted(&self) -> bool {
        false
    }

    fn is_reliable(&self) -> bool {
        false
    }

    fn addr(&self) -> std::io::Result<SocketAddr> {
        ClientSocket::addr(&self.inner)
    }

    fn is_closed(&mut self) -> bool {
        false
    }

    fn close(&mut self) {}

    fn preupdate(&mut self) {
        self.flush_outgoing();
        let now = Instant::now();
        loop {
            let mut buffer = std::mem::take(&mut self.buffer);
            let received = ClientSocket::try_recv(&mut self.inner, &mut buffer);
            let packet = match received {
                Ok((len, addr)) => Some((buffer[..len].to_vec(), addr)),
                Err(_) => None,
            };
            self.buffer = buffer;
            let Some((data, addr)) = packet else {
                break;
            };
            if let Some(delay) = self.delay() {
                self.incoming.push(Delayed {
                    due: now + delay,
                    addr,
                    data,
                });
            }
        }
    }

    fn try_recv(&mut self, buffer: &mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
        match Self::pop_due(&mut self.incoming, Instant::now()) {
            Some(packet) => {
                let len = packet.data.len().min(buffer.len());
                buffer[..len].copy_from_slice(&packet.data[..len]);
                Ok((len, packet.addr))
            }
            None => Err(std::io::ErrorKind::WouldBlock.into()),
        }
    }

    fn postupdate(&mut self) {
        self.flush_outgoing();
    }

    fn send(&mut self, addr: SocketAddr, packet: &[u8]) -> Result<(), NetcodeTransportError> {
        if let Some(delay) = self.delay() {
            self.outgoing.push(Delayed {
                due: Instant::now() + delay,
                addr,
                data: packet.to_vec(),
            });
        }
        self.flush_outgoing();
        Ok(())
    }
}
