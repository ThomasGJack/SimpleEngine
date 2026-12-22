//! Jeux Android (phase 147) : `sebuild --platform android` donne `<Jeu>.apk`, prêt à installer.
//!
//! L'APK contient le runtime (`libsimpleengine.so`), l'archive `data.sepak`, un manifeste et
//! une icône. Tout est écrit et signé en Rust : ni Java, ni Gradle, ni kit Android pour qui a
//! installé le moteur. Depuis les sources, compiler le runtime demande le NDK ([`ndk`]).

mod chunks;
mod ndk;
mod sign;

use std::io::Write;
use std::path::{Path, PathBuf};

use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

use crate::BuildError;
use crate::project::{MobileOrientation, ProjectFile};
use chunks::{Element, ICON_ID, Value};
pub use sign::{SigningKey, sign};

/// Bibliothèque du jeu dans l'APK.
pub const LIBRARY: &str = "libsimpleengine.so";
/// Android 9 : le plus ancien pris en charge (Vulkan 1.1, son AAudio).
pub const MIN_SDK: u32 = 28;
/// Android 15 : version pour laquelle l'application est écrite.
pub const TARGET_SDK: u32 = 35;
/// Icône du moteur, quand le jeu n'a pas la sienne.
const DEFAULT_ICON: &str = "assets/branding/png/icone_tuile/icone_tuile_192.png";
const ICON_PATH: &str = "res/mipmap-xxxhdpi-v4/icon.png";
/// Thème du système : plein écran, sans barre de titre.
const FULLSCREEN_THEME: u32 = 0x0103_0007;

/// Processeur visé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Abi {
    /// Téléphones et tablettes.
    Arm64,
    /// Émulateur sur PC, certains Chromebook.
    X86_64,
}

impl Abi {
    /// Nom chez Android (`lib/<nom>/` dans l'APK).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Arm64 => "arm64-v8a",
            Self::X86_64 => "x86_64",
        }
    }

    /// Cible Rust.
    #[must_use]
    pub fn rust_target(self) -> &'static str {
        match self {
            Self::Arm64 => "aarch64-linux-android",
            Self::X86_64 => "x86_64-linux-android",
        }
    }

    /// Processeur d'une cible Rust ; sans cible : les téléphones.
    ///
    /// # Errors
    /// Cible Android non prise en charge.
    pub fn from_target(target: Option<&str>) -> Result<Self, BuildError> {
        match target {
            None => Ok(Self::Arm64),
            Some(t) => [Self::Arm64, Self::X86_64]
                .into_iter()
                .find(|abi| abi.rust_target() == t)
                .ok_or_else(|| BuildError::Compile {
                    reason: format!(
                        "cible Android « {t} » non prise en charge ; cibles : {}, {}",
                        Self::Arm64.rust_target(),
                        Self::X86_64.rust_target()
                    ),
                }),
        }
    }
}

/// Runtime Android livré précompilé avec un moteur installé.
#[must_use]
pub fn bundled_runtime(root: &Path, abi: Abi) -> Option<PathBuf> {
    Some(
        root.join("bin/runtime/android")
            .join(abi.name())
            .join(LIBRARY),
    )
    .filter(|p| p.is_file())
}

/// Runtime pour `abi` : celui de l'installation, sinon compilé depuis les sources.
///
/// # Errors
/// Ni runtime livré ni sources, NDK absent ou compilation échouée.
pub(crate) fn runtime(workspace: &Path, abi: Abi) -> Result<PathBuf, BuildError> {
    if let Some(path) = bundled_runtime(workspace, abi) {
        return Ok(path);
    }
    if !workspace.join("Cargo.toml").is_file() {
        return Err(BuildError::Missing {
            what: "runtime Android du moteur".to_owned(),
            path: workspace.join("bin/runtime/android").display().to_string(),
            hint: format!(
                "installer une version publiée du moteur, qui le contient, ou donner --runtime ; processeur demandé : {}",
                abi.name()
            ),
        });
    }
    ndk::compile(workspace, abi)
}

/// Compile le runtime Android livré avec l'installeur : `<out>/<abi>/libsimpleengine.so`, à
/// placer dans `bin/runtime/android`.
///
/// # Errors
/// NDK absent, compilation échouée, dossier non inscriptible.
pub fn export_runtime(workspace: &Path, abi: Abi, out: &Path) -> Result<PathBuf, BuildError> {
    let library = ndk::compile(workspace, abi)?;
    let dir = out.join(abi.name());
    std::fs::create_dir_all(&dir).map_err(|e| BuildError::io(&dir, &e))?;
    let copy = dir.join(LIBRARY);
    std::fs::copy(&library, &copy).map_err(|e| BuildError::io(&copy, &e))?;
    Ok(copy)
}

/// Ce que contient un APK.
pub struct ApkContent<'a> {
    /// Projet du jeu.
    pub project: &'a ProjectFile,
    /// Runtime et son processeur.
    pub runtime: (&'a Path, Abi),
    /// Archive du jeu.
    pub pak: &'a Path,
    /// Empreinte de l'archive.
    pub pak_hash: &'a str,
    /// Icône PNG.
    pub icon: &'a Path,
    /// Texte de `LICENCES.txt`.
    pub licences: &'a str,
}

