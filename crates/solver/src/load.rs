//! Charges lourdes : un objet lourd porté par des objets légers.
//!
//! Des impulsions successives ne transmettent un poids qu'un appui à la fois, d'autant plus
//! lentement que les masses diffèrent. Les appuis autour d'un tel objet rejoignent donc le système
//! exact des articulations, qui les résout tous d'un coup.

use crate::body::BodyInput;
use crate::contact::{Chunk, ContactInput};

/// Rapport de masses à partir duquel un appui est chargé.
const RATIO: f32 = 8.0;

/// Corps légers suivis autour des objets lourds d'un groupe.
const REACH: usize = 48;

/// Appuis chargés d'un groupe, au plus. Un tas de gravats où tout pèse sur tout en a des centaines :
/// aucun d'eux ne porte seul une charge, et le système d'un coup coûterait plus que tout le reste.
const MOST: usize = 96;

/// Un appui chargé, et sa place parmi les appuis résolus par quatre.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Load {
    pub contact: u32,
    pub chunk: u32,
    pub lane: u8,
}

/// Les appuis chargés d'un groupe.
#[derive(Debug, Default)]
pub(crate) struct Loads {
    pub list: Vec<Load>,
    /// Corps légers qui portent, dans l'ordre où ils sont trouvés.
    carriers: Vec<u32>,
    carries: Vec<bool>,
}

impl Loads {
    /// Cherche les appuis chargés.
    pub fn find(&mut self, bodies: &[BodyInput], contacts: &[ContactInput], chunks: &[Chunk]) {
        self.list.clear();
        self.carriers.clear();
        let lightness = |id: u32| bodies[id as usize].inv_mass.max_element();
        // Le plus léger des deux corps, si l'autre pèse bien plus.
        let under = |c: &ContactInput| {
            let [a, b] = c.bodies.map(lightness);
            let (light, heavy, id) = if a > b {
                (a, b, c.bodies[0])
            } else {
                (b, a, c.bodies[1])
            };
            (heavy > 0.0 && light >= RATIO * heavy).then_some(id)
        };
        if !contacts.iter().any(|c| under(c).is_some()) {
            return;
        }
        self.carries.clear();
        self.carries.resize(bodies.len(), false);
        for id in contacts.iter().filter_map(under) {
            self.add(id);
        }
        // De proche en proche, jusqu'au sol ou à la limite.
        let mut from = 0;
        while from < self.carriers.len() && self.carriers.len() < REACH {
            let until = self.carriers.len();
            for c in contacts {
                let near = c.bodies.map(|id| self.carriers[from..until].contains(&id));
                if near[0] != near[1] {
                    let next = c.bodies[usize::from(near[0])];
                    if lightness(next) > 0.0 {
                        self.add(next);
                    }
                }
            }
            from = until;
        }
        let mut contact = 0;
        for (chunk, four) in chunks.iter().enumerate() {
            for lane in 0..four.lanes() {
                if contacts[contact]
                    .bodies
                    .iter()
                    .any(|id| self.carries[*id as usize])
                {
                    self.list.push(Load {
                        contact: contact as u32,
                        chunk: chunk as u32,
                        lane,
                    });
                }
                contact += 1;
            }
        }
        if self.list.len() > MOST {
            self.list.clear();
        }
    }

    fn add(&mut self, id: u32) {
        if self.carriers.len() < REACH && !self.carries[id as usize] {
            self.carries[id as usize] = true;
            self.carriers.push(id);
        }
    }
}
