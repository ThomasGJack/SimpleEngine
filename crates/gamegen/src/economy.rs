//! Économie (`data/economy.json`) et équilibrage automatique (`balance_game`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::quest::Quest;
use crate::spec::base_wage;

/// Version du format de l'économie.
pub const ECONOMY_VERSION: u32 = 1;

/// Économie du jeu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Economy {
    /// Version du format.
    pub version: u32,
    /// Monnaie affichée.
    pub currency: String,
    /// Argent d'un nouveau joueur.
    pub start_money: u32,
    /// Durée réelle d'une heure de jeu (s).
    pub game_hour_secs: u32,
    /// Intervalle entre deux paies (s).
    pub pay_interval_secs: u32,
    /// Salaire par heure de jeu, par métier.
    pub wages: BTreeMap<String, u32>,
    /// Prix des objets.
    pub prices: BTreeMap<String, u32>,
    /// Récompense visée par étape de quête.
    pub quest_reward_per_step: u32,
}

impl Economy {
    /// Économie de départ pour ces métiers (salaires de base, quelques objets).
    #[must_use]
    pub fn for_roles(roles: &[String]) -> Self {
        let wages = roles.iter().map(|r| (r.clone(), base_wage(r))).collect();
        let prices = [
            ("pain", 4),
            ("repas", 15),
            ("vêtements", 60),
            ("téléphone", 400),
            ("voiture", 9000),
            ("appartement", 250),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        Self {
            version: ECONOMY_VERSION,
            currency: "€".to_owned(),
            start_money: 100,
            game_hour_secs: 60,
            pay_interval_secs: 30,
            wages,
            prices,
            quest_reward_per_step: 25,
        }
    }

    /// Salaire médian par heure de jeu.
    #[must_use]
    pub fn median_wage(&self) -> u32 {
        let mut w: Vec<u32> = self.wages.values().copied().collect();
        w.sort_unstable();
        w.get(w.len() / 2).copied().unwrap_or(100)
    }

    /// Montant d'une paie pour `role`.
    #[must_use]
    pub fn pay(&self, role: &str) -> u32 {
        let wage = self.wages.get(role).copied().unwrap_or(0);
        ((f64::from(wage) * f64::from(self.pay_interval_secs)
            / f64::from(self.game_hour_secs.max(1)))
        .round() as u32)
            .max(u32::from(wage > 0))
    }
}

/// Bilan de l'équilibrage.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BalanceReport {
    /// Changements faits (« salaire du maire : 300 → 175 »).
    pub changes: Vec<String>,
    /// Points à surveiller.
    pub warnings: Vec<String>,
}

/// Salaire médian au-delà duquel l'équilibrage plafonne (100 h de salaire tiennent en `u32`).
const MAX_MEDIAN_WAGE: u32 = 10_000_000;

/// Équilibre l'économie et les récompenses de quête :
/// - salaires entre 75 % et 135 % du salaire médian ;
/// - argent de départ ≈ une heure de salaire médian ;
/// - prix entre 3 minutes et 100 heures de salaire médian ;
/// - récompense d'une quête = nombre d'étapes × `quest_reward_per_step` (± 30 %).
pub fn balance_game(economy: &mut Economy, quests: &mut [Quest]) -> BalanceReport {
    let mut report = BalanceReport::default();
    // Un salaire médian nul laisserait des prix sans plage possible ; énorme, il déborderait.
    let median = economy.median_wage().clamp(1, MAX_MEDIAN_WAGE);
    let (lo, hi) = ((median * 3) / 4, (median * 27) / 20);
    for (role, wage) in &mut economy.wages {
        let new = (*wage).clamp(lo, hi);
        if new != *wage {
            report.changes.push(format!(
                "salaire « {role} » : {} → {new} par heure de jeu",
                *wage
            ));
            *wage = new;
        }
    }
    let start = median;
    if economy.start_money.abs_diff(start) > start / 4 {
        report.changes.push(format!(
            "argent de départ : {} → {start}",
            economy.start_money
        ));
        economy.start_money = start;
    }
    let (pmin, pmax) = ((median / 20).max(1), median * 100);
    for (item, price) in &mut economy.prices {
        let new = (*price).clamp(pmin, pmax);
        if new != *price {
            report
                .changes
                .push(format!("prix « {item} » : {} → {new}", *price));
            *price = new;
        }
        let hours = f64::from(new) / f64::from(median.max(1));
        if hours > 40.0 {
            report.warnings.push(format!(
                "« {item} » demande {hours:.0} h de travail : objectif à long terme"
            ));
        }
    }
    for q in quests.iter_mut() {
        let steps = u32::try_from(q.steps.len()).unwrap_or(u32::MAX);
        let target = economy
            .quest_reward_per_step
            .saturating_mul(steps)
            .min(u32::MAX / 13);
        let (qlo, qhi) = ((target * 7) / 10, (target * 13) / 10);
        let new = q.reward.clamp(qlo, qhi.max(qlo));
        if new != q.reward {
            report
                .changes
                .push(format!("récompense « {} » : {} → {new}", q.id, q.reward));
            q.reward = new;
        }
    }
    if economy.pay_interval_secs == 0 {
        economy.pay_interval_secs = 30;
        report
            .changes
            .push("intervalle de paie nul corrigé à 30 s".to_owned());
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balance_survives_zero_and_huge_wages() {
        for wage in [0, 1, u32::MAX] {
            let mut e = Economy::for_roles(&["policier".into()]);
            e.wages.values_mut().for_each(|w| *w = wage);
            e.prices.insert("yacht".into(), u32::MAX);
            e.quest_reward_per_step = u32::MAX;
            let mut quests = vec![Quest {
                version: 1,
                id: "q".into(),
                title: "q".into(),
                giver: "x".into(),
                description: String::new(),
                steps: vec![
                    crate::QuestStep::GoTo {
                        zone: "port".into()
                    };
                    3
                ],
                reward: 1,
            }];
            balance_game(&mut e, &mut quests);
            assert!(e.prices.values().all(|p| *p >= 1), "{wage}");
            assert!(quests[0].reward > 0);
        }
    }

    #[test]
    fn balance_clamps_outliers() {
        let mut e = Economy::for_roles(&["policier".into(), "marchand".into(), "pêcheur".into()]);
        e.wages.insert("maire".into(), 1000);
        e.prices.insert("caillou".into(), 0);
        let mut quests = vec![Quest {
            version: 1,
            id: "q".into(),
            title: "q".into(),
            giver: "x".into(),
            description: String::new(),
            steps: vec![
                crate::QuestStep::GoTo {
                    zone: "port".into()
                };
                2
            ],
            reward: 5000,
        }];
        let r = balance_game(&mut e, &mut quests);
        assert!(
            r.changes.iter().any(|c| c.starts_with("salaire « maire »")),
            "{r:?}"
        );
        assert!(e.wages["maire"] <= e.median_wage() * 27 / 20);
        assert!(e.prices["caillou"] >= 1);
        assert_eq!(quests[0].reward, 65);
        // Équilibré : un second passage ne change plus rien.
        assert!(balance_game(&mut e, &mut quests).changes.is_empty());
    }
}
