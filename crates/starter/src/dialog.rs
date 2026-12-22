//! Sélecteur de dossier et explorateur de fichiers du système, sans dépendance : PowerShell sous Windows, `osascript`
//! sous macOS, `zenity` ou `kdialog` sous Linux.

use std::path::{Path, PathBuf};
use std::process::Command;

fn output(command: &mut Command) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Pas de fenêtre de console derrière le sélecteur.
        command.creation_flags(0x0800_0000);
    }
    let out = command.output().ok().filter(|o| o.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let path = text.trim_end_matches(['\r', '\n']);
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// Ouvre le sélecteur de dossier et attend la réponse (à appeler hors du fil de l'interface).
/// `None` si l'utilisateur annule ou si le système n'a pas de sélecteur.
#[must_use]
pub fn pick_folder(title: &str, start: &Path) -> Option<PathBuf> {
    if cfg!(windows) {
        // Titre et dossier passent par l'environnement : rien à échapper dans le script.
        let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
            Add-Type -AssemblyName System.Windows.Forms; \
            $w = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }; \
            $f = New-Object System.Windows.Forms.FolderBrowserDialog; \
            $f.Description = $env:SE_TITLE; $f.SelectedPath = $env:SE_START; \
            $f.ShowNewFolderButton = $true; \
            if ($f.ShowDialog($w) -eq 'OK') { [Console]::Write($f.SelectedPath) }";
        return output(
            Command::new("powershell")
                .args(["-NoProfile", "-STA", "-Command", script])
                .env("SE_TITLE", title)
                .env("SE_START", start),
        );
    }
    if cfg!(target_os = "macos") {
        return output(Command::new("osascript").args([
            "-e",
            "on run argv",
            "-e",
            "POSIX path of (choose folder with prompt (item 1 of argv))",
            "-e",
            "end run",
            title,
        ]));
    }
    let mut from = start.as_os_str().to_owned();
    from.push("/");
    let zenity = Command::new("zenity")
        .args(["--file-selection", "--directory"])
        .arg(format!("--title={title}"))
        .arg("--filename")
        .arg(&from)
        .output();
    match zenity {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            let path = text.trim_end();
            (out.status.success() && !path.is_empty()).then(|| PathBuf::from(path))
        }
        Err(_) => output(
            Command::new("kdialog")
                .args(["--title", title, "--getexistingdirectory"])
                .arg(start),
        ),
    }
}

/// Ouvre `dir` dans l'explorateur de fichiers.
///
/// # Errors
/// Explorateur introuvable (Linux sans `xdg-open`).
pub fn open_folder(dir: &Path) -> std::io::Result<()> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(program).arg(dir).spawn().map(|_| ())
}
