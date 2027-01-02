//! Dossier de distribution : runtime release (sans éditeur ni MCP) + `.sepak` + fichiers
//! Steam, prêt à envoyer avec `steamcmd`.
//!
//! Phase 61 : une plateforme par build (`windows`, `linux`, `macos`, `steamdeck`, voir
//! [`crate::platforms`]) ; macOS reçoit un paquet `.app`, chaque plateforme son dépôt Steam.
//!
//! ```text
//! <sortie>/
//!   game/                 contenu du dépôt Steam (ce que reçoit le joueur)
//!     <Jeu>.exe
//!     data.sepak
//!     steam_api64.dll     (build avec Steam)
//!     dxcompiler.dll      (Windows : compile les shaders sous DirectX 12)
//!   steam/                scripts d'envoi (jamais distribués)
//!     app_build_<app>.vdf
//!     depot_build_<depot>.vdf
//!     upload.ps1
//!   build_report.txt
//! ```

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::BuildError;
use crate::android::{self, Abi, ApkContent, SigningKey};
use crate::licences::{Program, write_licences};
use crate::pak::{PakCompression, PakReport, write_pak_with};
use crate::platforms::{DistPlatform, finish_platform};
use crate::private_paths::PrivatePaths;
use crate::project::{ProjectFile, SteamSettings};
use crate::resources::{RESOURCES_DIR, TALK_DIR, stage_resources};
use se_assetpipe::{PipelineReport, TextureMode, TextureTarget};

/// Nom de l'archive dans le dossier du jeu (cherchée par le runtime à côté de l'exécutable).
pub const DIST_PAK_NAME: &str = "data.sepak";
/// Témoin d'un dossier créé par `sebuild` (seuls ces dossiers sont vidés automatiquement).
const DIST_MARKER: &str = ".sebuild";
/// Compilateur de shaders de Microsoft (DXC), livré à côté des exécutables Windows. Un PC sans
/// pilote Vulkan passe par DirectX 12 : celui que Windows fournit (FXC) refuse nos shaders.
pub const DXC_NAME: &str = "dxcompiler.dll";
/// Paquet Cargo du runtime.
pub const RUNTIME_PACKAGE: &str = "client";

/// Profil Cargo du runtime distribué (phase 103, `Cargo.toml` : LTO fin, une seule unité de
/// code, symboles retirés).
pub const DIST_PROFILE: &str = "dist";

/// Dossier des clés de signature Android, dans les données de l'utilisateur.
const SIGNING_KEYS: &str = "signatures-android";

/// Paramètres d'un build.
#[derive(Debug, Clone)]
pub struct BuildOptions {
    /// Fichier `.seproj`.
    pub project: PathBuf,
    /// Dossier de sortie (créé ; vidé seulement s'il vient d'un build précédent).
    pub out: PathBuf,
    /// Compile le runtime avec Steamworks.
    pub steam: bool,
    /// Cible Rust (ex. `x86_64-pc-windows-msvc`) ; `None` : celle de la plateforme, ou la
    /// machine actuelle.
    pub target: Option<String>,
    /// Phase 61 : plateforme visée ; `None` : déduite de la cible, sinon machine actuelle.
    pub platform: Option<DistPlatform>,
    /// Exécutable runtime déjà compilé (saute `cargo build`, utile pour les tests).
    pub runtime: Option<PathBuf>,
    /// Racine du workspace Cargo (pour compiler le runtime).
    pub workspace: PathBuf,
    /// Applique le pipeline d'assets (phase 60) : assets inutilisés exclus, atlas, textures
    /// KTX2, JSON compactés, archive en zstd. `false` : archive de tous les assets en
    /// deflate (comportement de la phase 16).
    pub optimize: bool,
}

/// Bilan d'un build.
#[derive(Debug, Clone)]
pub struct BuildReport {
    /// Projet construit.
    pub project: ProjectFile,
    /// Dossier `game/` (à envoyer sur Steam).
    pub game_dir: PathBuf,
    /// Exécutable du jeu (dans `<Jeu>.app` sur macOS).
    pub executable: PathBuf,
    /// Phase 103 : taille de l'exécutable, en octets.
    pub executable_bytes: u64,
    /// Phase 103 : taille totale du dossier `game/` (ce que le joueur télécharge), en octets.
    pub game_bytes: u64,
    /// Plateforme construite.
    pub platform: DistPlatform,
    /// Fichiers propres à la plateforme (`.desktop`, `Info.plist`, liste Steam Deck…).
    pub platform_files: Vec<PathBuf>,
    /// Phase 108 : `multijoueur.toml` (adresse rejointe par le jeu), pour un jeu en ligne.
    pub launch_file: Option<PathBuf>,
    /// Phase 108 : dossier `serveur/` prêt à lancer, `None` pour un jeu solo ou sans binaire
    /// de serveur disponible.
    pub server_dir: Option<PathBuf>,
    /// Archive écrite.
    pub pak: PakReport,
    /// Fichiers Steam générés (`steam/…`), vide sans section `[steam]`.
    pub steam_files: Vec<PathBuf>,
    /// Bilan du pipeline d'assets (`None` si désactivé).
    pub pipeline: Option<PipelineReport>,
    /// Phase 147 : dossier de la clé qui signe l'application, et `true` si elle vient d'être
    /// créée.
    pub signing_key: Option<(PathBuf, bool)>,
    /// Phase 86 : kit de mod exporté dans `game/modkit/` (`None` si les mods sont désactivés).
    pub modkit: Option<crate::mods::ModKitReport>,
    /// Jeu Windows construit sans [`DXC_NAME`] : il lui faut un pilote Vulkan.
    pub dxc_missing: bool,
}

