//! Partage du temps entre les systèmes : une seule tolérance pour tous.

use se_ecs::resource::Resource;
use serde::{Deserialize, Serialize};

use crate::law::Law;
use crate::settings::DetailSettings;
use crate::zones::Zones;

/// Pas de la tolérance : un quart de doublement.
const STEPS: f32 = 4.0;
/// Tolérances essayées, de 1 (un pixel, ou le seuil physique) à 2^32.
const BINS: usize = 128;
/// Part du temps d'image gardée libre.
const RESERVE: f32 = 0.1;
/// Le partage laisse toujours au moins cette part de l'image à ce qu'il gère, même quand le reste
/// du moteur déborde : sinon tout deviendrait grossier pour un retard qui vient d'ailleurs.
const LEAST: f32 = 0.15;
/// Doublements de tolérance rendus par seconde quand la place revient : la qualité remonte sans
/// clignoter. Elle baisse, elle, tout de suite.
const RETURN: f32 = 4.0;
/// Images gardées pour rattacher un temps de carte graphique, connu en retard.
const PAST: usize = 4;

/// Où un système dépense son temps. Chaque part a son budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pool {
    /// Calcul qui décide du résultat du jeu, au pas fixe : seuils physiques et temps de référence
    /// seulement, donc le même partage sur toutes les machines.
    Game,
    /// Processeur, à chaque image du client.
    Cpu,
    /// Carte graphique, à chaque image du client.
    Gpu,
}

impl Pool {
    /// Toutes les parts.
    pub const ALL: [Self; 3] = [Self::Game, Self::Cpu, Self::Gpu];

    /// Nom en clair.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Game => "règles du jeu",
            Self::Cpu => "image, processeur",
            Self::Gpu => "image, carte graphique",
        }
    }
}

/// Ce qu'un système annonce en rejoignant le socle.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    /// Nom stable, en anglais (`soft_bodies`).
    pub name: &'static str,
    /// Nom en clair (« objets mous »).
    pub label: &'static str,
    /// Famille à laquelle une limite peut s'appliquer (`physics`, `render`, `sound`…).
    pub group: &'static str,
    /// Ce qu'il allège quand le temps manque, pour la réponse donnée au créateur.
    pub eases: &'static str,
    /// Part où il dépense son temps.
    pub pool: Pool,
    /// Loi de ses niveaux.
    pub law: Law,
    /// Coût (ms) d'une unité de travail sur la machine de référence. Fait foi dans
    /// [`Pool::Game`] ; ailleurs, le temps mesuré le remplace vite.
    pub reference: f32,
    /// Travail qu'il ne dépasse pas, même quand l'image a encore du temps : un détail qui laisse la
    /// place au reste. Le même sur toutes les machines ; une plus lente allège encore, par son
    /// budget. Vaut dans [`Pool::Cpu`] et [`Pool::Gpu`].
    pub ceiling: Option<f32>,
}

impl Spec {
    /// Système `name` ; compléter avec les méthodes ci-dessous.
    #[must_use]
    pub fn new(name: &'static str, label: &'static str, pool: Pool, law: Law) -> Self {
        Self {
            name,
            label,
            group: "",
            eases: "finesse du calcul",
            pool,
            law,
            reference: 0.001,
            ceiling: None,
        }
    }

    /// Famille du système.
    #[must_use]
    pub fn group(mut self, group: &'static str) -> Self {
        self.group = group;
        self
    }

    /// Ce qu'il allège.
    #[must_use]
    pub fn eases(mut self, what: &'static str) -> Self {
        self.eases = what;
        self
    }

    /// Coût de référence d'une unité de travail, en ms.
    #[must_use]
    pub fn reference(mut self, ms: f32) -> Self {
        self.reference = ms.max(0.0);
        self
    }

    /// Travail qu'il ne dépasse pas.
    #[must_use]
    pub fn ceiling(mut self, work: f32) -> Self {
        self.ceiling = Some(work.max(0.0));
        self
    }
}

