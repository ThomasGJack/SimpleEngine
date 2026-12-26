//! Mesure d'un jeu publié, dans un vrai navigateur, sur la carte graphique de cette machine.
//!
//! ```text
//! ./scripts/moteur-navigateur.sh
//! SE_PAGES=target/pages cargo test -p se_publish --features server --test dossiers
//! cargo run --release -p se_publish --example mesurer_jeu -- target/pages/plateforme-2d
//! ```
//!
//! Sert le dossier à 50 Mbit/s, l'ouvre dans Chrome ou Edge avec un profil jetable, clique sur
//! « Jouer », puis relève le temps du clic à la première image et la vitesse du jeu. Une deuxième
//! ouverture suit, avec les fichiers gardés par le navigateur. Options : `--seconds N` (15),
//! `--mbit N` (50), `--browser CHEMIN`, `--browser-arg ARGUMENT` (répétable).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Clique dès que la page est prête et envoie le temps qu'elle a elle-même mesuré.
const PROBE: &str = r#"
const tell = (text) => fetch("./mesure", { method: "POST", body: text });
const wait = () => {
  const problem = document.getElementById("probleme");
  if (!problem.hidden) tell("erreur " + problem.textContent);
  else if (document.documentElement.dataset.image) tell("image " + document.documentElement.dataset.image);
  else setTimeout(wait, 20);
};
setTimeout(() => { document.getElementById("jouer").click(); wait(); }, 500);
"#;

struct Options {
    page: PathBuf,
    seconds: u64,
    mbit: f64,
    browser: Option<PathBuf>,
    browser_args: Vec<String>,
}

/// Navigateur arrêté quoi qu'il arrive.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn options() -> Result<Options> {
    let mut args = std::env::args().skip(1);
    let mut o = Options {
        page: args.next().ok_or("dossier du jeu exporté attendu")?.into(),
        seconds: 15,
        mbit: 50.0,
        browser: None,
        browser_args: Vec::new(),
    };
    while let Some(arg) = args.next() {
        let value = args.next().ok_or(format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--seconds" => o.seconds = value.parse()?,
            "--mbit" => o.mbit = value.parse()?,
            "--browser" => o.browser = Some(value.into()),
            "--browser-arg" => o.browser_args.push(value),
            _ => {
                return Err(format!(
                    "option « {arg} » inconnue ; options : --seconds, --mbit, --browser, --browser-arg"
                )
                .into());
            }
        }
    }
    Ok(o)
}

/// Chrome d'abord, Edge ensuite.
fn find_browser() -> Result<PathBuf> {
    let mut places: Vec<PathBuf> = Vec::new();
    for key in ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"] {
        if let Some(root) = std::env::var_os(key) {
            places.push(Path::new(&root).join("Google/Chrome/Application/chrome.exe"));
            places.push(Path::new(&root).join("Microsoft/Edge/Application/msedge.exe"));
        }
    }
    places.extend(["/usr/bin/google-chrome", "/usr/bin/chromium"].map(PathBuf::from));
    places
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| "ni Chrome ni Edge trouvé ; donner son chemin avec --browser".into())
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") => "image/jpeg",
        _ => "application/octet-stream",
    }
}

/// Connexion de `rate` octets par seconde, partagée par tous les fichiers.
struct Line {
    free: Mutex<Instant>,
    rate: f64,
}

impl Line {
    fn send(&self, stream: &mut TcpStream, body: &[u8]) -> std::io::Result<()> {
        for part in body.chunks(16 * 1024) {
            let at = {
                let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
                *free = (*free).max(Instant::now())
                    + Duration::from_secs_f64(part.len() as f64 / self.rate);
                *free
            };
            std::thread::sleep(at.saturating_duration_since(Instant::now()));
            stream.write_all(part)?;
        }
        Ok(())
    }
}

