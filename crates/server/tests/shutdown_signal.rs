//! Audit de fiabilité : SIGTERM (`docker stop`, `systemctl stop`) arrête le serveur
//! proprement, avec l'instantané du monde relu par `--restore`.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn free_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[test]
fn sigterm_saves_world_snapshot_then_exits() {
    let dir = std::env::temp_dir().join(format!("se-sigterm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let save = dir.join("save");
    let mut child = Command::new(env!("CARGO_BIN_EXE_server"))
        .current_dir(&dir)
        .env_remove("SE_DATABASE_URL")
        .args(["--headless", "--no-admin-web", "--port"])
        .arg(free_port().to_string())
        .arg("--save-dir")
        .arg(&save)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    // « serveur prêt » : l'écoute des signaux est installée, quelle que soit la charge de la machine.
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut out = String::new();
    while !out.contains("serveur prêt") {
        let read = stdout.read_line(&mut out).unwrap();
        assert!(read > 0, "le serveur s'est arrêté avant d'être prêt\n{out}");
    }
    let killed = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "le serveur ne s'arrête pas après SIGTERM"
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    stdout.read_to_string(&mut out).unwrap();
    assert!(status.success(), "code {status:?}\n{out}");
    assert!(out.contains("arrêt demandé par le système"), "{out}");
    assert!(
        save.join(se_net::WORLD_SAVE_FILE).exists(),
        "instantané absent après SIGTERM\n{out}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
