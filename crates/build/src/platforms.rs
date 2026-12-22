//! Plateformes de distribution (phase 61) : Windows, Linux, macOS, Steam Deck, et Android
//! (phase 147, voir [`crate::android`]).
//!
//! - **Linux** : exécutable + `data.sepak` (+ `libsteam_api.so` cherchée à côté grâce au
//!   `rpath $ORIGIN`), lanceur `.desktop`.
//! - **Steam Deck** : même binaire que Linux (SteamOS), même dépôt Steam ; le runtime détecte
//!   le Deck et applique son profil (1280×800, plein écran, manette d'abord). Le build ajoute
//!   `steam_deck.txt`, la liste de contrôle « Deck Verified » à remplir.
//! - **macOS** : paquet `<Jeu>.app` (`Contents/MacOS`, `Contents/Resources/data.sepak`,
//!   icône `.icns`, `Info.plist`) ; le runtime cherche l'archive dans `../Resources`.

use std::path::{Path, PathBuf};

use crate::BuildError;
use crate::project::{ProjectFile, SteamSettings};

/// Plateforme visée par un build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DistPlatform {
    /// Windows (x86_64, MSVC, CRT statique).
    Windows,
    /// Linux (x86_64, glibc).
    Linux,
    /// macOS (Apple Silicon par défaut).
    MacOs,
    /// Steam Deck (SteamOS, x86_64) : binaire Linux + profil Deck.
    SteamDeck,
    /// Android (téléphones et tablettes, arm64) : `<Jeu>.apk`.
    Android,
}

impl DistPlatform {
    /// Toutes les plateformes, dans l'ordre des menus.
    pub const ALL: [Self; 5] = [
        Self::Windows,
        Self::Linux,
        Self::MacOs,
        Self::SteamDeck,
        Self::Android,
    ];

    /// Nom court : `windows`, `linux`, `macos`, `steamdeck`, `android`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::MacOs => "macos",
            Self::SteamDeck => "steamdeck",
            Self::Android => "android",
        }
    }

    /// Plateforme depuis son nom court.
    ///
    /// # Errors
    /// Message listant les noms acceptés.
    pub fn from_name(name: &str) -> Result<Self, String> {
        let wanted = match name {
            "steam_deck" | "deck" => "steamdeck",
            "mac" | "osx" => "macos",
            other => other,
        };
        Self::ALL
            .into_iter()
            .find(|p| p.name() == wanted)
            .ok_or_else(|| {
                format!(
                    "plateforme « {name} » inconnue ; plateformes : {} (iOS et consoles : \
                     non pris en charge)",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }

    /// Cible Rust par défaut.
    #[must_use]
    pub fn default_target(self) -> &'static str {
        match self {
            Self::Windows => "x86_64-pc-windows-msvc",
            Self::Linux | Self::SteamDeck => "x86_64-unknown-linux-gnu",
            Self::MacOs => "aarch64-apple-darwin",
            Self::Android => "aarch64-linux-android",
        }
    }

    /// Plateforme de la machine qui compile.
    #[must_use]
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }

    /// Plateforme d'une cible Rust (`None` : cible non prise en charge).
    #[must_use]
    pub fn from_target(target: &str) -> Option<Self> {
        if target.contains("windows") {
            Some(Self::Windows)
        } else if target.contains("apple-darwin") {
            Some(Self::MacOs)
        } else if target.contains("android") {
            Some(Self::Android)
        } else if target.contains("linux") {
            Some(Self::Linux)
        } else {
            None
        }
    }

    /// Dépôt Steam de cette plateforme (le Deck partage celui de Linux).
    #[must_use]
    pub fn depot(self, steam: &SteamSettings) -> u32 {
        match self {
            Self::Windows => steam.depot(),
            // Steam ne distribue pas de jeu Android : `sebuild` refuse les deux ensemble.
            Self::Linux | Self::SteamDeck | Self::Android => steam.linux_depot(),
            Self::MacOs => steam.macos_depot(),
        }
    }

    /// Nom du système pour Steamworks (`windows`, `linux`, `macos`).
    #[must_use]
    pub fn steam_os(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux | Self::SteamDeck | Self::Android => "linux",
            Self::MacOs => "macos",
        }
    }
}

