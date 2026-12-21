//! Audit de fiabilité : SIGTERM (`docker stop`, `systemctl stop`) arrête le serveur
//! proprement, avec l'instantané du monde relu par `--restore`.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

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
    // Laisse le serveur démarrer et installer son écoute des signaux.
    std::thread::sleep(Duration::from_secs(3));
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
    let out = std::io::read_to_string(child.stdout.take().unwrap()).unwrap();
    assert!(status.success(), "code {status:?}\n{out}");
    assert!(out.contains("arrêt demandé par le système"), "{out}");
    assert!(
        save.join(se_net::WORLD_SAVE_FILE).exists(),
        "instantané absent après SIGTERM\n{out}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
