//! Intégration au système : raccourcis, menu Démarrer, « Applications et fonctionnalités »
//! de Windows, association des `.seproj`, lancement, suppression différée.
//!
//! Aucune dépendance native : sous Windows, un script PowerShell (fourni par le système)
//! crée les raccourcis et écrit dans `HKEY_CURRENT_USER` ; les chemins lui sont passés
//! par variables d'environnement, jamais collés dans le script. Sous Linux, des fichiers
//! `.desktop` (freedesktop).

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use crate::error::{Result, SetupError};
use crate::state::{InstallState, total_size};

/// Clé de désinstallation Windows (sous `HKCU`).
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\SimpleEngine";
/// Identifiant du type de fichier `.seproj`.
pub const PROG_ID: &str = "SimpleEngine.Project";

/// Lance une commande sans ouvrir de fenêtre de console (Windows).
fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn run(cmd: &mut Command, what: &str) -> Result<String> {
    let out = quiet(cmd)
        .output()
        .map_err(|e| SetupError::System(format!("{what} : impossible de lancer : {e}")))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(SetupError::System(format!(
            "{what} a échoué ({}) : {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        )))
    }
}

/// Sans cela, PowerShell répond dans le jeu de caractères de la console : un « é » lu en UTF-8
/// devenait illisible.
const PS_UTF8: &str = "try { [Console]::OutputEncoding = [Text.Encoding]::UTF8 } catch {}\n";

/// Lance un script PowerShell avec des variables d'environnement.
fn powershell(script: &str, env: &[(&str, String)], what: &str) -> Result<String> {
    let script = format!("{PS_UTF8}{script}");
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &script,
    ]);
    for (k, v) in env {
        cmd.env(k, v);
    }
    run(&mut cmd, what)
}

const PS_INTEGRATE: &str = r#"
$ErrorActionPreference = 'Stop'
$sh = New-Object -ComObject WScript.Shell
function Lnk($path, $target, $arguments, $dir) {
  if ($env:SE_KEEP -eq '1' -and -not (Test-Path -LiteralPath $path)) { return }
  New-Item -ItemType Directory -Force -Path (Split-Path $path) | Out-Null
  $s = $sh.CreateShortcut($path); $s.TargetPath = $target; $s.Arguments = $arguments
  $s.WorkingDirectory = $dir; $s.IconLocation = "$($env:SE_ICON),0"; $s.Save()
  if (-not (Test-Path -LiteralPath $path)) { throw "$path : absent après sa création" }
}
# Un raccourci refusé (dossier protégé, antivirus) n'empêche ni l'autre, ni le registre.
$bad = @()
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'SimpleEngine'
$desk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'SimpleEngine.lnk'
try {
  if ($env:SE_MENU -eq '1') {
    Lnk (Join-Path $menu 'SimpleEngine.lnk') $env:SE_SETUP '' $env:SE_ROOT
    # Jusqu'à la 0.2.1, SimpleEngine Setup avait le sien.
    $old = Join-Path $menu 'SimpleEngine Setup.lnk'
    if (Test-Path -LiteralPath $old) { Remove-Item -Force -LiteralPath $old }
  } elseif (Test-Path $menu) { Remove-Item -Recurse -Force $menu }
} catch { $bad += "menu Démarrer : $($_.Exception.Message)" }
try {
  if ($env:SE_DESK -eq '1') { Lnk $desk $env:SE_SETUP '' $env:SE_ROOT }
  elseif (Test-Path $desk) { Remove-Item -Force $desk }
} catch { $bad += "bureau : $($_.Exception.Message)" }
$k = 'HKCU:\' + $env:SE_KEY
New-Item -Force -Path $k | Out-Null
$v = @{ DisplayName='SimpleEngine'; DisplayVersion=$env:SE_VERSION; Publisher='SimpleGames';
  DisplayIcon=$env:SE_ICON; InstallLocation=$env:SE_ROOT;
  UninstallString=('"' + $env:SE_SETUP + '" --uninstall'); ModifyPath=('"' + $env:SE_SETUP + '" --versions');
  URLInfoAbout='https://github.com/ThomasGJack/SimpleEngine'; HelpLink='https://github.com/ThomasGJack/SimpleEngine/wiki' }
