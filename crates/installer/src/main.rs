//! `simpleengine-setup` — installeur, hub de mises à jour et empaqueteur de SimpleEngine.
//!
//! ```text
//! simpleengine-setup                         accueil, ou installation s'il n'y a rien d'installé
//! simpleengine-setup --versions              page des versions (mettre à jour, réparer, désinstaller)
//! simpleengine-setup --one-shortcut          ramène les raccourcis d'avant la 0.2.2 à un seul
//! simpleengine-setup --silent [--dir D] [--components server,examples] [--no-shortcuts]
//! simpleengine-setup --uninstall [--silent] [--dir D]
//! simpleengine-setup --verify [--dir D]
//! simpleengine-setup --info [--dir D]
//! simpleengine-setup --open projet.seproj    ouvre un projet dans l'éditeur installé
//! simpleengine-setup --pack dist/SimpleEngine --version 0.1.0 [--target windows-x64] [--out dist]
//! simpleengine-setup --screenshot hub capture.png [--scale 2]
//! ```
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result, bail};
use installer::install::{self, InstallRequest};
use installer::payload::Payload;
use installer::state::{InstallState, SystemOptions, default_root, detect_root, human_size};
use installer::ui::model::Confirm;
use installer::{pack, system, ui};

#[derive(Default)]
struct Args {
    silent: bool,
    uninstall: bool,
    verify: bool,
    info: bool,
    versions: bool,
    one_shortcut: bool,
    no_shortcuts: bool,
    dir: Option<PathBuf>,
    components: Option<Vec<String>>,
    open: Option<PathBuf>,
    pack: Option<PathBuf>,
    version: Option<String>,
    target: Option<String>,
    out: Option<PathBuf>,
    screenshot: Option<(String, PathBuf)>,
    scale: f32,
}

fn parse() -> Result<Args> {
    let mut a = Args {
        scale: 2.0,
        ..Args::default()
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = |name: &str| {
            it.next()
                .with_context(|| format!("{name} attend une valeur"))
        };
        match arg.as_str() {
            "--silent" | "/S" => a.silent = true,
            "--uninstall" => a.uninstall = true,
            "--verify" => a.verify = true,
            "--info" => a.info = true,
            "--versions" => a.versions = true,
            se_starter::ONE_SHORTCUT_ARG => a.one_shortcut = true,
            "--no-shortcuts" => a.no_shortcuts = true,
            "--dir" => a.dir = Some(val("--dir")?.into()),
            "--components" => {
                a.components = Some(
                    val("--components")?
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect(),
                )
            }
            "--open" => a.open = Some(val("--open")?.into()),
            "--pack" => a.pack = Some(val("--pack")?.into()),
            "--version" => a.version = Some(val("--version")?),
            "--target" => a.target = Some(val("--target")?),
            "--out" => a.out = Some(val("--out")?.into()),
            "--scale" => {
                a.scale = val("--scale")?
                    .parse()
                    .context("--scale attend un nombre")?
            }
            "--screenshot" => {
                let screen = val("--screenshot")?;
                let out = val("--screenshot")?;
                a.screenshot = Some((screen, out.into()));
            }
            "-h" | "--help" => {
                println!("{}", include_str!("help.txt"));
                std::process::exit(0);
            }
            other => bail!(
                "option « {other} » inconnue ; options : --silent, --uninstall, --verify, --info, --versions, \
                 --one-shortcut, \
                 --dir, --components, --no-shortcuts, --open, --pack, --version, --target, --out, \
                 --screenshot, --scale, --help"
            ),
        }
    }
    Ok(a)
}

fn main() {
    if let Err(e) = real_main() {
        let text = format!("SimpleEngine Setup : {e:#}");
        eprintln!("{text}");
        // En mode fenêtre (Windows), la console n'existe pas : on garde une trace.
        let log = std::env::temp_dir().join("simpleengine-setup.log");
        let _ = std::fs::write(log, &text);
        std::process::exit(1);
    }
}