/// Place d'un système dans le socle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SystemId(pub(crate) usize);

#[derive(Debug, Clone)]
pub(crate) struct System {
    pub(crate) spec: Spec,
    pub(crate) zones: Zones,
    /// Coût appris (ms par unité de travail).
    unit: f32,
    /// Coût prévu (ms) à chaque tolérance.
    cost: Vec<f32>,
    /// Travail des dernières images, la plus récente en tête.
    past: [f32; PAST],
    /// Tolérance choisie (rang) et demandée par ses propres limites.
    pub(crate) bin: usize,
    floor: usize,
    pub(crate) planned: f32,
    /// Dernier temps mesuré et sa moyenne.
    pub(crate) spent: f32,
    pub(crate) mean: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PoolState {
    /// Tolérance en cours, en rangs ; décimale pendant qu'elle redescend.
    pub(crate) level: f32,
    /// Budget des systèmes gérés au dernier partage.
    pub(crate) budget: Option<f32>,
    /// Temps d'image visé par défaut, donné par le client.
    pub(crate) target: Option<f32>,
    /// Temps du reste du moteur sur cette part (moyenne).
    pub(crate) others: f32,
}

/// Le socle (ressource) : systèmes, zones et partage.
#[derive(Resource, Debug, Clone, Default)]
pub struct Detail {
    pub(crate) systems: Vec<System>,
    pub(crate) pools: [PoolState; 3],
    pub(crate) settings: DetailSettings,
    pub(crate) others: Vec<crate::report::Other>,
}

impl Detail {
    /// Fait entrer un système. Un nom déjà connu garde sa place et ses zones.
    pub fn join(&mut self, spec: Spec) -> SystemId {
        if let Some(i) = self.systems.iter().position(|s| s.spec.name == spec.name) {
            self.systems[i].spec = spec;
            return SystemId(i);
        }
        self.systems.push(System {
            unit: spec.reference,
            spec,
            zones: Zones::default(),
            cost: vec![0.0; BINS],
            past: [0.0; PAST],
            bin: 0,
            floor: 0,
            planned: 0.0,
            spent: 0.0,
            mean: 0.0,
        });
        SystemId(self.systems.len() - 1)
    }

    /// Système de ce nom.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<SystemId> {
        let at = self.systems.iter().position(|s| s.spec.name == name);
        at.map(SystemId)
    }

    /// Zones d'un système.
    #[must_use]
    pub fn zones(&self, system: SystemId) -> &Zones {
        &self.systems[system.0].zones
    }

    /// Zones d'un système, à modifier.
    pub fn zones_mut(&mut self, system: SystemId) -> &mut Zones {
        &mut self.systems[system.0].zones
    }

    /// Loi d'un système.
    #[must_use]
    pub fn law(&self, system: SystemId) -> &Law {
        &self.systems[system.0].spec.law
    }

    /// Réglages en cours.
    #[must_use]
    pub fn settings(&self) -> &DetailSettings {
        &self.settings
    }

    /// Change les réglages (posés par le composant [`DetailSettings`] de la scène).
    pub fn set_settings(&mut self, settings: DetailSettings) {
        self.settings = settings;
    }

    /// Temps d'image visé quand le créateur n'en donne pas (ms) : la période de l'écran.
    pub fn set_target(&mut self, ms: f32) {
        let ms = (ms.is_finite() && ms > 0.0).then_some(ms);
        for pool in [Pool::Cpu, Pool::Gpu] {
            self.pools[pool as usize].target = ms;
        }
    }

    /// Temps total mesuré sur une part pendant la dernière image (ms). Ce que les systèmes du
    /// socle n'ont pas dépensé est au reste du moteur, et réduit d'autant ce qui se partage.
    pub fn measured(&mut self, pool: Pool, ms: f32) {
        if !ms.is_finite() {
            return;
        }
        let here = self.systems.iter().filter(|s| s.spec.pool == pool);
        let managed: f32 = here.map(|s| s.spent).sum();
        let others = &mut self.pools[pool as usize].others;
        let now = (ms - managed).max(0.0);
        let k = if now > *others { 0.5 } else { 0.1 };
        *others += (now - *others) * k;
    }

