//! Phase 36 : chat ([`se_chat::ChatHub`]) et voix ([`se_voice::VoiceRouter`]) branchés sur
//! le serveur. Chaque tick : participants (joueurs + bots) relus depuis le réseau, lignes
//! de chat traitées, commandes vocales appliquées, trames de voix routées (proximité AOI,
//! radio, téléphone, canaux) puis envoyées aux vrais clients. Les bots peuvent « parler »
//! (sinus) pour les tests de charge (`voice_bots_talk`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use bevy_ecs::world::World;
use glam::Vec2;
use se_chat::{ChatChannel, ChatConfig, ChatFilter, ChatHub, VoiceAction};
use se_mcp::{Permission, ToolContent, ToolDef, ToolHints};
use se_net::NetServer;
use se_voice::{
    Attenuation, BITRATE, FRAME_MS, SAMPLE_RATE, UpFrame, VoiceConfig, VoiceRouter, parse_frequency,
};
use serde_json::{Map, Value, json};

use crate::GameServer;
use crate::phone::{Dialed, Phones};

/// Fichier du filtre de mots, à côté des assets du serveur.
pub const CHAT_FILTER_FILE: &str = "chat_filter.json";
/// Réglages du chat.
pub const CHAT_CONFIG_FILE: &str = "chat.toml";
/// Réglages de la voix.
pub const VOICE_CONFIG_FILE: &str = "voice.toml";

/// Bots qui parlent (voix synthétique).
#[derive(Debug, Default)]
pub struct BotVoices {
    talking: BTreeSet<u32>,
    voices: se_voice::BotVoices,
    seq: u64,
    owed_ms: f32,
}

/// Chat + voix du serveur.
pub struct Social {
    /// Chat.
    pub chat: ChatHub,
    /// Voix.
    pub voice: VoiceRouter,
    /// Voix synthétiques des bots.
    pub bots: BotVoices,
    /// Téléphones qui sonnent.
    phones: Phones,
    /// Fichier où `set_chat_filter` enregistre le filtre.
    pub filter_file: Option<PathBuf>,
    tick: u64,
    /// Coût du dernier tick chat + voix (µs).
    pub last_us: f64,
    /// Coût maximal observé (µs).
    pub max_us: f64,
    tick_rate: f64,
}

impl Social {
    /// Chat et voix avec les réglages par défaut.
    #[must_use]
    pub fn new(tick_rate: f64) -> Self {
        let hz = tick_rate.round().max(1.0) as u32;
        Self {
            chat: ChatHub::new(ChatConfig::default(), tick_rate as f32),
            voice: VoiceRouter::new(VoiceConfig::default(), hz),
            bots: BotVoices::default(),
            phones: Phones::default(),
            filter_file: None,
            tick: 0,
            last_us: 0.0,
            max_us: 0.0,
            tick_rate,
        }
    }

    /// Lit `chat.toml`, `voice.toml` et `chat_filter.json` dans `dir` s'ils existent ; le
    /// filtre sera enregistré dans `dir/chat_filter.json`.
    ///
    /// # Errors
    /// Fichier présent mais invalide (message qui dit lequel et pourquoi).
    pub fn load_files(&mut self, dir: &Path) -> Result<()> {
        let chat = dir.join(CHAT_CONFIG_FILE);
        if chat.is_file() {
            let text = std::fs::read_to_string(&chat)
                .with_context(|| format!("lecture de « {} »", chat.display()))?;
            self.chat = ChatHub::new(ChatConfig::from_toml(&text)?, self.tick_rate as f32);
        }
        let voice = dir.join(VOICE_CONFIG_FILE);
        if voice.is_file() {
            self.voice.set_config(VoiceConfig::load(&voice)?);
        }
        let filter = dir.join(CHAT_FILTER_FILE);
        if filter.is_file() {
            self.chat.set_filter(ChatFilter::load(&filter)?);
        }
        self.filter_file = Some(filter);
        Ok(())
    }

