//! Mesure de la 3D dans un vrai navigateur, sur la carte graphique de cette machine.
//!
//! ```text
//! cargo build --release -p server
//! cargo run --release -p se_build --bin sebuild -- --web --out target/toile
//! cargo run --release -p se_web --example mesure_navigateur
//! ```
//!
//! Ouvre Chrome (ou Edge) dans une fenêtre à part, avec un profil jetable, sur deux scènes : le
//! village de jour, puis la nuit avec des lampes et un feu. Environ une minute en tout. Le tableau
//! s'affiche et `target/mesure_navigateur.json` garde les chiffres. Options : `--seconds N` (20),
//! `--browser CHEMIN`, `--size LxH` (1920x1080), `--page DOSSIER` (target/toile),
//! `--browser-arg ARGUMENT` (répétable).

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const UDP_PORT: u16 = 5870;

struct Options {
    seconds: u32,
    browser: Option<PathBuf>,
    browser_args: Vec<String>,
    size: String,
    page: PathBuf,
}

/// Programme arrêté quoi qu'il arrive.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn options() -> Result<Options> {
    let mut o = Options {
        seconds: 20,
        browser: None,
        browser_args: Vec::new(),
        size: "1920x1080".into(),
        page: "target/toile".into(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args.next().ok_or(format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--seconds" => o.seconds = value.parse()?,
            "--browser" => o.browser = Some(value.into()),
            "--browser-arg" => o.browser_args.push(value),
            "--size" => o.size = value,
            "--page" => o.page = value.into(),
            _ => {
                return Err(format!(
                    "option « {arg} » inconnue ; options : --seconds, --browser, --browser-arg, --size, --page"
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
    places.extend(
        [
            "/usr/bin/google-chrome",
            "/usr/bin/chromium",
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        ]
        .map(PathBuf::from),
    );
    places
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| "ni Chrome ni Edge trouvé ; donner son chemin avec --browser".into())
}

fn night_scene() -> serde_json::Value {
    let cube = |name: &str, at: [f32; 3], scale: [f32; 3]| {
        serde_json::json!({ "components": {
            "Name": name,
            "Transform3d": { "translation": at, "scale": scale },
            "Model3d": { "model": "@cube", "tint": [0.6, 0.58, 0.55, 1.0] },
        }})
    };
    let mut entities = vec![
        cube("sol", [0.0, -0.5, 0.0], [120.0, 1.0, 120.0]),
        serde_json::json!({ "components": { "Name": "soleil", "DirectionalLight": {
            "direction": [-0.4, -0.7, -0.5], "intensity": 0.1, "ambient": [0.03, 0.03, 0.05] } } }),
        serde_json::json!({ "components": { "Name": "feu",
            "Transform3d": { "translation": [0.0, 0.0, -9.0] },
            "SmokeFire": { "power": 300.0, "on_ground": true, "light": true } } }),
    ];
    for i in 0..200 {
        let (x, z) = ((i % 20) as f32 * 5.0 - 47.5, (i / 20) as f32 * 6.0 - 45.0);
        let height = 1.0 + (i * 7 % 5) as f32;
        entities.push(cube("bloc", [x, height / 2.0, z], [1.5, height, 1.5]));
    }
    for i in 0..8 {
        entities.push(serde_json::json!({ "components": { "Name": "lampe",
            "Transform3d": { "translation": [i as f32 * 8.0 - 28.0, 4.0, -8.0 + (i % 2) as f32 * 6.0] },
            "PointLight": { "color": [1.0, 0.75, 0.45], "intensity": 8.0, "range": 14.0, "shadows": true } } }));
    }
    serde_json::json!({ "version": 2, "entities": entities })
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("wasm") => "application/wasm",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    }
}

/// Sert la page et les assets ; rend le corps d'un envoi à `/mesure`.
fn answer(mut stream: TcpStream, page: &Path, assets: &Path) -> Result<Option<String>> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let target = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<u64>()?.min(100_000);
        }
    }
    let path = target.split('?').next().unwrap_or("/");
    if path == "/mesure" {
        let mut body = String::new();
        reader.take(length).read_to_string(&mut body)?;
        stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")?;
        return Ok(Some(body));
    }
    let file = match path.strip_prefix("/assets/") {
        Some(rest) => assets.join(rest),
        None if path == "/" => page.join("index.html"),
        None => page.join(path.trim_start_matches('/')),
    };
    let found = (!path.contains(".."))
        .then(|| std::fs::read(&file).ok())
        .flatten();
    let (status, body) = match found {
        Some(body) => ("200 OK", body),
        None => ("404 Not Found", Vec::new()),
    };
    let kind = mime(&file);
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(&body)?;
    Ok(None)
}

