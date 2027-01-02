//! Coût de l'envoi des paquets d'un tick : un par un, comme avant, ou par lots. Mesure le temps
//! pris au tick, mais aussi quand le dernier paquet arrive, et si tous arrivent.
//!
//! `cargo run --release -p se_net --example banc_envoi -- [joueurs] [octets] [ticks]`

use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use renet2_netcode::{NativeSocket, ServerSocket};
use se_net::outbox::BatchSocket;

/// Ticks du serveur, à 20 Hz.
const TICK: Duration = Duration::from_millis(50);
/// Chacun reçoit sa part d'un tick sans déborder du tampon que Windows donne par défaut (64 Ko).
const RECEIVERS: usize = 32;

/// Arrivées de chaque tick : nombre, et la dernière.
type Arrivals = Vec<(usize, Option<Instant>)>;

/// Reçoit jusqu'à la fin de la mesure. Chaque paquet commence par le numéro de son tick.
fn receive(socket: &UdpSocket, over: &AtomicBool, ticks: usize) -> std::io::Result<Arrivals> {
    let mut arrivals: Arrivals = vec![(0, None); ticks];
    let mut buffer = [0; 2048];
    loop {
        match socket.recv_from(&mut buffer) {
            Ok(_) => {
                let now = Instant::now();
                let tick = u32::from_le_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]);
                if let Some(seen) = arrivals.get_mut(tick as usize) {
                    *seen = (seen.0 + 1, Some(now));
                }
            }
            // Rien depuis 200 ms.
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if over.load(Ordering::Acquire) {
                    return Ok(arrivals);
                }
            }
            Err(e) => return Err(e),
        }
    }
}

fn show(name: &str, what: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    if let Some(worst) = times.last() {
        println!(
            "{name}, {what} : médiane {:.3} ms, 99 % {:.3} ms, pire {worst:.3} ms",
            times[times.len() / 2],
            times[times.len() * 99 / 100],
        );
    }
}

fn run(
    name: &str,
    socket: &mut dyn ServerSocket,
    flush: &dyn Fn(),
    (players, bytes, ticks): (usize, usize, usize),
) -> std::io::Result<()> {
    let receivers = (0..RECEIVERS)
        .map(|_| {
            let socket = UdpSocket::bind("127.0.0.1:0")?;
            socket.set_read_timeout(Some(Duration::from_millis(200)))?;
            Ok(socket)
        })
        .collect::<std::io::Result<Vec<_>>>()?;
    let to = (receivers.iter().map(UdpSocket::local_addr)).collect::<std::io::Result<Vec<_>>>()?;
    let over = AtomicBool::new(false);
    let (starts, spent, arrivals) = std::thread::scope(|scope| {
        let threads: Vec<_> = (receivers.iter())
            .map(|socket| scope.spawn(|| receive(socket, &over, ticks)))
            .collect();
        let mut packet = vec![7; bytes.max(4)];
        let (mut starts, mut spent) = (Vec::new(), Vec::new());
        let first = Instant::now();
        for tick in 0..ticks {
            let due = first + TICK * tick as u32;
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            packet[..4].copy_from_slice(&(tick as u32).to_le_bytes());
            let started = Instant::now();
            for player in 0..players {
                let addr: SocketAddr = to[player % RECEIVERS];
                let _ = socket.send(addr, &packet);
            }
            flush();
            spent.push(started.elapsed().as_secs_f64() * 1000.0);
            starts.push(started);
        }
        std::thread::sleep(TICK);
        over.store(true, Ordering::Release);
        let arrivals: Vec<Arrivals> = threads
            .into_iter()
            .filter_map(|t| t.join().ok()?.ok())
            .collect();
        (starts, spent, arrivals)
    });
    let received: usize = arrivals.iter().flatten().map(|(count, _)| count).sum();
    let last = (starts.iter().enumerate())
        .filter_map(|(tick, started)| {
            let last = arrivals.iter().filter_map(|a| a[tick].1).max()?;
            Some(last.saturating_duration_since(*started).as_secs_f64() * 1000.0)
        })
        .collect();
    show(name, "temps pris au tick", spent);
    show(name, "dernier paquet reçu", last);
    println!(
        "{name}, reçus : {:.2} % ({received} sur {})",
        received as f64 * 100.0 / (players * ticks) as f64,
        players * ticks
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<usize>());
    let players = args.next().transpose()?.unwrap_or(1000).max(1);
    let bytes = args.next().transpose()?.unwrap_or(800);
    let ticks = args.next().transpose()?.unwrap_or(100).max(1);
    println!("{players} joueurs, {bytes} octets chacun, {ticks} ticks");
    let size = (players, bytes, ticks);
    // Chaque façon passe deux fois, en alternance : une machine qui change d'allure se voit.
    for _ in 0..2 {
        let mut one_by_one = NativeSocket::new(UdpSocket::bind("127.0.0.1:0")?)?;
        run("un par un", &mut one_by_one, &|| {}, size)?;
        let mut batches = BatchSocket::new(UdpSocket::bind("127.0.0.1:0")?)?;
        let outbox = batches.outbox();
        run("par lots", &mut batches, &|| outbox.flush(), size)?;
    }
    Ok(())
}
