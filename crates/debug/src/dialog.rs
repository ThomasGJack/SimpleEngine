//! Message d'erreur affiché dans une fenêtre du système (phase 109).
//!
//! Un jeu distribué et l'éditeur se lancent d'un double-clic, sans console : sans cette
//! fenêtre, une erreur au démarrage (carte graphique non prise en charge, fichier absent)
//! ne se voit pas. Aucune dépendance : PowerShell sous Windows, `osascript` sous macOS,
//! `zenity` ou `kdialog` sous Linux.

use std::io::IsTerminal;
use std::process::{Command, Stdio};

/// Adresse de la page d'aide.
pub const HELP_URL: &str = "https://github.com/ThomasGJack/SimpleEngine/wiki/Ca-ne-marche-pas";

/// `true` si personne ne peut lire l'erreur dans une console. Jamais sous `cargo`, pour ne pas
/// bloquer un test ; `SE_ERROR_DIALOG=0` l'interdit aussi.
#[must_use]
pub fn wanted() -> bool {
    let has = |name: &str| std::env::var_os(name).is_some();
    let display =
        cfg!(any(windows, target_os = "macos")) || has("DISPLAY") || has("WAYLAND_DISPLAY");
    display
        && !has("CARGO_MANIFEST_DIR")
        && std::env::var("SE_ERROR_DIALOG").as_deref() != Ok("0")
        && !std::io::stderr().is_terminal()
}

/// Texte affiché : l'erreur, puis ce qu'il faut faire quand la cause est connue.
#[must_use]
pub fn message(error: &str) -> String {
    let lower = error.to_lowercase();
    let advice = if ["gpu", "adaptateur", "adapter", "surface", "wgpu"]
        .iter()
        .any(|word| lower.contains(word))
    {
        "La carte graphique ou son pilote n'est pas pris en charge. Mets le pilote à jour, \
         puis redémarre l'ordinateur."
    } else {
        "Si le problème revient, la page d'aide donne les causes les plus courantes."
    };
    format!("{error}\n\n{advice}\n\nAide : {HELP_URL}")
}

/// Affiche `text` dans une fenêtre du système et attend qu'elle soit fermée. Renvoie `false`
/// si le système n'a rien pour l'afficher.
pub fn show_error(title: &str, text: &str) -> bool {
    let run = |command: &mut Command| {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
    };
    if cfg!(windows) {
        // Titre et texte passent par l'environnement : rien à échapper dans le script.
        let mut command = Command::new("powershell");
        command
            .args([
                "-NoProfile",
                "-Command",
                "Add-Type -AssemblyName System.Windows.Forms; \
                 [void][System.Windows.Forms.MessageBox]::Show($env:SE_TEXT, $env:SE_TITLE, \
                 'OK', 'Error')",
            ])
            .env("SE_TITLE", title)
            .env("SE_TEXT", text);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Pas de fenêtre de console derrière le message.
            command.creation_flags(0x0800_0000);
        }
        return run(&mut command);
    }
    if cfg!(target_os = "macos") {
        return run(Command::new("osascript").args([
            "-e",
            "on run argv",
            "-e",
            "display alert (item 1 of argv) message (item 2 of argv) as critical",
            "-e",
            "end run",
            title,
            text,
        ]));
    }
    run(Command::new("zenity").args(["--error", "--no-markup", "--title", title, "--text", text]))
        || run(Command::new("kdialog").args(["--title", title, "--error", text]))
}

/// Erreur fatale au démarrage de `program` : montrée dans une fenêtre si personne ne peut la
/// lire dans une console ([`wanted`]). À appeler pour un programme lancé d'un double-clic, sans
/// option.
pub fn fatal(program: &str, error: &str) {
    if wanted() {
        show_error(
            &format!("{program} : démarrage impossible"),
            &message(error),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_says_what_to_do() {
        let gpu = message("aucun GPU utilisable : pas de Vulkan ni de DirectX 12");
        assert!(gpu.contains("pilote") && gpu.contains(HELP_URL), "{gpu}");
        let file = message("fichier « data.sepak » introuvable");
        assert!(
            file.contains("data.sepak") && file.contains(HELP_URL),
            "{file}"
        );
    }
}
