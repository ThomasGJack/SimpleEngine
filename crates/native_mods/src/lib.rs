//! Greffe 5 (phase 90) : mods natifs (DLL).
//!
//! Un mod natif apporte une bibliothèque C (`[native] libraries` dans `mod.toml`). C'est la
//! seule porte vers du code non sandboxé, d'où des règles strictes :
//!
//! - installé **à la main** seulement (jamais en un clic depuis un dépôt, jamais téléchargé
//!   par un serveur : voir `se_mods`) ;
//! - chargé **après confirmation du joueur**, une fois par empreinte de fichiers (un mod
//!   modifié redemande) ; l'avertissement dit clairement que le code a tous les droits ;
//! - refusé par les serveurs avec anti-triche (`ModPolicy::check_native`).
//!
//! ABI : la bibliothèque exporte `se_native_mod_api_version() -> u32` (doit valoir
//! [`NATIVE_API_VERSION`]), `se_native_mod_init() -> i32` (0 = succès) et, en option,
//! `se_native_mod_call(i64) -> i64`.
//!
//! Ce crate est le **seul** du moteur autorisé à charger une bibliothèque : il porte sa
//! propre exception à `unsafe` (docs/decisions.md, « Greffe 5 »), limitée aux appels de
//! `libloading` ci-dessous.

#![allow(unsafe_code)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use se_mods::{ModPackage, SignatureState};

/// Version de l'ABI des mods natifs.
pub const NATIVE_API_VERSION: u32 = 1;
/// Fichier des consentements du joueur (une ligne `id empreinte` par mod accepté).
pub const CONSENT_FILE: &str = "natifs_acceptes.txt";

/// Erreur d'un mod natif.
#[derive(Debug, thiserror::Error)]
pub enum NativeError {
    /// Le mod n'a pas de code natif pour cette plateforme.
    #[error("mod « {id} » : {reason}")]
    Missing {
        /// Mod.
        id: String,
        /// Ce qui manque.
        reason: String,
    },
    /// Le joueur a refusé.
    #[error("mod natif « {0} » non chargé : le joueur a refusé")]
    Declined(String),
    /// Bibliothèque illisible ou ABI incompatible.
    #[error("mod natif « {id} » ({path}) : {reason}")]
    Load {
        /// Mod.
        id: String,
        /// Bibliothèque.
        path: String,
        /// Raison.
        reason: String,
    },
    /// Fichier de consentement impossible à écrire.
    #[error("« {path} » : {reason}")]
    Io {
        /// Fichier.
        path: String,
        /// Raison.
        reason: String,
    },
}

/// Ce que le joueur voit avant de charger un mod natif.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeWarning {
    /// Mod.
    pub id: String,
    /// Nom affiché.
    pub name: String,
    /// Bibliothèque qui sera chargée.
    pub library: PathBuf,
    /// Clé de l'auteur si le mod est signé.
    pub author_key: Option<String>,
    /// Texte de l'avertissement.
    pub text: String,
}

/// Consentements du joueur, par mod et empreinte de fichiers.
#[derive(Debug, Clone)]
pub struct NativeConsent {
    path: PathBuf,
    granted: BTreeSet<String>,
}

impl NativeConsent {
    /// Lit les consentements rangés dans `dir` (profil du joueur).
    #[must_use]
    pub fn open(dir: &Path) -> Self {
        let path = dir.join(CONSENT_FILE);
        let granted = std::fs::read_to_string(&path)
            .map(|t| t.lines().map(str::to_owned).collect())
            .unwrap_or_default();
        Self { path, granted }
    }

    fn key(id: &str, hash: &str) -> String {
        format!("{id} {hash}")
    }

    /// `true` si ce mod, dans cette version exacte, a déjà été accepté.
    #[must_use]
    pub fn is_granted(&self, id: &str, hash: &str) -> bool {
        self.granted.contains(&Self::key(id, hash))
    }

    /// Note l'accord du joueur.
    ///
    /// # Errors
    /// Écriture impossible.
    pub fn grant(&mut self, id: &str, hash: &str) -> Result<(), NativeError> {
        self.granted.insert(Self::key(id, hash));
        self.save()
    }

    /// Retire l'accord donné à un mod (toutes versions).
    ///
    /// # Errors
    /// Écriture impossible.
    pub fn revoke(&mut self, id: &str) -> Result<(), NativeError> {
        let prefix = format!("{id} ");
        self.granted.retain(|k| !k.starts_with(&prefix));
        self.save()
    }

    fn save(&self) -> Result<(), NativeError> {
        let io = |e: &dyn std::fmt::Display| NativeError::Io {
            path: self.path.display().to_string(),
            reason: e.to_string(),
        };
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io(&e))?;
        }
        let text: Vec<&str> = self.granted.iter().map(String::as_str).collect();
        std::fs::write(&self.path, text.join("\n")).map_err(|e| io(&e))
    }
}