fn answer(mut stream: TcpStream, page: &Path, line: &Line, heard: &Sender<String>) -> Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let target = first.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<u64>()?.min(10_000);
        }
    }
    let path = target
        .split('?')
        .next()
        .unwrap_or("/")
        .trim_start_matches('/');
    if path == "mesure" {
        let mut body = String::new();
        reader.take(length).read_to_string(&mut body)?;
        stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")?;
        heard.send(body)?;
        return Ok(());
    }
    let file = page.join(if path.is_empty() { "index.html" } else { path });
    let body = match path {
        "" => {
            let html = std::fs::read_to_string(&file)?;
            let probe = "<script type=\"module\" src=\"./mesure.js\"></script></body>";
            Some(html.replace("</body>", probe).into_bytes())
        }
        "mesure.js" => Some(PROBE.as_bytes().to_vec()),
        _ if path.contains("..") => None,
        _ => std::fs::read(&file).ok(),
    };
    let status = if body.is_some() {
        "200 OK"
    } else {
        "404 Not Found"
    };
    let body = body.unwrap_or_default();
    // Comme le service : le moteur et le jeu sont gardés par le navigateur.
    let keep = if path.is_empty() {
        "no-store"
    } else {
        "public, max-age=3600"
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: {keep}\r\nConnection: close\r\n\r\n",
        mime(&file),
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    line.send(&mut stream, &body)?;
    Ok(())
}

/// Vitesses écrites par le jeu dans la console de sa page (« 143.9 FPS — tick 41 »).
fn speeds(browser: &mut Child) -> Receiver<f64> {
    let (send, receive) = channel();
    if let Some(log) = browser.stderr.take() {
        std::thread::spawn(move || {
            for line in BufReader::new(log)
                .lines()
                .map_while(std::result::Result::ok)
            {
                let found = line
                    .split_once(" FPS")
                    .and_then(|(before, _)| before.rsplit(['"', ' ']).next())
                    .and_then(|n| n.parse().ok());
                if let Some(speed) = found
                    && send.send(speed).is_err()
                {
                    return;
                }
            }
        });
    }
    receive
}

fn main() -> Result<()> {
    let o = options()?;
    let program = o.browser.clone().map_or_else(find_browser, Ok)?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = format!("http://{}/", listener.local_addr()?);
    let (send, heard) = channel();
    let (page, line) = (
        o.page.clone(),
        Arc::new(Line {
            free: Mutex::new(Instant::now()),
            rate: o.mbit * 125_000.0,
        }),
    );
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (page, line, send) = (page.clone(), Arc::clone(&line), send.clone());
            // Une connexion coupée par le navigateur n'arrête pas la mesure.
            std::thread::spawn(move || {
                let _ = answer(stream, &page, &line, &send);
            });
        }
    });
    let profile = std::env::temp_dir().join(format!("se_mesurer_jeu_{}", std::process::id()));
    println!(
        "{} à {} Mbit/s, {}",
        o.page.display(),
        o.mbit,
        program.display()
    );
    let mut result = Ok(());
    for visit in ["première visite", "visite suivante"] {
        result = measure(&o, &program, &profile, &address, &heard, visit);
        if result.is_err() {
            break;
        }
    }
    // Le navigateur finit d'écrire son profil un instant après sa fermeture.
    std::thread::sleep(Duration::from_secs(1));
    let _ = std::fs::remove_dir_all(&profile);
    result
}

fn measure(
    o: &Options,
    program: &Path,
    profile: &Path,
    address: &str,
    heard: &Receiver<String>,
    visit: &str,
) -> Result<()> {
    let mut browser = Running(
        Command::new(program)
            .arg(format!("--user-data-dir={}", profile.display()))
            .args([
                "--no-first-run",
                "--no-default-browser-check",
                "--enable-logging=stderr",
            ])
            .args([
                "--autoplay-policy=no-user-gesture-required",
                "--window-size=1920,1080",
            ])
            .args(&o.browser_args)
            .arg(format!("--app={address}"))
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?,
    );
    let speeds = speeds(&mut browser.0);
    let told = heard
        .recv_timeout(Duration::from_secs(180))
        .map_err(|_| "aucune image au bout de 3 minutes")?;
    let Some(ms) = told.strip_prefix("image ") else {
        return Err(told.into());
    };
    std::thread::sleep(Duration::from_secs(o.seconds));
    let mut seen: Vec<f64> = speeds.try_iter().collect();
    // La première seconde prépare encore des images.
    seen.drain(..seen.len().min(1));
    seen.sort_by(f64::total_cmp);
    let speed = match (seen.first(), seen.get(seen.len() / 2)) {
        (Some(worst), Some(middle)) => format!("{middle:.0} FPS (pire seconde : {worst:.0})"),
        _ => "vitesse non relevée".to_owned(),
    };
    println!(
        "{visit} : première image {:.1} s après le clic, {speed}",
        ms.parse::<f64>()? / 1000.0
    );
    Ok(())
}
