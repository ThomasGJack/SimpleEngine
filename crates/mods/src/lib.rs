//! **Greffe** : les mods des jeux SimpleEngine.
//!
//! Phase 86 (Greffe 1) : un mod est un dossier ou une archive `.semod` avec un manifeste
//! `mod.toml` ([`ModManifest`] : id, auteurs, semver, licence, compatibilité, dépendances,
//! permissions, côté, signature ed25519). Il s'installe dans `mods/` et se pose sur le jeu
//! compilé par un système de fichiers en couches ([`activate`]) : le `.sepak` reste intact,
//! seuls les assets marqués remplaçables peuvent être remplacés, et les données moddables
//! se modifient par patchs ([`merge_patch`] RFC 7386 avec fusion des tableaux par `id`,
//! [`json_patch`] RFC 6902). Les conflits entre mods sans lien de dépendance sont nommés.
//!
//! Phase 87 (Greffe 2) : les scripts Luau des mods tournent dans un hôte à part
//! ([`ModRuntime`]) : permissions par API, exports et bus d'événements à espaces de noms,
//! hooks du créateur, désactivation après plantages, kill switch, mode sans échec et
//! bissection ([`bisect`]).
//!
//! Phase 88 (Greffe 3) : le serveur impose ses mods ([`publish_server_mods`]), le client
//! les télécharge par hash ([`download_mods`]) et le serveur vérifie leurs empreintes au
//! handshake ([`ModPolicy`]).
//!
//! Phase 89 (Greffe 4) : dépôt de mods ([`ModRegistry`] : publication, recherche, notes,
//! installation en un clic, mises à jour avec journal), profils ([`Profiles`]), modpacks
//! `.semodpack` et codes courts ([`ModPack`]), graphe des dépendances.
//!
//! Ce qui est moddable est décidé par le créateur du jeu dans la section `[mods]` du
//! `.seproj` ([`se_build::ModsSettings`]), désactivée par défaut.

mod error;
pub mod manifest;
pub mod net;
pub mod order;
pub mod pack;
pub mod package;
pub mod patch;
pub mod portal;
pub mod registry;
pub mod runtime;
pub mod safety;
pub mod vfs;

pub use error::ModError;
pub use manifest::{
    KNOWN_PERMISSIONS, MOD_EXTENSION, MOD_FORMAT_VERSION, MOD_MANIFEST, ModCompat, ModManifest,
    ModNative, ModPermissions, ModSide, ModSideSection, ModSignature, is_valid_id, lenient_version,
    native_platform,
};
pub use net::{
    ClientMod, DownloadedMods, MOD_ARCHIVE_DIR, MOD_LIST_FILE, MOD_LIST_VERSION, ModPolicy,
    ServerModEntry, ServerModList, ServerMods, cached_archive, cleanup_mod_data, download_mods,
    download_mods_with, fetch_mod_list, migrate_mod_data, publish_server_mods,
};
pub use order::{LoadOrder, dependency_graph, load_order};
pub use pack::{
    MODPACK_EXTENSION, MODPACK_VERSION, ModPack, PackEntry, SHORT_CODE_LEN, normalize_code,
};
pub use package::{
    ExtractLimits, ModPackage, SignatureState, files_hash, generate_key, list_mod_files, sign_mod,
    verify, write_semod,
};
pub use patch::{diff_paths, json_patch, merge_patch};
pub use portal::{portal_install, portal_search};
pub use registry::{
    BrowseSort, DEFAULT_PROFILE, ModRegistry, PROFILES_DIR, Profile, Profiles, REGISTRY_FILE,
    REGISTRY_VERSION, RegistryMod, RegistryVersion,
};
pub use runtime::{
    ALWAYS_ALLOWED, DEPRECATED, GATED, MAX_CRASHES, MOD_API_VERSION, ModRuntime, ModRuntimeConfig,
    ModStatus, denied_tables, run_mods,
};
pub use safety::{CRASH_MARKER, CrashGuard, bisect};
pub use vfs::{
    GameInfo, JSON_PATCH_SUFFIX, LoadPolicy, MERGE_PATCH_SUFFIX, ModLayer, ModsActivation,
    RefusedMod, activate, find_mods,
};