/// Un mod natif chargé. La bibliothèque reste chargée tant que la valeur vit.
pub struct NativeMod {
    /// Mod.
    pub id: String,
    /// Version d'ABI annoncée.
    pub api_version: u32,
    library: libloading::Library,
    path: PathBuf,
}

impl std::fmt::Debug for NativeMod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeMod")
            .field("id", &self.id)
            .field("api_version", &self.api_version)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

type ApiVersionFn = extern "C" fn() -> u32;
type InitFn = extern "C" fn() -> i32;
type CallFn = extern "C" fn(i64) -> i64;

impl NativeMod {
    /// Appelle `se_native_mod_call(x)` si la bibliothèque l'exporte.
    ///
    /// # Errors
    /// Symbole absent.
    pub fn call(&self, x: i64) -> Result<i64, NativeError> {
        // SAFETY : le symbole est déclaré par l'ABI des mods natifs avec cette signature ;
        // le joueur a accepté de charger ce code (voir le module).
        let f = unsafe { self.library.get::<CallFn>(b"se_native_mod_call\0") }
            .map_err(|e| self.err(&e))?;
        Ok(f(x))
    }

    fn err(&self, e: &dyn std::fmt::Display) -> NativeError {
        NativeError::Load {
            id: self.id.clone(),
            path: self.path.display().to_string(),
            reason: e.to_string(),
        }
    }
}

/// Avertissement à montrer au joueur pour ce mod.
///
/// # Errors
/// Pas de bibliothèque pour cette plateforme.
pub fn warning(pkg: &ModPackage) -> Result<NativeWarning, NativeError> {
    let m = &pkg.manifest;
    let rel = m.native_library().ok_or_else(|| NativeError::Missing {
        id: m.id.clone(),
        reason: format!(
            "aucune bibliothèque native pour {} ; plateformes du mod : {}",
            se_mods::native_platform(),
            m.native
                .as_ref()
                .map(|n| n.libraries.keys().cloned().collect::<Vec<_>>().join(", "))
                .unwrap_or_else(|| "aucune (mod sans [native])".to_owned())
        ),
    })?;
    let author_key = match &pkg.signature {
        SignatureState::Signed(k) => Some(k.clone()),
        SignatureState::Unsigned => None,
    };
    let text = format!(
        "ATTENTION : « {} » contient du code natif ({rel}). Ce code n'est pas dans la sandbox : \
         il a tous les droits sur votre ordinateur (fichiers, réseau, comptes). Ne l'acceptez que \
         si vous faites confiance à son auteur{}. Les serveurs avec anti-triche refuseront ce mod.",
        m.name,
        author_key
            .as_ref()
            .map(|k| format!(" (clé {k})"))
            .unwrap_or_else(|| ", qui n'a pas signé le mod".to_owned())
    );
    Ok(NativeWarning {
        id: m.id.clone(),
        name: m.name.clone(),
        library: pkg.root.join(rel),
        author_key,
        text,
    })
}

/// Charge un mod natif. Sans accord déjà donné pour cette empreinte, `ask` montre
/// l'avertissement au joueur ; `false` = rien n'est chargé.
///
/// # Errors
/// Pas de bibliothèque, refus du joueur, bibliothèque illisible, ABI incompatible,
/// initialisation en échec.
pub fn load_native(
    pkg: &ModPackage,
    consent: &mut NativeConsent,
    ask: &mut dyn FnMut(&NativeWarning) -> bool,
) -> Result<NativeMod, NativeError> {
    let warn = warning(pkg)?;
    let id = pkg.id().to_owned();
    if !consent.is_granted(&id, &pkg.files_hash) {
        if !ask(&warn) {
            return Err(NativeError::Declined(id));
        }
        consent.grant(&id, &pkg.files_hash)?;
    }
    let path = warn.library;
    let fail = |reason: String| NativeError::Load {
        id: id.clone(),
        path: path.display().to_string(),
        reason,
    };
    // SAFETY : charger une bibliothèque exécute son code d'initialisation ; c'est précisément
    // ce que le joueur vient d'accepter. Exception à `unsafe` limitée à ce crate.
    let library = unsafe { libloading::Library::new(&path) }.map_err(|e| fail(e.to_string()))?;
    // SAFETY : symboles de l'ABI des mods natifs, signatures fixées par ce module.
    let version = unsafe { library.get::<ApiVersionFn>(b"se_native_mod_api_version\0") }
        .map_err(|e| fail(format!("symbole se_native_mod_api_version absent : {e}")))?;
    let api_version = version();
    if api_version != NATIVE_API_VERSION {
        return Err(fail(format!(
            "ABI native {api_version}, le moteur attend {NATIVE_API_VERSION}"
        )));
    }
    // SAFETY : idem.
    let init = unsafe { library.get::<InitFn>(b"se_native_mod_init\0") }
        .map_err(|e| fail(format!("symbole se_native_mod_init absent : {e}")))?;
    let code = init();
    if code != 0 {
        return Err(fail(format!("initialisation en échec (code {code})")));
    }
    Ok(NativeMod {
        id,
        api_version,
        library,
        path,
    })
}
