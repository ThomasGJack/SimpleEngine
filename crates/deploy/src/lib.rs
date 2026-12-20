//! `se_deploy` — déploiement en un clic du serveur SimpleEngine (phase 40).
//!
//! - [`target`] : cible `.sedeploy` (Docker local / distant, SSH + systemd).
//! - [`job`] : déploiement en arrière-plan (étapes, journal, durée), partagé par le bouton
//!   « Déployer » de l'éditeur et les outils MCP `deploy_server` / `deploy_status`.
//! - [`probe`] : vrai handshake UDP `se_net` pour dire « en ligne ».
//! - [`schedule`] : redémarrages planifiés (`restart_schedule` du `.seserver`).
//! - [`backup`] + [`s3`] + [`sigv4`] : sauvegardes zip envoyées vers un stockage S3,
//!   rétention des N dernières.

pub mod backup;
pub mod clock;
mod error;
pub mod job;
pub mod probe;
pub mod s3;
pub mod schedule;
pub mod sigv4;
pub mod target;

pub use backup::{
    BackupEntry, BackupOptions, BackupReport, DEFAULT_KEEP, DatabaseDump, list_backups, run_backup,
};
pub use clock::{Civil, now_unix};
pub use error::DeployError;
pub use job::{DeployJob, DeployPhase, DeployStatus, StepState, plan};
pub use probe::{ProbeReport, probe_server, resolve};
pub use s3::{S3Client, S3Config, S3Object};
pub use schedule::{DailyTime, DueRestart, RestartSchedule, RestartTracker};
pub use target::{
    DEPLOY_TARGET_EXTENSION, DEPLOY_TARGET_VERSION, DeployTarget, TargetKind, list_targets,
};
