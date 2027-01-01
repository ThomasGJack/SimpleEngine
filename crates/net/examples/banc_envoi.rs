//! Coût de l'envoi des paquets d'un tick : un par un, comme avant, ou par lots.
//!
//! `cargo run --release -p se_net --example banc_envoi -- [joueurs] [octets] [ticks]`

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use renet2_netcode::{NativeSocket, ServerSocket};
use se_net::outbox::BatchSocket;

/// Temps pris au tick (ms) pour chaque tick, du plus court au plus long.
fn run(
    socket: &mut dyn ServerSocket,
    flush: &dyn Fn(),
    to: &[SocketAddr],
    bytes: usize,
    ticks: usize,
) -> Vec<f64> {
    let packet = vec![7; bytes];
    let mut times: Vec<f64> = (0..ticks)
        .map(|_| {
            let started = Instant::now();
            for addr in to {
                let _ = socket.send(*addr, &packet);
            }
            flush();
            let spent = started.elapsed().as_secs_f64() * 1000.0;
            std::thread::sleep(Duration::from_millis(20));
            spent
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times
}

fn show(name: &str, times: &[f64]) {
    println!(
        "{name} : médiane {:.3} ms, 99 % {:.3} ms, pire {:.3} ms",
        times[times.len() / 2],
        times[times.len() * 99 / 100],
        times[times.len() - 1]
    );
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<usize>());
    let players = args.next().transpose()?.unwrap_or(1000);
    let bytes = args.next().transpose()?.unwrap_or(800);
    let ticks = args.next().transpose()?.unwrap_or(200).max(1);
    println!("{players} joueurs, {bytes} octets chacun, {ticks} ticks");

    let receivers: Vec<UdpSocket> = (0..players)
        .map(|_| {
            let socket = UdpSocket::bind("127.0.0.1:0")?;
            socket.set_nonblocking(true)?;
            Ok(socket)
        })
        .collect::<std::io::Result<_>>()?;
    let to: Vec<SocketAddr> = receivers
        .iter()
        .map(UdpSocket::local_addr)
        .collect::<std::io::Result<_>>()?;
    let received = || {
        let mut buffer = [0; 2048];
        let mut count = 0;
        for socket in &receivers {
            while socket.recv_from(&mut buffer).is_ok() {
                count += 1;
            }
        }
        count
    };

    // Chaque façon passe deux fois, en alternance : une machine qui change d'allure se voit.
    for _ in 0..2 {
        let mut one_by_one = NativeSocket::new(UdpSocket::bind("127.0.0.1:0")?)?;
        show(
            "un par un",
            &run(&mut one_by_one, &|| {}, &to, bytes, ticks),
        );
        println!("  reçus : {} sur {}", received(), players * ticks);
        let mut batches = BatchSocket::new(UdpSocket::bind("127.0.0.1:0")?)?;
        let outbox = batches.outbox();
        show(
            "par lots",
            &run(&mut batches, &|| outbox.flush(), &to, bytes, ticks),
        );
        drop(batches);
        println!("  reçus : {} sur {}", received(), players * ticks);
    }
    Ok(())
}