foreach ($n in $v.Keys) { New-ItemProperty -Force -Path $k -Name $n -Value $v[$n] -PropertyType String | Out-Null }
New-ItemProperty -Force -Path $k -Name EstimatedSize -Value ([int]$env:SE_SIZEKB) -PropertyType DWord | Out-Null
New-ItemProperty -Force -Path $k -Name NoModify -Value 0 -PropertyType DWord | Out-Null
New-ItemProperty -Force -Path $k -Name NoRepair -Value 0 -PropertyType DWord | Out-Null
$c = 'HKCU:\Software\Classes'
if ($env:SE_ASSOC -eq '1') {
  New-Item -Force -Path "$c\.seproj" -Value $env:SE_PROGID | Out-Null
  New-Item -Force -Path "$c\$($env:SE_PROGID)" -Value 'Projet SimpleEngine' | Out-Null
  New-Item -Force -Path "$c\$($env:SE_PROGID)\DefaultIcon" -Value "$($env:SE_ICON),0" | Out-Null
  New-Item -Force -Path "$c\$($env:SE_PROGID)\shell\open\command" -Value ('"' + $env:SE_SETUP + '" --open "%1"') | Out-Null
} elseif (Test-Path "$c\$($env:SE_PROGID)") {
  Remove-Item -Recurse -Force "$c\$($env:SE_PROGID)"
}
if ($bad.Count) { [Console]::Error.WriteLine($bad -join ' ; '); exit 1 }
"#;

/// Écrit « 1 » pour chaque raccourci présent : menu Démarrer, puis bureau.
const PS_SHORTCUTS: &str = r#"
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'SimpleEngine\SimpleEngine.lnk'
$desk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'SimpleEngine.lnk'
"$([int](Test-Path $menu)) $([int](Test-Path $desk))"
"#;

const PS_UNINTEGRATE: &str = r#"
# Raccourcis et registre sont uniques : s'ils appartiennent à une installation d'un autre dossier,
# ils restent.
$owner = (Get-ItemProperty -ErrorAction SilentlyContinue ('HKCU:\' + $env:SE_KEY)).InstallLocation
if ($owner -and $owner.TrimEnd('\') -ne $env:SE_ROOT.TrimEnd('\')) { exit 0 }
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'SimpleEngine'
$desk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'SimpleEngine.lnk'
if (Test-Path $menu) { Remove-Item -Recurse -Force $menu }
if (Test-Path $desk) { Remove-Item -Force $desk }
if (Test-Path ('HKCU:\' + $env:SE_KEY)) { Remove-Item -Recurse -Force ('HKCU:\' + $env:SE_KEY) }
$c = 'HKCU:\Software\Classes'
$ext = Get-Item -ErrorAction SilentlyContinue "$c\.seproj"
if ($ext -and $ext.GetValue('') -eq $env:SE_PROGID) { Remove-Item -Recurse -Force "$c\.seproj" }
if (Test-Path "$c\$($env:SE_PROGID)") { Remove-Item -Recurse -Force "$c\$($env:SE_PROGID)" }
"#;

fn desktop_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let custom = std::fs::read_to_string(home.join(".config/user-dirs.dirs"))
        .ok()
        .and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("XDG_DESKTOP_DIR="))
                .map(|v| {
                    v.trim_matches('"')
                        .replace("$HOME", &home.to_string_lossy())
                })
        });
    Some(
        custom
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("Desktop")),
    )
}

fn applications_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|d| d.join("applications"))
}

fn desktop_entry(name: &str, exec: &Path, workdir: &Path, comment: &str, icon: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName={name}\nComment={comment}\n\
         Exec=\"{}\"\nPath={}\nIcon={}\nTerminal=false\nCategories=Development;Game;\n",
        exec.display(),
        workdir.display(),
        icon.display()
    )
}

/// Type des fichiers `.seproj` sous Linux.
const MIME_TYPE: &str = "application/x-simpleengine-project";
const MIME_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-simpleengine-project">
    <comment>Projet SimpleEngine</comment>
    <sub-class-of type="text/plain"/>
    <glob pattern="*.seproj"/>
  </mime-type>
</mime-info>
"#;