impl BuildReport {
    /// Résumé lisible (aussi écrit dans `build_report.txt`).
    #[must_use]
    pub fn summary(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "{} {} — build terminé",
            self.project.name, self.project.game_version
        );
        let _ = writeln!(s, "plateforme : {}", self.platform.name());
        let _ = writeln!(s, "jeu : {}", self.game_dir.display());
        let _ = writeln!(
            s,
            "exécutable : {} ({} Ko)",
            self.executable.display(),
            self.executable_bytes.div_ceil(1024)
        );
        let _ = writeln!(
            s,
            "taille du jeu à télécharger : {} Ko",
            self.game_bytes.div_ceil(1024)
        );
        let _ = writeln!(
            s,
            "{DIST_PAK_NAME} : {} fichiers, {} Ko d'assets → {} Ko (empreinte {})",
            self.pak.files.len(),
            self.pak.raw_bytes.div_ceil(1024),
            self.pak.pak_bytes.div_ceil(1024),
            self.pak.hash
        );
        if let Some(p) = &self.pipeline {
            let _ = writeln!(s, "pipeline : {}", p.summary());
            for step in &p.steps {
                let _ = writeln!(s, "  - {step}");
            }
            for (file, reference) in &p.missing {
                let _ = writeln!(s, "  ! référence cassée dans {file} : « {reference} »");
            }
        }
        for f in &self.platform_files {
            let _ = writeln!(s, "{} : {}", self.platform.name(), f.display());
        }
        if let (Some(settings), Some(_)) = (&self.project.multiplayer, &self.launch_file) {
            let _ = writeln!(s, "en ligne : le jeu rejoint {}", settings.address);
            let _ = match &self.server_dir {
                Some(dir) => writeln!(s, "serveur : {}", dir.display()),
                None => writeln!(
                    s,
                    "serveur : non inclus, le compiler une fois puis refaire le build : cargo build --profile dist -p server"
                ),
            };
        }
        if self.dxc_missing {
            let _ = writeln!(
                s,
                "attention : {DXC_NAME} absente, le jeu demandera un pilote Vulkan ; lancer \
                 scripts\\dxc.ps1 puis refaire le build"
            );
        }
        if let Some(kit) = &self.modkit {
            let _ = writeln!(
                s,
                "kit de mod : {} ({} données, {} assets remplaçables, {} composants)",
                kit.dir.display(),
                kit.data.len(),
                kit.replaceable.len(),
                kit.components.len()
            );
        }
        if let Some((dir, created)) = &self.signing_key {
            let _ = writeln!(
                s,
                "application : {} (version {}), à installer avec « adb install -r » ou en \
                 ouvrant le fichier sur le téléphone",
                self.project.application_id(),
                self.project.version_code()
            );
            let _ = writeln!(
                s,
                "clé de signature{} : {} ; en garder une copie : sans elle, plus de mise à \
                 jour possible du jeu",
                if *created { " créée" } else { "" },
                dir.display()
            );
        }
        if self.platform == DistPlatform::Android {
            return s;
        }
        if self.steam_files.is_empty() {
            let _ = writeln!(s, "Steam : aucune section [steam] dans le projet");
        } else {
            for f in &self.steam_files {
                let _ = writeln!(s, "Steam : {}", f.display());
            }
        }
        s
    }
}

/// Racine du moteur : le dossier de version installé (`assets/`, `bin/`…) si l'exécutable en
/// cours en vient, sinon le workspace Cargo où `sebuild` et l'éditeur compilent le runtime.
#[must_use]
pub fn default_workspace() -> PathBuf {
    installed_root()
        .or_else(se_starter::engine_root)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Phase 108 : dossier de version de l'installeur (`bin/editor` → son parent), `None` depuis
/// le dépôt.
#[must_use]
pub fn installed_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let bin = exe.parent()?;
    let root = bin.parent()?;
    (bin.ends_with("bin") && root.join("assets").is_dir()).then(|| root.to_path_buf())
}

