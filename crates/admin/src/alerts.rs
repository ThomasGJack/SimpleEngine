//! Alertes Discord : un webhook (URL lue dans une variable d'environnement, jamais écrite
//! dans un fichier) reçoit les événements importants : ban, triche détectée, serveur
//! surchargé, démarrage / arrêt. L'envoi HTTP se fait sur un fil à part ; le jeu ne bloque
//! jamais. Les alertes récentes restent consultables (outil MCP `admin_alerts`, console web).

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{Sender, channel};

use serde::Serialize;
use serde_json::json;

/// Gravité.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertLevel {
    /// Information.
    Info,
    /// À surveiller.
    Warning,
    /// Urgent.
    Critical,
}

impl AlertLevel {
    fn color(self) -> u32 {
        match self {
            Self::Info => 0x4F_A3_E0,
            Self::Warning => 0xF0_A0_30,
            Self::Critical => 0xE0_40_40,
        }
    }
}

/// Une alerte.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Alert {
    /// Heure (secondes Unix).
    pub at: i64,
    /// Gravité.
    pub level: AlertLevel,
    /// Règle (`ban`, `tick_slow`, `cheat`…) : sert à limiter les répétitions.
    pub rule: String,
    /// Titre court.
    pub title: String,
    /// Détail.
    pub text: String,
    /// `true` si l'alerte est partie vers Discord.
    pub sent: bool,
}

/// Corps JSON d'un message de webhook Discord.
#[must_use]
pub fn discord_payload(server: &str, alert: &Alert) -> serde_json::Value {
    json!({
        "username": "SimpleEngine",
        "embeds": [{
            "title": format!("[{server}] {}", alert.title),
            "description": alert.text,
            "color": alert.level.color(),
            "footer": { "text": format!("règle : {}", alert.rule) },
        }]
    })
}

/// Émetteur d'alertes.
pub struct AlertSink {
    server: String,
    webhook: Option<Sender<serde_json::Value>>,
    recent: VecDeque<Alert>,
    last_by_rule: HashMap<String, i64>,
    /// Secondes minimales entre deux alertes d'une même règle.
    pub cooldown: i64,
}

impl AlertSink {
    /// Sans webhook : les alertes sont seulement gardées en mémoire.
    #[must_use]
    pub fn local(server: &str) -> Self {
        Self {
            server: server.to_owned(),
            webhook: None,
            recent: VecDeque::new(),
            last_by_rule: HashMap::new(),
            cooldown: 60,
        }
    }

    /// Envoie aussi vers le webhook `url` (Discord ou compatible).
    #[must_use]
    pub fn with_webhook(server: &str, url: &str) -> Self {
        let (tx, rx) = channel::<serde_json::Value>();
        let url = url.to_owned();
        let spawned = std::thread::Builder::new()
            .name("se-alertes".into())
            .spawn(move || {
                let agent: ureq::Agent = ureq::Agent::config_builder()
                    .timeout_global(Some(std::time::Duration::from_secs(10)))
                    .build()
                    .into();
                for body in rx {
                    if let Err(e) = agent.post(&url).send_json(&body) {
                        eprintln!("alerte Discord non envoyée : {e}");
                    }
                }
            });
        let mut sink = Self::local(server);
        if spawned.is_ok() {
            sink.webhook = Some(tx);
        }
        sink
    }

    /// Webhook lu dans la variable d'environnement `env` (absente = alertes locales).
    #[must_use]
    pub fn from_env(server: &str, env: &str) -> Self {
        match std::env::var(env) {
            Ok(url) if url.starts_with("http") => Self::with_webhook(server, url.trim()),
            _ => Self::local(server),
        }
    }

    /// `true` si un webhook est branché.
    #[must_use]
    pub fn has_webhook(&self) -> bool {
        self.webhook.is_some()
    }

    /// Émet une alerte (ignorée si la même règle a déjà sonné il y a moins de
    /// [`Self::cooldown`] secondes). Renvoie `true` si elle a été émise.
    pub fn raise(
        &mut self,
        now: i64,
        level: AlertLevel,
        rule: &str,
        title: &str,
        text: &str,
    ) -> bool {
        if let Some(last) = self.last_by_rule.get(rule)
            && now - last < self.cooldown
        {
            return false;
        }
        self.last_by_rule.insert(rule.to_owned(), now);
        let mut alert = Alert {
            at: now,
            level,
            rule: rule.to_owned(),
            title: title.to_owned(),
            text: text.to_owned(),
            sent: false,
        };
        if let Some(tx) = &self.webhook {
            alert.sent = tx.send(discord_payload(&self.server, &alert)).is_ok();
        }
        eprintln!("[alerte {:?}] {title} : {text}", alert.level);
        self.recent.push_back(alert);
        while self.recent.len() > 200 {
            self.recent.pop_front();
        }
        true
    }

    /// Alertes récentes, de la plus ancienne à la plus récente.
    #[must_use]
    pub fn recent(&self) -> Vec<&Alert> {
        self.recent.iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooldown_per_rule() {
        let mut s = AlertSink::local("test");
        assert!(s.raise(0, AlertLevel::Warning, "tick_slow", "Lent", "30 ms"));
        assert!(!s.raise(10, AlertLevel::Warning, "tick_slow", "Lent", "31 ms"));
        assert!(s.raise(10, AlertLevel::Info, "ban", "Ban", "x"));
        assert!(s.raise(61, AlertLevel::Warning, "tick_slow", "Lent", "32 ms"));
        assert_eq!(s.recent().len(), 3);
        let p = discord_payload("Arène", s.recent()[0]);
        assert_eq!(p["embeds"][0]["title"], "[Arène] Lent");
    }
}
