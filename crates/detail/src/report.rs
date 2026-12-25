//! Ce que le partage a fait : pour l'éditeur, le MCP et Luau.

use std::time::Duration;

use se_ecs::world::World;
use serde::Serialize;

use crate::plan::{Detail, Pool};

/// Un système dans le dernier partage.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SystemReport {
    /// Nom stable.
    pub name: &'static str,
    /// Nom en clair.
    pub label: &'static str,
    /// Famille.
    pub group: &'static str,
    /// Part du temps où il compte.
    pub pool: Pool,
    /// Zones.
    pub zones: usize,
    /// Zones à chaque niveau, du plus grossier au plus fin.
    pub by_level: Vec<usize>,
    /// Coût prévu (ms) ; en temps de référence pour les règles du jeu.
    pub planned_ms: f32,
    /// Coût mesuré, en moyenne (ms).
    pub measured_ms: f32,
    /// Coût prévu du calcul complet (ms).
    pub full_ms: f32,
    /// Erreur tolérée, en multiples d'un pixel ou du seuil physique. 1 : rien n'est abandonné.
    pub tolerance: f32,
    /// Plus grande erreur restante, dans la même unité.
    pub worst_error: f32,
    /// Ce qui a été allégé faute de temps ; absent si tout tient.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eased: Option<String>,
}

/// Une part du temps.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PoolReport {
    /// Part.
    pub pool: Pool,
    /// Nom en clair.
    pub label: &'static str,
    /// Temps à partager (ms) ; absent quand rien ne le limite.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget_ms: Option<f32>,
    /// Temps prévu des systèmes du socle (ms).
    pub planned_ms: f32,
    /// Temps du reste du moteur (ms).
    pub others_ms: f32,
    /// Erreur tolérée par tous.
    pub tolerance: f32,
}

/// Un système qui tient lui-même son temps (image, scripts…) et annonce ce qu'il coûte.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Other {
    /// Nom stable.
    pub name: &'static str,
    /// Nom en clair.
    pub label: &'static str,
    /// Coût mesuré (ms).
    pub ms: f32,
    /// Ce qu'il a allégé pour tenir ; absent si rien.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eased: Option<String>,
}

/// Annonce, au socle du monde s'il y en a un, ce qu'un système vient de coûter
/// ([`Detail::announce`]).
pub fn announce(
    world: &mut World,
    name: &'static str,
    label: &'static str,
    spent: Duration,
    eased: Option<String>,
) {
    if let Some(mut detail) = world.get_resource_mut::<Detail>() {
        let ms = spent.as_secs_f32() * 1000.0;
        detail.announce(Other {
            name,
            label,
            ms,
            eased,
        });
    }
}

/// Rapport complet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DetailReport {
    /// « Tout calculer » en cours.
    pub everything: bool,
    /// Parts qui ont au moins un système.
    pub pools: Vec<PoolReport>,
    /// Systèmes, du plus cher au moins cher.
    pub systems: Vec<SystemReport>,
}

impl Detail {
    /// Annonce le coût d'un système qui n'a pas de zones ici. Son temps compte déjà dans le reste
    /// du moteur ([`Self::measured`]) : l'annonce sert à dire où il passe.
    pub fn announce(&mut self, other: Other) {
        match self.others.iter_mut().find(|o| o.name == other.name) {
            Some(known) => *known = other,
            None => self.others.push(other),
        }
    }

    /// Systèmes annoncés par [`Self::announce`].
    #[must_use]
    pub fn others(&self) -> &[Other] {
        &self.others
    }

    /// Rapport du dernier partage.
    #[must_use]
    pub fn report(&self) -> DetailReport {
        let mut systems: Vec<_> = (0..self.systems.len()).map(|i| self.report_of(i)).collect();
        systems.sort_by(|a, b| b.planned_ms.total_cmp(&a.planned_ms));
        let pools = Pool::ALL.into_iter().filter_map(|pool| {
            let here = || systems.iter().filter(|s| s.pool == pool);
            here().next()?;
            let state = &self.pools[pool as usize];
            Some(PoolReport {
                pool,
                label: pool.label(),
                budget_ms: state.budget,
                planned_ms: here().map(|s| s.planned_ms).sum(),
                others_ms: state.others,
                tolerance: self.tolerance(pool),
            })
        });
        DetailReport {
            everything: self.settings.everything,
            pools: pools.collect(),
            systems,
        }
    }

    fn report_of(&self, i: usize) -> SystemReport {
        let s = &self.systems[i];
        let law = &s.spec.law;
        let mut by_level = vec![0; usize::from(law.levels())];
        let (mut worst, mut eased, mut full) = (0.0_f32, 0, 0.0);
        for zone in s.zones.ids() {
            let level = s.zones.level(zone).min(law.finest());
            by_level[usize::from(level)] += 1;
            let error = s.zones.error(zone, law);
            worst = worst.max(error);
            eased += usize::from(error > 1.001);
            full += s.zones.work[zone.0 as usize];
        }
        let full = full * law.work(law.finest()) * self.unit_of(i);
        SystemReport {
            name: s.spec.name,
            label: s.spec.label,
            group: s.spec.group,
            pool: s.spec.pool,
            zones: s.zones.len(),
            by_level,
            planned_ms: s.planned,
            measured_ms: s.mean,
            full_ms: full,
            tolerance: self.tolerance_of(crate::SystemId(i)),
            worst_error: worst,
            eased: (eased > 0).then(|| {
                let unit = match s.spec.pool {
                    Pool::Game => "fois le seuil physique",
                    _ => "pixels",
                };
                format!(
                    "{} : {} en baisse sur {eased} zone(s), erreur de {worst:.1} {unit} au plus",
                    s.spec.label, s.spec.eases
                )
            }),
        }
    }
}