    /// Un tick : participants, chat, commandes vocales, voix. `dt` en secondes ; `muted` dit
    /// si un joueur (nom, jeton de session) est réduit au silence par un administrateur.
    pub fn tick(
        &mut self,
        net: &mut NetServer,
        world: &World,
        dt: f32,
        muted: impl Fn(&str, Option<&str>) -> bool,
    ) {
        let begin = Instant::now();
        self.tick += 1;
        let viewers = net.viewer_stats(world);
        let mut clients: BTreeMap<u32, Option<u64>> = BTreeMap::new();
        let mut positions: Vec<(u32, Vec2)> = Vec::with_capacity(viewers.len());
        for v in &viewers {
            clients.insert(v.net_id, v.client_id);
            positions.push((v.net_id, v.position));
        }
        self.chat.sync_members(
            self.tick,
            viewers
                .iter()
                .map(|v| (v.net_id, v.name.as_str(), v.client_id, v.position)),
        );
        for (id, text) in net.drain_chat() {
            let _ = self.chat.submit(id, &text);
        }
        for action in self.chat.drain_voice_actions() {
            // Un bot n'a personne pour décrocher : il répond tout de suite.
            let bot = matches!(action, VoiceAction::Call { target, .. }
                if clients.get(&target).is_some_and(Option::is_none));
            self.apply_voice_action(action, bot);
        }
        let alive: BTreeSet<u32> = clients.keys().copied().collect();
        self.voice.retain(&alive);
        for (from, to) in self.phones.tick(f64::from(dt), &alive) {
            self.chat.system(Some(from), "pas de réponse");
            self.chat.system(Some(to), "appel manqué");
        }
        self.bots.talking.retain(|id| alive.contains(id));
        let mut frames: Vec<(u32, UpFrame)> = net
            .drain_voice()
            .into_iter()
            .filter_map(|(id, bytes)| UpFrame::decode(&bytes).ok().map(|f| (id, f)))
            .collect();
        let speakers: BTreeSet<u32> = frames.iter().map(|(id, _)| *id).collect();
        for id in speakers {
            let silenced = net
                .viewer_info(id)
                .is_some_and(|v| muted(&v.name, v.token.as_deref()));
            if silenced || self.voice.member(id).is_some() {
                self.voice.member_mut(id).muted = silenced;
            }
        }
        self.bot_frames(dt, &mut frames);
        for (listener, frame) in self.voice.route(&frames, &positions) {
            if let Some(Some(client_id)) = clients.get(&listener) {
                net.send_voice(*client_id, &frame.encode());
            }
        }
        for out in self.chat.drain_outbox() {
            let json = out.message.to_json();
            for id in out.recipients {
                if let Some(Some(client_id)) = clients.get(&id) {
                    net.send_chat(*client_id, &json);
                }
            }
        }
        let us = begin.elapsed().as_secs_f64() * 1e6;
        self.last_us = us;
        self.max_us = self.max_us.max(us);
    }

    fn bot_frames(&mut self, dt: f32, frames: &mut Vec<(u32, UpFrame)>) {
        if self.bots.talking.is_empty() {
            self.bots.owed_ms = 0.0;
            return;
        }
        self.bots.owed_ms += dt * 1000.0;
        while self.bots.owed_ms >= FRAME_MS as f32 {
            self.bots.owed_ms -= FRAME_MS as f32;
            let seq = self.bots.seq;
            self.bots.seq += 1;
            for id in &self.bots.talking {
                // Codec en panne : le bot se tait, le serveur continue.
                let Ok(audio) = self.bots.voices.frame(*id, seq) else {
                    continue;
                };
                frames.push((
                    *id,
                    UpFrame {
                        seq: seq as u16,
                        flags: 0,
                        audio,
                    },
                ));
            }
        }
    }

    fn name(&self, id: u32) -> String {
        self.chat
            .members()
            .get(&id)
            .map_or_else(|| format!("#{id}"), |m| m.name.clone())
    }