/// Écrit et signe l'APK `out`.
///
/// # Errors
/// Fichier illisible, dossier non inscriptible, signature impossible.
pub fn write_apk(content: &ApkContent<'_>, key: &SigningKey, out: &Path) -> Result<(), BuildError> {
    let read = |path: &Path| std::fs::read(path).map_err(|e| BuildError::io(path, &e));
    let zip_error = |e: zip::result::ZipError| BuildError::Pak {
        path: out.display().to_string(),
        reason: e.to_string(),
    };
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    // Lus sans être décompressés : Android les projette directement en mémoire, alignés.
    let stored = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .with_alignment(4);
    let package = content.project.application_id();
    let library = format!("lib/{}/{LIBRARY}", content.runtime.1.name());
    let files = [
        (
            "AndroidManifest.xml",
            chunks::manifest(&manifest(content.project)),
            deflated,
        ),
        (
            "resources.arsc",
            chunks::icon_table(&package, ICON_PATH),
            stored,
        ),
        (ICON_PATH, read(content.icon)?, stored),
        (
            "assets/data.hash",
            content.pak_hash.as_bytes().to_vec(),
            stored,
        ),
        ("assets/data.sepak", read(content.pak)?, stored),
        (
            "assets/LICENCES.txt",
            content.licences.as_bytes().to_vec(),
            deflated,
        ),
        (
            library.as_str(),
            read(content.runtime.0)?,
            stored.with_alignment(16384),
        ),
    ];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data, options) in files {
        zip.start_file(name, options).map_err(zip_error)?;
        zip.write_all(&data).map_err(|e| BuildError::io(out, &e))?;
    }
    let apk = zip.finish().map_err(zip_error)?.into_inner();
    std::fs::write(out, sign(&apk, key)?).map_err(|e| BuildError::io(out, &e))
}

/// Icône du jeu : `[mobile] icon` du projet, sinon celle du moteur.
///
/// # Errors
/// Fichier introuvable ou qui n'est pas un PNG.
pub(crate) fn icon(
    project: &ProjectFile,
    assets: &Path,
    workspace: &Path,
) -> Result<PathBuf, BuildError> {
    let (path, hint) = match &project.mobile.icon {
        Some(icon) => (
            assets.join(icon),
            "« mobile.icon » du projet : une image PNG des assets, idéalement 192 × 192",
        ),
        None => (
            workspace.join(DEFAULT_ICON),
            "donner une image PNG des assets dans « mobile.icon » du projet",
        ),
    };
    let png = std::fs::read(&path).is_ok_and(|data| data.starts_with(b"\x89PNG"));
    if png {
        return Ok(path);
    }
    Err(BuildError::Missing {
        what: "icône PNG du jeu".to_owned(),
        path: path.display().to_string(),
        hint: hint.to_owned(),
    })
}

fn manifest(project: &ProjectFile) -> Element {
    let orientation = match project.mobile.orientation {
        // Paysage ou portrait, dans les deux sens de tenue du téléphone.
        MobileOrientation::Landscape => 6,
        MobileOrientation::Portrait => 7,
        MobileOrientation::Auto => 13,
    };
    // Toutes les configurations (écran, clavier, langue, opérateur, thème, polices) : aucune ne
    // relance le jeu, qui repartirait de zéro. Le bit de poids fort couvre les couleurs et les
    // polices du système, qui changent aussi juste après le démarrage du téléphone.
    let config_changes = 0xd000_ffff;
    let feature = |name: &str, required: bool| {
        Element::new("uses-feature")
            .with("name", name)
            .with("required", Value::Bool(required))
    };
    let launcher = Element::new("intent-filter")
        .child(Element::new("action").with("name", "android.intent.action.MAIN"))
        .child(Element::new("category").with("name", "android.intent.category.LAUNCHER"));
    let library = Element::new("meta-data")
        .with("name", "android.app.lib_name")
        .with("value", "simpleengine");
    let activity = Element::new("activity")
        .with("name", "android.app.NativeActivity")
        .with("label", project.name.trim())
        .with("exported", Value::Bool(true))
        .with("launchMode", Value::Int(2))
        .with("screenOrientation", Value::Int(orientation))
        .with("configChanges", Value::Int(config_changes))
        .child(library)
        .child(launcher);
    let application = Element::new("application")
        .with("label", project.name.trim())
        .with("icon", Value::Reference(ICON_ID))
        .with("theme", Value::Reference(FULLSCREEN_THEME))
        .with("hasCode", Value::Bool(false))
        .with("isGame", Value::Bool(true))
        .with("appCategory", Value::Int(0))
        .with("allowBackup", Value::Bool(true))
        .with("extractNativeLibs", Value::Bool(false))
        .child(activity);
    Element::new("manifest")
        .with("package", project.application_id().as_str())
        .with("versionCode", Value::Int(project.version_code()))
        .with("versionName", project.game_version.as_str())
        .with("compileSdkVersion", Value::Int(TARGET_SDK))
        .child(
            Element::new("uses-sdk")
                .with("minSdkVersion", Value::Int(MIN_SDK))
                .with("targetSdkVersion", Value::Int(TARGET_SDK)),
        )
        .child(Element::new("uses-permission").with("name", "android.permission.INTERNET"))
        // Une manette ou un écran tactile suffit : le jeu reste proposé aux deux.
        .child(feature("android.hardware.touchscreen", false))
        .child(feature("android.hardware.gamepad", false))
        .child(application)
}
