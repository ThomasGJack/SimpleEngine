//! Compilation du runtime Android avec le NDK (compilateur C++ et bibliothèques du système
//! Android). Un moteur installé livre ce runtime déjà compilé : le NDK ne sert qu'à qui
//! travaille sur les sources du moteur.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{Abi, LIBRARY, MIN_SDK};
use crate::BuildError;
use crate::dist::DIST_PROFILE;
use crate::private_paths::PrivatePaths;

/// Paquet Cargo de l'application Android.
const PACKAGE: &str = "se_android";

/// Dossier `bin` du compilateur du NDK, ou les endroits où il a été cherché.
fn toolchain() -> Result<PathBuf, BuildError> {
    let host = if cfg!(windows) {
        "windows-x86_64"
    } else if cfg!(target_os = "macos") {
        "darwin-x86_64"
    } else {
        "linux-x86_64"
    };
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let mut roots: Vec<PathBuf> = ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"]
        .into_iter()
        .filter_map(var)
        .collect();
    // Emplacements d'Android Studio sous Windows, macOS et Linux.
    let sdks = [
        var("ANDROID_HOME"),
        var("ANDROID_SDK_ROOT"),
        var("LOCALAPPDATA").map(|d| d.join("Android/Sdk")),
        var("HOME").map(|d| d.join("Library/Android/sdk")),
        var("HOME").map(|d| d.join("Android/Sdk")),
    ];
    for sdk in sdks.into_iter().flatten() {
        roots.extend(newest_ndk(&sdk.join("ndk")));
    }
    let bin = |root: &PathBuf| root.join("toolchains/llvm/prebuilt").join(host).join("bin");
    roots
        .iter()
        .map(bin)
        .find(|dir| dir.join(tool("clang")).is_file())
        .ok_or_else(|| BuildError::Missing {
            what: "NDK Android (compilateur du runtime)".to_owned(),
            path: if roots.is_empty() {
                "ANDROID_NDK_HOME, ANDROID_HOME/ndk, dossier d'Android Studio".to_owned()
            } else {
                roots
                    .iter()
                    .map(|r| r.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            },
            hint:
                "l'installer avec Android Studio (SDK Manager, « NDK (Side by side) ») ou donner \
                   son dossier dans ANDROID_NDK_HOME ; un moteur installé n'en a pas besoin"
                    .to_owned(),
        })
}

fn newest_ndk(dir: &Path) -> Option<PathBuf> {
    let version = |path: &Path| -> Vec<u32> {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
            .split('.')
            .filter_map(|p| p.parse().ok())
            .collect()
    };
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .max_by_key(|p| version(p))
}

fn tool(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// Compile `libsimpleengine.so` pour `abi`.
///
/// # Errors
/// NDK absent, compilation échouée, chemin personnel dans le résultat.
pub(super) fn compile(workspace: &Path, abi: Abi) -> Result<PathBuf, BuildError> {
    let bin = toolchain()?;
    let target = abi.rust_target();
    let under = target.replace('-', "_");
    let clang_target = format!("--target={target}{MIN_SDK}");
    let private = PrivatePaths::of_this_machine(workspace);
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo
        .current_dir(workspace)
        .args(["build", "--profile", DIST_PROFILE, "-p", PACKAGE])
        .args(["--target", target]);
    private.apply(
        &mut cargo,
        &[
            &format!("-Clink-arg={clang_target}"),
            // Android 15 a des pages mémoire de 16 Ko.
            "-Clink-arg=-Wl,-z,max-page-size=16384",
            // Bibliothèque C++ de Luau incluse, au lieu d'un second fichier `.so`.
            "-Clink-arg=-lc++abi",
        ],
    );
    let c_flags = [vec![clang_target], private.clang_flags()]
        .concat()
        .join(" ");
    let vars: [(String, OsString); 7] = [
        (format!("CC_{under}"), bin.join(tool("clang")).into()),
        (format!("CXX_{under}"), bin.join(tool("clang++")).into()),
        (format!("AR_{under}"), bin.join(tool("llvm-ar")).into()),
        (format!("CFLAGS_{under}"), c_flags.clone().into()),
        (format!("CXXFLAGS_{under}"), c_flags.into()),
        (format!("CXXSTDLIB_{under}"), "c++_static".into()),
        (
            format!("CARGO_TARGET_{}_LINKER", under.to_uppercase()),
            bin.join(tool("clang")).into(),
        ),
    ];
    cargo.envs(vars).env("CC_SHELL_ESCAPED_FLAGS", "1");
    let output = cargo.output().map_err(|e| BuildError::Compile {
        reason: format!("lancement de cargo impossible : {e}"),
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let hint = if stderr.contains("target may not be installed") {
            format!("\nInstaller la cible Rust : rustup target add {target}")
        } else {
            String::new()
        };
        let lines: Vec<&str> = stderr.lines().collect();
        return Err(BuildError::Compile {
            reason: format!(
                "cargo build pour Android a échoué ({}) :\n{}{hint}",
                output.status,
                lines[lines.len().saturating_sub(30)..].join("\n")
            ),
        });
    }
    let library = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| workspace.join("target"), PathBuf::from)
        .join(target)
        .join(DIST_PROFILE)
        .join(LIBRARY);
    private.check(&library)?;
    Ok(library)
}
