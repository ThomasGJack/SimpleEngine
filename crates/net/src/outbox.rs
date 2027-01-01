//! Départ des paquets UDP du serveur, sans retenir le tick.
//!
//! Un envoi demandé au système prend quelques microsecondes : avec mille joueurs, le tick passait
//! plusieurs millisecondes à attendre, paquet après paquet. Les paquets d'un tick sont maintenant
//! recopiés à la suite dans un seul tampon, puis confiés à un fil d'envoi qui travaille pendant
//! que le tick continue. Sous Linux, ce fil en remet jusqu'à [`GROUP`] au système d'un coup
//! (`sendmmsg`).
//!
//! L'ordre des paquets ne change pas. Un petit lot part tout de suite, sans fil : une partie entre
//! amis ne crée jamais le fil d'envoi.

use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use renet2_netcode::{NetcodeTransportError, ServerSocket};

/// Au-dessous de ce nombre de paquets, réveiller un fil coûte plus que l'envoi lui-même.
const DIRECT: usize = 16;
/// Un lot part dès qu'il atteint ce nombre : l'envoi avance pendant que le tick chiffre la suite.
const BATCH: usize = 256;
/// Paquets remis au système en un appel (Linux).
#[cfg(target_os = "linux")]
const GROUP: usize = 64;
/// Tampon d'envoi du système plein : attente la plus longue pour un lot. Le reste est perdu,
/// comme sur un réseau saturé.
const PATIENCE: Duration = Duration::from_millis(5);
/// Lots en attente au-delà desquels le réseau ne suit plus : les suivants sont perdus.
const MAX_WAITING: usize = 64;

/// Paquets à la suite dans un même tampon.
#[derive(Debug, Default)]
struct Batch {
    bytes: Vec<u8>,
    /// Destinataire et fin de chaque paquet dans `bytes`.
    ends: Vec<(SocketAddr, usize)>,
}

impl Batch {
    fn push(&mut self, to: SocketAddr, packet: &[u8]) {
        self.bytes.extend_from_slice(packet);
        self.ends.push((to, self.bytes.len()));
    }

    fn clear(&mut self) {
        self.bytes.clear();
        self.ends.clear();
    }

    fn packet(&self, index: usize) -> (SocketAddr, &[u8]) {
        let start = index.checked_sub(1).map_or(0, |before| self.ends[before].1);
        let (to, end) = self.ends[index];
        (to, &self.bytes[start..end])
    }
}

#[derive(Debug)]
struct Sending {
    batches: Sender<Batch>,
    thread: JoinHandle<()>,
}

#[derive(Debug, Default)]
struct Queue {
    batch: Batch,
    sending: Option<Sending>,
    /// Tampons rendus par le fil d'envoi, pour ne rien allouer à chaque tick.
    spare: Option<Receiver<Batch>>,
}

#[derive(Debug)]
struct Shared {
    socket: UdpSocket,
    queue: Mutex<Queue>,
    /// Lots confiés au fil et pas encore partis.
    waiting: Arc<AtomicUsize>,
}

/// Fait partir les paquets en attente d'une [`BatchSocket`].
#[derive(Debug, Clone)]
pub struct Outbox(Arc<Shared>);

impl Outbox {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.0.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fait partir les paquets en attente, sans attendre la fin de l'envoi.
    pub fn flush(&self) {
        self.release(&mut self.queue());
    }

    fn release(&self, queue: &mut Queue) {
        if queue.batch.ends.is_empty() {
            return;
        }
        let waiting = self.0.waiting.load(Ordering::Acquire);
        if waiting == 0 && queue.batch.ends.len() < DIRECT {
            send_all(&self.0.socket, &queue.batch, Duration::ZERO);
            queue.batch.clear();
            return;
        }
        if waiting >= MAX_WAITING {
            queue.batch.clear();
            return;
        }
        if queue.sending.is_none() {
            self.start(queue);
        }
        let Some(sending) = &queue.sending else {
            // Pas de fil disponible : envoi sur place.
            send_all(&self.0.socket, &queue.batch, PATIENCE);
            queue.batch.clear();
            return;
        };
        let mut next = (queue.spare.as_ref())
            .and_then(|spare| spare.try_recv().ok())
            .unwrap_or_default();
        next.clear();
        let batch = std::mem::replace(&mut queue.batch, next);
        self.0.waiting.fetch_add(1, Ordering::AcqRel);
        if sending.batches.send(batch).is_err() {
            self.0.waiting.fetch_sub(1, Ordering::AcqRel);
        }
    }

