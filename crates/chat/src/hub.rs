//! Le chat côté serveur : participants, routage par canal, filtre, débit, historique et
//! file de traduction. Déterministe (`BTreeMap`, aucun temps réel : le débit compte en ticks).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use glam::Vec2;
use se_net::AoiGrid;
use serde::Serialize;

use crate::ChatError;
use crate::command::{COMMANDS, ChatLine, parse_line};
use crate::config::{ChatConfig, ChatFilter};
use crate::message::{ChatChannel, ChatKind, ChatMessage};
use crate::translate::{TranslationJob, Translator};

/// Participant du chat.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatMember {
    /// Nom affiché.
    pub name: String,
    /// Connexion (`None` pour un bot).
    pub client_id: Option<u64>,
    /// Guilde.
    pub guild: Option<String>,
    /// Langue (code ISO).
    pub language: String,
    /// Position (m).
    pub position: Vec2,
    #[serde(skip)]
    tokens: f32,
    #[serde(skip)]
    refilled_at: u64,
}

/// Action vocale demandée par une commande de chat (`/radio`, `/call`…), à appliquer par le
/// serveur sur `se_voice`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceAction {
    /// Règle (`Some("101.5")`) ou éteint la radio.
    Radio {
        /// Joueur.
        who: u32,
        /// Fréquence tapée (MHz).
        frequency: Option<String>,
    },
    /// Appel 1 à 1.
    Call {
        /// Appelant.
        who: u32,
        /// Appelé.
        target: u32,
    },
    /// Raccroche.
    HangUp {
        /// Joueur.
        who: u32,
    },
    /// Rejoint / quitte un canal vocal.
    Channel {
        /// Joueur.
        who: u32,
        /// Canal (`None` : quitter).
        name: Option<String>,
    },
}

/// Message à envoyer à des participants.
#[derive(Debug, Clone, PartialEq)]
pub struct Outgoing {
    /// Destinataires (entités).
    pub recipients: Vec<u32>,
    /// Message.
    pub message: ChatMessage,
}

/// Mesures du chat (outil MCP).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ChatStats {
    /// Messages acceptés.
    pub messages: u64,
    /// Messages refusés (débit, commande inconnue…).
    pub rejected: u64,
    /// Messages dont un mot a été masqué.
    pub filtered: u64,
    /// Livraisons (message × destinataire).
    pub deliveries: u64,
    /// Traductions livrées.
    pub translations: u64,
}

/// Chat du serveur.
#[derive(Debug, Clone)]
pub struct ChatHub {
    config: ChatConfig,
    filter: ChatFilter,
    tick_rate: f32,
    tick: u64,
    next_id: u64,
    next_job: u64,
    members: BTreeMap<u32, ChatMember>,
    grid: AoiGrid,
    history: VecDeque<ChatMessage>,
    outbox: Vec<Outgoing>,
    jobs: BTreeMap<u64, TranslationJob>,
    actions: Vec<VoiceAction>,
    stats: ChatStats,
}

/// Traductions en attente au plus.
const MAX_JOBS: usize = 1000;

impl ChatHub {
    /// Chat vide ; `tick_rate` (Hz) sert au débit autorisé.
    #[must_use]
    pub fn new(config: ChatConfig, tick_rate: f32) -> Self {
        let cell = config.proximity_radius.max(10.0);
        Self {
            config,
            filter: ChatFilter::default(),
            tick_rate: tick_rate.max(1.0),
            tick: 0,
            next_id: 1,
            next_job: 1,
            members: BTreeMap::new(),
            grid: AoiGrid::new(cell),
            history: VecDeque::new(),
            outbox: Vec::new(),
            jobs: BTreeMap::new(),
            actions: Vec::new(),
            stats: ChatStats::default(),
        }
    }

    /// Réglages.
    #[must_use]
    pub fn config(&self) -> &ChatConfig {
        &self.config
    }

    /// Filtre actuel.
    #[must_use]
    pub fn filter(&self) -> &ChatFilter {
        &self.filter
    }

    /// Remplace le filtre de mots.
    pub fn set_filter(&mut self, filter: ChatFilter) {
        self.filter = filter;
    }