    /// `who` appelle `target` : ça sonne chez lui, et la ligne s'ouvre quand il rappelle.
    fn dial(&mut self, who: u32, target: u32, bot: bool) {
        let (a, b) = (self.name(who), self.name(target));
        if who == target {
            self.chat
                .system(Some(who), "tu ne peux pas t'appeler toi-même");
            return;
        }
        if self.voice.member(who).and_then(|m| m.phone) == Some(target) {
            self.chat
                .system(Some(who), &format!("tu es déjà en ligne avec {b}"));
            return;
        }
        let abandoned = self.phones.cancel_other(who, target);
        let dialed = self.phones.dial(who, target);
        if dialed == Dialed::Answered || bot {
            self.phones.cancel(who);
            for id in [who, target] {
                if let Some(other) = self.voice.hang_up(id) {
                    self.chat.system(Some(other), "l'autre a raccroché");
                }
            }
            self.voice.call(who, target);
            for (id, other) in [(who, &b), (target, &a)] {
                self.chat.system(
                    Some(id),
                    &format!("appel en cours avec {other} (/hangup pour raccrocher)"),
                );
            }
        } else if dialed == Dialed::Rings {
            self.chat.system(
                Some(who),
                &format!("ça sonne chez {b} (/hangup pour arrêter)"),
            );
            self.chat.system(
                Some(target),
                &format!("{a} t'appelle (/call {a} pour décrocher, /hangup pour refuser)"),
            );
        } else {
            self.chat
                .system(Some(who), &format!("ça sonne toujours chez {b}"));
        }
        if let Some(other) = abandoned {
            self.chat.system(Some(other), "appel manqué");
        }
    }

    /// Raccroche, renonce à son appel, ou refuse ceux qui sonnent.
    fn hang_up(&mut self, who: u32) {
        if let Some(other) = self.voice.hang_up(who) {
            self.chat.system(Some(who), "appel terminé");
            self.chat.system(Some(other), "l'autre a raccroché");
        } else if let Some(other) = self.phones.cancel(who) {
            self.chat.system(Some(who), "appel annulé");
            self.chat.system(Some(other), "appel manqué");
        } else {
            let callers = self.phones.refuse(who);
            let text = if callers.is_empty() {
                "aucun appel en cours"
            } else {
                "appel refusé"
            };
            self.chat.system(Some(who), text);
            for from in callers {
                self.chat.system(Some(from), "appel refusé");
            }
        }
    }

    fn apply_voice_action(&mut self, action: VoiceAction, bot: bool) {
        match action {
            VoiceAction::Radio { who, frequency } => match frequency {
                None => {
                    self.voice.set_radio(who, None);
                    self.chat.system(Some(who), "radio éteinte");
                }
                Some(text) => match parse_frequency(&text) {
                    Ok(khz) => {
                        self.voice.set_radio(who, Some(khz));
                        self.chat.system(
                            Some(who),
                            &format!(
                                "radio réglée sur {:.1} MHz (parler à la radio : touche B)",
                                f64::from(khz) / 1000.0
                            ),
                        );
                    }
                    Err(e) => self.chat.system(Some(who), &e.to_string()),
                },
            },
            VoiceAction::Call { who, target } => self.dial(who, target, bot),
            VoiceAction::HangUp { who } => self.hang_up(who),
            VoiceAction::Channel { who, name } => {
                let text = match &name {
                    Some(n) => format!("canal vocal « {n} » rejoint"),
                    None => "canal vocal quitté".to_owned(),
                };
                self.voice.set_channel(who, name);
                self.chat.system(Some(who), &text);
            }
        }
    }