fn real_main() -> Result<()> {
    let args = parse()?;
    let exe = std::env::current_exe().context("chemin de l'exécutable introuvable")?;
    let root = args.dir.clone().unwrap_or_else(detect_root);

    if let Some((screen, out)) = &args.screenshot {
        return screenshot(screen, out, args.scale);
    }
    if let Some(dist) = &args.pack {
        let version = args
            .version
            .clone()
            .context("--pack attend aussi --version (ex. --version 0.1.0)")?;
        let out = pack::pack(&pack::PackRequest {
            dist: dist.clone(),
            version,
            target: args
                .target
                .clone()
                .unwrap_or_else(|| installer::current_target().into()),
            out_dir: args.out.clone().unwrap_or_else(|| PathBuf::from("dist")),
            setup_exe: exe,
        })?;
        println!(
            "{} fichiers, {} : {}\ninstalleur : {}",
            out.manifest.files.len(),
            human_size(out.manifest.size_of(&out.manifest.default_components())),
            out.zip.display(),
            out.setup.display()
        );
        return Ok(());
    }
    if let Some(project) = &args.open {
        // Double-clic sur un `.seproj` : sans console, l'erreur se lit dans la fenêtre du hub, d'où
        // l'on peut installer la bonne version ou réparer.
        let state = InstallState::load(&root)?.context("SimpleEngine n'est pas installé")?;
        return match system::launch_project(&root, &state, project) {
            Ok(_) => Ok(()),
            Err(e) => {
                eprintln!("SimpleEngine Setup : {e}");
                let message = Confirm::message("Projet impossible à ouvrir", e.to_string());
                Ok(ui::app::run(exe, Some(root), Some(message), false)?)
            }
        };
    }
    if args.one_shortcut {
        system::keep_one_shortcut(&root)?;
        return Ok(());
    }
    if args.info {
        return info(&exe, &root);
    }
    if args.verify {
        let state = InstallState::load(&root)?
            .with_context(|| format!("aucune installation dans {}", root.display()))?;
        let cur = state.current.clone().context("aucune version courante")?;
        let bad = install::verify(&root, &cur)?;
        if bad.is_empty() {
            println!("{cur} : tous les fichiers sont intacts");
            return Ok(());
        }
        bail!(
            "{cur} : {} fichier(s) abîmé(s) : {}",
            bad.len(),
            bad.join(", ")
        );
    }
    if args.uninstall && args.silent {
        ui::app::uninstall_everything(&root, &exe)?;
        println!("SimpleEngine désinstallé de {}", root.display());
        return Ok(());
    }
    if args.silent {
        return silent_install(&exe, &args);
    }
    let ask = args.uninstall.then(ui::app::uninstall_confirm);
    ui::app::run(exe, args.dir, ask, args.versions)?;
    Ok(())
}

fn silent_install(exe: &std::path::Path, args: &Args) -> Result<()> {
    let mut payload = Payload::from_exe(exe)?;
    let root = args.dir.clone().unwrap_or_else(default_root);
    let components = args
        .components
        .clone()
        .map(|mut c| {
            c.extend(
                payload
                    .manifest
                    .components
                    .iter()
                    .filter(|k| k.required)
                    .map(|k| k.id.clone()),
            );
            c
        })
        .unwrap_or_else(|| payload.manifest.default_components());
    let req = InstallRequest {
        root: root.clone(),
        components,
        make_current: true,
    };
    let never = AtomicBool::new(false);
    let report = install::install(&mut payload, &req, &mut |_| {}, &never)?;
    pack::copy_program(exe, &root.join(installer::setup_exe_name()))?;
    let mut state = report.state;
    state.system = if args.no_shortcuts {
        SystemOptions {
            desktop_shortcut: false,
            start_menu: false,
            file_association: false,
        }
    } else {
        SystemOptions::default()
    };
    state.one_shortcut = true;
    state.save(&root)?;
    system::integrate(&root, &state)?;
    println!(
        "SimpleEngine {} installé dans {} ({} fichiers, {})",
        report.version,
        root.display(),
        report.files,
        human_size(report.bytes)
    );
    Ok(())
}

fn info(exe: &std::path::Path, root: &std::path::Path) -> Result<()> {
    println!(
        "SimpleEngine Setup {} (made by SimpleGames)",
        installer::SETUP_VERSION
    );
    match Payload::from_exe(exe) {
        Ok(p) => {
            let m = &p.manifest;
            println!(
                "charge utile : SimpleEngine {} ({}), {} fichiers",
                m.engine_version,
                m.target,
                m.files.len()
            );
            for c in &m.components {
                let tag = if c.required { " (obligatoire)" } else { "" };
                println!(
                    "  - {} « {} » : {}{tag}",
                    c.id,
                    c.name,
                    human_size(m.size_of(std::slice::from_ref(&c.id)))
                );
            }
        }
        Err(_) => println!("charge utile : aucune (hub seul)"),
    }
    match InstallState::load(root)? {
        Some(s) => {
            println!("installation : {}", root.display());
            for v in &s.versions {
                let cur = if s.current.as_deref() == Some(v.version.as_str()) {
                    " (courante)"
                } else {
                    ""
                };
                println!("  - {}{cur} : {}", v.version, human_size(v.size));
            }
        }
        None => println!("installation : aucune dans {}", root.display()),
    }
    Ok(())
}

fn screenshot(screen: &str, out: &std::path::Path, scale: f32) -> Result<()> {
    let model = ui::demo::model(screen).with_context(|| {
        format!(
            "écran « {screen} » inconnu ; écrans : {}",
            ui::demo::SCREENS.join(", ")
        )
    })?;
    let fonts = ui::paint::Fonts::load()?;
    let slides = ui::screens::Slides::load()?;
    let (w, h, rgba) = ui::screens::render_rgba(
        &model,
        &fonts,
        &slides,
        scale,
        ui::screens::Pointer::default(),
    )?;
    let img = image::RgbaImage::from_raw(w, h, rgba).context("image de capture invalide")?;
    img.save(out)
        .with_context(|| format!("écriture de {}", out.display()))?;
    println!("{}", out.display());
    Ok(())
}
