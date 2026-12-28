//! `sebuild` — construit le dossier de distribution d'un jeu SimpleEngine.
//!
//! ```text
//! cargo run -p se_build --bin sebuild -- <projet.seproj> [options]
//!
//!   --out DOSSIER     sortie (défaut : dist/<exécutable>)
//!   --steam           runtime compilé avec Steamworks (+ steam_api64.dll)
//!   --platform NOM    windows | linux | macos | steamdeck (défaut : machine actuelle),
//!                     android : .apk signé (phase 147),
//!                     mobile : assets seuls, textures de téléphone (data.sepak, phase 134)
//!   --mobile-textures FORMAT  astc | etc2 (avec --platform mobile ; défaut : le projet)
//!   --target CIBLE    cible Rust (ex. x86_64-pc-windows-msvc ; défaut : celle de la plateforme)
//!   --runtime FICHIER runtime déjà compilé (saute cargo build)
//!   --no-optimize     sans pipeline d'assets (tous les assets, archive deflate)
//!   --web             build navigateur (WebGPU, phase 38) : index.html + client wasm
//!   --sync-assets     ne construit rien : crée les fiches .semeta et répare les liens (phase 133)
//!   --upgrade         met le projet à jour vers cette version du moteur (sauvegarde comprise)
//!   --dry-run         (avec --upgrade) montre ce qui changerait, sans rien écrire
//!   --rollback        rend le projet tel qu'avant la dernière mise à jour
//!   --force           (avec --rollback) même si des fichiers ont été retouchés depuis
//!   --server PARAMS   (avec --web) serveur par défaut de la page, ex. ws=ws://1.2.3.4:5001
//!   --cargo ARGS…     lance cargo avec ces arguments, sans chemin personnel dans le résultat
//!   --android-runtime DOSSIER  compile la bibliothèque Android livrée avec l'installeur
//!   --licences PROGRAMME FICHIER  écrit les licences des briques d'un programme livré :
//!                     editeur, jeu ou serveur (pour cette machine), ou demos
//!   --check FICHIER…  échoue si un exécutable contient un chemin personnel de cette machine
//! ```

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use se_build::android::{Abi, export_runtime};
use se_build::{
    BuildOptions, DistPlatform, PrivatePaths, Program, ProjectFile, build, third_party_text,
};

const USAGE: &str = "usage : sebuild <projet.seproj> [--out DOSSIER] [--steam] \
                     [--platform windows|linux|macos|steamdeck|android|mobile] [--mobile-textures astc|etc2] [--target CIBLE] [--runtime FICHIER] \
                     [--no-optimize] [--sync-assets] [--upgrade [--dry-run]] [--rollback [--force]] [--web [--server PARAMS]]\n        \
                     sebuild --cargo ARGUMENTS…\n        sebuild --android-runtime DOSSIER [--target CIBLE]\n        sebuild --licences editeur|jeu|serveur|demos|equipe FICHIER\n        sebuild --check FICHIER…";