/// Phase 108 : runtime livré précompilé dans `bin/runtime/` d'une installation. Il permet de
/// construire un jeu pour la machine actuelle sans Rust ni terminal.
#[must_use]
pub fn bundled_runtime(root: &Path) -> Option<PathBuf> {
    let name = format!("{RUNTIME_PACKAGE}{}", std::env::consts::EXE_SUFFIX);
    Some(root.join("bin/runtime").join(name)).filter(|p| p.is_file())
}

fn project_dir(project: &Path) -> PathBuf {
    project
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// Lit un projet et donne son dossier d'assets.
pub(crate) fn load_project(path: &Path) -> Result<(ProjectFile, PathBuf), BuildError> {
    let mut project = ProjectFile::load(path)?;
    let assets_dir = project.assets_dir(&project_dir(path));
    // Phase 133 : la scène de départ a pu être déplacée depuis.
    if let Ok(scene) =
        se_core::asset_path(&assets_dir, &project.start_scene).strip_prefix(&assets_dir)
    {
        project.start_scene = scene.to_string_lossy().replace('\\', "/");
    }
    Ok((project, assets_dir))
}

/// Passe les assets dans le pipeline (dossier temporaire dans `out`) et écrit l'archive.
fn optimized_pak(
    project: &ProjectFile,
    assets_dir: &Path,
    out: &Path,
    pak_path: &Path,
    (target, compression): (TextureTarget, PakCompression),
) -> Result<(PakReport, PipelineReport), BuildError> {
    let staging = out.join(PIPELINE_STAGING);
    let result = run_pipeline(project, assets_dir, &staging, target).and_then(|report| {
        let pak = write_pak_with(project, &staging, pak_path, compression)?;
        Ok((pak, report))
    });
    let _ = std::fs::remove_dir_all(&staging);
    result
}

/// Assets d'un paquet sans exécutable : ressources embarquées comprises, optimisés pour
/// `target`, dans l'archive `pak_path`.
pub(crate) fn write_assets(
    project: &ProjectFile,
    assets_dir: &Path,
    workspace: &Path,
    out: &Path,
    pak_path: &Path,
    (target, compression): (TextureTarget, PakCompression),
) -> Result<(PakReport, PipelineReport), BuildError> {
    if project.resources.is_empty() {
        return optimized_pak(project, assets_dir, out, pak_path, (target, compression));
    }
    let staged = out.join(RESOURCES_STAGING);
    let result = stage_resources(project, assets_dir, &workspace.join("assets"), &staged)
        .and_then(|_| optimized_pak(project, &staged, out, pak_path, (target, compression)));
    let _ = std::fs::remove_dir_all(&staged);
    result
}

/// Phase 214 : archive d'un jeu joué dans une page, écrite dans `pak_path`. Les images y restent
/// en PNG : un téléphone ne lit pas les textures compressées des PC, et le fichier est plus léger.
///
/// # Errors
/// Projet invalide, scène de départ absente, écriture impossible.
pub fn pack_for_page(
    project: &Path,
    workspace: &Path,
    pak_path: &Path,
) -> Result<(ProjectFile, PakReport), BuildError> {
    let (mut file, assets) = load_project(project)?;
    file.pipeline.textures = "png".to_owned();
    let out = pak_path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(out).map_err(|e| BuildError::io(out, &e))?;
    let how = (TextureTarget::Pc, PakCompression::Smallest);
    let (report, _) = write_assets(&file, &assets, workspace, out, pak_path, how)?;
    Ok((file, report))
}

/// Construit le dossier de distribution.
///
/// # Errors
/// Projet invalide, compilation échouée, dossier de sortie non vide et inconnu, écriture
/// impossible.
pub fn build(options: &BuildOptions) -> Result<BuildReport, BuildError> {
    let (project, assets_dir) = load_project(&options.project)?;
    let project_dir = project_dir(&options.project);
    if options.steam && options.platform == Some(DistPlatform::Android) {
        return Err(BuildError::Project {
            path: options.project.display().to_string(),
            reason: "Steam ne distribue pas de jeu Android : construire sans Steam".to_owned(),
        });
    }
    if options.steam && project.steam.is_none() {
        return Err(BuildError::Project {
            path: options.project.display().to_string(),
            reason:
                "build Steam demandé mais aucune section [steam] (ex. « [steam] app_id = 480 »)"
                    .to_owned(),
        });
    }

    let platform = options
        .platform
        .or_else(|| {
            options
                .target
                .as_deref()
                .and_then(DistPlatform::from_target)
        })
        .unwrap_or_else(DistPlatform::current);
    if platform == DistPlatform::Android {
        return build_android(options, project, &assets_dir);
    }
    // Cible explicite, sinon celle de la plateforme quand elle n'est pas la machine actuelle.
    let target = options.target.clone().or_else(|| {
        let native = DistPlatform::current();
        let same = platform == native
            || (platform == DistPlatform::SteamDeck && native == DistPlatform::Linux);
        (!same).then(|| platform.default_target().to_owned())
    });
    let runtime = match &options.runtime {
        Some(path) => path.clone(),
        // Runtime de l'installation, pour la machine actuelle et sans Steam ; sinon compilé.
        None => match bundled_runtime(&options.workspace)
            .filter(|_| target.is_none() && !options.steam)
        {
            Some(path) => path,
            None => compile_runtime(options, target.as_deref())?,
        },
    };
    if !runtime.is_file() {
        return Err(BuildError::Missing {
            what: "exécutable du runtime".to_owned(),
            path: runtime.display().to_string(),
            hint: format!(
                "compiler d'abord « cargo build --profile {DIST_PROFILE} -p {RUNTIME_PACKAGE} --no-default-features »"
            ),
        });
    }

    // Le serveur livré avec un jeu en ligne a pu être compilé à la main (`cargo build`).
    if options.runtime.is_none()
        && project.multiplayer.is_some()
        && let Some(server) = crate::multiplayer::find_server(&runtime)
    {
        PrivatePaths::of_this_machine(&options.workspace).check(&server)?;
    }

    prepare_out_dir(&options.out)?;
    let game_dir = options.out.join("game");
    create_dir(&game_dir)?;

    let exe_ext = runtime
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let executable = game_dir.join(format!("{}{exe_ext}", project.executable_name()));
    copy(&runtime, &executable)?;

    let pak_path = game_dir.join(DIST_PAK_NAME);
    let (assets_dir, pak, pipeline) = write_game_pak(options, &project, assets_dir, &pak_path)?;

    // Phase 86 : kit de mod à côté du .sepak (le .sepak lui-même ne change pas).
    let modkit = if project.mods.enabled {
        Some(crate::mods::export_modkit(
            &project,
            &assets_dir,
            &game_dir.join(crate::mods::MODKIT_DIR),
        )?)
    } else {
        None
    };
    let _ = std::fs::remove_dir_all(options.out.join(RESOURCES_STAGING));
    if options.steam {
        copy_steam_runtime_lib(&runtime, &game_dir)?;
    }
    let dxc_missing = platform == DistPlatform::Windows
        && match find_dxc(&runtime, &options.workspace) {
            Some(dxc) => copy(&dxc, &game_dir.join(DXC_NAME)).map(|()| false)?,
            None => true,
        };
    let (executable, platform_files) = finish_platform(
        platform,
        &project,
        &game_dir,
        &executable,
        &pak_path,
        &options.workspace,
    )?;
    let program = Program::Game {
        platform,
        steam: options.steam,
    };
    write_licences(&project_dir, &game_dir, program)?;
    if platform == DistPlatform::MacOs
        && let Some(contents) = executable.parent().and_then(Path::parent)
    {
        // Le paquet `.app` circule souvent sans son dossier.
        write_licences(&project_dir, &contents.join("Resources"), program)?;
    }
    // Phase 108 : le jeu en ligne rejoint son serveur, livré à côté.
    let (launch_file, server_dir) = match &project.multiplayer {
        Some(settings) => {
            let beside = executable.parent().unwrap_or(&game_dir);
            let source = project.assets_dir(&project_dir);
            crate::multiplayer::write_multiplayer(
                &project.name,
                settings,
                &source,
                &runtime,
                beside,
                &options.out,
            )?
        }
        None => (None, None),
    };
    if let Some(dir) = &server_dir {
        write_licences(&project_dir, dir, Program::Server(platform))?;
    }
    let steam_files = match project.steam {
        Some(steam) => write_steam_scripts(&project, steam, platform, &options.out)?,
        None => Vec::new(),
    };

    let executable_bytes = std::fs::metadata(&executable)
        .map_err(|e| BuildError::io(&executable, &e))?
        .len();
    let game_bytes = dir_size(&game_dir);
    let report = BuildReport {
        project,
        game_dir,
        executable,
        executable_bytes,
        game_bytes,
        platform,
        platform_files,
        launch_file,
        server_dir,
        pak,
        steam_files,
        pipeline,
        modkit,
        signing_key: None,
        dxc_missing,
    };
    write_report(&options.out, &report)?;
    Ok(report)
}

/// Réunit assets et ressources, les optimise et écrit l'archive. Renvoie le dossier d'assets
/// complet (dans [`RESOURCES_STAGING`] si le jeu a des ressources : à effacer après usage).
fn write_game_pak(
    options: &BuildOptions,
    project: &ProjectFile,
    assets_dir: PathBuf,
    pak_path: &Path,
) -> Result<(PathBuf, PakReport, Option<PipelineReport>), BuildError> {
    // Phase 69 : ressources (et leurs cerveaux) + modèles de dialogue embarqués.
    let resource_staging = options.out.join(RESOURCES_STAGING);
    let assets_dir = if project.resources.is_empty() {
        assets_dir
    } else {
        stage_resources(
            project,
            &assets_dir,
            &options.workspace.join("assets"),
            &resource_staging,
        )?;
        resource_staging.clone()
    };
    let (pak, pipeline) = if options.optimize {
        let target = if options.platform == Some(DistPlatform::Android) {
            crate::mobile::texture_target(&project.pipeline.mobile_textures).map_err(|reason| {
                BuildError::Project {
                    path: options.project.display().to_string(),
                    reason,
                }
            })?
        } else {
            TextureTarget::Pc
        };
        let (pak, report) = optimized_pak(
            project,
            &assets_dir,
            &options.out,
            pak_path,
            (target, PakCompression::Zstd),
        )?;
        (pak, Some(report))
    } else {
        (
            write_pak_with(project, &assets_dir, pak_path, PakCompression::Deflate)?,
            None,
        )
    };
    Ok((assets_dir, pak, pipeline))
}

/// L'adresse `hôte:port` désigne la machine qui la lit.
fn is_this_machine(address: &str) -> bool {
    let host = address.rsplit_once(':').map_or(address, |(host, _)| host);
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

/// Phase 147 : `game/<Jeu>.apk`, signé.
fn build_android(
    options: &BuildOptions,
    project: ProjectFile,
    assets_dir: &Path,
) -> Result<BuildReport, BuildError> {
    // Sur un téléphone, 127.0.0.1 est le téléphone : le jeu n'aurait rien à rejoindre.
    if let Some(m) = project.multiplayer.as_ref().filter(|m| !m.opens_alone())
        && is_this_machine(&m.address)
    {
        return Err(BuildError::Project {
            path: options.project.display().to_string(),
            reason: format!(
                "[multiplayer] address = « {} » désigne le téléphone lui-même : donner l'adresse \
                 du serveur (réseau local, ex. 192.168.1.20:5000, ou nom.de.domaine:port), ou un \
                 mode solo (menu = true)",
                m.address
            ),
        });
    }
    let abi = Abi::from_target(options.target.as_deref())?;
    let icon = android::icon(&project, assets_dir, &options.workspace)?;
    let runtime = match &options.runtime {
        Some(path) => path.clone(),
        None => android::runtime(&options.workspace, abi)?,
    };
    prepare_out_dir(&options.out)?;
    let game_dir = options.out.join("game");
    create_dir(&game_dir)?;
    let pak_path = options.out.join(DIST_PAK_NAME);
    let (_, pak, pipeline) =
        write_game_pak(options, &project, assets_dir.to_path_buf(), &pak_path)?;
    let _ = std::fs::remove_dir_all(options.out.join(RESOURCES_STAGING));
    let store = se_platform::paths::user_data_dir(SIGNING_KEYS);
    let key = SigningKey::load_or_create(&store, &project.application_id())?;
    let apk = game_dir.join(format!("{}.apk", project.executable_name()));
    let content = ApkContent {
        project: &project,
        runtime: (&runtime, abi),
        pak: &pak_path,
        pak_hash: &pak.hash,
        icon: &icon,
        licences: &crate::licences_text(
            &project_dir(&options.project),
            Program::Game {
                platform: DistPlatform::Android,
                steam: false,
            },
        )?,
    };
    android::write_apk(&content, &key, &apk)?;
    // L'archive est dans l'APK.
    std::fs::remove_file(&pak_path).map_err(|e| BuildError::io(&pak_path, &e))?;
    let apk_bytes = dir_size(&game_dir);
    let report = BuildReport {
        project,
        game_dir,
        executable: apk,
        executable_bytes: apk_bytes,
        game_bytes: apk_bytes,
        platform: DistPlatform::Android,
        platform_files: Vec::new(),
        launch_file: None,
        server_dir: None,
        pak,
        steam_files: Vec::new(),
        pipeline,
        modkit: None,
        signing_key: Some((key.dir, key.created)),
        dxc_missing: false,
    };
    write_report(&options.out, &report)?;
    Ok(report)
}

fn write_report(out: &Path, report: &BuildReport) -> Result<(), BuildError> {
    let path = out.join("build_report.txt");
    std::fs::write(&path, report.summary()).map_err(|e| BuildError::io(&path, &e))
}

/// Taille totale des fichiers d'un dossier (récursif), en octets ; les entrées illisibles
/// comptent pour zéro.
fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(t) if t.is_dir() => dir_size(&entry.path()),
            Ok(_) => entry.metadata().map_or(0, |m| m.len()),
            Err(_) => 0,
        })
        .sum()
}

