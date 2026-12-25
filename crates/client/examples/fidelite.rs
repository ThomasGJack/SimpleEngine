//! Phase 192 : le moteur comparé à toutes ses références, en une commande.
//!
//! ```text
//! cargo run --release -p client --example fidelite -- [--full] [--subject lumiere]
//!     [--quality high,ultra] [--defect friction|lamp|sound] [--page docs/fidelite.md]
//!     [--json fichier] [--project dossier] [--accept sujet/ligne]
//! ```
//!
//! Le mode court (d'office) sert au travail de tous les jours, `--full` avant une version. Le
//! programme finit en erreur si une ligne est rouge. Les mesures de cette machine sont gardées
//! dans `perf/`.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use client::fidelity::{board, light_trial, machine};
use se_fidelity::{Defect, History, Mode, Options, Setup, check, history_file, page};

struct Args {
    options: Options,
    page: Option<PathBuf>,
    json: Option<PathBuf>,
    project: PathBuf,
    accept: Option<String>,
}

fn args(root: PathBuf) -> Result<Args> {
    let mut out = Args {
        options: Options::default(),
        page: None,
        json: None,
        project: root,
        accept: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        if arg == "--full" {
            out.options.mode = Mode::Full;
            continue;
        }
        let value = it
            .next()
            .with_context(|| format!("{arg} attend une valeur, ou est inconnu"))?;
        match arg.as_str() {
            "--subject" => out.options.subject = Some(value),
            "--quality" => {
                out.options.qualities = value.split(',').map(str::to_owned).collect();
            }
            "--defect" => {
                out.options.defect = Some(Defect::parse(&value).map_err(anyhow::Error::msg)?);
            }
            "--page" => out.page = Some(value.into()),
            "--json" => out.json = Some(value.into()),
            "--project" => out.project = value.into(),
            "--accept" => out.accept = Some(value),
            _ => bail!(
                "option « {arg} » inconnue ; options : --full, --subject, --quality, --defect, --page, --json, --project, --accept"
            ),
        }
    }
    Ok(out)
}

fn main() -> Result<()> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let assets = root.join("assets");
    let args = args(root)?;
    if let Some(line) = &args.accept {
        let file = history_file(&args.project);
        let mut history = History::load(&file, "")?;
        if !history.accept(line) {
            bail!(
                "ligne « {line} » sans mesure passée dans {}",
                file.display()
            );
        }
        history.save(&file)?;
        println!("écart accepté : écrire la raison dans docs/decisions.md");
        return Ok(());
    }
    let setup = Setup {
        board: board(&assets, &args.project, light_trial())?,
        assets,
        machine: machine(),
    };
    let done = check(setup, &args.project, &args.options, |step| {
        eprintln!("  {step}");
    })?;
    let report = &done.report;
    for subject in &report.subjects {
        println!("{:<28} {}", subject.title, subject.sentence);
    }
    for row in report.red() {
        println!("\nROUGE {} : {}", row.id, row.complaint());
        println!("  cause probable : {}", row.cause());
    }
    println!(
        "\n{} ({:.0} s, {})",
        report.summary(),
        report.seconds,
        done.machine
    );
    if let Some(file) = &args.page {
        std::fs::write(file, page(report, &done.machine, &done.version))
            .with_context(|| file.display().to_string())?;
    }
    if let Some(file) = &args.json {
        std::fs::write(file, serde_json::to_string_pretty(report)?)
            .with_context(|| file.display().to_string())?;
    }
    if report.red().next().is_some() {
        bail!("au moins une ligne est rouge");
    }
    Ok(())
}