    /// Fait parler (`Some(n)` : les `n` premiers bots, `None` : tous) ou taire les bots.
    pub fn set_bots_talking(
        &mut self,
        net: &NetServer,
        world: &World,
        count: Option<usize>,
    ) -> usize {
        let bots: Vec<u32> = net
            .viewer_stats(world)
            .into_iter()
            .filter(|v| v.bot)
            .map(|v| v.net_id)
            .collect();
        let take = count.unwrap_or(bots.len()).min(bots.len());
        self.bots.talking = bots[..take].iter().copied().collect();
        self.bots.talking.len()
    }
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

/// Outils MCP du chat et de la voix.
#[must_use]
pub fn social_tool_defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "chat_send",
            description: "Envoie un message de chat. `channel` : global (défaut), proximity, guild, private, system. Sans `from`, le message vient du serveur ; avec `from` (ID d'entité d'un joueur), il parle en son nom (proximité : bulle au-dessus de sa tête). `to` = ID du destinataire pour private.",
            schema: object(
                json!({
                    "text": { "type": "string" },
                    "channel": { "type": "string", "enum": ["global", "proximity", "guild", "private", "system"] },
                    "from": { "type": "integer" },
                    "to": { "type": "integer" }
                }),
                &["text"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE.online(),
        },
        ToolDef {
            name: "chat_history",
            description: "Derniers messages de chat (du plus ancien au plus récent) : id, canal, nature (say, me, do, system, translation), auteur, texte filtré, langue, ligne affichée. `n` ≤ 200 (défaut 50), `channel` pour filtrer.",
            schema: object(
                json!({ "n": { "type": "integer", "minimum": 1, "maximum": 200 }, "channel": { "type": "string" } }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ.online(),
        },
        ToolDef {
            name: "set_chat_filter",
            description: "Remplace la liste des mots interdits (mots entiers, sans casse, remplacés par des *). Enregistrée dans chat_filter.json (versionné) à côté des assets du serveur ; `confirm_overwrite: true` obligatoire si le fichier existe déjà.",
            schema: object(
                json!({
                    "words": { "type": "array", "items": { "type": "string" } },
                    "confirm_overwrite": { "type": "boolean" }
                }),
                &["words"],
            ),
            permission: Permission::Run,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "chat_pending_translations",
            description: "Messages à traduire pour des joueurs d'une autre langue (traduction IA) : job, message_id, from_language, to_language, auteur, texte, destinataires. Traduire chaque texte puis appeler chat_submit_translation. `n` ≤ 100 (défaut 20).",
            schema: object(
                json!({ "n": { "type": "integer", "minimum": 1, "maximum": 100 } }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ.online(),
        },
        ToolDef {
            name: "chat_submit_translation",
            description: "Livre la traduction d'une tâche (job de chat_pending_translations) aux joueurs qui l'attendent ; elle s'affiche « [langue] Auteur : texte ».",
            schema: object(
                json!({ "job": { "type": "integer" }, "text": { "type": "string" } }),
                &["job", "text"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE.online(),
        },
        ToolDef {
            name: "chat_set_member",
            description: "Règle la guilde (`guild`, chaîne vide = aucune) et/ou la langue (`language`, code ISO comme fr, en, de) d'un joueur ou bot (`id` = ID d'entité, voir list_players).",
            schema: object(
                json!({ "id": { "type": "integer" }, "guild": { "type": "string" }, "language": { "type": "string" } }),
                &["id"],
            ),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "voice_stats",
            description: "Mesures de la voix : codec, rayon et courbe d'atténuation, orateurs et trames du dernier tick, voix écartées par la limite par auditeur, coût du routage (µs, dernier / moyen / max), coût total chat + voix par tick, débit voix par auditeur (octets/s moyen / max), bots qui parlent, statistiques du chat, gain à 0, 5, 10, 15, 20, 25 m.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "voice_codec_check",
            description: "Compare le codec de la voix (Opus) à l'ancien (ADPCM) sur la même voix de synthèse : débit (kbit/s), écart entendu avec l'original (0 = identique, distorsion spectrale de Bark) sur toute la bande et sur celle du téléphone, écart quand une trame sur dix se perd. `ok` : Opus consomme moins à qualité au moins égale.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "voice_bots_talk",
            description: "Fait parler des bots en même temps (voix synthétique : un sinus par bot, 20 ms par trame) pour tester la voix de proximité : `n` premiers bots (tous si absent), `on: false` pour les faire taire. Lire ensuite voice_stats.",
            schema: object(
                json!({ "n": { "type": "integer", "minimum": 1 }, "on": { "type": "boolean" } }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "set_voice_range",
            description: "Règle la voix de proximité : `radius` (m, portée), `full_volume_distance` (m), `curve` (linear, inverse, smooth), `max_streams` (voix par auditeur). Les champs absents ne changent pas.",
            schema: object(
                json!({
                    "radius": { "type": "number" },
                    "full_volume_distance": { "type": "number" },
                    "curve": { "type": "string", "enum": ["linear", "inverse", "smooth"] },
                    "max_streams": { "type": "integer", "minimum": 1 }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
    ]
}

type Out = Result<(Vec<ToolContent>, String), String>;

fn json_out(value: Value, summary: String) -> Out {
    Ok((vec![ToolContent::Json(value)], summary))
}

fn opt_u32(args: &Map<String, Value>, key: &str) -> Result<Option<u32>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| format!("argument « {key} » invalide : {v} (entier ≥ 0 attendu)")),
    }
}

fn limit(args: &Map<String, Value>, default: usize, max: usize) -> usize {
    args.get("n")
        .and_then(Value::as_u64)
        .map_or(default, |n| (n as usize).clamp(1, max))
}

/// Exécute un outil du chat / de la voix ; `None` si l'outil n'est pas l'un des leurs.
#[allow(clippy::too_many_lines)]
pub fn call(game: &mut GameServer, tool: &str, args: &Map<String, Value>) -> Option<Out> {
    let social = &mut game.social;
    Some(match tool {
        "chat_send" => {
            (|| {
                let text = args
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or("argument « text » manquant (texte du message)")?;
                let name = args
                    .get("channel")
                    .and_then(Value::as_str)
                    .unwrap_or("global");
                let channel = ChatChannel::parse(name).ok_or_else(|| {
                format!("canal « {name} » inconnu ; canaux : global, proximity, guild, private, system")
            })?;
                let from = opt_u32(args, "from")?;
                let to = opt_u32(args, "to")?;
                if channel == ChatChannel::Private && to.is_none() {
                    return Err(
                        "canal private : argument « to » (ID du destinataire) manquant".to_owned(),
                    );
                }
                let message = social
                    .chat
                    .announce(channel, from, to, text)
                    .map_err(|e| e.to_string())?;
                let summary = format!("message {} envoyé : {}", message.id, message.display());
                json_out(
                    json!({ "id": message.id, "display": message.display(), "filtered": message.filtered }),
                    summary,
                )
            })()
        }
        "chat_history" => {
            let channel = match args.get("channel").and_then(Value::as_str) {
                None => None,
                Some(name) => match ChatChannel::parse(name) {
                    Some(c) => Some(c),
                    None => {
                        return Some(Err(format!(
                            "canal « {name} » inconnu ; canaux : global, proximity, guild, private, system"
                        )));
                    }
                },
            };
            let list: Vec<Value> = social
                .chat
                .history(limit(args, 50, 200), channel)
                .into_iter()
                .map(|m| {
                    let mut v = m.to_json();
                    if let Value::Object(o) = &mut v {
                        o.insert("display".into(), Value::String(m.display()));
                    }
                    v
                })
                .collect();
            let summary = format!("{} messages", list.len());
            json_out(json!({ "messages": list }), summary)
        }
        "set_chat_filter" => (|| {
            let words: Vec<String> = args
                .get("words")
                .and_then(Value::as_array)
                .ok_or("argument « words » manquant (liste de mots)")?
                .iter()
                .filter_map(|w| w.as_str().map(str::to_owned))
                .collect();
            let filter = ChatFilter::new(words);
            let mut saved = None;
            if let Some(path) = &social.filter_file {
                let confirm = args
                    .get("confirm_overwrite")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if path.is_file() && !confirm {
                    return Err(format!(
                        "« {} » existe déjà : rappeler avec confirm_overwrite: true pour l'écraser",
                        path.display()
                    ));
                }
                se_core::write_atomic(path, filter.to_json())
                    .map_err(|e| format!("écriture de « {} » impossible : {e}", path.display()))?;
                saved = Some(path.display().to_string());
            }
            let count = filter.words.len();
            social.chat.set_filter(filter);
            json_out(
                json!({ "words": count, "saved": saved }),
                format!("filtre : {count} mots"),
            )
        })(),
        "chat_pending_translations" => {
            let jobs: Vec<Value> = social
                .chat
                .pending_translations(limit(args, 20, 100))
                .into_iter()
                .map(|j| serde_json::to_value(j).unwrap_or(Value::Null))
                .collect();
            let summary = format!("{} traductions en attente", jobs.len());
            json_out(json!({ "jobs": jobs }), summary)
        }
        "chat_submit_translation" => (|| {
            let job = args
                .get("job")
                .and_then(Value::as_u64)
                .ok_or("argument « job » manquant (voir chat_pending_translations)")?;
            let text = args
                .get("text")
                .and_then(Value::as_str)
                .ok_or("argument « text » manquant (texte traduit)")?;
            let m = social
                .chat
                .submit_translation(job, text)
                .map_err(|e| e.to_string())?;
            json_out(
                json!({ "id": m.id, "display": m.display() }),
                format!("traduction livrée : {}", m.display()),
            )
        })(),
        "chat_set_member" => (|| {
            let id = opt_u32(args, "id")?.ok_or("argument « id » manquant (ID d'entité)")?;
            if let Some(guild) = args.get("guild").and_then(Value::as_str) {
                let guild = (!guild.trim().is_empty()).then(|| guild.trim().to_owned());
                social
                    .chat
                    .set_guild(id, guild)
                    .map_err(|e| e.to_string())?;
            }
            if let Some(lang) = args.get("language").and_then(Value::as_str) {
                social
                    .chat
                    .set_language(id, lang)
                    .map_err(|e| e.to_string())?;
            }
            let member = social.chat.members().get(&id).cloned();
            let value = serde_json::to_value(member).unwrap_or(Value::Null);
            json_out(value, format!("participant {id} mis à jour"))
        })(),
        "voice_stats" => {
            let config = social.voice.config().clone();
            let curve: Vec<Value> = [0.0f32, 5.0, 10.0, 15.0, 20.0, 25.0]
                .iter()
                .map(|d| json!({ "distance": d, "gain": (config.gain_at(*d) * 1000.0).round() / 1000.0 }))
                .collect();
            let stats = social.voice.stats().clone();
            let summary = format!(
                "{} orateurs, routage {:.0} µs, {:.0} o/s max par auditeur",
                stats.speakers, stats.route_us, stats.bytes_per_listener_max
            );
            json_out(
                json!({
                    "codec": format!("opus {} kHz, trames de {FRAME_MS} ms ({} kbit/s)", SAMPLE_RATE / 1000, BITRATE / 1000),
                    "config": config,
                    "router": stats,
                    "social_tick_us": social.last_us.round(),
                    "social_tick_us_max": social.max_us.round(),
                    "bots_talking": social.bots.talking.len(),
                    "chat": social.chat.stats(),
                    "gain_curve": curve,
                }),
                summary,
            )
        }
        "voice_codec_check" => se_voice::check_codecs()
            .map_err(|e| e.to_string())
            .and_then(|check| {
                let [new, old] = &check.scores;
                let summary = format!(
                    "Opus {:.1} kbit/s contre {:.1}, écart entendu {:.4} contre {:.4} : {}",
                    new.kbps,
                    old.kbps,
                    new.distortion,
                    old.distortion,
                    if check.ok { "conforme" } else { "insuffisant" }
                );
                json_out(json!(check), summary)
            }),
        "voice_bots_talk" => {
            let on = args.get("on").and_then(Value::as_bool).unwrap_or(true);
            let n = args.get("n").and_then(Value::as_u64).map(|n| n as usize);
            let count = if on {
                social.set_bots_talking(&game.net, &game.engine.world, n)
            } else {
                social.bots.talking.clear();
                0
            };
            json_out(json!({ "talking": count }), format!("{count} bots parlent"))
        }
        "set_voice_range" => (|| {
            let mut config = social.voice.config().clone();
            if let Some(r) = args.get("radius").and_then(Value::as_f64) {
                config.proximity_radius = r as f32;
            }
            if let Some(d) = args.get("full_volume_distance").and_then(Value::as_f64) {
                config.full_volume_distance = d as f32;
            }
            if let Some(c) = args.get("curve").and_then(Value::as_str) {
                config.attenuation = Attenuation::parse(c).map_err(|e| e.to_string())?;
            }
            if let Some(m) = args.get("max_streams").and_then(Value::as_u64) {
                config.max_streams_per_listener = m as usize;
            }
            config.validate().map_err(|e| e.to_string())?;
            let summary = format!("portée de la voix : {} m", config.proximity_radius);
            let value = serde_json::to_value(&config).unwrap_or(Value::Null);
            social.voice.set_config(config);
            json_out(value, summary)
        })(),
        _ => return None,
    })
}
