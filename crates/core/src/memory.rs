//! Mémoire (phase 101, Élan 4) : allocations par étape du tick et mémoire par composant.
//!
//! - **Allocations** : le moteur ne remplace pas l'allocateur (cela demanderait du code
//!   `unsafe`, interdit dans le workspace). Un binaire, un banc ou un test qui installe un
//!   allocateur compteur (par exemple `stats_alloc`) branche une sonde avec
//!   [`set_alloc_probe`] ; le [`crate::TickProfile`] note alors les allocations de chaque
//!   étape du tick. Sans sonde, les compteurs restent à zéro.
//! - **Mémoire par composant** : [`memory_report`] additionne, archétype par archétype, la
//!   taille des composants stockés (nombre d'entités × taille du type). C'est la mémoire
//!   « en ligne » des tables de l'ECS ; les tampons possédés par un composant (chaînes,
//!   vecteurs) n'y sont pas comptés.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use bevy_ecs::world::World;
use serde::Serialize;

/// Compteurs cumulés d'un allocateur (depuis le lancement du programme).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct AllocCounters {
    /// Allocations et réallocations.
    pub allocations: u64,
    /// Octets alloués (réallocations comprises).
    pub bytes: u64,
}

impl AllocCounters {
    /// Différence `self - earlier` (compteurs cumulés : jamais négative).
    #[must_use]
    pub fn since(self, earlier: Self) -> Self {
        Self {
            allocations: self.allocations.saturating_sub(earlier.allocations),
            bytes: self.bytes.saturating_sub(earlier.bytes),
        }
    }
}

/// Sonde qui lit les compteurs de l'allocateur global.
pub type AllocProbe = fn() -> AllocCounters;

static PROBE: OnceLock<AllocProbe> = OnceLock::new();

/// Branche la sonde d'allocations (une seule fois par programme). Renvoie `false` si une
/// sonde était déjà branchée (elle est gardée).
pub fn set_alloc_probe(probe: AllocProbe) -> bool {
    PROBE.set(probe).is_ok()
}

/// `true` si une sonde d'allocations est branchée.
#[must_use]
pub fn alloc_probe_installed() -> bool {
    PROBE.get().is_some()
}

/// Compteurs actuels de l'allocateur (zéros sans sonde).
#[must_use]
pub fn alloc_counters() -> AllocCounters {
    PROBE
        .get()
        .map_or_else(AllocCounters::default, |probe| probe())
}

/// Mémoire d'un type de composant dans les tables de l'ECS.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ComponentMemory {
    /// Nom court du type (`Transform3d`).
    pub name: String,
    /// Entités qui le portent.
    pub entities: u64,
    /// Taille d'un composant, en octets.
    pub size: u64,
    /// Total (entités × taille), en octets.
    pub bytes: u64,
}

/// Mémoire de l'ECS : par composant, du plus gros au plus petit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MemoryReport {
    /// Entités vivantes.
    pub entities: u64,
    /// Archétypes (combinaisons de composants) existants.
    pub archetypes: u64,
    /// Ressources (données globales) présentes.
    pub resources: u64,
    /// Total des composants stockés, en octets.
    pub component_bytes: u64,
    /// Détail par composant, trié par taille décroissante.
    pub components: Vec<ComponentMemory>,
}

impl MemoryReport {
    /// Les `limit` composants les plus gourmands.
    #[must_use]
    pub fn top(&self, limit: usize) -> &[ComponentMemory] {
        &self.components[..limit.min(self.components.len())]
    }
}

/// Mesure la mémoire des composants du monde, archétype par archétype.
#[must_use]
pub fn memory_report(world: &World) -> MemoryReport {
    let components = world.components();
    let mut by_type: BTreeMap<String, ComponentMemory> = BTreeMap::new();
    let mut archetypes = 0u64;
    for archetype in world.archetypes().iter() {
        archetypes += 1;
        let len = archetype.len() as u64;
        if len == 0 {
            continue;
        }
        for id in archetype.components() {
            let Some(info) = components.get_info(*id) else {
                continue;
            };
            let size = info.layout().size() as u64;
            let name = crate::short_system_name(&info.name().to_string());
            let entry = by_type.entry(name.clone()).or_insert(ComponentMemory {
                name,
                size,
                ..ComponentMemory::default()
            });
            entry.entities += len;
            entry.bytes += len * size;
        }
    }
    let mut list: Vec<ComponentMemory> = by_type.into_values().collect();
    list.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    MemoryReport {
        entities: u64::from(world.entities().count_spawned()),
        archetypes,
        resources: world.iter_resources().count() as u64,
        component_bytes: list.iter().map(|c| c.bytes).sum(),
        components: list,
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::component::Component;

    use super::*;

    #[derive(Component)]
    struct Big(#[allow(dead_code)] [u8; 64]);

    #[derive(Component)]
    struct Small(#[allow(dead_code)] u16);

    #[test]
    fn report_counts_components_per_archetype() {
        let mut world = World::new();
        for _ in 0..10 {
            world.spawn((Big([0; 64]), Small(1)));
        }
        for _ in 0..5 {
            world.spawn(Small(2));
        }
        let report = memory_report(&world);
        assert!(report.entities >= 15, "{}", report.entities);
        let big = &report.components[0];
        assert_eq!(
            (big.name.as_str(), big.entities, big.bytes),
            ("Big", 10, 640)
        );
        let small = report
            .components
            .iter()
            .find(|c| c.name == "Small")
            .unwrap();
        assert_eq!((small.entities, small.bytes), (15, 30));
        // Le monde porte aussi quelques composants internes de bevy_ecs.
        assert_eq!(
            report.component_bytes,
            report.components.iter().map(|c| c.bytes).sum::<u64>()
        );
        assert!(report.component_bytes >= 670);
        assert_eq!(report.top(1).len(), 1);
    }

    #[test]
    fn counters_difference_saturates() {
        let a = AllocCounters {
            allocations: 5,
            bytes: 100,
        };
        let b = AllocCounters {
            allocations: 7,
            bytes: 90,
        };
        assert_eq!(
            b.since(a),
            AllocCounters {
                allocations: 2,
                bytes: 0
            }
        );
    }
}
