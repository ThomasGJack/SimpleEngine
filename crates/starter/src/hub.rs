//! Garder SimpleEngine Setup (le hub) à la version du moteur installé.
//!
//! Une mise à jour ne télécharge que le moteur : le hub restait celui de la première installation,
//! avec ses défauts. Chaque version contient donc son hub, posé à la place de l'ancien par la mise
//! à jour, ou par l'éditeur quand la mise à jour venait d'un hub qui ne savait pas le faire.

use std::path::{Path, PathBuf};

/// Hub livré dans le dossier `bin` d'une version.
pub const BUNDLED_HUB: &str = if cfg!(windows) {
    "simpleengine-setup.exe"
} else {
    "simpleengine-setup"
};
/// Hub posé à la racine de l'installation.
pub const INSTALLED_HUB: &str = if cfg!(windows) {
    "SimpleEngine Setup.exe"
} else {
    "simpleengine-setup"
};

/// Nom provisoire du programme remplacé : Windows refuse d'effacer un programme qui tourne.
pub fn replaced_program(program: &Path) -> PathBuf {
    let mut name = program.file_name().unwrap_or_default().to_owned();
    name.push(".ancien");
    program.with_file_name(name)
}

/// Met `new` à la place de `program`, même s'il tourne. En cas d'échec, `program` reste en place.
pub fn replace_program(new: &Path, program: &Path) -> std::io::Result<()> {
    let old = replaced_program(program);
    let _ = std::fs::remove_file(&old);
    let moved = program.exists();
    if moved {
        std::fs::rename(program, &old)?;
    }
    if let Err(e) = std::fs::rename(new, program) {
        if moved {
            let _ = std::fs::rename(&old, program);
        }
        return Err(e);
    }
    // Encore ouvert sous Windows : il partira au prochain remplacement.
    let _ = std::fs::remove_file(&old);
    Ok(())
}

/// Pose le hub de la version courante de l'installation `root`, s'il diffère de celui en place.
/// Rend vrai s'il a été remplacé. Rien ne change si la version courante n'est pas la plus récente
/// installée : son hub serait plus ancien.
pub fn refresh_hub(root: &Path) -> std::io::Result<bool> {
    let _ = std::fs::remove_file(replaced_program(&root.join(INSTALLED_HUB)));
    let text = std::fs::read_to_string(root.join("install.json"))?;
    let state: serde_json::Value = serde_json::from_str(&text)?;
    // Les versions sont rangées de la plus récente à la plus ancienne.
    let latest = &state["versions"][0];
    if state["current"].as_str().is_none() || state["current"] != latest["version"] {
        return Ok(false);
    }
    let Some(dir) = latest["dir"].as_str() else {
        return Ok(false);
    };
    let bundled = root.join(dir).join("bin").join(BUNDLED_HUB);
    let installed = root.join(INSTALLED_HUB);
    if !bundled.is_file() {
        return Ok(false);
    }
    let bytes = std::fs::read(&bundled)?;
    if std::fs::read(&installed).is_ok_and(|b| b == bytes) {
        return Ok(false);
    }
    let new = installed.with_extension("new");
    // La copie garde le droit d'exécution.
    std::fs::copy(&bundled, &new)?;
    replace_program(&new, &installed)?;
    Ok(true)
}

/// Variable d'environnement donnée à l'éditeur par l'accueil : le fichier à créer une fois affiché.
pub const READY_ENV: &str = "SE_READY_FILE";

/// Dit à l'accueil que la fenêtre de l'éditeur est affichée : il peut se fermer. Sans effet si
/// l'éditeur a été lancé autrement.
pub fn signal_ready() {
    if let Some(file) = std::env::var_os(READY_ENV) {
        // Sans ce fichier, l'accueil se ferme au bout de quelques secondes.
        let _ = std::fs::write(file, "prêt");
    }
}

/// Vrai si les raccourcis de l'installation `root` datent d'avant l'accueil : une mise à jour faite
/// par un ancien SimpleEngine Setup vient de les recréer, l'un vers l'éditeur, l'autre vers lui.
pub fn has_old_shortcuts(root: &Path) -> bool {
    std::fs::read_to_string(root.join("install.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .is_some_and(|s| s["current"].is_string() && s["one_shortcut"] != true)
}

/// Option de SimpleEngine Setup qui ramène les raccourcis existants à un seul, vers l'accueil.
pub const ONE_SHORTCUT_ARG: &str = "--one-shortcut";

/// Dossier d'installation d'un éditeur installé par SimpleEngine Setup
/// (`<racine>/versions/<version>/bin/editor`), `None` pour une version portable ou compilée.
pub fn installation_of(editor: &Path) -> Option<PathBuf> {
    let versions = editor.parent()?.parent()?.parent()?;
    let root = versions.parent()?;
    (versions.file_name()? == "versions" && root.join("install.json").is_file())
        .then(|| root.to_path_buf())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn install(name: &str, current: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("se-hub-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for v in ["0.2.1", "0.2.0"] {
            let bin = root.join("versions").join(v).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::write(bin.join(BUNDLED_HUB), format!("hub {v}")).unwrap();
        }
        std::fs::write(root.join(INSTALLED_HUB), "hub 0.1.0").unwrap();
        let json = format!(
            r#"{{"version":1,"current":"{current}","versions":[
                {{"version":"0.2.1","dir":"versions/0.2.1"}},{{"version":"0.2.0","dir":"versions/0.2.0"}}]}}"#
        );
        std::fs::write(root.join("install.json"), json).unwrap();
        root
    }

    #[test]
    fn an_update_brings_its_hub() {
        let root = install("new", "0.2.1");
        assert!(refresh_hub(&root).unwrap());
        let hub = root.join(INSTALLED_HUB);
        assert_eq!(std::fs::read_to_string(&hub).unwrap(), "hub 0.2.1");
        assert!(!replaced_program(&hub).exists());
        assert!(!refresh_hub(&root).unwrap(), "déjà à jour");
        assert!(has_old_shortcuts(&root));
        let state = root.join("install.json");
        let text = std::fs::read_to_string(&state).unwrap();
        std::fs::write(&state, text.replacen('{', r#"{"one_shortcut":true,"#, 1)).unwrap();
        assert!(!has_old_shortcuts(&root));
        let editor = root.join("versions/0.2.1/bin/editor");
        assert_eq!(installation_of(&editor), Some(root.clone()));
        assert_eq!(installation_of(Path::new("/opt/x/bin/editor")), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn going_back_to_an_older_version_keeps_the_hub() {
        let root = install("old", "0.2.0");
        assert!(!refresh_hub(&root).unwrap());
        let hub = std::fs::read_to_string(root.join(INSTALLED_HUB)).unwrap();
        assert_eq!(hub, "hub 0.1.0");
        std::fs::remove_dir_all(root).unwrap();
    }
}
