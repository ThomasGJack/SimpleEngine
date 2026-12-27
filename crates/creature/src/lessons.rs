//! Leçons en cours dans une partie : chaque créature garde la sienne, et reprend ses cerveaux dès
//! qu'ils progressent.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use se_ecs::EntityId;
use se_ecs::resource::Resource;

use crate::gait::Brains;
use crate::plan::CreaturePlan;
use crate::school::{Desk, Lesson};

/// Une leçon qui attend son tour.
struct Waiting {
    id: EntityId,
    plan: CreaturePlan,
    brains: Brains,
    minutes: f32,
    desk: Desk,
}

/// Leçons de la scène (ressource). Elles se perdent en quittant, leurs cerveaux restent écrits.
///
/// Une seule tourne à la fois : elle prend tous les cœurs. Les autres attendent leur tour.
#[derive(Resource, Default)]
pub struct Lessons {
    all: BTreeMap<EntityId, (Lesson, u64)>,
    waiting: VecDeque<Waiting>,
    trouble: Option<String>,
}

impl Lessons {
    /// Inscrit `id` à une leçon ; elle commence dès que la place est libre. Les fichiers de `desk`
    /// contiennent déjà `brains` ([`Desk::pages`]).
    ///
    /// # Errors
    /// Corps ou cerveaux impossibles, ou plus de fil disponible.
    pub fn enroll(
        &mut self,
        id: EntityId,
        plan: CreaturePlan,
        brains: Brains,
        minutes: f32,
        desk: Desk,
    ) -> Result<(), String> {
        self.abandon(id);
        self.waiting.push_back(Waiting {
            id,
            plan,
            brains,
            minutes,
            desk,
        });
        self.next()
    }

    /// Commence la leçon suivante si aucune ne tourne.
    fn next(&mut self) -> Result<(), String> {
        if self.running().is_some() {
            return Ok(());
        }
        let Some(w) = self.waiting.pop_front() else {
            return Ok(());
        };
        let lesson = Lesson::start(Arc::new(w.plan), w.brains, w.minutes, w.desk)?;
        self.all.insert(w.id, (lesson, 0));
        Ok(())
    }

    /// Leçon de `id`, en cours ou finie.
    #[must_use]
    pub fn of(&self, id: EntityId) -> Option<&Lesson> {
        self.all.get(&id).map(|(l, _)| l)
    }

    /// Place de `id` dans la file d'attente, à partir de 1.
    #[must_use]
    pub fn place(&self, id: EntityId) -> Option<usize> {
        self.waiting.iter().position(|w| w.id == id).map(|i| i + 1)
    }

    /// Pourquoi une leçon de la file n'a pas pu commencer.
    #[must_use]
    pub fn trouble(&self) -> Option<&str> {
        self.trouble.as_deref()
    }

    /// Créature qui apprend en ce moment.
    #[must_use]
    pub fn running(&self) -> Option<EntityId> {
        self.all
            .iter()
            .find(|(_, (l, _))| !l.over())
            .map(|(i, _)| *i)
    }

    /// Arrête la leçon de `id` ; `false` si elle n'en avait pas.
    pub fn stop(&mut self, id: EntityId) -> bool {
        let before = self.waiting.len();
        self.waiting.retain(|w| w.id != id);
        let running = self.of(id).filter(|l| !l.over());
        if let Some(lesson) = running {
            lesson.stop();
        }
        running.is_some() || self.waiting.len() != before
    }

    /// Arrête la leçon de `id` sans qu'elle écrive plus rien, avant d'en commencer une autre.
    pub fn abandon(&mut self, id: EntityId) {
        self.stop(id);
        if let Some(lesson) = self.of(id) {
            lesson.abandon();
        }
    }

    /// Fait avancer la file. `true` si une leçon a écrit de meilleurs cerveaux depuis la dernière
    /// fois.
    pub(crate) fn news(&mut self) -> bool {
        if let Err(e) = self.next() {
            self.trouble = Some(e);
        }
        let mut any = false;
        for (lesson, seen) in self.all.values_mut() {
            let now = lesson.version();
            any |= std::mem::replace(seen, now) != now;
        }
        any
    }
}

impl Drop for Lessons {
    fn drop(&mut self) {
        for (lesson, _) in self.all.values() {
            lesson.stop();
        }
    }
}