/// Fichiers propres à la plateforme, après la copie de l'exécutable et de l'archive dans
/// `game/`. Renvoie le chemin final de l'exécutable et les fichiers ajoutés.
///
/// # Errors
/// Écriture impossible.
pub fn finish_platform(
    platform: DistPlatform,
    project: &ProjectFile,
    game_dir: &Path,
    executable: &Path,
    pak: &Path,
    workspace: &Path,
) -> Result<(PathBuf, Vec<PathBuf>), BuildError> {
    match platform {
        // Tout est déjà dans l'APK.
        DistPlatform::Windows | DistPlatform::Android => Ok((executable.to_path_buf(), Vec::new())),
        DistPlatform::Linux => {
            make_executable(executable)?;
            let desktop = write_desktop_entry(project, game_dir)?;
            Ok((executable.to_path_buf(), vec![desktop]))
        }
        DistPlatform::SteamDeck => {
            make_executable(executable)?;
            let desktop = write_desktop_entry(project, game_dir)?;
            let checklist = game_dir.join(DECK_CHECKLIST);
            write(&checklist, &deck_checklist(project))?;
            Ok((executable.to_path_buf(), vec![desktop, checklist]))
        }
        DistPlatform::MacOs => mac_bundle(project, game_dir, executable, pak, workspace),
    }
}

/// Liste de contrôle « Deck Verified » écrite dans les builds Steam Deck.
pub const DECK_CHECKLIST: &str = "steam_deck.txt";

fn deck_checklist(project: &ProjectFile) -> String {
    format!(
        "{name} — liste de contrôle Steam Deck (Deck Verified)\n\
         Généré par sebuild. Outil MCP : deck_check (vérifie input.toml).\n\n\
         [x] Binaire Linux natif (pas besoin de Proton)\n\
         [x] Profil Deck appliqué au lancement : 1280×800 plein écran, texte ≥ 1,25×, \
         préréglage de rendu « bas », 60 i/s\n\
         [ ] Chaque action d'input.toml a une liaison manette (deck_check)\n\
         [ ] Aucun texte à saisir sans clavier virtuel (Steam + X)\n\
         [ ] Textes lisibles à 1280×800 (capture : client --deck)\n\
         [ ] Icônes de boutons manette (pas « Appuyez sur Entrée »)\n\
         [ ] Lancement sans lanceur tiers ni fenêtre de compte\n",
        name = project.name
    )
}

/// Lanceur `.desktop` (menus Linux, mode Bureau du Deck).
fn write_desktop_entry(project: &ProjectFile, game_dir: &Path) -> Result<PathBuf, BuildError> {
    let exe = project.executable_name();
    let path = game_dir.join(format!("{exe}.desktop"));
    let text = format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec=sh -c 'cd \"$(dirname \"$0\")\" && \
         ./{exe}' %k\nTerminal=false\nCategories=Game;\n",
        project.name.replace('\n', " ")
    );
    write(&path, &text)?;
    Ok(path)
}

