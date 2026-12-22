//! Joueurs témoins d'un essai d'endurance : vrais clients UDP qui marchent et gagnent un objet
//! par seconde. Chacun retient ce qu'il a vu dans son inventaire ; tout recul est une perte.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use se_action::{INVENTORY_KIND, InventoryMessage};
use se_net::{ClientOptions, ClientState, LinkSwitch, MoveInput, NetClient};

/// Début du nom des témoins : le script du serveur témoin les reconnaît ainsi.
pub(super) const NAME: &str = "Temoin";
/// Objet gagné.
pub(super) const ITEM: &str = "jeton";
/// Un témoin qui ne gagne plus rien depuis ce délai n'est pas revenu en jeu.
const PROGRESS_WITHIN: Duration = Duration::from_secs(4);

/// Un joueur témoin.
pub(super) struct Witness {
    options: ClientOptions,
    client: Option<NetClient>,
    /// Session reçue à la première arrivée : il doit la garder toute la vie de l'essai.
    pub(super) token: Option<String>,
    /// Plus grand nombre d'objets vu.
    pub(super) seen: u64,
    progressed: Instant,
    /// Changement de direction suivant et état du hasard.
    turn_at: Instant,
    rng: u32,
    input: MoveInput,
}

/// Anomalie vue par un témoin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Fault {
    /// L'inventaire a reculé.
    Lost { seen: u64, now: u64 },
    /// Le serveur l'a pris pour un nouveau joueur.
    NewSession,
}

impl Witness {
    pub(super) fn new(index: usize, server: SocketAddr, link: &LinkSwitch) -> Self {
        let mut options = ClientOptions::new(server, format!("{NAME} {index:03}"));
        options.link = Some(link.clone());
        let now = Instant::now();
        Self {
            options,
            client: None,
            token: None,
            seen: 0,
            progressed: now,
            turn_at: now,
            rng: 0x9E37_79B9 ^ (index as u32 + 1).wrapping_mul(0x85EB_CA6B),
            input: MoveInput::default(),
        }
    }

    pub(super) fn name(&self) -> &str {
        &self.options.name
    }

    /// Connecté, et son inventaire avance.
    pub(super) fn is_playing(&self) -> bool {
        self.is_connected() && self.seen > 0 && self.progressed.elapsed() < PROGRESS_WITHIN
    }

    /// Connecté, et un objet gagné est arrivé depuis `instant`.
    pub(super) fn progressed_since(&self, instant: Instant) -> bool {
        self.is_connected() && self.progressed > instant
    }

    pub(super) fn is_connected(&self) -> bool {
        self.client
            .as_ref()
            .is_some_and(|c| c.state() == &ClientState::Connected)
    }

    fn next(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng
    }

    /// Fait vivre le client. Un client qui a renoncé est relancé avec sa session, comme un
    /// joueur qui rouvre le jeu.
    pub(super) fn update(&mut self, dt: Duration) -> Vec<Fault> {
        let mut faults = Vec::new();
        if self.turn_at <= Instant::now() {
            let direction = self.next();
            let axis = |n: u32| (n % 3) as i8 - 1;
            self.input = MoveInput::new(axis(direction >> 8), axis(direction >> 16));
            self.turn_at =
                Instant::now() + Duration::from_millis(u64::from(500 + direction % 2500));
        }
        let given_up = match &self.client {
            None => true,
            Some(c) => matches!(
                c.state(),
                ClientState::Disconnected(_) | ClientState::Rejected(_)
            ),
        };
        if given_up {
            self.options.session_token.clone_from(&self.token);
            match NetClient::connect(self.options.clone()) {
                Ok(client) => self.client = Some(client),
                Err(e) => eprintln!("{} : connexion impossible : {e}", self.options.name),
            }
        }
        let Some(client) = self.client.as_mut() else {
            return faults;
        };
        client.update(dt, self.input);
        if client.state() == &ClientState::Connected
            && let Some(token) = client.session_token()
            && self.token.as_deref() != Some(token)
            && self.token.replace(token.to_owned()).is_some()
        {
            faults.push(Fault::NewSession);
        }
        for message in client.drain_extensions_of(INVENTORY_KIND) {
            let Ok(message) = serde_json::from_value::<InventoryMessage>(message) else {
                continue;
            };
            let count = message
                .slots
                .iter()
                .filter(|(_, item, _)| item == ITEM)
                .map(|(_, _, n)| u64::from(*n))
                .sum();
            if count < self.seen {
                faults.push(Fault::Lost {
                    seen: self.seen,
                    now: count,
                });
                // La suite se mesure depuis ce qui reste : une perte n'est comptée qu'une fois.
                self.seen = count;
            } else if count > self.seen {
                self.seen = count;
                self.progressed = Instant::now();
            }
        }
        faults
    }

    pub(super) fn leave(&mut self) {
        self.client = None;
    }
}
