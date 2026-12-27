//! Mention de licence livrée avec chaque jeu : la condition 2 de `EXCEPTION-JEUX.md`.
//!
//! Le même fichier donne les briques d'autres auteurs embarquées (paquets Rust, Luau, polices,
//! données) et le texte de leurs licences, que la plupart demandent de joindre.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{BuildError, DistPlatform};

/// Fichier des licences, à côté du jeu.
pub const LICENCES_FILE: &str = "LICENCES.txt";
/// Ligne d'auteur à conserver, la même que dans `EXCEPTION-JEUX.md`.
pub const REQUIRED_NOTICE: &str = "Required Notice: Copyright (c) 2026 Thomas G. (SimpleGames) et les contributeurs de SimpleEngine — https://github.com/ThomasGJack/SimpleEngine";

/// Début de la partie écrite par le build : ce qui suit est refait à chaque fois.
const THIRD_PARTY_TITLE: &str = "=== Logiciels et données d'autres auteurs ===";
/// Liste générée par `tests/licences.rs` depuis `Cargo.lock`.
const THIRD_PARTY: &str = include_str!("../data/licences/tiers.json");

/// Programme distribué : chacun a sa liste, car il n'embarque pas les mêmes briques.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    /// Jeu exporté pour une plateforme.
    Game {
        /// Plateforme du jeu.
        platform: DistPlatform,
        /// Compilé avec Steamworks.
        steam: bool,
    },
    /// Serveur livré avec un jeu en ligne.
    Server(DistPlatform),
    /// Jeu dans le navigateur.
    Web,
    /// Phase 214 : jeu solo publié, joué dans une page sans serveur.
    Page,
    /// Page des démos du site.
    Demos,
    /// Serveur d'équipe (Linux), avec le serveur de jeu des parties d'essai.
    Team,
    /// Moteur installé : éditeur, client, serveur, installeur et runtimes des jeux.
    Editor(DistPlatform),
}

impl Program {
    /// Nom dans `tiers.json` : `jeu-linux`, `steam-windows`, `serveur-macos`, `web`…
    #[must_use]
    pub fn id(self) -> String {
        let (kind, platform) = match self {
            Self::Game {
                platform,
                steam: false,
            } => ("jeu", platform),
            Self::Game { platform, .. } => ("steam", platform),
            Self::Server(platform) => ("serveur", platform),
            Self::Editor(platform) => ("editeur", platform),
            Self::Web => return "web".to_owned(),
            Self::Page => return "page".to_owned(),
            Self::Demos => return "demos".to_owned(),
            Self::Team => return "equipe".to_owned(),
        };
        // Le Steam Deck reçoit le binaire Linux.
        let platform = match platform {
            DistPlatform::SteamDeck => DistPlatform::Linux,
            other => other,
        };
        format!("{kind}-{}", platform.name())
    }
}

/// Contenu de `data/licences/tiers.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThirdParty {
    /// Version du format.
    pub version: u32,
    /// Briques, par nom puis version.
    pub components: Vec<Component>,
    /// Textes de licence, sans doublon.
    pub texts: Vec<String>,
}

/// Brique d'un autre auteur : paquet Rust, police, code repris, données.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    /// Nom.
    pub name: String,
    /// Version, vide quand la brique n'en a pas.
    pub version: String,
    /// Licence retenue.
    pub licence: String,
    /// Où trouver son code source.
    pub source: String,
    /// [`Program::id`] de chaque programme qui la contient, séparés par une espace.
    pub programs: String,
    /// Rangs dans [`ThirdParty::texts`].
    pub texts: Vec<usize>,
}

impl ThirdParty {
    /// Liste livrée avec le moteur.
    ///
    /// # Errors
    /// Fichier généré illisible.
    pub fn load() -> Result<Self, BuildError> {
        serde_json::from_str(THIRD_PARTY).map_err(|e| BuildError::Project {
            path: "crates/build/data/licences/tiers.json".to_owned(),
            reason: e.to_string(),
        })
    }

    /// Briques embarquées dans `program`.
    pub fn of(&self, program: Program) -> impl Iterator<Item = &Component> {
        let id = program.id();
        // Le serveur d'équipe est livré avec le serveur de jeu, pour les parties d'essai.
        let game = (program == Program::Team).then(|| Program::Server(DistPlatform::Linux).id());
        self.components.iter().filter(move |c| {
            let mut all = c.programs.split(' ');
            all.any(|p| p == id || Some(p) == game.as_deref())
        })
    }
}

/// Briques d'autres auteurs contenues dans `program`, avec le texte de leurs licences.
///
/// # Errors
/// [`BuildError::Project`] : liste illisible, ou vide pour ce programme.
pub fn third_party_text(program: Program) -> Result<String, BuildError> {
    let list = ThirdParty::load()?;
    let mut out = format!(
        "{THIRD_PARTY_TITLE}\n\n\
         Le moteur contient les briques ci-dessous. Chacune garde sa licence ; l'adresse mène à \
         son code source.\n\n"
    );
    let mut users: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for part in list.of(program) {
        let name = format!("{} {}", part.name, part.version);
        let name = name.trim_end();
        let _ = writeln!(out, "- {name} : {} ; {}", part.licence, part.source);
        for text in &part.texts {
            users.entry(*text).or_default().push(name.to_owned());
        }
    }
    if users.is_empty() {
        return Err(BuildError::Project {
            path: "crates/build/data/licences/tiers.json".to_owned(),
            reason: format!("aucune licence pour « {} »", program.id()),
        });
    }
    for (index, names) in users {
        let text = list.texts.get(index).map_or("", String::as_str);
        let _ = write!(
            out,
            "\n----------------------------------------\nPour : {}\n\n{text}\n",
            names.join(", ")
        );
    }
    Ok(out)
}