    /// Mesures.
    #[must_use]
    pub fn stats(&self) -> &ChatStats {
        &self.stats
    }

    /// Participants.
    #[must_use]
    pub fn members(&self) -> &BTreeMap<u32, ChatMember> {
        &self.members
    }

    /// Met à jour les participants (une fois par tick) : `(entité, nom, connexion, position)`.
    /// Les absents sont retirés ; la grille de proximité est reconstruite.
    pub fn sync_members<'a>(
        &mut self,
        tick: u64,
        list: impl IntoIterator<Item = (u32, &'a str, Option<u64>, Vec2)>,
    ) {
        self.tick = tick;
        self.grid.clear();
        let mut alive = BTreeSet::new();
        for (id, name, client_id, position) in list {
            alive.insert(id);
            self.grid.insert(id, position);
            let burst = self.config.rate_burst as f32;
            let language = self.config.default_language.clone();
            let member = self.members.entry(id).or_insert_with(|| ChatMember {
                name: name.to_owned(),
                client_id,
                guild: None,
                language,
                position,
                tokens: burst,
                refilled_at: tick,
            });
            member.position = position;
            member.client_id = client_id;
            if member.name != name {
                name.clone_into(&mut member.name);
            }
        }
        self.members.retain(|id, _| alive.contains(id));
    }

    /// Change la guilde d'un participant (`None` : aucune).
    ///
    /// # Errors
    /// Participant inconnu.
    pub fn set_guild(&mut self, id: u32, guild: Option<String>) -> Result<(), ChatError> {
        self.member_mut(id)?.guild = guild;
        Ok(())
    }

    /// Change la langue d'un participant.
    ///
    /// # Errors
    /// Participant inconnu.
    pub fn set_language(&mut self, id: u32, language: &str) -> Result<(), ChatError> {
        self.member_mut(id)?.language = language.to_lowercase();
        Ok(())
    }

    fn known(&self) -> String {
        let list: Vec<String> = self
            .members
            .iter()
            .take(20)
            .map(|(id, m)| format!("{id} ({})", m.name))
            .collect();
        if list.is_empty() {
            "aucun".to_owned()
        } else {
            list.join(", ")
        }
    }

    fn member_mut(&mut self, id: u32) -> Result<&mut ChatMember, ChatError> {
        let known = self.known();
        self.members
            .get_mut(&id)
            .ok_or(ChatError::UnknownSender { id, known })
    }