    fn start(&self, queue: &mut Queue) {
        let Ok(socket) = self.0.socket.try_clone() else {
            return;
        };
        let (batches, to_send) = channel::<Batch>();
        let (give_back, spare) = channel();
        let waiting = Arc::clone(&self.0.waiting);
        let thread = std::thread::Builder::new()
            .name("se-envoi".to_owned())
            .spawn(move || {
                for batch in to_send {
                    send_all(&socket, &batch, PATIENCE);
                    waiting.fetch_sub(1, Ordering::AcqRel);
                    let _ = give_back.send(batch);
                }
            });
        if let Ok(thread) = thread {
            queue.sending = Some(Sending { batches, thread });
            queue.spare = Some(spare);
        }
    }

    /// Fait partir ce qui reste et attend que tout soit parti.
    fn finish(&self) {
        let sending = {
            let mut queue = self.queue();
            self.release(&mut queue);
            queue.sending.take()
        };
        if let Some(Sending { batches, thread }) = sending {
            drop(batches);
            let _ = thread.join();
        }
    }
}

/// Socket UDP du serveur dont les envois partent par lots. Les paquets attendent
/// [`Outbox::flush`], la fin de la réception ou un lot plein.
#[derive(Debug)]
pub struct BatchSocket {
    socket: UdpSocket,
    outbox: Outbox,
}

impl BatchSocket {
    /// Enveloppe `socket`, passée en non bloquant.
    ///
    /// # Errors
    /// Si le système refuse ce mode ou une seconde poignée sur la socket.
    pub fn new(socket: UdpSocket) -> std::io::Result<Self> {
        socket.set_nonblocking(true)?;
        let outbox = Outbox(Arc::new(Shared {
            socket: socket.try_clone()?,
            queue: Mutex::default(),
            waiting: Arc::default(),
        }));
        Ok(Self { socket, outbox })
    }

    /// De quoi faire partir les paquets une fois la socket confiée au transport.
    #[must_use]
    pub fn outbox(&self) -> Outbox {
        self.outbox.clone()
    }
}

/// Les adieux aux joueurs partent avant la fermeture.
impl Drop for BatchSocket {
    fn drop(&mut self) {
        self.outbox.finish();
    }
}

impl ServerSocket for BatchSocket {
    fn is_encrypted(&self) -> bool {
        false
    }

    fn is_reliable(&self) -> bool {
        false
    }

    fn addr(&self) -> std::io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    fn is_closed(&mut self) -> bool {
        false
    }

    fn close(&mut self) {}
    fn connection_denied(&mut self, _: SocketAddr) {}
    fn connection_accepted(&mut self, _: u64, _: SocketAddr) {}
    fn disconnect(&mut self, _: SocketAddr) {}
    fn preupdate(&mut self) {}

    fn try_recv(&mut self, buffer: &mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
        self.socket.recv_from(buffer)
    }

    fn postupdate(&mut self) {
        self.outbox.flush();
    }

    fn send(&mut self, addr: SocketAddr, packet: &[u8]) -> Result<(), NetcodeTransportError> {
        let mut queue = self.outbox.queue();
        queue.batch.push(addr, packet);
        if queue.batch.ends.len() >= BATCH {
            self.outbox.release(&mut queue);
        }
        Ok(())
    }
}

/// Envoie tout le lot dans l'ordre. Un paquet refusé par le système est perdu, les suivants
/// partent ; tampon plein, attend au plus `patience` en tout.
fn send_all(socket: &UdpSocket, batch: &Batch, patience: Duration) {
    let mut sent = 0;
    let mut deadline = None;
    while sent < batch.ends.len() {
        match send_some(socket, batch, sent) {
            Ok(n) => sent += n.max(1),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                let now = Instant::now();
                if now >= *deadline.get_or_insert(now + patience) {
                    return;
                }
                std::thread::sleep(Duration::from_micros(100));
            }
            Err(_) => sent += 1,
        }
    }
}