/// Linux : un double-clic sur un `.seproj` lance `setup --open`. `None` retire l'association.
fn associate_projects(open_with: Option<(&Path, &Path, &Path)>) -> Result<()> {
    let Some(apps) = applications_dir() else {
        return Ok(());
    };
    let mime = apps.with_file_name("mime");
    let types = mime.join("packages/simpleengine.xml");
    let opener = apps.join("simpleengine-projet.desktop");
    if let Some((setup, root, icon)) = open_with {
        for (file, text) in [
            (&types, MIME_XML.to_owned()),
            (
                &opener,
                format!(
                    "[Desktop Entry]\nType=Application\nVersion=1.0\nName={}\nExec=\"{}\" --open %f\n\
                     Path={}\nIcon={}\nTerminal=false\nNoDisplay=true\nMimeType={MIME_TYPE};\n",
                    crate::PRODUCT,
                    setup.display(),
                    root.display(),
                    icon.display()
                ),
            ),
        ] {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir).map_err(|e| SetupError::io(dir, e))?;
            }
            std::fs::write(file, text).map_err(|e| SetupError::io(file, e))?;
        }
    } else if types.is_file() || opener.is_file() {
        let _ = std::fs::remove_file(&types);
        let _ = std::fs::remove_file(&opener);
    } else {
        return Ok(());
    }
    // Absents d'un système minimal : l'association se fait alors à la prochaine session.
    let _ = Command::new("update-mime-database").arg(&mime).output();
    let _ = Command::new("update-desktop-database").arg(&apps).output();
    if open_with.is_some() {
        let _ = Command::new("xdg-mime")
            .args(["default", "simpleengine-projet.desktop", MIME_TYPE])
            .output();
    }
    Ok(())
}

/// Icône des raccourcis, posée à la racine de l'installation.
pub const ICON_FILE: &str = if cfg!(windows) {
    "simpleengine.ico"
} else {
    "simpleengine.png"
};

/// Écrit l'icône officielle dans le dossier d'installation (`.ico` sous Windows, `.png`
/// ailleurs) pour les raccourcis, et renvoie son chemin.
fn write_icon(root: &Path) -> Result<PathBuf> {
    let bytes = if cfg!(windows) {
        crate::ICON_ICO
    } else {
        crate::ICON_PNG
    };
    let path = root.join(ICON_FILE);
    std::fs::write(&path, bytes).map_err(|e| SetupError::io(&path, e))?;
    Ok(path)
}

/// Crée ou met à jour le raccourci (bureau, menu Démarrer), l'entrée de désinstallation et
/// l'association de fichiers. Le raccourci ouvre l'accueil, qui ouvre la version courante.
pub fn integrate(root: &Path, state: &InstallState) -> Result<()> {
    apply_shortcuts(root, state, false)
}

/// Installation faite par la 0.2.1 ou avant : ses deux raccourcis deviennent un seul, vers
/// l'accueil. Un raccourci retiré par l'utilisateur ne revient pas. Rend vrai si c'était à faire.
pub fn keep_one_shortcut(root: &Path) -> Result<bool> {
    let Some(mut state) = InstallState::load(root)? else {
        return Ok(false);
    };
    if state.one_shortcut || state.current_version().is_none() {
        return Ok(false);
    }
    apply_shortcuts(root, &state, true)?;
    state.one_shortcut = true;
    state.save(root)?;
    Ok(true)
}

