//! Phase 175 : demande de réglage automatique, entre ceux qui la font (écran d'options, éditeur,
//! outil MCP) et le rendu qui mesure.
//!
//! Une demande attend dans [`AutoTune`] ; le rendu la prend, publie son avancement puis pose le
//! résultat. Sans demande, rien ne tourne.

use crate::prelude::Resource;
use crate::world::World;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Point de vue essayé (m, dans le monde).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TuneView {
    /// Place de l'œil.
    pub eye: [f32; 3],
    /// Point regardé.
    pub look_at: [f32; 3],
}

/// Ce que le réglage doit tenir, et sur quoi le mesurer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TuneRequest {
    /// Images par seconde à tenir.
    pub fps: f32,
    /// Taille de l'image ; absente : celle de la fenêtre, sinon 1920 × 1080.
    pub size: Option<(u32, u32)>,
    /// Temps de recherche au plus, par scène (s).
    pub seconds: f32,
    /// Fichiers de scène à régler, relatifs aux assets ; `all` : toutes. Vide : la scène en cours,
    /// ou celles du jeu si elle n'a pas d'objet 3D (menu).
    pub scenes: Vec<String>,
    /// Points de vue de la scène en cours. Vide : sa caméra, et la même tournée d'un tiers de
    /// tour.
    pub views: Vec<TuneView>,
}

impl Default for TuneRequest {
    fn default() -> Self {
        Self {
            fps: 60.0,
            size: None,
            seconds: Self::SECONDS,
            scenes: Vec::new(),
            views: Vec::new(),
        }
    }
}

impl TuneRequest {
    /// Durée d'une recherche si rien n'est précisé (s).
    pub const SECONDS: f32 = 90.0;
    /// Points de vue au plus.
    pub const MOST_VIEWS: usize = 4;

    /// # Errors
    /// Ce qui ne va pas, et les valeurs possibles.
    pub fn validate(&self) -> Result<(), String> {
        if !(10.0..=500.0).contains(&self.fps) {
            return Err(format!(
                "cadence {} : de 10 à 500 images par seconde",
                self.fps
            ));
        }
        if !(5.0..=600.0).contains(&self.seconds) {
            return Err(format!("durée {} : de 5 à 600 secondes", self.seconds));
        }
        if let Some((w, h)) = self.size
            && !((64..=7680).contains(&w) && (36..=4320).contains(&h))
        {
            return Err(format!("taille {w} × {h} : de 64 × 36 à 7680 × 4320"));
        }
        if self.views.len() > Self::MOST_VIEWS {
            return Err(format!(
                "{} points de vue : {} au plus",
                self.views.len(),
                Self::MOST_VIEWS
            ));
        }
        let finite = |v: &TuneView| v.eye.iter().chain(&v.look_at).all(|n| n.is_finite());
        if !self.views.iter().all(|v| finite(v) && v.eye != v.look_at) {
            return Err("point de vue invalide : `eye` et `look_at` [x, y, z] différents".into());
        }
        Ok(())
    }
}

/// Où en est la recherche.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TuneProgress {
    /// Scène mesurée.
    pub scene: String,
    /// Part faite, de 0 à 1.
    pub done: f32,
    /// Réglages déjà mesurés.
    pub tried: usize,
}

impl TuneProgress {
    /// Une ligne pour le joueur.
    #[must_use]
    pub fn line(&self) -> String {
        format!("Réglage des graphismes : {:.0} %", self.done * 100.0)
    }
}

/// Réglage automatique : demande, avancement et résultat.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct AutoTune {
    /// Un rendu s'occupe des demandes dans ce programme.
    pub hosted: bool,
    /// Fichier de la scène ouverte dans l'éditeur, relatif aux assets.
    pub scene: Option<String>,
    /// Demande en attente.
    pub wanted: Option<TuneRequest>,
    /// Arrêter la recherche en cours ; les scènes déjà réglées le restent.
    pub stop: bool,
    /// Oublier les réglages gardés pour ce jeu sur cette machine.
    pub forget: bool,
    /// Recherche en cours.
    pub running: Option<TuneProgress>,
    /// Résultat de la dernière recherche, ou ce qui l'a empêchée.
    pub report: Option<Result<Value, String>>,
    /// Réglages gardés pour cette machine.
    pub kept: Option<Value>,
}

impl AutoTune {
    /// Demande une recherche.
    ///
    /// # Errors
    /// Demande invalide, recherche déjà en cours, ou programme sans rendu.
    pub fn ask(&mut self, request: TuneRequest) -> Result<(), String> {
        request.validate()?;
        if !self.hosted {
            return Err(
                "réglage impossible ici : le lancer dans l'éditeur, ou dans le jeu hors ligne"
                    .into(),
            );
        }
        if self.busy() {
            return Err("un réglage est déjà en cours : l'attendre ou l'arrêter d'abord".into());
        }
        self.report = None;
        self.stop = false;
        self.wanted = Some(request);
        Ok(())
    }

    /// Une recherche attend ou tourne.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.wanted.is_some() || self.running.is_some()
    }

    /// Vrai si une recherche attend ou tourne dans ce monde.
    #[must_use]
    pub fn active(world: &World) -> bool {
        world.get_resource::<Self>().is_some_and(Self::busy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_request_says_what_is_possible() {
        let mut tune = AutoTune::default();
        let ask = |fps| TuneRequest {
            fps,
            ..TuneRequest::default()
        };
        assert!(tune.ask(ask(60.0)).unwrap_err().contains("éditeur"));
        tune.hosted = true;
        assert!(tune.ask(ask(0.0)).unwrap_err().contains("10 à 500"));
        assert!(tune.ask(ask(f32::NAN)).is_err());
        tune.ask(ask(60.0)).unwrap();
        assert!(tune.ask(ask(30.0)).unwrap_err().contains("en cours"));
        assert_eq!(tune.wanted.unwrap().fps, 60.0);
    }
}