fn main() -> Result<()> {
    let workspace = se_build::default_workspace();
    let mut first = std::env::args().skip(1);
    match first.next().as_deref() {
        Some("--cargo") => return run_cargo(&workspace, first.collect()),
        Some("--android-runtime") => return export_android_runtime(&workspace, first.collect()),
        Some("--licences") => return write_third_party(first.collect()),
        Some("--check") => return check_files(&workspace, first.collect()),
        _ => {}
    }
    let mut project = None;
    let mut out = None;
    let mut steam = false;
    let mut target = None;
    let mut platform = None;
    let mut runtime = None;
    let (mut mobile, mut mobile_textures) = (false, None);
    let mut optimize = true;
    let mut web = false;
    let mut sync = false;
    let (mut upgrade, mut dry_run, mut rollback, mut force) = (false, false, false, false);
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
            "--upgrade" => upgrade = true,
            "--dry-run" => dry_run = true,
            "--rollback" => rollback = true,
            "--force" => force = true,
            "--server" => server = Some(args.next().context("--server attend des paramètres")?),
            "--platform" => {
                let name = args.next().context("--platform attend un nom")?;
                if name == "mobile" {
                    mobile = true;
                } else {
                    platform = Some(
                        DistPlatform::from_name(&name)
                            .map_err(|e| anyhow::anyhow!("{e} ; ou mobile (assets seuls)"))?,
                    );
                }
            }
            "--mobile-textures" => {
                mobile_textures = Some(
                    args.next()
                        .context("--mobile-textures attend astc ou etc2")?,
                );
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
    if mobile_textures.is_some() && !mobile {
        bail!(
            "--mobile-textures va avec --platform mobile ; pour un .apk, régler \
             mobile_textures dans la section [pipeline] du .seproj"
        );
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
    if rollback {
        let (backup, ops) = se_build::upgrade::rollback(&project, force)?;
        se_build::upgrade::apply(&ops)?;
        println!(
            "{} fichier(s) rendus, projet revenu à la version {}",
            backup.files.len(),
            backup.from.as_deref().unwrap_or("d'avant la 0.2")
        );
        return Ok(());
    }
    if upgrade {
        return upgrade_project(&project, dry_run);
    }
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
    if mobile {
        let name = ProjectFile::load(&project)?.executable_name();
        let report = se_build::build_mobile(&se_build::MobileBuildOptions {
            project,
            out: out.unwrap_or_else(|| PathBuf::from("dist").join(format!("{name}-mobile"))),
            workspace,
            textures: mobile_textures,
        })?;
        print!("{}", report.summary());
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

/// `--cargo` : `cargo` avec les chemins de cette machine remplacés (scripts de distribution).
fn run_cargo(workspace: &std::path::Path, args: Vec<String>) -> Result<()> {
    if args.is_empty() {
        bail!("--cargo attend les arguments de cargo, ex. --cargo build --release -p client");
    }
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = std::process::Command::new(cargo);
    command.args(&args);
    PrivatePaths::of_this_machine(workspace).apply(&mut command, &[]);
    let status = command.status().context("lancement de cargo impossible")?;
    if !status.success() {
        bail!("cargo {} a échoué ({status})", args.join(" "));
    }
    Ok(())
}

/// `--android-runtime` : la bibliothèque Android que l'installeur livre à l'éditeur.
fn export_android_runtime(workspace: &std::path::Path, args: Vec<String>) -> Result<()> {
    let (out, target) = match args.as_slice() {
        [out] => (out, None),
        [out, option, target] if option == "--target" => (out, Some(target.as_str())),
        _ => bail!("usage : sebuild --android-runtime DOSSIER [--target CIBLE]"),
    };
    let abi = Abi::from_target(target)?;
    let library = export_runtime(workspace, abi, std::path::Path::new(out))?;
    println!("runtime Android : {}", library.display());
    Ok(())
}

/// `--licences` : les briques d'autres auteurs dans ce que nous publions nous-mêmes.
fn write_third_party(args: Vec<String>) -> Result<()> {
    let [program, file] = args.as_slice() else {
        bail!("usage : sebuild --licences editeur|jeu|serveur|demos|equipe FICHIER");
    };
    let program = match program.as_str() {
        "editeur" => Program::Editor(DistPlatform::current()),
        "jeu" => Program::Game {
            platform: DistPlatform::current(),
            steam: false,
        },
        "serveur" => Program::Server(DistPlatform::current()),
        "demos" => Program::Demos,
        "equipe" => Program::Team,
        other => {
            bail!("programme « {other} » inconnu ; acceptés : editeur, jeu, serveur, demos, equipe")
        }
    };
    std::fs::write(file, third_party_text(program)?)
        .with_context(|| format!("écriture de {file} impossible"))?;
    println!("licences : {file}");
    Ok(())
}

/// `--check` : relit des exécutables avant de les distribuer.
fn check_files(workspace: &std::path::Path, files: Vec<String>) -> Result<()> {
    if files.is_empty() {
        bail!("--check attend au moins un fichier");
    }
    let paths = PrivatePaths::of_this_machine(workspace);
    for file in &files {
        paths.check(std::path::Path::new(file))?;
        println!("{file} : aucun chemin personnel");
    }
    Ok(())
}

/// `--upgrade` : montre la mise à jour, puis l'écrit sauf avec `--dry-run`.
fn upgrade_project(project: &std::path::Path, dry_run: bool) -> anyhow::Result<()> {
    let plan = se_build::upgrade::plan(project)?;
    println!("{}", plan.summary());
    for file in &plan.files {
        println!("  {} : {}", file.path, file.changes.join(", "));
        for (line, before, after) in &file.preview {
            println!("    {line:>5} - {before}\n          + {after}");
        }
    }
    for fix in &plan.manual {
        println!("  à la main, {}:{} : {}", fix.path, fix.line, fix.message);
    }
    if plan.newer {
        bail!("mise à jour impossible");
    }
    if dry_run || plan.is_empty() {
        return Ok(());
    }
    let (backup, ops) = plan.ops()?;
    se_build::upgrade::apply(&ops)?;
    println!(
        "fait ; originaux dans {}/{} (retour arrière : --rollback)",
        se_build::upgrade::BACKUP_DIR,
        backup.name
    );
    Ok(())
}