/// `keep` : ne touche qu'aux raccourcis déjà présents.
fn apply_shortcuts(root: &Path, state: &InstallState, keep: bool) -> Result<()> {
    if state.current_version().is_none() {
        return Err(SetupError::System(
            "aucune version courante à raccourcir".into(),
        ));
    }
    let setup = root.join(crate::setup_exe_name());
    let version = state.current.clone().unwrap_or_default();
    let icon = write_icon(root)?;
    if cfg!(windows) {
        let b = |x: bool| if x { "1".to_string() } else { "0".to_string() };
        powershell(
            PS_INTEGRATE,
            &[
                ("SE_SETUP", setup.display().to_string()),
                ("SE_ICON", icon.display().to_string()),
                ("SE_ROOT", root.display().to_string()),
                ("SE_VERSION", version),
                ("SE_KEY", UNINSTALL_KEY.to_string()),
                ("SE_PROGID", PROG_ID.to_string()),
                ("SE_SIZEKB", (total_size(state) / 1024).to_string()),
                ("SE_KEEP", b(keep)),
                ("SE_MENU", b(state.system.start_menu)),
                ("SE_DESK", b(state.system.desktop_shortcut)),
                ("SE_ASSOC", b(state.system.file_association)),
            ],
            "création des raccourcis",
        )?;
        return Ok(());
    }
    associate_projects(
        state
            .system
            .file_association
            .then_some((&setup, root, &icon)),
    )?;
    if let Some(apps) = applications_dir() {
        let main = apps.join("simpleengine.desktop");
        let hub = apps.join("simpleengine-setup.desktop");
        // Jusqu'à la 0.2.1, SimpleEngine Setup avait son propre raccourci.
        let _ = std::fs::remove_file(&hub);
        if state.system.start_menu {
            std::fs::create_dir_all(&apps).map_err(|e| SetupError::io(&apps, e))?;
            let entry = desktop_entry(
                crate::PRODUCT,
                &setup,
                root,
                "Le moteur de jeu piloté par l'IA",
                &icon,
            );
            if !keep || main.is_file() {
                std::fs::write(&main, entry).map_err(|e| SetupError::io(&main, e))?;
            }
        } else {
            let _ = std::fs::remove_file(&main);
        }
    }
    if let Some(desk) = desktop_dir() {
        let link = desk.join("simpleengine.desktop");
        if state.system.desktop_shortcut && desk.is_dir() && (!keep || link.is_file()) {
            let entry = desktop_entry(crate::PRODUCT, &setup, root, "SimpleEngine", &icon);
            std::fs::write(&link, entry).map_err(|e| SetupError::io(&link, e))?;
            // Sans le droit d'exécution, plusieurs bureaux (Cinnamon, XFCE) refusent d'ouvrir
            // un raccourci posé sur le bureau.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&link, std::fs::Permissions::from_mode(0o755))
                    .map_err(|e| SetupError::io(&link, e))?;
            }
        } else if !keep {
            let _ = std::fs::remove_file(&link);
        }
    }
    Ok(())
}

/// Vrai s'il manque le raccourci du menu Démarrer ou celui du bureau.
pub fn shortcuts_missing() -> Result<bool> {
    if cfg!(windows) {
        let found = powershell(PS_SHORTCUTS, &[], "recherche des raccourcis")?;
        return Ok(found != "1 1");
    }
    let menu = applications_dir().is_none_or(|d| d.join("simpleengine.desktop").is_file());
    // Sans dossier « Bureau », aucun raccourci n'y est possible.
    let desk =
        desktop_dir().is_none_or(|d| !d.is_dir() || d.join("simpleengine.desktop").is_file());
    Ok(!(menu && desk))
}

/// Retire raccourcis, entrée de désinstallation et association de fichiers.
pub fn unintegrate(root: &Path) -> Result<()> {
    if cfg!(windows) {
        powershell(
            PS_UNINTEGRATE,
            &[
                ("SE_KEY", UNINSTALL_KEY.to_string()),
                ("SE_PROGID", PROG_ID.to_string()),
                ("SE_ROOT", root.display().to_string()),
            ],
            "suppression des raccourcis",
        )?;
        return Ok(());
    }
    associate_projects(None)?;
    if let Some(apps) = applications_dir() {
        let _ = std::fs::remove_file(apps.join("simpleengine.desktop"));
        let _ = std::fs::remove_file(apps.join("simpleengine-setup.desktop"));
    }
    if let Some(desk) = desktop_dir() {
        let _ = std::fs::remove_file(desk.join("simpleengine.desktop"));
    }
    Ok(())
}

/// Au-delà, l'accueil se ferme même si l'éditeur ne s'est pas annoncé.
const OPENING_LIMIT: Duration = Duration::from_secs(45);
/// Même chose pour une version d'avant l'accueil, qui ne s'annonce jamais.
const OPENING_LIMIT_OLD: Duration = Duration::from_secs(5);

/// Un éditeur qui démarre.
#[derive(Debug)]
pub struct Launched {
    child: Child,
    ready: PathBuf,
    since: Instant,
    limit: Duration,
}