/// Texte des licences d'un jeu. Le `LICENCES.txt` du projet (polices, sons, images…) vient
/// d'abord ; la mention du moteur le suit, sauf s'il la contient déjà (moteur modifié, dont
/// l'adresse du code change). Les briques d'autres auteurs viennent toujours à la fin.
///
/// # Errors
/// [`BuildError::Io`] : fichier du projet présent mais illisible.
pub fn licences_text(project_dir: &Path, program: Program) -> Result<String, BuildError> {
    let path = project_dir.join(LICENCES_FILE);
    let own = if path.is_file() {
        std::fs::read_to_string(&path).map_err(|e| BuildError::io(&path, &e))?
    } else {
        String::new()
    };
    // Un `LICENCES.txt` repris d'un build précédent ne garde pas l'ancienne liste.
    let own = own.split(THIRD_PARTY_TITLE).next().unwrap_or_default();
    let own = own.trim_end();
    let gap = if own.is_empty() { "" } else { "\n\n" };
    let notice = if own.contains("Required Notice:") {
        String::new()
    } else {
        format!(
            "Ce jeu utilise SimpleEngine.\n{REQUIRED_NOTICE}\n\
             Code source du moteur : https://github.com/ThomasGJack/SimpleEngine\n\
             Licence du moteur : GNU GPL v3 ou ultérieure, avec l'exception « Jeux libres ». Elle \
             ne s'applique ni au contenu ni au code de ce jeu.\n\n"
        )
    };
    Ok(format!("{own}{gap}{notice}{}", third_party_text(program)?))
}

/// Écrit [`LICENCES_FILE`] dans `dir`.
///
/// # Errors
/// [`BuildError::Io`] : lecture ou écriture impossible.
pub(crate) fn write_licences(
    project_dir: &Path,
    dir: &Path,
    program: Program,
) -> Result<PathBuf, BuildError> {
    let path = dir.join(LICENCES_FILE);
    std::fs::write(&path, licences_text(project_dir, program)?)
        .map_err(|e| BuildError::io(&path, &e))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_is_the_one_of_the_licence() {
        let exception = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../EXCEPTION-JEUX.md");
        let text = std::fs::read_to_string(exception).unwrap();
        assert!(text.lines().any(|l| l.trim() == REQUIRED_NOTICE));
    }

    const GAME: Program = Program::Game {
        platform: DistPlatform::Linux,
        steam: false,
    };

    #[test]
    fn every_program_has_its_list() {
        let list = ThirdParty::load().unwrap();
        let mut programs = vec![Program::Web, Program::Page, Program::Demos];
        for platform in DistPlatform::ALL {
            programs.push(Program::Game {
                platform,
                steam: false,
            });
            if platform != DistPlatform::Android {
                programs.push(Program::Server(platform));
                programs.push(Program::Editor(platform));
                programs.push(Program::Game {
                    platform,
                    steam: true,
                });
            }
        }
        for program in programs {
            let text = third_party_text(program).unwrap();
            for part in list.of(program) {
                assert!(
                    text.contains(&part.source),
                    "{} : {}",
                    program.id(),
                    part.name
                );
                assert!(!part.texts.is_empty(), "{} sans texte", part.name);
            }
            let browser = matches!(program, Program::Web | Program::Demos);
            assert_eq!(text.contains("- luau0-src "), !browser, "{}", program.id());
        }
    }

    #[test]
    fn the_project_keeps_its_own_licences() {
        let dir = std::env::temp_dir().join(format!("se_licences_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(
            licences_text(&dir, GAME)
                .unwrap()
                .starts_with("Ce jeu utilise")
        );
        let file = dir.join(LICENCES_FILE);
        std::fs::write(&file, "Police Lilas : licence OFL.\n").unwrap();
        let text = licences_text(&dir, GAME).unwrap();
        assert!(text.starts_with("Police Lilas : licence OFL.\n\nCe jeu utilise"));
        assert!(text.contains(REQUIRED_NOTICE));
        // La licence MIT demande que sa mention suive le code des nœuds.
        assert!(text.contains("Permission is hereby granted"));
        // Moteur modifié : le projet donne lui-même la mention et l'adresse de son code ; les
        // autres auteurs restent cités.
        let own = format!("{REQUIRED_NOTICE}\nCode source : https://exemple.fr/moteur\n");
        std::fs::write(&file, &own).unwrap();
        let text = licences_text(&dir, GAME).unwrap();
        assert!(text.starts_with(&own));
        assert_eq!(text.matches("Required Notice:").count(), 1);
        assert!(text.contains("- wgpu "));
        // Un fichier repris d'un build précédent ne double rien.
        std::fs::write(&file, &text).unwrap();
        assert_eq!(licences_text(&dir, GAME).unwrap(), text);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
