//! Recherche du runtime OpenXR actif.
//!
//! 1. Le chargeur de Khronos (`openxr_loader.dll`, `libopenxr_loader.so.1`) s'il est à côté
//!    du jeu ou installé : il gère aussi les couches d'API ;
//! 2. sinon le runtime actif, ouvert directement par la même négociation que le chargeur
//!    (spécification OpenXR, « Loader-Runtime Negotiation »). Le joueur n'a rien à installer.
//!
//! `SE_OPENXR_LOADER=off` saute l'étape 1 (tests).
#![allow(unsafe_code)]

use std::path::{Path, PathBuf};

use openxr as xr;
use se_xr::XrError;
use xr::sys;

/// Variable standard d'OpenXR : manifeste du runtime à utiliser.
const RUNTIME_ENV: &str = "XR_RUNTIME_JSON";

/// Point d'entrée OpenXR de la machine.
pub fn entry() -> Result<xr::Entry, XrError> {
    let skip_loader = std::env::var("SE_OPENXR_LOADER").is_ok_and(|v| v == "off");
    if !skip_loader {
        // SAFETY : le chargeur de Khronos (ou un équivalent installé par le système) suit la
        // spécification OpenXR ; `Entry` garde la bibliothèque chargée tant qu'il existe.
        if let Ok(entry) = unsafe { xr::Entry::load(&()) } {
            return Ok(entry);
        }
    }
    let manifest = active_runtime_manifest()?;
    let library = library_from_manifest(&manifest)?;
    open_runtime(&library)
}

fn device_error(message: impl Into<String>) -> XrError {
    XrError::Device(message.into())
}

/// Manifeste JSON du runtime actif.
fn active_runtime_manifest() -> Result<PathBuf, XrError> {
    if let Some(path) = std::env::var_os(RUNTIME_ENV).filter(|p| !p.is_empty()) {
        return Ok(path.into());
    }
    platform_manifest().ok_or_else(|| {
        device_error(
            "aucun runtime OpenXR actif sur cette machine. Installer SteamVR (Steam Frame, \
             Index, Vive), l'application Meta Quest Link ou un autre runtime, le choisir comme \
             runtime OpenXR par défaut dans ses réglages, puis relancer ; sans casque : \
             --vr-simulated",
        )
    })
}

/// Windows : valeur `ActiveRuntime` du registre, écrite par le runtime choisi.
#[cfg(windows)]
fn platform_manifest() -> Option<PathBuf> {
    use std::os::windows::process::CommandExt;
    /// Pas de fenêtre de console pour `reg.exe`.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("reg")
        .args([
            "query",
            r"HKLM\SOFTWARE\Khronos\OpenXR\1",
            "/v",
            "ActiveRuntime",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    registry_value(&String::from_utf8_lossy(&output.stdout)).map(PathBuf::from)
}

/// Linux : `active_runtime.json` du joueur, puis de la machine (dossiers XDG).
#[cfg(target_os = "linux")]
fn platform_manifest() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    config
        .into_iter()
        .chain([PathBuf::from("/etc/xdg"), PathBuf::from("/etc")])
        .map(|dir| dir.join("openxr/1/active_runtime.json"))
        .find(|p| p.is_file())
}

/// Valeur `REG_SZ` de la sortie de `reg query`.
#[cfg(any(windows, test))]
fn registry_value(output: &str) -> Option<&str> {
    let line = output.lines().find(|l| l.contains("REG_SZ"))?;
    let value = line.split_once("REG_SZ")?.1.trim();
    (!value.is_empty()).then_some(value)
}

/// Bibliothèque désignée par un manifeste (chemin relatif au manifeste).
fn library_from_manifest(manifest: &Path) -> Result<PathBuf, XrError> {
    let shown = manifest.display();
    let text = std::fs::read_to_string(manifest)
        .map_err(|e| device_error(format!("runtime OpenXR « {shown} » illisible : {e}")))?;
    let json: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| device_error(format!("runtime OpenXR « {shown} » invalide : {e}")))?;
    let library = json["runtime"]["library_path"]
        .as_str()
        .filter(|l| !l.is_empty())
        .ok_or_else(|| {
            device_error(format!(
                "runtime OpenXR « {shown} » : « runtime.library_path » manque"
            ))
        })?;
    let path = PathBuf::from(library);
    // Un nom seul se cherche dans les dossiers du système ; un chemin relatif part du
    // manifeste (réel : le fichier actif est souvent un lien).
    if path.is_absolute() || path.components().count() == 1 {
        return Ok(path);
    }
    let real = manifest
        .canonicalize()
        .unwrap_or_else(|_| manifest.to_owned());
    Ok(real.parent().unwrap_or(Path::new(".")).join(path))
}