impl Launched {
    /// `Ok(true)` : sa fenêtre est affichée, ou il est temps de lui laisser la place.
    ///
    /// # Errors
    /// L'éditeur s'est arrêté avant de s'afficher.
    pub fn poll(&mut self) -> Result<bool> {
        if self.ready.is_file() {
            return Ok(true);
        }
        match self.child.try_wait() {
            Ok(Some(status)) if !status.success() => Err(SetupError::System(format!(
                "l'éditeur s'est arrêté avant de s'afficher ({status}). « Versions et réparation », puis « Réparer », remet ses fichiers en état."
            ))),
            Ok(Some(_)) => Ok(true),
            _ => Ok(self.since.elapsed() >= self.limit),
        }
    }
}

impl Drop for Launched {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.ready);
    }
}

/// Lance l'éditeur de la version courante (dossier de travail = dossier de la version).
pub fn launch(root: &Path, state: &InstallState, args: &[String]) -> Result<Launched> {
    let exe = state
        .current_exe(root)
        .ok_or_else(|| SetupError::NotInstalled {
            version: "courante".into(),
            installed: state.installed_list(),
        })?;
    launch_exe(root, &exe, args)
}

/// Ouvre un projet (dossier ou `.seproj`) avec la version qui l'a enregistré (phase 157), ou
/// avec la version courante s'il n'en indique aucune.
pub fn launch_project(root: &Path, state: &InstallState, project: &Path) -> Result<Launched> {
    let dir = project_dir_for(project);
    let args = ["--project".to_owned(), dir.display().to_string()];
    let Some(engine) = project_engine(project) else {
        return launch(root, state, &args);
    };
    let version = state.version_for(&engine).ok_or_else(|| {
        SetupError::System(format!(
            "ce projet vient de SimpleEngine {engine}, plus récent que les versions installées ({}). Mets SimpleEngine à jour, puis ouvre à nouveau le projet",
            state.installed_list()
        ))
    })?;
    launch_exe(
        root,
        &root.join(&version.dir).join(&version.main_exe),
        &args,
    )
}

/// Vrai si l'exécutable est celui d'une version qui annonce sa fenêtre (après la 0.2.1).
fn announces(dir: &Path) -> bool {
    dir.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|v| crate::version::is_newer(v, "0.2.1"))
}

fn launch_exe(root: &Path, exe: &Path, args: &[String]) -> Result<Launched> {
    let dir = exe
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root.to_path_buf());
    let ready = std::env::temp_dir().join(format!("simpleengine-ouvert-{}", std::process::id()));
    let _ = std::fs::remove_file(&ready);
    let child = Command::new(exe)
        .args(args)
        .env(se_starter::READY_ENV, &ready)
        .current_dir(&dir)
        .spawn()
        .map_err(|e| SetupError::io(exe, e))?;
    Ok(Launched {
        child,
        ready,
        since: Instant::now(),
        limit: if announces(&dir) {
            OPENING_LIMIT
        } else {
            OPENING_LIMIT_OLD
        },
    })
}

/// Ouvre une adresse web dans le navigateur par défaut.
pub fn open_url(url: &str) -> Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(SetupError::System(format!("adresse refusée : {url}")));
    }
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("explorer.exe");
        c.arg(url);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    quiet(&mut cmd)
        .spawn()
        .map(|_| ())
        .map_err(|e| SetupError::System(format!("impossible d'ouvrir {url} : {e}")))
}

/// Supprime le dossier d'installation après la fermeture de ce programme (Windows ne
/// permet pas à un exécutable de se supprimer lui-même pendant qu'il tourne).
#[cfg(not(windows))]
pub fn schedule_self_delete(root: &Path) -> Result<()> {
    let _ = std::fs::remove_dir_all(root);
    Ok(())
}

/// Ligne de commande `cmd.exe` de la suppression différée. Elle est passée telle quelle
/// (`raw_arg`) : avec `args`, Rust échappe les guillemets en `\"`, que `cmd.exe` ne comprend
/// pas, et `rmdir` échouait en laissant le dossier sur le disque.
#[cfg_attr(not(windows), allow(dead_code))]
fn self_delete_line(root: &Path) -> String {
    format!(
        "/D /C \"ping 127.0.0.1 -n 3 > nul & rmdir /s /q \"{}\"\"",
        root.display()
    )
}

