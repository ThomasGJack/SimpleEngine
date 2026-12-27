//! Démarrer un jeu sans terminal (phase 108) : modèles de projet embarqués, création d'un
//! projet, liste des projets récents et copie des exemples.
//!
//! Le crate n'a ni fenêtre ni GPU : l'éditeur, ses outils MCP et le hub de l'installeur s'en
//! servent tous les trois. Les fichiers des modèles sont dans `templates/`.
//!
//! ```no_run
//! let parent = se_starter::default_projects_dir();
//! let project = se_starter::create_project("Mon jeu", &parent, "plateforme-2d")?;
//! println!("{}", project.dir.display());
//! # Ok::<(), se_starter::StarterError>(())
//! ```

mod create;
mod dialog;
mod error;
mod examples;
mod hub;
mod online;
mod paths;
mod recent;
mod templates;
mod window_libs;

pub use create::{
    CreatedProject, create_project, folder_name, planned_dir, project_file_in, project_name,
};
pub use dialog::{open_folder, pick_folder};
pub use error::StarterError;
pub use examples::{Example, copy_example, example, examples};
pub use hub::{
    BUNDLED_HUB, INSTALLED_HUB, ONE_SHORTCUT_ARG, READY_ENV, has_old_shortcuts, installation_of,
    refresh_hub, replace_program, replaced_program, signal_ready,
};
pub use online::{
    ONLINE_RULES, ONLINE_SERVER, OnlineGame, OnlineView, PUBLIC_RELAY, SoloGame, make_online,
    with_public_relay,
};
pub use paths::{bring_engine_asset, data_dir, default_projects_dir, engine_assets, engine_root};
pub use recent::{RECENT_FILE, RECENT_LIMIT, RecentProject, RecentProjects};
pub use templates::{TEMPLATES, Template, TemplateFile, template};
pub use window_libs::{MissingLibrary, check_window_libraries};
