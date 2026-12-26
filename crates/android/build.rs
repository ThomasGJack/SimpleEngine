//! Édition de liens de `libsimpleengine.so`.

use std::error::Error;
use std::process::Command;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RUSTC_LINKER");
    if std::env::var("CARGO_CFG_TARGET_OS")? != "android" {
        return Ok(());
    }
    // Un symbole oublié arrête la compilation ici, au lieu du jeu sur le téléphone.
    println!("cargo:rustc-cdylib-link-arg=-Wl,--no-undefined");
    // Le code natif de Luau appelle `__clear_cache` sur arm64. Cette fonction est dans les
    // bibliothèques du compilateur du NDK, que rustc ne lie pas (`-nodefaultlibs`).
    // Sans éditeur de liens du NDK (`cargo check`), rien n'est lié : rien à ajouter.
    let (Ok(clang), Ok(target)) = (std::env::var("RUSTC_LINKER"), std::env::var("TARGET")) else {
        return Ok(());
    };
    let output = Command::new(&clang)
        .arg(format!("--target={target}28"))
        .args(["--rtlib=compiler-rt", "--print-libgcc-file-name"])
        .output();
    let builtins = output
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|path| path.trim().to_owned())
        .filter(|path| std::path::Path::new(path).is_file());
    match builtins {
        Some(path) => println!("cargo:rustc-cdylib-link-arg={path}"),
        None => println!("cargo:warning=« {clang} » ne donne pas les bibliothèques du NDK"),
    }
    Ok(())
}