fn start_server(config: &Path) -> Result<Running> {
    let name = format!("server{}", std::env::consts::EXE_SUFFIX);
    let program = ["target/release", "target/debug"]
        .iter()
        .map(|dir| Path::new(dir).join(&name))
        .find(|p| p.is_file())
        .ok_or("serveur introuvable ; lancer d'abord « cargo build --release -p server »")?;
    let mut child = Command::new(program)
        .args(["--headless", "--no-database", "--config"])
        .arg(config)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::sleep(Duration::from_secs(3));
    if let Some(status) = child.try_wait()? {
        return Err(
            format!("le serveur s'est arrêté ({status}) ; port {UDP_PORT} déjà pris ?").into(),
        );
    }
    Ok(Running(child))
}

fn main() -> Result<()> {
    let o = options()?;
    if !o.page.join("index.html").is_file() {
        return Err(format!(
            "page introuvable dans « {} » ; lancer d'abord « cargo run --release -p se_build --bin sebuild -- --web --out target/toile »",
            o.page.display()
        )
        .into());
    }
    let browser = o.browser.clone().map_or_else(find_browser, Ok)?;
    let assets = std::env::current_dir()?.join("assets");
    let work = std::env::temp_dir().join(format!("se-mesure-{}", std::process::id()));
    std::fs::create_dir_all(&work)?;
    let night = work.join("nuit.sescene");
    std::fs::write(&night, night_scene().to_string())?;
    let scenes = [
        ("village de jour", assets.join("scenes/monde3d.sescene")),
        ("nuit, 8 lampes et un feu", night),
    ];
    let mut results = Vec::new();
    let mut table =
        String::from("scène | 1re image | carte prête | images/s | médiane | 99 % | calcul\n");
    for (label, scene) in &scenes {
        let run = measure(&o, &browser, &assets, &work, scene);
        let mut result = match run {
            Ok(result) => result,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&work);
                return Err(format!("{label} : {e}").into());
            }
        };
        let ms = |key: &str| result["bench"][key].as_f64().unwrap_or(f64::NAN);
        writeln!(
            table,
            "{label} | {:.0} ms | {:.0} ms | {:.0} | {:.2} ms | {:.2} ms | {:.2} ms",
            ms("first_image_ms"),
            ms("complete_ms"),
            ms("fps"),
            ms("median_ms"),
            ms("p99_ms"),
            ms("cpu_ms"),
        )?;
        result["scene"] = (*label).into();
        results.push(result);
    }
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all("target")?;
    std::fs::write(
        "target/mesure_navigateur.json",
        serde_json::to_string_pretty(&results)?,
    )?;
    println!("{table}\nDétail : target/mesure_navigateur.json");
    Ok(())
}

fn measure(
    o: &Options,
    browser: &Path,
    assets: &Path,
    work: &Path,
    scene: &Path,
) -> Result<serde_json::Value> {
    let config = work.join("mesure.seserver");
    let text = |p: &Path| p.display().to_string().replace('\\', "/");
    std::fs::write(
        &config,
        format!(
            "version = 1\nname = \"Mesure\"\nbind = \"127.0.0.1\"\nport = {UDP_PORT}\nslots = 4\n\
             scene = \"{}\"\nspawn = [0.0, -2.0]\nplayer_model = \"@cube\"\n\
             [web]\nwebsocket_port = {}\n",
            text(scene),
            UDP_PORT + 1
        ),
    )?;
    let _server = start_server(&config)?;
    let http = TcpListener::bind("127.0.0.1:0")?;
    let url = format!(
        "http://127.0.0.1:{}/?ws=ws://127.0.0.1:{}&ws_socket=1&name=Mesure&bench={}",
        http.local_addr()?.port(),
        UDP_PORT + 1,
        o.seconds
    );
    // Sans la limite de l'écran, sinon 60 images par seconde cacheraient la marge.
    let _browser = Running(
        Command::new(browser)
            .arg(format!("--user-data-dir={}", work.join("profil").display()))
            .args([
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-extensions",
                "--disable-features=Translate",
            ])
            .args(["--disable-frame-rate-limit", "--disable-gpu-vsync"])
            .arg(format!("--window-size={}", o.size.replace('x', ",")))
            .args(&o.browser_args)
            .arg(format!("--app={url}"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    );
    http.set_nonblocking(true)?;
    let limit = Duration::from_secs(u64::from(o.seconds) + 120);
    let start = Instant::now();
    while start.elapsed() < limit {
        match http.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false)?;
                // Une connexion ouverte d'avance puis fermée par le navigateur n'est pas une panne.
                if let Ok(Some(body)) = answer(stream, &o.page, assets) {
                    return Ok(serde_json::from_str(&body)?);
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    Err(format!(
        "pas de résultat après {} s : WebGPU désactivé ou page bloquée ?",
        limit.as_secs()
    )
    .into())
}