/// Dossier temporaire (dans la sortie) où sont réunis assets et ressources embarquées.
pub const RESOURCES_STAGING: &str = ".ressources";

/// Dossier temporaire (dans la sortie) où le pipeline écrit la copie optimisée des assets.
pub const PIPELINE_STAGING: &str = ".assets-optimises";

/// Applique le pipeline d'assets du projet sur une copie de `assets_dir` écrite dans
/// `staging`, avec les textures de la machine `target`.
///
/// # Errors
/// Erreur du pipeline (racine introuvable, image illisible, référence cassée…).
pub fn run_pipeline(
    project: &ProjectFile,
    assets_dir: &Path,
    staging: &Path,
    target: TextureTarget,
) -> Result<PipelineReport, BuildError> {
    let settings = &project.pipeline;
    let mut roots = vec![project.start_scene.clone()];
    roots.extend(settings.keep.iter().cloned());
    // Phase 86 : données et assets ouverts aux mods toujours gardés, et laissés tels quels
    // (pas d'atlas ni de KTX2) pour qu'un mod puisse les remplacer par chemin.
    let mods = &project.mods;
    let moddable_assets = mods.enabled && !mods.replaceable.is_empty();
    if mods.enabled {
        for rel in crate::pak::list_files(assets_dir)? {
            if mods.is_patchable(&rel) || mods.is_replaceable(&rel) {
                roots.push(rel);
            }
        }
    }
    // Phase 69 : les ressources démarrées et les modèles de dialogue ne sont référencés par
    // aucune scène (les scripts les nomment) : toujours gardés.
    if !project.resources.is_empty() {
        for dir in [RESOURCES_DIR, TALK_DIR] {
            if assets_dir.join(dir).is_dir() {
                roots.push(dir.to_owned());
            }
        }
    }
    // Le serveur désigne les images par leur nom d'origine : le jeu les garde telles quelles.
    let online = project.multiplayer.as_ref();
    if let Some(settings) = online {
        roots.extend(crate::multiplayer::served_assets(settings, assets_dir)?);
    }
    let same_names = moddable_assets || online.is_some();
    let options = se_assetpipe::PipelineOptions {
        roots,
        strip_unused: settings.strip_unused,
        atlas: settings.atlas && !same_names,
        textures: if same_names {
            Ok(TextureMode::Png)
        } else {
            TextureMode::parse(&settings.textures)
        }
        .map_err(|e| BuildError::Project {
            path: project.name.clone(),
            reason: e.to_string(),
        })?,
        target,
        linear_filter: project.filter == "linear",
        minify_json: settings.minify_json,
        asset_compression: !same_names,
    };
    let stale = se_patine::files::refresh_all(assets_dir);
    let mut report =
        se_assetpipe::optimize(assets_dir, staging, &options).map_err(|e| BuildError::Pak {
            path: staging.display().to_string(),
            reason: format!("pipeline d'assets : {e}"),
        })?;
    report.steps.extend(stale);
    Ok(report)
}

