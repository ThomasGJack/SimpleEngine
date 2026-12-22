//! `sebuild` — construit le dossier de distribution d'un jeu SimpleEngine.
//!
//! ```text
//! cargo run -p se_build --bin sebuild -- <projet.seproj> [options]
//!
//!   --out DOSSIER     sortie (défaut : dist/<exécutable>)
//!   --steam           runtime compilé avec Steamworks (+ steam_api64.dll)
//!   --platform NOM    windows | linux | macos | steamdeck (défaut : machine actuelle)
//!   --target CIBLE    cible Rust (ex. x86_64-pc-windows-msvc ; défaut : celle de la plateforme)
//!   --runtime FICHIER runtime déjà compilé (saute cargo build)
//!   --no-optimize     sans pipeline d'assets (tous les assets, archive deflate)
//!   --web             build navigateur (WebGPU, phase 38) : index.html + client wasm
//!   --sync-assets     ne construit rien : crée les fiches .semeta et répare les liens (phase 133)
//!   --server PARAMS   (avec --web) serveur par défaut de la page, ex. ws=ws://1.2.3.4:5001
//! ```

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use se_build::{BuildOptions, DistPlatform, ProjectFile, build};

const USAGE: &str = "usage : sebuild <projet.seproj> [--out DOSSIER] [--steam] \
                     [--platform windows|linux|macos|steamdeck] [--target CIBLE] [--runtime FICHIER] \
                     [--no-optimize] [--sync-assets] [--web [--server PARAMS]]";

fn main() -> Result<()> {
    let workspace = se_build::default_workspace();
    let mut project = None;
    let mut out = None;
    let mut steam = false;
    let mut target = None;
    let mut platform = None;
    let mut runtime = None;
    let mut optimize = true;
    let mut web = false;
    let mut sync = false;
    let mut server = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => {
                out = Some(PathBuf::from(
                    args.next().context("--out attend un dossier")?,
                ))
            }
            "--steam" => steam = true,
            "--no-optimize" => optimize = false,
            "--web" => web = true,
            "--sync-assets" => sync = true,
            "--server" => server = Some(args.next().context("--server attend des paramètres")?),
            "--platform" => {
                let name = args.next().context("--platform attend un nom")?;
                platform = Some(DistPlatform::from_name(&name).map_err(anyhow::Error::msg)?);
            }
            "--target" => target = Some(args.next().context("--target attend une cible")?),
            "--runtime" => {
                runtime = Some(PathBuf::from(
                    args.next().context("--runtime attend un fichier")?,
                ));
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            other if other.starts_with("--") => {
                bail!("option « {other} » inconnue ; {USAGE}")
            }
            path => project = Some(PathBuf::from(path)),
        }
    }
    if web {
        let out = out.unwrap_or_else(|| PathBuf::from("dist/web"));
        let report = se_build::build_web(&se_build::WebBuildOptions {
            project,
            out,
            workspace,
            wasm: None,
            default_server: server,
        })?;
        print!("{}", report.summary());
        return Ok(());
    }
    let Some(project) = project else {
        bail!("aucun fichier .seproj donné ; {USAGE}");
    };
    if sync {
        let dir = project.parent().map(PathBuf::from).unwrap_or_default();
        let assets = ProjectFile::load(&project)?.assets_dir(&dir);
        let report = se_assetpipe::plan_sync(&assets, false)?;
        report.plan.apply()?;
        println!("{}", report.summary());
        for link in se_assetpipe::ids::broken_links(&assets)? {
            println!("lien cassé : {} → « {} »", link.file, link.link);
        }
        return Ok(());
    }
    let out = match out {
        Some(out) => out,
        None => PathBuf::from("dist").join(ProjectFile::load(&project)?.executable_name()),
    };
    if runtime.is_none() {
        println!("compilation du runtime en release (quelques minutes la première fois)…");
    }
    let report = build(&BuildOptions {
        project,
        out,
        steam,
        target,
        platform,
        runtime,
        workspace,
        optimize,
    })?;
    print!("{}", report.summary());
    Ok(())
}