    /// Temps mesuré du dernier partage d'un système (ms).
    pub fn spent(&mut self, system: SystemId, ms: f32) {
        self.spent_late(system, ms, 0);
    }

    /// Comme [`Self::spent`], pour un temps qui arrive `late` images plus tard (carte graphique).
    pub fn spent_late(&mut self, system: SystemId, ms: f32, late: usize) {
        let s = &mut self.systems[system.0];
        if !ms.is_finite() || ms < 0.0 {
            return;
        }
        s.spent = ms;
        s.mean += (ms - s.mean) * 0.1;
        let work = s.past[late.min(PAST - 1)];
        if s.spec.pool == Pool::Game || work <= 0.0 {
            return;
        }
        // Vite à la hausse, lentement à la baisse : une mesure trop belle ne relance pas tout.
        let real = ms / work;
        s.unit += (real - s.unit) * if real > s.unit { 0.5 } else { 0.05 };
    }

    /// Partage une part du temps entre ses systèmes et donne son niveau à chaque zone. À appeler
    /// une fois par image ([`Pool::Cpu`], [`Pool::Gpu`]) ou par tick ([`Pool::Game`]), quand
    /// toutes les demandes sont posées et avant le calcul.
    pub fn plan(&mut self, pool: Pool, dt: f32) {
        self.share(pool, dt, None);
    }

    /// Comme [`Self::plan`] pour un seul système, juste avant son calcul : les autres systèmes de
    /// sa part comptent pour leur dernière demande et gardent leurs niveaux. Pour ce qui se suit
    /// dans un tick sans point commun où tout partager.
    pub fn plan_system(&mut self, system: SystemId, dt: f32) {
        self.share(self.systems[system.0].spec.pool, dt, Some(system.0));
    }

    fn share(&mut self, pool: Pool, dt: f32, only: Option<usize>) {
        let settings = &self.settings;
        let full = settings.everything;
        let systems = &mut self.systems;
        for (i, s) in systems.iter_mut().enumerate() {
            if s.spec.pool == pool {
                s.floor = 0;
                if only.is_none_or(|o| o == i) {
                    s.forecast();
                }
            }
        }
        // Plafond que chaque système se donne.
        for s in systems.iter_mut().filter(|s| s.spec.pool == pool) {
            let ceiling = s.spec.ceiling.filter(|_| pool != Pool::Game);
            s.floor = ceiling.map_or(0, |work| lowest(|b| s.cost[b], work * s.unit));
        }
        // Limites posées sur un système ou une famille.
        for limit in &settings.limits {
            let hit = |s: &System| s.spec.pool == pool && limit.covers(&s.spec);
            let cost =
                |b: usize| -> f32 { systems.iter().filter(|s| hit(s)).map(|s| s.cost[b]).sum() };
            let floor = lowest(cost, limit.ms);
            for s in systems.iter_mut().filter(|s| hit(s)) {
                s.floor = s.floor.max(floor);
            }
        }
        let state = &mut self.pools[pool as usize];
        state.budget = match pool {
            Pool::Game => settings.game_ms,
            _ => settings.frame_ms.or(state.target).map(|frame| {
                let free = frame * (1.0 - RESERVE) - state.others;
                free.max(frame * LEAST)
            }),
        };
        let wanted = state.budget.map_or(0, |budget| {
            let cost = |b: usize| -> f32 {
                let here = systems.iter().filter(|s| s.spec.pool == pool);
                here.map(|s| s.cost[b.max(s.floor)]).sum()
            };
            lowest(cost, budget)
        });
        // La tolérance ne redescend qu'une fois par tour, au passage du premier système de la part.
        let first = systems.iter().position(|s| s.spec.pool == pool);
        let turn = only.is_none() || only == first;
        let down = if turn {
            RETURN * STEPS * dt.clamp(0.0, 0.5)
        } else {
            0.0
        };
        state.level = (state.level - down).max(wanted as f32);
        let common = state.level.ceil() as usize;
        for (i, s) in systems.iter_mut().enumerate() {
            if s.spec.pool != pool || only.is_some_and(|o| o != i) {
                continue;
            }
            s.bin = common.max(s.floor);
            s.planned = if full { s.full_cost() } else { s.cost[s.bin] };
            s.past.rotate_right(1);
            s.past[0] = if s.unit > 0.0 {
                s.planned / s.unit
            } else {
                0.0
            };
            let tolerance = s.bin as f32 / STEPS;
            // Une zone gardée plus fine que prévu coûterait un temps qui n'existe pas.
            let strict = s.bin > 0;
            s.zones.assign(&s.spec.law, tolerance, full, strict, dt);
        }
    }