/// Paquet macOS `<Jeu>.app`.
fn mac_bundle(
    project: &ProjectFile,
    game_dir: &Path,
    executable: &Path,
    pak: &Path,
    workspace: &Path,
) -> Result<(PathBuf, Vec<PathBuf>), BuildError> {
    let exe = project.executable_name();
    let contents = game_dir.join(format!("{exe}.app")).join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    for dir in [&macos, &resources] {
        std::fs::create_dir_all(dir).map_err(|e| BuildError::io(dir, &e))?;
    }
    let bundled_exe = macos.join(&exe);
    rename(executable, &bundled_exe)?;
    make_executable(&bundled_exe)?;
    let bundled_pak = resources.join(crate::DIST_PAK_NAME);
    rename(pak, &bundled_pak)?;
    // La bibliothèque Steam reste à côté de l'exécutable (rpath @executable_path).
    let steam_lib = game_dir.join("libsteam_api.dylib");
    if steam_lib.is_file() {
        rename(&steam_lib, &macos.join("libsteam_api.dylib"))?;
    }
    let mut files = vec![bundled_exe.clone(), bundled_pak];
    let icon = workspace.join("assets/branding/macos/simpleengine.icns");
    let icon_line = if icon.is_file() {
        let to = resources.join("icon.icns");
        std::fs::copy(&icon, &to).map_err(|e| BuildError::io(&icon, &e))?;
        files.push(to);
        "\t<key>CFBundleIconFile</key>\n\t<string>icon</string>\n"
    } else {
        ""
    };
    let plist = contents.join("Info.plist");
    write(&plist, &info_plist(project, &exe, icon_line))?;
    files.push(plist);
    Ok((bundled_exe, files))
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn info_plist(project: &ProjectFile, exe: &str, icon_line: &str) -> String {
    let id: String = exe
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    // Sans ce texte, macOS arrête un programme qui ouvre le micro.
    let microphone = if project.multiplayer.is_some() {
        "\t<key>NSMicrophoneUsageDescription</key>\n\t<string>Parler aux autres joueurs.</string>\n"
    } else {
        ""
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\
         \t<key>CFBundleName</key>\n\t<string>{name}</string>\n\
         \t<key>CFBundleDisplayName</key>\n\t<string>{name}</string>\n\
         \t<key>CFBundleExecutable</key>\n\t<string>{exe}</string>\n\
         \t<key>CFBundleIdentifier</key>\n\t<string>fr.simplegames.{id}</string>\n\
         \t<key>CFBundleVersion</key>\n\t<string>{version}</string>\n\
         \t<key>CFBundleShortVersionString</key>\n\t<string>{version}</string>\n\
         \t<key>CFBundlePackageType</key>\n\t<string>APPL</string>\n\
         {icon_line}{microphone}\
         \t<key>LSMinimumSystemVersion</key>\n\t<string>11.0</string>\n\
         \t<key>LSApplicationCategoryType</key>\n\t<string>public.app-category.games</string>\n\
         \t<key>NSHighResolutionCapable</key>\n\t<true/>\n\
         </dict>\n</plist>\n",
        name = xml_escape(&project.name),
        exe = xml_escape(exe),
        version = xml_escape(&project.game_version),
    )
}

#[cfg(unix)]
pub(crate) fn make_executable(path: &Path) -> Result<(), BuildError> {
    use std::os::unix::fs::PermissionsExt;
    let mut perm = std::fs::metadata(path)
        .map_err(|e| BuildError::io(path, &e))?
        .permissions();
    perm.set_mode(perm.mode() | 0o755);
    std::fs::set_permissions(path, perm).map_err(|e| BuildError::io(path, &e))
}

/// Sous Windows, les droits d'exécution Unix ne s'appliquent pas (archive faite sur Linux
/// ou macOS, ou `chmod +x` côté joueur ; Steam les conserve).
#[cfg(not(unix))]
pub(crate) fn make_executable(_path: &Path) -> Result<(), BuildError> {
    Ok(())
}

fn rename(from: &Path, to: &Path) -> Result<(), BuildError> {
    std::fs::rename(from, to).map_err(|e| BuildError::io(from, &e))
}

fn write(path: &Path, text: &str) -> Result<(), BuildError> {
    std::fs::write(path, text).map_err(|e| BuildError::io(path, &e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_targets_and_depots() {
        assert_eq!(DistPlatform::from_name("deck"), Ok(DistPlatform::SteamDeck));
        assert!(
            DistPlatform::from_name("switch")
                .unwrap_err()
                .contains("steamdeck")
        );
        assert_eq!(
            DistPlatform::from_target("aarch64-apple-darwin"),
            Some(DistPlatform::MacOs)
        );
        assert_eq!(
            DistPlatform::SteamDeck.default_target(),
            "x86_64-unknown-linux-gnu"
        );
        let steam: SteamSettings = toml::from_str("app_id = 480").unwrap();
        let depots = DistPlatform::ALL.map(|p| p.depot(&steam));
        assert_eq!(depots, [481, 482, 483, 482, 482]);
    }
}