/// Supprime `root` (dossier d'installation, contenant ce programme) quelques secondes après
/// la fin du processus.
#[cfg(windows)]
pub fn schedule_self_delete(root: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new("cmd.exe");
    cmd.raw_arg(self_delete_line(root));
    // Le dossier courant ne doit pas être dans `root`, sinon Windows refuse de le supprimer.
    cmd.current_dir(std::env::temp_dir());
    quiet(&mut cmd)
        .spawn()
        .map(|_| ())
        .map_err(|e| SetupError::System(format!("suppression différée impossible : {e}")))
}

/// Texte du presse-papiers (pour coller un chemin), si disponible.
pub fn clipboard_text() -> Option<String> {
    let out = if cfg!(windows) {
        powershell("Get-Clipboard -Raw", &[], "presse-papiers").ok()
    } else {
        run(Command::new("wl-paste").arg("-n"), "wl-paste")
            .or_else(|_| {
                run(
                    Command::new("xclip").args(["-o", "-selection", "clipboard"]),
                    "xclip",
                )
            })
            .ok()
    }?;
    let line = out.lines().next()?.trim().to_string();
    (!line.is_empty()).then_some(line)
}

/// Version du moteur inscrite dans un `.seproj` (clé `engine`), ou dans le seul `.seproj` du
/// dossier donné.
pub fn project_engine(path: &Path) -> Option<String> {
    let file = if path.is_dir() {
        let mut found = std::fs::read_dir(path)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "seproj"));
        let only = found.next()?;
        if found.next().is_some() {
            return None;
        }
        only
    } else {
        path.to_path_buf()
    };
    let text = std::fs::read_to_string(file).ok()?;
    text.lines()
        .map(str::trim)
        .take_while(|l| !l.starts_with('['))
        .find_map(|l| l.strip_prefix("engine")?.trim_start().strip_prefix('='))
        .and_then(|v| v.split('"').nth(1).map(str::to_owned))
}

/// Dossier du projet à ouvrir pour un fichier `.seproj` (double-clic dans l'explorateur).
pub fn project_dir_for(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::InstalledVersion;

    #[test]
    fn self_delete_line_quotes_path_for_cmd() {
        let line = self_delete_line(Path::new(
            r"C:\Users\Jo Doe\AppData\Local\Programs\SimpleEngine",
        ));
        assert_eq!(
            line,
            r#"/D /C "ping 127.0.0.1 -n 3 > nul & rmdir /s /q "C:\Users\Jo Doe\AppData\Local\Programs\SimpleEngine"""#
        );
        assert!(
            !line.contains("\\\""),
            "aucun guillemet échappé façon C : {line}"
        );
    }

    #[test]
    fn a_project_opens_with_the_version_that_saved_it() {
        let dir = std::env::temp_dir().join(format!("se-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("jeu.seproj");
        std::fs::write(
            &file,
            "version = 1\nengine = \"0.2.1\" # moteur\nname = \"a\"\n[mods]\nengine = \"9.9.9\"\n",
        )
        .unwrap();
        assert_eq!(project_engine(&file).as_deref(), Some("0.2.1"));
        assert_eq!(project_engine(&dir).as_deref(), Some("0.2.1"));
        std::fs::remove_dir_all(&dir).unwrap();

        let version = |v: &str| InstalledVersion {
            version: v.into(),
            dir: format!("versions/{v}"),
            components: Vec::new(),
            size: 0,
            installed_at: 0,
            main_exe: "bin/editor".into(),
        };
        let mut state = InstallState::default();
        for v in ["0.2.0", "0.2.3", "0.3.0", "0.4.0"] {
            state.upsert(version(v));
        }
        state.current = Some("0.3.0".into());
        let pick = |s: &InstallState, e: &str| s.version_for(e).map(|v| v.version.clone());
        // Même mineure, dernier correctif ; les autres versions restent installées à côté.
        assert_eq!(pick(&state, "0.2.1").as_deref(), Some("0.2.3"));
        assert_eq!(pick(&state, "0.4.0").as_deref(), Some("0.4.0"));
        // Version du projet absente : la courante si elle est plus récente.
        assert_eq!(pick(&state, "0.1.0").as_deref(), Some("0.3.0"));
        // Projet plus récent que tout ce qui est installé.
        assert_eq!(pick(&state, "0.5.0"), None);
    }
}