    pub(crate) fn unit_of(&self, system: usize) -> f32 {
        self.systems[system].unit
    }

    /// Tolérance commune d'une part : 1 quand tout tient sous un pixel ou sous le seuil physique,
    /// 2 quand le manque de temps double l'erreur admise.
    #[must_use]
    pub fn tolerance(&self, pool: Pool) -> f32 {
        crate::law::exp2(self.pools[pool as usize].level.ceil() / STEPS)
    }

    /// Tolérance appliquée à un système, ses propres limites comprises.
    #[must_use]
    pub fn tolerance_of(&self, system: SystemId) -> f32 {
        crate::law::exp2(self.systems[system.0].bin as f32 / STEPS)
    }
}

/// Premier rang qui tient dans `budget`. Quand rien n'y tient, le premier au coût le plus bas :
/// tolérer plus d'erreur que cela ne ferait rien gagner. Le coût ne fait que baisser avec le rang.
fn lowest(cost: impl Fn(usize) -> f32, budget: f32) -> usize {
    let budget = budget.max(cost(BINS - 1));
    let (mut lo, mut hi) = (0, BINS - 1);
    while lo < hi {
        let middle = (lo + hi) / 2;
        if cost(middle) <= budget {
            hi = middle;
        } else {
            lo = middle + 1;
        }
    }
    lo
}

impl System {
    /// Coût prévu à chaque tolérance, en une seule lecture des zones : chaque niveau n'est payé
    /// que sous la tolérance où il devient utile.
    fn forecast(&mut self) {
        let law = &self.spec.law;
        // Rang de tolérance où chaque niveau cesse d'être utile, et ce qu'il ajoute.
        let mut gains = [(0.0_f32, 0.0_f32); crate::MAX_LEVELS as usize];
        let count = law.error.len() - 1;
        for (l, gain) in gains.iter_mut().enumerate().take(count) {
            *gain = (law.error[l], law.work[l + 1] - law.work[l]);
        }
        let mut bins = [0.0_f64; BINS];
        let mut base = 0.0_f64;
        for (error, work) in self.zones.error.iter().zip(&self.zones.work) {
            if *work <= 0.0 {
                continue;
            }
            base += f64::from(*work);
            for (shift, more) in &gains[..count] {
                let from = (error + shift) * STEPS;
                if from <= 0.0 {
                    break;
                }
                bins[(from.ceil() as usize - 1).min(BINS - 1)] += f64::from(work * more);
            }
        }
        let mut sum = base * f64::from(law.work[0]);
        for (cost, bin) in self.cost.iter_mut().zip(bins).rev() {
            sum += bin;
            *cost = sum as f32 * self.unit;
        }
    }

    fn full_cost(&self) -> f32 {
        let finest = self.spec.law.work(self.spec.law.finest());
        self.zones.work.iter().sum::<f32>() * finest * self.unit
    }
}