/// Envoie un ou plusieurs paquets à partir de `first` ; renvoie combien sont partis.
#[cfg(target_os = "linux")]
fn send_some(socket: &UdpSocket, batch: &Batch, first: usize) -> std::io::Result<usize> {
    use std::io::IoSlice;

    use rustix::net::{MMsgHdr, SendAncillaryBuffer, SendFlags, SocketAddrAny, sendmmsg};

    let last = batch.ends.len().min(first + GROUP);
    if last == first + 1 {
        let (to, packet) = batch.packet(first);
        return socket.send_to(packet, to).map(|_| 1);
    }
    let packets: Vec<(SocketAddrAny, [IoSlice<'_>; 1])> = (first..last)
        .map(|index| {
            let (to, packet) = batch.packet(index);
            (to.into(), [IoSlice::new(packet)])
        })
        .collect();
    let mut controls: Vec<SendAncillaryBuffer<'_, '_, '_>> = Vec::new();
    controls.resize_with(packets.len(), SendAncillaryBuffer::default);
    let mut messages: Vec<MMsgHdr<'_>> = packets
        .iter()
        .zip(&mut controls)
        .map(|((to, packet), control)| MMsgHdr::new_with_addr(to, packet, control))
        .collect();
    Ok(sendmmsg(socket, &mut messages, SendFlags::empty())?)
}

/// Envoie le paquet `first`.
#[cfg(not(target_os = "linux"))]
fn send_some(socket: &UdpSocket, batch: &Batch, first: usize) -> std::io::Result<usize> {
    let (to, packet) = batch.packet(first);
    socket.send_to(packet, to).map(|_| 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receiver() -> (UdpSocket, SocketAddr) {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let addr = socket.local_addr().unwrap();
        (socket, addr)
    }

    fn sender() -> BatchSocket {
        BatchSocket::new(UdpSocket::bind("127.0.0.1:0").unwrap()).unwrap()
    }

    fn next(socket: &UdpSocket) -> Vec<u8> {
        let mut buffer = [0; 2048];
        let (len, _) = socket.recv_from(&mut buffer).unwrap();
        buffer[..len].to_vec()
    }

    /// Paquet numéroté, de longueur variable.
    fn packet(number: u32) -> Vec<u8> {
        let mut bytes = number.to_le_bytes().to_vec();
        bytes.resize(4 + number as usize % 50, number as u8);
        bytes
    }

    #[test]
    fn a_small_batch_leaves_at_once_without_a_thread() {
        let (receiver, to) = receiver();
        let mut socket = sender();
        for number in 0..3 {
            socket.send(to, &packet(number)).unwrap();
        }
        socket.outbox().flush();
        for number in 0..3 {
            assert_eq!(next(&receiver), packet(number));
        }
        assert!(socket.outbox.queue().sending.is_none());
    }

    /// Petits et grands lots mêlés : chacun reçoit les siens, entiers et dans l'ordre.
    #[test]
    fn everyone_gets_their_packets_in_order() {
        let receivers = [receiver(), receiver(), receiver()];
        let mut socket = sender();
        let mut number = 0;
        for size in [40, 3, 130, 1, 90, 5, 31] {
            for _ in 0..size {
                let (_, to) = &receivers[number as usize % 3];
                socket.send(*to, &packet(number)).unwrap();
                number += 1;
            }
            socket.outbox().flush();
        }
        for expected in 0..number {
            let (receiver, _) = &receivers[expected as usize % 3];
            assert_eq!(next(receiver), packet(expected));
        }
    }

    #[test]
    fn a_full_batch_does_not_wait_for_the_end_of_the_tick() {
        let (receiver, to) = receiver();
        let mut socket = sender();
        for number in 0..BATCH as u32 {
            socket.send(to, &packet(number)).unwrap();
        }
        for number in 0..100 {
            assert_eq!(next(&receiver), packet(number));
        }
    }

    /// Un destinataire impossible ne prive pas les autres de leurs paquets.
    #[test]
    fn a_refused_packet_does_not_stop_the_others() {
        let (receiver, to) = receiver();
        let mut socket = sender();
        for number in 0..40 {
            if number == 7 {
                let huge = vec![0; 70_000];
                socket.send(to, &huge).unwrap();
            }
            socket.send(to, &packet(number)).unwrap();
        }
        socket.outbox().flush();
        for number in 0..40 {
            assert_eq!(next(&receiver), packet(number));
        }
    }

    #[test]
    fn closing_sends_what_is_left() {
        let (receiver, to) = receiver();
        let mut socket = sender();
        for number in 0..50 {
            socket.send(to, &packet(number)).unwrap();
        }
        drop(socket);
        for number in 0..50 {
            assert_eq!(next(&receiver), packet(number));
        }
    }
}