#[cfg(windows)]
fn load_library(path: &Path) -> Result<libloading::Library, libloading::Error> {
    use libloading::os::windows::{
        LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, Library,
    };
    let flags = if path.is_absolute() {
        // Les DLL dont dépend le runtime sont dans son propre dossier.
        LOAD_LIBRARY_SEARCH_DEFAULT_DIRS | LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR
    } else {
        LOAD_LIBRARY_SEARCH_DEFAULT_DIRS
    };
    // SAFETY : bibliothèque désignée par le runtime OpenXR actif de la machine, choisie par
    // le joueur ; c'est exactement ce que charge le chargeur de Khronos.
    unsafe { Library::load_with_flags(path, flags) }.map(Into::into)
}

#[cfg(target_os = "linux")]
fn load_library(path: &Path) -> Result<libloading::Library, libloading::Error> {
    // SAFETY : comme sous Windows, bibliothèque du runtime OpenXR actif de la machine.
    unsafe { libloading::Library::new(path) }
}

/// Ouvre la bibliothèque d'un runtime et négocie son interface.
fn open_runtime(path: &Path) -> Result<xr::Entry, XrError> {
    let shown = path.display().to_string();
    let library = load_library(path)
        .map_err(|e| device_error(format!("runtime OpenXR « {shown} » : {e}")))?;
    let info = sys::NegotiateLoaderInfo {
        struct_type: sys::NegotiateLoaderInfo::TYPE,
        struct_version: sys::NegotiateLoaderInfo::VERSION,
        struct_size: size_of::<sys::NegotiateLoaderInfo>(),
        min_interface_version: 1,
        max_interface_version: sys::CURRENT_LOADER_RUNTIME_VERSION as u32,
        min_api_version: xr::Version::new(1, 0, 0),
        max_api_version: xr::Version::new(1, 0x3ff, 0xfff),
    };
    let mut request = sys::NegotiateRuntimeRequest {
        struct_type: sys::NegotiateRuntimeRequest::TYPE,
        struct_version: sys::NegotiateRuntimeRequest::VERSION,
        struct_size: size_of::<sys::NegotiateRuntimeRequest>(),
        runtime_interface_version: 0,
        runtime_api_version: xr::Version::new(0, 0, 0),
        get_instance_proc_addr: None,
    };
    // SAFETY : la spécification impose à tout runtime d'exporter cette fonction avec cette
    // signature ; les deux structures ont le type, la version et la taille demandés.
    let result = unsafe {
        library
            .get::<sys::pfn::NegotiateLoaderRuntimeInterface>(
                b"xrNegotiateLoaderRuntimeInterface\0",
            )
            .map(|negotiate| negotiate(&info, &mut request))
    }
    .map_err(|e| device_error(format!("runtime OpenXR « {shown} » : {e}")))?;
    let get_proc = request
        .get_instance_proc_addr
        .filter(|_| result == sys::Result::SUCCESS)
        .ok_or_else(|| {
            device_error(format!(
                "le runtime OpenXR « {shown} » refuse la négociation ({result})"
            ))
        })?;
    // Le runtime reste chargé jusqu'à la fin du programme : `Entry` garde des pointeurs vers
    // son code sans garder la bibliothèque.
    std::mem::forget(library);
    // SAFETY : `get_proc` vient du runtime, qui s'engage à suivre la spécification.
    unsafe { xr::Entry::from_get_instance_proc_addr(get_proc, &()) }
        .map_err(|e| device_error(format!("runtime OpenXR « {shown} » : {e}")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn reads_the_registry_output() {
        let text = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Khronos\\OpenXR\\1\r\n    \
                    ActiveRuntime    REG_SZ    C:\\Program Files (x86)\\Steam\\steamapps\\common\\SteamVR\\steamxr_win64.json\r\n\r\n";
        assert_eq!(
            registry_value(text),
            Some("C:\\Program Files (x86)\\Steam\\steamapps\\common\\SteamVR\\steamxr_win64.json")
        );
        assert_eq!(registry_value("ERREUR : clé introuvable"), None);
    }

    #[test]
    fn manifest_paths_and_errors() {
        let dir = std::env::temp_dir().join(format!("se_openxr_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("runtime.json");
        let write = |library: &str| {
            let json = serde_json::json!({"runtime": {"library_path": library}});
            std::fs::write(&manifest, json.to_string()).unwrap();
        };
        write("bin/runtime.so");
        let library = library_from_manifest(&manifest).unwrap();
        assert_eq!(library, dir.canonicalize().unwrap().join("bin/runtime.so"));
        write("libseule.so");
        let library = library_from_manifest(&manifest).unwrap();
        assert_eq!(library, PathBuf::from("libseule.so"));
        std::fs::write(&manifest, "{}").unwrap();
        let error = library_from_manifest(&manifest).unwrap_err().to_string();
        assert!(error.contains("library_path"), "{error}");
        let error = open_runtime(&dir.join("absent.so")).err().unwrap();
        assert!(error.to_string().contains("absent.so"), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