/// Compile le runtime avec le profil `dist`, sans éditeur ni MCP (`--no-default-features`).
/// Sur Windows (MSVC), le CRT est lié statiquement : aucun « Visual C++ Redistributable »
/// n'est nécessaire sur le PC du joueur.
fn compile_runtime(options: &BuildOptions, target: Option<&str>) -> Result<PathBuf, BuildError> {
    if !options.workspace.join("Cargo.toml").is_file() {
        return Err(BuildError::Missing {
            what: "runtime du jeu".to_owned(),
            path: options.workspace.join("bin/runtime").display().to_string(),
            hint: "l'installation construit un jeu pour ce système, sans Steam (réparer \
                   l'installation depuis le hub si le fichier manque) ; une autre plateforme ou \
                   Steam demandent le code source du moteur et Rust"
                .to_owned(),
        });
    }
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut cmd = Command::new(cargo);
    cmd.current_dir(&options.workspace).args([
        "build",
        "--profile",
        DIST_PROFILE,
        "-p",
        RUNTIME_PACKAGE,
        "--no-default-features",
    ]);
    if options.steam {
        cmd.args(["--features", "steam"]);
    }
    let target = target.map(str::to_owned);
    if let Some(t) = &target {
        cmd.args(["--target", t]);
    }
    let msvc = target
        .as_deref()
        .map_or(cfg!(all(windows, target_env = "msvc")), |t| {
            t.contains("windows-msvc")
        });
    let linux = target
        .as_deref()
        .map_or(cfg!(target_os = "linux"), |t| t.contains("linux"));
    let macos = target
        .as_deref()
        .map_or(cfg!(target_os = "macos"), |t| t.contains("apple-darwin"));
    // Dossier séparé : changer RUSTFLAGS invaliderait le cache du build de développement.
    let dist_dir = options.workspace.join("target/dist");
    let mut flags: Vec<&str> = Vec::new();
    if msvc {
        flags.extend(["-C", "target-feature=+crt-static"]);
        cmd.env("CARGO_TARGET_DIR", &dist_dir);
    } else if linux && options.steam {
        // libsteam_api.so est cherchée à côté de l'exécutable (Windows le fait d'office).
        flags.extend(["-C", "link-arg=-Wl,-rpath,$ORIGIN"]);
        cmd.env("CARGO_TARGET_DIR", &dist_dir);
    } else if macos && options.steam {
        // Phase 61 : même chose sur macOS, à côté de l'exécutable dans `<Jeu>.app`.
        flags.extend(["-C", "link-arg=-Wl,-rpath,@executable_path"]);
        cmd.env("CARGO_TARGET_DIR", &dist_dir);
    }
    let private = PrivatePaths::of_this_machine(&options.workspace);
    private.apply(&mut cmd, &flags);
    // Sortie capturée : en MCP stdio, stdout est réservé au protocole.
    let output = cmd.output().map_err(|e| BuildError::Compile {
        reason: format!("lancement de cargo impossible : {e}"),
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let lines: Vec<&str> = stderr.lines().collect();
        let tail = lines[lines.len().saturating_sub(30)..].join("\n");
        return Err(BuildError::Compile {
            reason: format!("cargo build a échoué ({}) :\n{tail}", output.status),
        });
    }
    let target_dir = if msvc || ((linux || macos) && options.steam) {
        dist_dir
    } else {
        std::env::var_os("CARGO_TARGET_DIR")
            .map_or_else(|| options.workspace.join("target"), PathBuf::from)
    };
    let mut dir = target_dir;
    if let Some(t) = &target {
        dir.push(t);
    }
    dir.push(DIST_PROFILE);
    let windows = target
        .as_deref()
        .map_or(cfg!(windows), |t| t.contains("windows"));
    let runtime = dir.join(if windows {
        format!("{RUNTIME_PACKAGE}.exe")
    } else {
        RUNTIME_PACKAGE.to_owned()
    });
    private.check(&runtime)?;
    Ok(runtime)
}

/// Refuse de vider un dossier non vide qui ne vient pas de `sebuild`.
pub(crate) fn prepare_out_dir(out: &Path) -> Result<(), BuildError> {
    if out.exists() {
        let marker = out.join(DIST_MARKER);
        let empty = std::fs::read_dir(out)
            .map_err(|e| BuildError::io(out, &e))?
            .next()
            .is_none();
        if !empty && !marker.is_file() {
            return Err(BuildError::OutDirNotEmpty {
                path: out.display().to_string(),
            });
        }
        std::fs::remove_dir_all(out).map_err(|e| BuildError::io(out, &e))?;
    }
    create_dir(out)?;
    let marker = out.join(DIST_MARKER);
    std::fs::write(
        &marker,
        b"dossier genere par sebuild, vide a chaque build\n",
    )
    .map_err(|e| BuildError::io(&marker, &e))
}

/// Copie la bibliothèque Steam fournie par `steamworks-sys` à côté de l'exécutable.
/// Elle est cherchée dans les dossiers `build/steamworks-sys-*/out` autour du runtime
/// (la disposition change avec `--target` et selon la version de Cargo) ; la plus récente
/// gagne.
fn copy_steam_runtime_lib(runtime: &Path, game_dir: &Path) -> Result<(), BuildError> {
    let names = ["steam_api64.dll", "libsteam_api.so", "libsteam_api.dylib"];
    let mut best: Option<(std::time::SystemTime, PathBuf, &str)> = None;
    for root in runtime.ancestors().skip(1).take(3) {
        find_files(root, &names, 6, &mut |path, name| {
            let in_steamworks = path.components().any(|c| {
                c.as_os_str()
                    .to_string_lossy()
                    .starts_with("steamworks-sys")
            });
            if !in_steamworks {
                return;
            }
            let modified = std::fs::metadata(path)
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            if best.as_ref().is_none_or(|(t, _, _)| modified > *t) {
                best = Some((modified, path.to_path_buf(), name));
            }
        });
    }
    match best {
        Some((_, path, name)) => copy(&path, &game_dir.join(name)),
        None => Err(steam_lib_missing(runtime)),
    }
}

/// [`DXC_NAME`] : à côté du runtime, dans `bin/` d'une installation, ou dans `target/dxc` du dépôt
/// (`scripts/dxc.ps1`).
fn find_dxc(runtime: &Path, workspace: &Path) -> Option<PathBuf> {
    runtime
        .ancestors()
        .skip(1)
        .take(2)
        .map(Path::to_path_buf)
        .chain([workspace.join("target/dxc")])
        .map(|dir| dir.join(DXC_NAME))
        .find(|p| p.is_file())
}

/// Parcourt `dir` (profondeur limitée) et appelle `found` pour chaque fichier nommé `names`.
fn find_files(
    dir: &Path,
    names: &[&'static str],
    depth: u32,
    found: &mut dyn FnMut(&Path, &'static str),
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            let skip = matches!(
                entry.file_name().to_str(),
                Some("deps" | "incremental" | ".fingerprint" | "examples")
            );
            if depth > 0 && !skip {
                find_files(&path, names, depth - 1, found);
            }
        } else if let Some(name) = names
            .iter()
            .find(|n| entry.file_name().to_str() == Some(**n))
        {
            found(&path, name);
        }
    }
}

fn steam_lib_missing(runtime: &Path) -> BuildError {
    BuildError::Missing {
        what: "bibliothèque Steam (steam_api64.dll)".to_owned(),
        path: runtime
            .parent()
            .map(|p| p.join("build").display().to_string())
            .unwrap_or_default(),
        hint: "le runtime doit être compilé avec « --features steam »".to_owned(),
    }
}

/// Scripts `steamcmd` : description de l'application, du dépôt et commande d'envoi.
fn write_steam_scripts(
    project: &ProjectFile,
    steam: SteamSettings,
    platform: DistPlatform,
    out: &Path,
) -> Result<Vec<PathBuf>, BuildError> {
    let dir = out.join("steam");
    create_dir(&dir)?;
    let app = steam.app_id;
    let depot = platform.depot(&steam);
    let app_vdf = dir.join(format!("app_build_{app}.vdf"));
    let depot_vdf = dir.join(format!("depot_build_{depot}.vdf"));
    let windows = platform == DistPlatform::Windows;
    let upload = dir.join(if windows { "upload.ps1" } else { "upload.sh" });
    let desc = format!(
        "{} {} ({})",
        project.name,
        project.game_version,
        platform.name()
    )
    .replace('"', "'");
    let sep = if windows { "\\" } else { "/" };
    let app_text = format!(
        "\"AppBuild\"\n{{\n\t\"AppID\" \"{app}\"\n\t\"Desc\" \"{desc}\"\n\t\"ContentRoot\" \"..{sep}game{sep}\"\n\t\"BuildOutput\" \"..{sep}steam_output{sep}\"\n\t\"SetLive\" \"\"\n\t\"Depots\"\n\t{{\n\t\t\"{depot}\" \"depot_build_{depot}.vdf\"\n\t}}\n}}\n"
    );
    let depot_text = format!(
        "\"DepotBuild\"\n{{\n\t\"DepotID\" \"{depot}\"\n\t\"FileMapping\"\n\t{{\n\t\t\"LocalPath\" \"*\"\n\t\t\"DepotPath\" \".\"\n\t\t\"Recursive\" \"1\"\n\t}}\n\t\"FileExclusion\" \"*.pdb\"\n\t\"FileExclusion\" \"steam_appid.txt\"\n}}\n"
    );
    let upload_text = if windows {
        format!(
            "# Envoi du build sur Steam (App {app}, dépôt {depot}).\n\
         # Pré-requis : steamcmd (SDK Steamworks, tools/ContentBuilder/builder) dans le PATH.\n\
         # Usage : ./upload.ps1 -User <compte_steamworks>\n\
         param([Parameter(Mandatory = $true)][string]$User)\n\
         $ErrorActionPreference = 'Stop'\n\
         Set-Location $PSScriptRoot\n\
         steamcmd +login $User +run_app_build \"$PSScriptRoot\\app_build_{app}.vdf\" +quit\n\
         if ($LASTEXITCODE -ne 0) {{ throw \"steamcmd a échoué (code $LASTEXITCODE)\" }}\n\
         Write-Host 'Build envoyé. Le mettre en ligne depuis la page Builds de Steamworks.'\n"
        )
    } else {
        format!(
            "#!/bin/sh\n\
             # Envoi du build {os} sur Steam (App {app}, dépôt {depot}).\n\
             # Pré-requis : steamcmd (SDK Steamworks, tools/ContentBuilder/builder_{os}) dans le PATH.\n\
             # Usage : ./upload.sh <compte_steamworks>\n\
             set -e\n\
             if [ -z \"$1\" ]; then echo \"usage : ./upload.sh <compte_steamworks>\" >&2; exit 1; fi\n\
             cd \"$(dirname \"$0\")\"\n\
             steamcmd +login \"$1\" +run_app_build \"$(pwd)/app_build_{app}.vdf\" +quit\n\
             echo 'Build envoyé. Le mettre en ligne depuis la page Builds de Steamworks.'\n",
            os = platform.steam_os()
        )
    };
    for (path, text) in [
        (&app_vdf, app_text),
        (&depot_vdf, depot_text),
        (&upload, upload_text),
    ] {
        std::fs::write(path, text).map_err(|e| BuildError::io(path, &e))?;
    }
    if !windows {
        crate::platforms::make_executable(&upload)?;
    }
    Ok(vec![app_vdf, depot_vdf, upload])
}

pub(crate) fn create_dir(dir: &Path) -> Result<(), BuildError> {
    std::fs::create_dir_all(dir).map_err(|e| BuildError::io(dir, &e))
}

pub(crate) fn copy(from: &Path, to: &Path) -> Result<(), BuildError> {
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| BuildError::io(from, &e))
}