    /// Trouve un participant par nom (sans casse) ou `#id`.
    ///
    /// # Errors
    /// [`ChatError::UnknownRecipient`] avec quelques noms existants.
    pub fn find(&self, name: &str) -> Result<u32, ChatError> {
        let id = name
            .strip_prefix('#')
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|id| self.members.contains_key(id));
        id.or_else(|| {
            self.members
                .iter()
                .find(|(_, m)| m.name.eq_ignore_ascii_case(name))
                .map(|(id, _)| *id)
        })
        .ok_or_else(|| ChatError::UnknownRecipient {
            name: name.to_owned(),
            known: self.known(),
        })
    }

    fn take_token(&mut self, id: u32) -> Result<(), ChatError> {
        let (burst, rate, tick, tick_rate) = (
            self.config.rate_burst,
            self.config.rate_per_second,
            self.tick,
            self.tick_rate,
        );
        let member = self.member_mut(id)?;
        let elapsed = tick.saturating_sub(member.refilled_at) as f32 / tick_rate;
        member.tokens = (member.tokens + elapsed * rate).min(burst as f32);
        member.refilled_at = tick;
        if member.tokens < 1.0 {
            return Err(ChatError::RateLimited {
                wait_secs: (1.0 - member.tokens) / rate.max(0.001),
                burst,
                per_second: rate,
            });
        }
        member.tokens -= 1.0;
        Ok(())
    }

    /// Traite une ligne tapée par `from`. En cas d'erreur, un message système est aussi
    /// envoyé à l'auteur (il voit pourquoi). Les commandes vocales sont mises de côté
    /// ([`Self::drain_voice_actions`]).
    ///
    /// # Errors
    /// Ligne vide, trop longue, débit, commande inconnue, destinataire introuvable…
    pub fn submit(&mut self, from: u32, line: &str) -> Result<Option<ChatMessage>, ChatError> {
        let result = self.submit_inner(from, line);
        if let Err(err) = &result {
            self.stats.rejected += 1;
            if self.members.contains_key(&from) {
                self.system(Some(from), &err.to_string());
            }
        }
        result
    }

    fn submit_inner(&mut self, from: u32, line: &str) -> Result<Option<ChatMessage>, ChatError> {
        if !self.members.contains_key(&from) {
            return Err(ChatError::UnknownSender {
                id: from,
                known: self.known(),
            });
        }
        let len = line.chars().count();
        if len > self.config.max_length {
            return Err(ChatError::TooLong {
                len,
                max: self.config.max_length,
            });
        }
        let parsed = parse_line(line)?;
        let (channel, kind, text, to) = match parsed {
            ChatLine::Say(t) => (ChatChannel::Proximity, ChatKind::Say, t, None),
            ChatLine::Me(t) => (ChatChannel::Proximity, ChatKind::Me, t, None),
            ChatLine::Do(t) => (ChatChannel::Proximity, ChatKind::Do, t, None),
            ChatLine::Global(t) => (ChatChannel::Global, ChatKind::Say, t, None),
            ChatLine::Guild(t) => (ChatChannel::Guild, ChatKind::Say, t, None),
            ChatLine::Whisper { to, text } => {
                let target = self.find(&to)?;
                (ChatChannel::Private, ChatKind::Say, text, Some(target))
            }
            ChatLine::Language(code) => {
                self.set_language(from, &code)?;
                self.system(Some(from), &format!("langue réglée : {code}"));
                return Ok(None);
            }
            ChatLine::Radio(frequency) => {
                self.actions.push(VoiceAction::Radio {
                    who: from,
                    frequency,
                });
                return Ok(None);
            }
            ChatLine::Call(name) => {
                let target = self.find(&name)?;
                self.actions.push(VoiceAction::Call { who: from, target });
                return Ok(None);
            }
            ChatLine::HangUp => {
                self.actions.push(VoiceAction::HangUp { who: from });
                return Ok(None);
            }
            ChatLine::VoiceChannel(name) => {
                self.actions.push(VoiceAction::Channel { who: from, name });
                return Ok(None);
            }
            ChatLine::Help => {
                self.system(Some(from), &format!("commandes : {COMMANDS}"));
                return Ok(None);
            }
        };
        self.take_token(from)?;
        let sender = self
            .members
            .get(&from)
            .cloned()
            .ok_or(ChatError::UnknownSender {
                id: from,
                known: String::new(),
            })?;
        let guild = if channel == ChatChannel::Guild {
            Some(sender.guild.clone().ok_or(ChatError::NoGuild)?)
        } else {
            None
        };
        let (text, filtered) = self.filter.apply(&text);
        if filtered {
            self.stats.filtered += 1;
        }
        let message = ChatMessage {
            id: self.alloc_id(),
            tick: self.tick,
            channel,
            kind,
            from: Some(from),
            from_name: sender.name.clone(),
            to,
            guild: guild.clone(),
            text,
            language: Some(sender.language.clone()),
            bubble_seconds: (channel == ChatChannel::Proximity)
                .then_some(self.config.bubble_seconds),
            translation_of: None,
            filtered,
        };
        let recipients = self.recipients(&message, sender.position);
        self.deliver(message.clone(), recipients);
        Ok(Some(message))
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn recipients(&self, message: &ChatMessage, origin: Vec2) -> Vec<u32> {
        match message.channel {
            ChatChannel::Proximity => {
                let r = self.config.proximity_radius;
                let reach = (r / self.grid.cell_size()).ceil() as i32;
                let mut list: Vec<u32> = self
                    .grid
                    .around(self.grid.cell_of(origin), reach)
                    .filter(|(_, p)| p.distance(origin) <= r)
                    .map(|(id, _)| id)
                    .collect();
                list.sort_unstable();
                list
            }
            ChatChannel::Global => self.members.keys().copied().collect(),
            ChatChannel::Guild => self
                .members
                .iter()
                .filter(|(_, m)| m.guild.is_some() && m.guild == message.guild)
                .map(|(id, _)| *id)
                .collect(),
            ChatChannel::Private | ChatChannel::System => {
                let mut list: Vec<u32> = message.from.into_iter().chain(message.to).collect();
                list.sort_unstable();
                list.dedup();
                list
            }
        }
    }

    fn deliver(&mut self, message: ChatMessage, recipients: Vec<u32>) {
        self.stats.messages += 1;
        self.stats.deliveries += recipients.len() as u64;
        // Tâches de traduction : une par langue de destinataire différente de l'auteur.
        if let Some(lang) = message.language.clone()
            && message.kind != ChatKind::System
        {
            let mut by_lang: BTreeMap<String, Vec<u32>> = BTreeMap::new();
            for id in &recipients {
                if let Some(m) = self.members.get(id)
                    && m.language != lang
                {
                    by_lang.entry(m.language.clone()).or_default().push(*id);
                }
            }
            for (to_language, ids) in by_lang {
                // Sans traducteur branché, personne ne vide la file : les plus vieilles tâches
                // cèdent la place.
                while self.jobs.len() >= MAX_JOBS {
                    self.jobs.pop_first();
                }
                let job = self.next_job;
                self.next_job += 1;
                self.jobs.insert(
                    job,
                    TranslationJob {
                        job,
                        message_id: message.id,
                        from_language: lang.clone(),
                        to_language,
                        from_name: message.from_name.clone(),
                        text: message.text.clone(),
                        recipients: ids,
                        tick: self.tick,
                    },
                );
            }
        }
        // Une réponse du serveur à un seul joueur (aide, refus) n'a rien à faire dans
        // l'historique commun : en les provoquant, un joueur en chassait les vrais messages.
        if message.kind != ChatKind::System || message.to.is_none() {
            self.history.push_back(message.clone());
            while self.history.len() > self.config.history_limit {
                self.history.pop_front();
            }
        }
        self.outbox.push(Outgoing {
            recipients,
            message,
        });
    }

    /// Envoie un message du serveur à `to` (ou à tout le monde si `None`).
    pub fn system(&mut self, to: Option<u32>, text: &str) {
        let message = ChatMessage {
            id: self.alloc_id(),
            tick: self.tick,
            channel: ChatChannel::System,
            kind: ChatKind::System,
            from: None,
            from_name: "Serveur".to_owned(),
            to,
            guild: None,
            text: text.to_owned(),
            language: None,
            bubble_seconds: None,
            translation_of: None,
            filtered: false,
        };
        let recipients = match to {
            Some(id) => vec![id],
            None => self.members.keys().copied().collect(),
        };
        self.deliver(message, recipients);
    }

    /// Message envoyé par l'IA / le serveur sur un canal (outil MCP `chat_send`), au nom de
    /// `from` si donné (sans débit ni commande), sinon au nom du serveur.
    ///
    /// # Errors
    /// Participant inconnu, guilde absente.
    pub fn announce(
        &mut self,
        channel: ChatChannel,
        from: Option<u32>,
        to: Option<u32>,
        text: &str,
    ) -> Result<ChatMessage, ChatError> {
        if text.trim().is_empty() {
            return Err(ChatError::Empty);
        }
        let (name, position, guild, language) = match from {
            Some(id) => {
                let m = self
                    .members
                    .get(&id)
                    .ok_or_else(|| ChatError::UnknownSender {
                        id,
                        known: self.known(),
                    })?;
                (
                    m.name.clone(),
                    m.position,
                    m.guild.clone(),
                    Some(m.language.clone()),
                )
            }
            None => ("Serveur".to_owned(), Vec2::ZERO, None, None),
        };
        if channel == ChatChannel::Guild && guild.is_none() {
            return Err(ChatError::NoGuild);
        }
        if let Some(id) = to
            && !self.members.contains_key(&id)
        {
            return Err(ChatError::UnknownRecipient {
                name: format!("#{id}"),
                known: self.known(),
            });
        }
        let (text, filtered) = self.filter.apply(text);
        let message = ChatMessage {
            id: self.alloc_id(),
            tick: self.tick,
            channel,
            kind: if from.is_some() {
                ChatKind::Say
            } else {
                ChatKind::System
            },
            from,
            from_name: name,
            to,
            guild,
            text,
            language,
            bubble_seconds: (channel == ChatChannel::Proximity && from.is_some())
                .then_some(self.config.bubble_seconds),
            translation_of: None,
            filtered,
        };
        let recipients = self.recipients(&message, position);
        self.deliver(message.clone(), recipients);
        Ok(message)
    }

    /// Messages à envoyer depuis le dernier appel.
    pub fn drain_outbox(&mut self) -> Vec<Outgoing> {
        std::mem::take(&mut self.outbox)
    }

    /// Actions vocales demandées depuis le dernier appel.
    pub fn drain_voice_actions(&mut self) -> Vec<VoiceAction> {
        std::mem::take(&mut self.actions)
    }

    /// Derniers messages (au plus `limit`, du plus ancien au plus récent), filtrés par canal.
    #[must_use]
    pub fn history(&self, limit: usize, channel: Option<ChatChannel>) -> Vec<&ChatMessage> {
        let mut list: Vec<&ChatMessage> = self
            .history
            .iter()
            .rev()
            .filter(|m| channel.is_none_or(|c| m.channel == c))
            .take(limit)
            .collect();
        list.reverse();
        list
    }

    /// Tâches de traduction en attente (les plus anciennes d'abord).
    #[must_use]
    pub fn pending_translations(&self, limit: usize) -> Vec<&TranslationJob> {
        self.jobs.values().take(limit).collect()
    }

    /// Livre la traduction d'une tâche aux joueurs qui l'attendent (texte filtré).
    ///
    /// # Errors
    /// Tâche inconnue ou texte vide.
    pub fn submit_translation(&mut self, job: u64, text: &str) -> Result<ChatMessage, ChatError> {
        if text.trim().is_empty() {
            return Err(ChatError::Empty);
        }
        let Some(task) = self.jobs.remove(&job) else {
            let pending: Vec<String> = self.jobs.keys().take(20).map(u64::to_string).collect();
            return Err(ChatError::UnknownJob {
                id: job,
                pending: if pending.is_empty() {
                    "aucune".to_owned()
                } else {
                    pending.join(", ")
                },
            });
        };
        let (text, filtered) = self.filter.apply(text);
        let original = self.history.iter().find(|m| m.id == task.message_id);
        let channel = original.map_or(ChatChannel::Global, |m| m.channel);
        let from = original.and_then(|m| m.from);
        let message = ChatMessage {
            id: self.alloc_id(),
            tick: self.tick,
            channel,
            kind: ChatKind::Translation,
            from,
            from_name: task.from_name.clone(),
            to: None,
            guild: None,
            text,
            language: Some(task.to_language.clone()),
            bubble_seconds: None,
            translation_of: Some(task.message_id),
            filtered,
        };
        let recipients: Vec<u32> = task
            .recipients
            .iter()
            .filter(|id| self.members.contains_key(id))
            .copied()
            .collect();
        self.stats.translations += 1;
        self.stats.deliveries += recipients.len() as u64;
        self.outbox.push(Outgoing {
            recipients,
            message: message.clone(),
        });
        Ok(message)
    }

    /// Fait traiter au plus `max` tâches par un traducteur automatique. Renvoie le nombre
    /// de traductions livrées.
    pub fn run_translator(&mut self, translator: &mut dyn Translator, max: usize) -> usize {
        let jobs: Vec<TranslationJob> = self.jobs.values().take(max).cloned().collect();
        let mut done = 0;
        for job in jobs {
            if let Some(text) =
                translator.translate(&job.text, &job.from_language, &job.to_language)
                && self.submit_translation(job.job, &text).is_ok()
            {
                done += 1;
            }
        }
        done
    }
}
