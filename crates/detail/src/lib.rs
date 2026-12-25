//! `se_detail` — socle commun de la simulation à détail variable (phase 184).
//!
//! Chaque système découpe son calcul en zones ([`Zones`]) et dit, pour chacune, l'erreur
//! qu'elle ferait au plus grossier et le travail qu'elle demande. Le socle ([`Detail`]) en tire
//! le niveau de chaque zone :
//!
//! - assez de temps : chaque zone prend le premier niveau dont l'erreur tient sous un pixel, ou
//!   sous le seuil physique de ce qu'elle touche ;
//! - pas assez : la tolérance monte, **la même pour tous**. C'est le partage qui perd le moins,
//!   car aucune zone ne garde un détail plus fin que ce qu'une autre a dû abandonner.
//!
//! Le travail d'une image se connaît avant de le faire : une charge qui double relève la
//! tolérance dans l'image même, sans attendre un ralentissement.
//!
//! ## Brancher un système
//!
//! ```
//! use se_detail::{Detail, Law, Pool, Spec, Need, Zones};
//!
//! let mut detail = Detail::default();
//! // Une fois : le système et la loi de ses zones (4 niveaux, deux fois plus fin à chaque
//! // niveau : erreur divisée par 4, travail multiplié par 8).
//! let cloth = detail.join(Spec::new("cloth", "tissu", Pool::Gpu, Law::new(4, 4.0, 8.0)));
//! let zone = detail.zones_mut(cloth).add();
//!
//! // À chaque image : ce que chaque zone demande, puis le partage, puis le calcul.
//! detail.zones_mut(cloth).set(zone, Need { error: 6.0, work: 0.2 });
//! detail.plan(Pool::Gpu, 1.0 / 60.0);
//! let level = detail.zones(cloth).level(zone);
//! assert_eq!(level, 2); // 6 pixels d'erreur, puis 1,5, puis 0,4.
//! // … calculer la zone à ce niveau …
//! detail.spent(cloth, 0.8);
//! ```
//!
//! ## Ce que le serveur décide
//!
//! Un système dont dépend le résultat du jeu se déclare dans [`Pool::Game`]. Ses besoins viennent
//! de seuils physiques seulement ([`touch_error`]), jamais d'une caméra, et son coût est compté
//! en temps **de référence** ([`Spec::reference`]), jamais mesuré : la puissance de la machine ne
//! change donc aucun résultat.

#![forbid(unsafe_code)]

mod clock;
mod eye;
mod law;
mod plan;
mod report;
mod settings;
mod view;
mod weave;
mod zones;

pub use clock::{Beat, Rhythm, balance};
pub use eye::{Eye, touch_error};
pub use law::{Law, MAX_LEVELS};
pub use plan::{Detail, Pool, Spec, SystemId};
pub use report::{DetailReport, Other, PoolReport, SystemReport, announce};
pub use settings::{
    DetailRequest, DetailSettings, Limit, Plan, describe, install_detail,
    register_detail_components, settings_command, settle, with_detail,
};
pub use view::{DetailView, Mark};
pub use weave::Weave;
pub use zones::{FADE, Need, ZoneId, Zones};
