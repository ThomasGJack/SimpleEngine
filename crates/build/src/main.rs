//! `sebuild` — construit le dossier de distribution d'un jeu SimpleEngine.
//!
//! ```text
//! cargo run -p se_build --bin sebuild -- <projet.seproj> [options]
//!
//!   --out DOSSIER     sortie (défaut : dist/<exécutable>)
//!   --steam           runtime compilé avec Steamworks (+ steam_api64.dll)
//!   --target CIBLE    cible Rust (ex. x86_64-pc-windows-msvc)
//!   --runtime FICHIER runtime déjà compilé (saute cargo build)
//!   --no-optimize     sans pipeline d'assets (tous les assets, archive deflate)
//! ```

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use se_build::{BuildOptions, ProjectFile, build};

const USAGE: &str = "usage : sebuild <projet.seproj> [--out DOSSIER] [--steam] \
                     [--target CIBLE] [--runtime FICHIER] [--no-optimize]";

fn main() -> Result<()> {
    let workspace = se_build::default_workspace();
    let mut project = None;
    let mut out = None;
    let mut steam = false;
    let mut target = None;
    let mut runtime = None;
    let mut optimize = true;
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
    let Some(project) = project else {
        bail!("aucun fichier .seproj donné ; {USAGE}");
    };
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
        runtime,
        workspace,
        optimize,
    })?;
    print!("{}", report.summary());
    Ok(())
}
