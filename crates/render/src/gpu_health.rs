//! Santé du GPU : erreurs wgpu non capturées et perte du périphérique.
//!
//! Par défaut, wgpu **panique** à la première erreur de validation non capturée, et un reset
//! du pilote (TDR sous Windows, mise à jour du pilote, GPU débranché) fait planter le jeu ou
//! l'éditeur. [`GpuHealth::install`] remplace ce comportement : chaque erreur est notée et
//! écrite une fois dans la console (avec un plafond pour ne pas noyer les logs), et la perte
//! du périphérique lève un drapeau que la boucle de rendu lit avec
//! [`GpuHealth::lost`] pour s'arrêter proprement (sauvegarde, message clair).
//!
//! Mode strict : en build de développement (tests, CI, `cargo run` sans `--release`), une
//! erreur de **validation** panique toujours, comme avant, pour qu'aucun bug de rendu ne
//! passe inaperçu. Les builds release (jeux distribués) continuent de tourner. La variable
//! `SE_GPU_STRICT=1` (ou `0`) force l'un ou l'autre.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

/// Nombre de messages d'erreur différents écrits dans la console (les suivants sont
/// seulement comptés).
pub const MAX_LOGGED_ERRORS: usize = 20;

#[derive(Debug, Default)]
struct Inner {
    validation: u64,
    out_of_memory: u64,
    internal: u64,
    logged: BTreeSet<String>,
    last_error: Option<String>,
    lost: Option<String>,
    strict: bool,
}

/// Variable d'environnement qui force le mode strict (`1`) ou tolérant (`0`).
pub const GPU_STRICT_ENV: &str = "SE_GPU_STRICT";

/// Mode strict par défaut : oui en développement, non en release.
fn strict_from_env() -> bool {
    match std::env::var(GPU_STRICT_ENV).ok().as_deref().map(str::trim) {
        Some("1" | "true" | "on") => true,
        Some("0" | "false" | "off") => false,
        _ => cfg!(debug_assertions),
    }
}

/// État partagé entre wgpu (rappels) et le moteur. Cloner partage le même état.
#[derive(Debug, Clone, Default)]
pub struct GpuHealth(Arc<Mutex<Inner>>);

/// Résumé de [`GpuHealth`], pour les logs, l'éditeur et les outils MCP.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct GpuHealthReport {
    /// Erreurs de validation (usage invalide de l'API : bug du moteur ou d'un shader).
    pub validation_errors: u64,
    /// Manques de mémoire vidéo.
    pub out_of_memory_errors: u64,
    /// Erreurs internes du pilote ou de wgpu.
    pub internal_errors: u64,
    /// Dernière erreur reçue.
    pub last_error: Option<String>,
    /// Périphérique perdu : raison donnée par le pilote.
    pub lost: Option<String>,
}

impl GpuHealth {
    /// Branche les rappels d'erreur et de perte sur `device`.
    #[must_use]
    pub fn install(device: &wgpu::Device) -> Self {
        let health = Self::default();
        health.set_strict(strict_from_env());
        let errors = health.clone();
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            errors.record_error(&error);
        }));
        let lost = health.clone();
        device.set_device_lost_callback(move |reason, message| {
            lost.record_lost(reason, &message);
        });
        health
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Mode strict : une erreur de validation panique (voir la documentation du module).
    pub fn set_strict(&self, strict: bool) {
        self.lock().strict = strict;
    }

    /// Note une erreur (utilisé par le rappel wgpu ; public pour les tests).
    pub fn record_error(&self, error: &wgpu::Error) {
        let (kind, text) = match error {
            wgpu::Error::Validation { description, .. } => ("validation", description.clone()),
            wgpu::Error::OutOfMemory { .. } => ("mémoire vidéo épuisée", error.to_string()),
            wgpu::Error::Internal { description, .. } => ("interne", description.clone()),
        };
        let mut inner = self.lock();
        match error {
            wgpu::Error::Validation { .. } => inner.validation += 1,
            wgpu::Error::OutOfMemory { .. } => inner.out_of_memory += 1,
            wgpu::Error::Internal { .. } => inner.internal += 1,
        }
        let line = format!("[gpu] erreur {kind} : {text}");
        inner.last_error = Some(line.clone());
        // Périphérique perdu : les erreurs qui suivent en découlent, ce ne sont pas des bugs.
        let strict =
            inner.strict && inner.lost.is_none() && matches!(error, wgpu::Error::Validation { .. });
        if strict {
            drop(inner);
            // Développement : même comportement que wgpu sans gestionnaire, voulu pour que
            // les tests et la CI échouent sur tout bug de rendu.
            #[allow(clippy::panic)]
            {
                panic!("{line} (mode strict : {GPU_STRICT_ENV}=0 pour continuer quand même)");
            }
        }
        if inner.lost.is_some() {
            return; // les écrire ferait croire à un défaut du rendu
        }
        if inner.logged.len() < MAX_LOGGED_ERRORS && inner.logged.insert(text) {
            eprintln!("{line}");
            if inner.logged.len() == MAX_LOGGED_ERRORS {
                eprintln!(
                    "[gpu] {MAX_LOGGED_ERRORS} erreurs différentes écrites : les suivantes sont seulement comptées"
                );
            }
        }
    }

    /// Note la perte du périphérique (rappel wgpu ; public pour les tests).
    pub fn record_lost(&self, reason: wgpu::DeviceLostReason, message: &str) {
        // `Destroyed` = fermeture normale (périphérique libéré par le moteur) : rien à signaler.
        if matches!(reason, wgpu::DeviceLostReason::Destroyed) {
            return;
        }
        let text = format!(
            "le GPU a été perdu ({reason:?}{}{message}) : pilote réinitialisé ou mis à jour, \
             carte débranchée ou surchauffe",
            if message.is_empty() { "" } else { " : " }
        );
        eprintln!("[gpu] {text}");
        self.lock().lost = Some(text);
    }

    /// Perte provoquée (essai de la reprise, phase 120) : `device` est détruit pour de bon,
    /// comme après un reset du pilote, et la perte est signalée.
    pub fn force_loss(&self, device: &wgpu::Device) {
        self.lock().lost = Some("perte du GPU provoquée pour un essai".to_owned());
        device.destroy();
    }

    /// Raison de la perte du périphérique, si elle a eu lieu : plus aucun rendu n'est possible
    /// avec lui. La boucle de rendu en crée un nouveau (`WindowRenderer::into_recovery`) ou
    /// s'arrête proprement.
    #[must_use]
    pub fn lost(&self) -> Option<String> {
        self.lock().lost.clone()
    }

    /// Compteurs et dernière erreur.
    #[must_use]
    pub fn report(&self) -> GpuHealthReport {
        let inner = self.lock();
        GpuHealthReport {
            validation_errors: inner.validation,
            out_of_memory_errors: inner.out_of_memory,
            internal_errors: inner.internal,
            last_error: inner.last_error.clone(),
            lost: inner.lost.clone(),
        }
    }
}
