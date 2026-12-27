//! Règles de l'équipe : qui est connecté, et ce qu'il a le droit de faire.
//!
//! Chaque fonction publique reçoit un [`Caller`] et vérifie elle-même la permission.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::guard::Guard;
use crate::roles::{Permission, Role, builtin};
use crate::store::{
    Account, AiAccess, DATA_FILE, DATA_VERSION, JournalEntry, Member, OneTimeCode, Project,
    SESSIONS_FILE, SETUP_FILE, Session, TeamData, Totp, append_journal, project_dir, read_journal,
    read_json, write_json,
};
use crate::trial::{TestLimits, Trials};
use crate::{TeamError, secret, totp};

/// Validité du code d'installation.
pub const SETUP_SECONDS: u64 = 30 * 60;
/// Validité d'une invitation.
pub const INVITATION_SECONDS: u64 = 48 * 3600;
/// Une session sans activité se ferme après ce temps.
const SESSION_SECONDS: u64 = 30 * 86_400;
/// Fichier posé par le panneau pour demander la mise à jour : le service système la fait.
pub const UPDATE_REQUEST: &str = "mise-a-jour.demande";
const MAX_ACCOUNTS: usize = 1000;
const MAX_PROJECTS: usize = 1000;
const MAX_SESSIONS: usize = 50;

type Res<T> = Result<T, TeamError>;

/// Qui fait la demande.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// Clé du compte.
    pub account: String,
    /// Demande faite par son IA.
    pub ai: bool,
    /// Numéro de la session.
    pub session: String,
}

/// Connexion demandée.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SignIn {
    /// Nom du compte.
    pub name: String,
    /// Mot de passe.
    pub password: String,
    /// Code du téléphone, ou code de secours.
    pub code: String,
    /// Appareil, affiché dans la liste.
    pub device: String,
}

/// Projet à créer ou à modifier.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NewProject {
    /// Nom.
    pub name: String,
    /// Description.
    pub description: String,
    /// Minutes sans activité avant qu'une réservation se libère ; absent : inchangé.
    pub hold_minutes: Option<u64>,
    /// Limites des serveurs de test, réservées aux administrateurs ; absent : inchangé.
    pub tests: Option<TestLimits>,
}

/// Réglages de l'équipe ; un champ absent ne change pas.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SettingsChange {
    /// Nom de l'équipe.
    pub name: Option<String>,
    /// Double authentification obligatoire pour les administrateurs.
    pub admins_need_totp: Option<bool>,
    /// Heure (UTC) de la sauvegarde.
    pub backup_hour: Option<u8>,
}

/// Session renvoyée après une connexion.
#[derive(Debug, Clone, Serialize)]
pub struct SignedIn {
    /// Jeton secret de la session.
    pub token: String,
    /// Nom affiché du compte.
    pub name: String,
}

pub(crate) struct Inner {
    pub data: TeamData,
    /// Sessions, par empreinte de leur jeton.
    pub sessions: BTreeMap<String, Session>,
    guard: Guard,
    /// Secrets de double authentification proposés, pas encore confirmés.
    pending_totp: BTreeMap<String, String>,
}

/// L'équipe : données, sessions et journal.
pub struct Team {
    pub(crate) root: PathBuf,
    pub(crate) inner: Mutex<Inner>,
    /// Une sauvegarde ou une restauration à la fois.
    pub(crate) backup: Mutex<()>,
    /// Historiques des projets déjà lus. À prendre avant `inner`, jamais après.
    pub(crate) repos: Mutex<BTreeMap<String, crate::repo::Repo>>,
    /// Fichiers en cours d'envoi.
    pub(crate) sending: Mutex<std::collections::HashSet<String>>,
    /// Scènes ouvertes en direct et réservations. À prendre après `repos`, avant `inner`.
    pub(crate) halls: Mutex<BTreeMap<String, crate::live::Hall>>,
    /// Images, démos et bugs déjà lus.
    pub(crate) showcases: Mutex<crate::showcase::Showcases>,
    /// Serveurs de test.
    pub(crate) trials: Trials,
    /// Un seul lancement de démo à la fois.
    pub(crate) demo_start: Mutex<()>,
    shift: AtomicU64,
    /// Un seul programme modifie ces données à la fois ; rendu à la fermeture.
    _lock: Option<std::fs::File>,
}

/// Clé d'un compte : son nom en minuscules.
fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

pub(crate) fn invalid<T>(message: impl Into<String>) -> Res<T> {
    Err(TeamError::Invalid(message.into()))
}

pub(crate) fn forbidden<T>(message: impl Into<String>) -> Res<T> {
    Err(TeamError::Forbidden(message.into()))
}

fn check_text(what: &str, text: &str, min: usize, max: usize) -> Res<String> {
    let text = text.trim();
    let n = text.chars().count();
    if n < min || n > max || text.chars().any(char::is_control) {
        return invalid(format!(
            "{what} : de {min} à {max} caractères, sur une ligne"
        ));
    }
    Ok(text.to_owned())
}

fn check_minutes(minutes: Option<u64>) -> Res<()> {
    if minutes.is_some_and(|m| !(5..=1440).contains(&m)) {
        return invalid("durée d'une réservation sans activité : de 5 minutes à 24 heures");
    }
    Ok(())
}

fn check_name(name: &str) -> Res<String> {
    let name = check_text("nom du compte", name, 2, 32)?;
    if !name
        .chars()
        .all(|c| c.is_alphanumeric() || " -_.".contains(c))
    {
        return invalid("nom du compte : lettres, chiffres, espaces, « - », « _ » et « . »");
    }
    Ok(name)
}

fn list<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.take(20).collect();
    if names.is_empty() {
        "aucun".to_owned()
    } else {
        names.join(", ")
    }
}

impl TeamData {
    pub(crate) fn role(&self, id: &str) -> Option<Role> {
        self.roles.get(id).cloned().or_else(|| {
            builtin()
                .into_iter()
                .find(|(b, _)| *b == id)
                .map(|(_, r)| r)
        })
    }

    fn account(&self, account: &str) -> Res<&Account> {
        self.accounts
            .get(account)
            .ok_or_else(|| TeamError::NotFound(format!("compte « {account} » inconnu")))
    }

    /// Droits réels dans un projet : rôle et ajouts, réduits pour une IA. `None` : ce projet
    /// n'existe pas pour ce compte.
    pub(crate) fn rights(&self, who: &Caller, project: &str) -> Option<Role> {
        let account = self.accounts.get(&who.account).filter(|a| !a.disabled)?;
        let project = self.projects.get(project)?;
        let mut role = if account.admin {
            Role {
                name: "Administrateur".to_owned(),
                permissions: Permission::ALL.into(),
                only: Vec::new(),
            }
        } else {
            self.member_role(project.members.get(&who.account)?)?
        };
        if who.ai {
            match account.ai {
                AiAccess::Full => {}
                AiAccess::Read => role
                    .permissions
                    .retain(|p| matches!(p, Permission::View | Permission::Media)),
                AiAccess::None => return None,
            }
        }
        Some(role)
    }

    fn member_role(&self, member: &Member) -> Option<Role> {
        let mut role = self.role(&member.role)?;
        role.permissions.extend(&member.extra);
        Some(role)
    }

    fn active_admins(&self) -> usize {
        self.accounts
            .values()
            .filter(|a| a.admin && !a.disabled && a.password.is_some())
            .count()
    }

    /// Vérifie des données venues d'une sauvegarde.
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.version != DATA_VERSION {
            return Err(format!(
                "version {} inconnue ; version lue ici : {DATA_VERSION}",
                self.version
            ));
        }
        if self.active_admins() == 0 {
            return Err("aucun administrateur utilisable".to_owned());
        }
        for id in self.projects.keys() {
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return Err(format!("identifiant de projet « {id} » refusé"));
            }
        }
        for role in self.roles.values() {
            role.check()?;
        }
        Ok(())
    }
}

impl Team {
    /// Ouvre les données de `root` (créé s'il le faut).
    ///
    /// # Errors
    /// Dossier inaccessible, fichier illisible, ou serveur déjà lancé sur ce dossier : rien
    /// n'est alors écrasé.
    pub fn open(root: &Path) -> Res<Self> {
        create_private(root)?;
        let path = root.join("serveur.lock");
        let lock = std::fs::File::create(&path).map_err(|e| TeamError::file(&path, e))?;
        lock.try_lock().map_err(|_| {
            TeamError::Invalid(format!(
                "un serveur d'équipe utilise déjà {} : l'arrêter d'abord \
                 (systemctl stop simpleengine-equipe)",
                root.display()
            ))
        })?;
        crate::backup::finish_interrupted(root)?;
        Self::read(root, Some(lock))
    }

    /// Lit les données pendant que le serveur tourne. Seuls [`Self::new_setup_code`] et la
    /// lecture sont sûrs : le serveur garde sa propre copie du reste.
    ///
    /// # Errors
    /// Dossier inaccessible ou fichier illisible.
    pub fn peek(root: &Path) -> Res<Self> {
        create_private(root)?;
        Self::read(root, None)
    }

    fn read(root: &Path, lock: Option<std::fs::File>) -> Res<Self> {
        let path = root.join(DATA_FILE);
        let data: TeamData = read_json(&path)?.unwrap_or_default();
        if !data.accounts.is_empty() {
            data.check().map_err(|e| TeamError::file(&path, e))?;
        }
        Ok(Self {
            root: root.to_path_buf(),
            inner: Mutex::new(Inner {
                data,
                sessions: read_json(&root.join(SESSIONS_FILE))?.unwrap_or_default(),
                guard: Guard::default(),
                pending_totp: BTreeMap::new(),
            }),
            backup: Mutex::new(()),
            repos: Mutex::default(),
            sending: Mutex::default(),
            halls: Mutex::default(),
            showcases: Mutex::default(),
            trials: Trials::default(),
            demo_start: Mutex::new(()),
            shift: AtomicU64::new(0),
            _lock: lock,
        })
    }

    /// Dossier des données.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Avance l'horloge du serveur (essais des délais).
    #[doc(hidden)]
    pub fn advance_clock(&self, seconds: u64) {
        self.shift.fetch_add(seconds, Ordering::Relaxed);
    }

    /// Heure du serveur (secondes Unix).
    #[must_use]
    pub fn now(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
            + self.shift.load(Ordering::Relaxed)
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Modifie les données : la copie n'est gardée que si elle est écrite sur le disque.
    fn change<T>(&self, f: impl FnOnce(&mut TeamData) -> Res<T>) -> Res<T> {
        let mut inner = self.lock();
        let mut next = inner.data.clone();
        let out = f(&mut next)?;
        if next != inner.data {
            write_json(&self.root.join(DATA_FILE), &next)?;
            inner.data = next;
        }
        Ok(out)
    }

    fn save_sessions(&self, inner: &Inner) -> Res<()> {
        write_json(&self.root.join(SESSIONS_FILE), &inner.sessions)
    }

    /// Nom affiché d'un compte.
    pub(crate) fn name_of(&self, who: &Caller) -> String {
        let inner = self.lock();
        inner
            .data
            .accounts
            .get(&who.account)
            .map_or_else(|| who.account.clone(), |a| a.name.clone())
    }

    /// Ajoute une ligne au journal. Un disque plein ne doit pas annuler l'action déjà faite :
    /// l'erreur est seulement écrite dans la sortie du service.
    pub(crate) fn note(&self, who: Option<&Caller>, project: Option<&str>, what: String) {
        let name = who.map_or_else(String::new, |w| self.name_of(w));
        let entry = JournalEntry {
            time: self.now(),
            who: name,
            ai: who.is_some_and(|w| w.ai),
            project: project.map(str::to_owned),
            what,
        };
        if let Err(e) = append_journal(&self.root, &entry) {
            eprintln!("journal : {e}");
        }
    }

    // ----- Installation ----------------------------------------------------------------

    /// `true` tant qu'aucun compte n'existe.
    #[must_use]
    pub fn needs_setup(&self) -> bool {
        self.lock().data.accounts.is_empty()
    }

    /// Crée le code à usage unique qui permet de créer l'administrateur.
    ///
    /// # Errors
    /// Serveur déjà installé.
    pub fn new_setup_code(&self) -> Res<String> {
        if !self.needs_setup() {
            return invalid(
                "ce serveur a déjà un administrateur ; mot de passe perdu : \
                 `se_team reinitialiser NOM`",
            );
        }
        let code = secret::random_code(3)?;
        let stored = OneTimeCode {
            hash: secret::hash_code(&code),
            expires: self.now() + SETUP_SECONDS,
        };
        write_json(&self.root.join(SETUP_FILE), &stored)?;
        Ok(code)
    }

    /// Vérifie le code d'installation.
    ///
    /// # Errors
    /// Code faux ou périmé, trop d'essais, serveur déjà installé.
    pub fn check_setup_code(&self, code: &str, ip: IpAddr) -> Res<()> {
        if !self.needs_setup() {
            return forbidden("ce serveur est déjà installé");
        }
        let now = self.now();
        {
            let mut inner = self.lock();
            if let Some(seconds) = inner.guard.wait("(installation)", ip, now) {
                return Err(TeamError::TooMany { seconds });
            }
            inner.guard.attempt("(installation)", ip, now);
        }
        // Relu à chaque essai : `se_team code` peut en donner un autre pendant que le serveur
        // tourne.
        let stored: Option<OneTimeCode> = read_json(&self.root.join(SETUP_FILE))?;
        match stored {
            Some(s) if s.hash == secret::hash_code(code) && s.expires >= now => {
                self.lock().guard.success("(installation)", ip);
                Ok(())
            }
            Some(s) if s.expires < now => Err(TeamError::SignedOut(
                "ce code n'est plus valable (30 minutes) ; en demander un autre sur le serveur : \
                 `sudo se_team code`"
                    .to_owned(),
            )),
            _ => Err(TeamError::SignedOut(
                "code d'installation faux ; il est affiché par la commande d'installation"
                    .to_owned(),
            )),
        }
    }

    /// Crée le premier administrateur et le connecte.
    ///
    /// # Errors
    /// Voir [`Self::check_setup_code`] ; nom ou mot de passe refusé.
    pub fn setup(&self, code: &str, team: &str, sign: &SignIn, ip: IpAddr) -> Res<SignedIn> {
        let name = check_name(&sign.name)?;
        let team = check_text("nom de l'équipe", team, 2, 60)?;
        secret::check_password(&name, &sign.password)?;
        self.check_setup_code(code, ip)?;
        let hash = secret::hash_password(&sign.password)?;
        let now = self.now();
        self.change(|d| {
            // Deux demandes en même temps : une seule crée l'administrateur.
            if !d.accounts.is_empty() {
                return forbidden("ce serveur est déjà installé");
            }
            d.name = team;
            let mut account = new_account(&name, now);
            account.admin = true;
            account.password = Some(hash);
            d.accounts.insert(key(&name), account);
            Ok(())
        })?;
        let _ = std::fs::remove_file(self.root.join(SETUP_FILE));
        self.note(
            None,
            None,
            format!("serveur installé, administrateur {name}"),
        );
        self.open_session(&key(&name), &sign.device)
    }

    // ----- Connexion -------------------------------------------------------------------

    /// Connecte un compte.
    ///
    /// # Errors
    /// Identifiants faux, trop d'essais, compte suspendu. Quand il manque le code du téléphone,
    /// l'erreur est [`TeamError::SignedOut`] avec le texte de [`NEED_CODE`].
    pub fn sign_in(&self, sign: &SignIn, ip: IpAddr) -> Res<SignedIn> {
        let account = key(&sign.name);
        let now = self.now();
        let (hash, totp) = {
            let mut inner = self.lock();
            if let Some(seconds) = inner.guard.wait(&account, ip, now) {
                return Err(TeamError::TooMany { seconds });
            }
            inner.guard.attempt(&account, ip, now);
            let a = inner.data.accounts.get(&account);
            (
                a.and_then(|a| a.password.clone()),
                a.is_some_and(|a| a.totp.is_some()),
            )
        };
        // Hors du verrou : ce calcul est long exprès.
        if !secret::verify_password(hash.as_deref(), &sign.password) {
            return Err(TeamError::SignedOut(
                "nom ou mot de passe incorrect".to_owned(),
            ));
        }
        if totp {
            if sign.code.trim().is_empty() {
                self.lock().guard.refund(&account, ip);
                return Err(TeamError::SignedOut(NEED_CODE.to_owned()));
            }
            self.use_second_factor(&account, &sign.code)?;
        }
        if self.lock().data.account(&account)?.disabled {
            return forbidden("ce compte est suspendu : voir avec l'administrateur");
        }
        self.lock().guard.success(&account, ip);
        self.open_session(&account, &sign.device)
    }

    fn use_second_factor(&self, account: &str, code: &str) -> Res<()> {
        let now = self.now();
        let recovery = secret::hash_code(code);
        let used_recovery = self.change(|d| {
            let wrong = || TeamError::SignedOut("code incorrect ou déjà utilisé".to_owned());
            let t = d
                .accounts
                .get_mut(account)
                .and_then(|a| a.totp.as_mut())
                .ok_or_else(wrong)?;
            if let Some(step) = totp::verify(&t.secret, code, now, t.last) {
                t.last = step;
                Ok(None)
            } else if let Some(at) = t.recovery.iter().position(|r| *r == recovery) {
                t.recovery.remove(at);
                Ok(Some(t.recovery.len()))
            } else {
                Err(wrong())
            }
        })?;
        if let Some(left) = used_recovery {
            let who = Caller {
                account: account.to_owned(),
                ai: false,
                session: String::new(),
            };
            self.note(
                Some(&who),
                None,
                format!("connexion avec un code de secours ({left} restants)"),
            );
        }
        Ok(())
    }

    fn open_session(&self, account: &str, device: &str) -> Res<SignedIn> {
        let token = secret::random_token()?;
        let now = self.now();
        let device: String = device
            .chars()
            .filter(|c| !c.is_control())
            .take(60)
            .collect();
        let name = self.change(|d| {
            let a = d
                .accounts
                .get_mut(account)
                .ok_or_else(|| TeamError::NotFound("compte supprimé".to_owned()))?;
            a.last_seen = now;
            Ok(a.name.clone())
        })?;
        let mut inner = self.lock();
        inner.sessions.retain(|_, s| s.seen + SESSION_SECONDS > now);
        // Les plus anciennes laissent la place.
        let mut mine: Vec<(u64, String)> = inner
            .sessions
            .iter()
            .filter(|(_, s)| s.account == account)
            .map(|(k, s)| (s.seen, k.clone()))
            .collect();
        mine.sort_unstable();
        for (_, k) in mine
            .iter()
            .take((mine.len() + 1).saturating_sub(MAX_SESSIONS))
        {
            inner.sessions.remove(k);
        }
        inner.sessions.insert(
            crate::sha256_hex(token.as_bytes()),
            Session {
                id: crate::hex(&secret::random_bytes::<6>()?),
                account: account.to_owned(),
                device: if device.trim().is_empty() {
                    "Appareil inconnu".to_owned()
                } else {
                    device
                },
                created: now,
                seen: now,
            },
        );
        self.save_sessions(&inner)?;
        Ok(SignedIn { token, name })
    }

    /// Retrouve le compte d'un jeton de session.
    ///
    /// # Errors
    /// Session inconnue, périmée, ou compte suspendu.
    pub fn caller(&self, token: &str, ai: bool) -> Res<Caller> {
        let now = self.now();
        let hash = crate::sha256_hex(token.as_bytes());
        let mut inner = self.lock();
        let out = TeamError::SignedOut("session terminée : se reconnecter".to_owned());
        let Some(s) = inner.sessions.get_mut(&hash) else {
            return Err(out);
        };
        if s.seen + SESSION_SECONDS <= now {
            inner.sessions.remove(&hash);
            return Err(out);
        }
        let stale = s.seen + 600 < now;
        s.seen = now;
        let who = Caller {
            account: s.account.clone(),
            ai,
            session: s.id.clone(),
        };
        let account = inner
            .data
            .accounts
            .get(&who.account)
            .filter(|a| !a.disabled);
        let Some(account) = account else {
            return Err(out);
        };
        if ai && account.ai == AiAccess::None {
            return forbidden(format!(
                "{} n'a pas ouvert ce serveur à son IA",
                account.name
            ));
        }
        if stale {
            self.save_sessions(&inner)?;
        }
        Ok(who)
    }

    /// Ferme la session en cours, ou l'appareil `id` du même compte.
    ///
    /// # Errors
    /// Appareil inconnu.
    pub fn sign_out(&self, who: &Caller, id: Option<&str>) -> Res<()> {
        self.person(who)?;
        let id = id.unwrap_or(&who.session);
        let mut inner = self.lock();
        let before = inner.sessions.len();
        inner
            .sessions
            .retain(|_, s| s.account != who.account || s.id != id);
        if inner.sessions.len() == before {
            return Err(TeamError::NotFound("appareil déjà déconnecté".to_owned()));
        }
        self.save_sessions(&inner)
    }

    /// Ferme toutes les sessions d'un compte, sauf `keep`.
    fn close_sessions(&self, account: &str, keep: Option<&str>) -> Res<()> {
        let mut inner = self.lock();
        inner
            .sessions
            .retain(|_, s| s.account != account || Some(s.id.as_str()) == keep);
        self.save_sessions(&inner)
    }

    // ----- Vérifications ---------------------------------------------------------------

    /// Refuse une IA : ce qui touche aux comptes et au serveur reste fait par une personne.
    #[allow(clippy::unused_self)]
    fn person(&self, who: &Caller) -> Res<()> {
        if who.ai {
            return forbidden(
                "réservé à une personne : une IA ne gère ni les comptes, ni la sécurité, ni le \
                 serveur",
            );
        }
        Ok(())
    }

    /// Refuse qui n'est pas administrateur.
    pub(crate) fn admin(&self, who: &Caller) -> Res<()> {
        let inner = self.lock();
        let a = inner.data.account(&who.account)?;
        if !a.admin || a.disabled {
            return forbidden(format!(
                "réservé aux administrateurs du serveur ; {} ne l'est pas",
                a.name
            ));
        }
        if inner.data.admins_need_totp && a.totp.is_none() {
            return forbidden(
                "cette équipe demande la double authentification aux administrateurs : \
                 l'activer dans « Mon compte »",
            );
        }
        Ok(())
    }

    pub(crate) fn admin_person(&self, who: &Caller) -> Res<()> {
        self.person(who)?;
        self.admin(who)
    }

    /// Droits dans un projet, si `permission` en fait partie.
    ///
    /// # Errors
    /// Projet inconnu de ce compte, ou permission manquante.
    pub fn require(&self, who: &Caller, project: &str, permission: Permission) -> Res<Role> {
        let inner = self.lock();
        // Même réponse pour un projet inexistant et un projet interdit : rien n'est révélé.
        let role = inner.data.rights(who, project).ok_or_else(|| {
            TeamError::NotFound(format!(
                "projet « {project} » inconnu ou non partagé avec ce compte"
            ))
        })?;
        if !role.permissions.contains(&permission) {
            return forbidden(format!(
                "le rôle « {} » ne permet pas : {}",
                role.name,
                permission.label().to_lowercase()
            ));
        }
        Ok(role)
    }

    /// Vérifie qu'on peut modifier le fichier `path` d'un projet.
    ///
    /// # Errors
    /// Permission manquante, fichier hors du rôle ou chemin hors du projet.
    pub fn require_edit(&self, who: &Caller, project: &str, path: &str) -> Res<()> {
        let role = self.require(who, project, Permission::Edit)?;
        if role.can_edit(path) {
            return Ok(());
        }
        if crate::roles::clean_path(path).is_none() {
            return invalid(format!("chemin « {path} » refusé : il sort du projet"));
        }
        forbidden(format!(
            "le rôle « {} » ne permet pas de modifier « {path} » ; fichiers permis : {}",
            role.name,
            role.only.join(", ")
        ))
    }

    // ----- Mon compte ------------------------------------------------------------------

    /// Compte connecté : droits, appareils, équipe.
    ///
    /// # Errors
    /// Compte supprimé entre-temps.
    pub fn me(&self, who: &Caller) -> Res<Value> {
        let inner = self.lock();
        let a = inner.data.account(&who.account)?;
        let mut sessions: Vec<&Session> = inner
            .sessions
            .values()
            .filter(|s| s.account == who.account)
            .collect();
        sessions.sort_by_key(|s| std::cmp::Reverse(s.seen));
        let devices: Vec<Value> = sessions
            .iter()
            .filter(|_| !who.ai)
            .map(|s| {
                json!({ "id": s.id, "device": s.device, "created": s.created, "seen": s.seen,
                        "current": s.id == who.session })
            })
            .collect();
        Ok(json!({
            "key": who.account, "name": a.name, "admin": a.admin, "ai": a.ai,
            "is_ai": who.ai,
            "totp": a.totp.is_some(),
            "recovery_left": a.totp.as_ref().map(|t| t.recovery.len()),
            "needs_totp": a.admin && inner.data.admins_need_totp && a.totp.is_none(),
            "devices": devices,
            "team": inner.data.name,
        }))
    }

    /// Change son mot de passe ; les autres appareils sont déconnectés.
    ///
    /// # Errors
    /// Ancien mot de passe faux, nouveau refusé, trop d'essais.
    pub fn change_password(&self, who: &Caller, old: &str, new: &str, ip: IpAddr) -> Res<()> {
        self.person(who)?;
        self.confirm_password(who, old, ip)?;
        secret::check_password(&who.account, new)?;
        let hash = secret::hash_password(new)?;
        self.change(|d| {
            if let Some(a) = d.accounts.get_mut(&who.account) {
                a.password = Some(hash);
                a.invite = None;
            }
            Ok(())
        })?;
        self.close_sessions(&who.account, Some(&who.session))?;
        self.note(Some(who), None, "mot de passe changé".to_owned());
        Ok(())
    }

    fn confirm_password(&self, who: &Caller, password: &str, ip: IpAddr) -> Res<()> {
        let now = self.now();
        let hash = {
            let mut inner = self.lock();
            if let Some(seconds) = inner.guard.wait(&who.account, ip, now) {
                return Err(TeamError::TooMany { seconds });
            }
            inner.guard.attempt(&who.account, ip, now);
            inner.data.account(&who.account)?.password.clone()
        };
        if !secret::verify_password(hash.as_deref(), password) {
            return forbidden("mot de passe actuel incorrect");
        }
        self.lock().guard.success(&who.account, ip);
        Ok(())
    }

    /// Choisit ce que son IA peut faire.
    ///
    /// # Errors
    /// Demande faite par l'IA elle-même.
    pub fn set_ai_access(&self, who: &Caller, ai: AiAccess) -> Res<()> {
        self.person(who)?;
        self.change(|d| {
            if let Some(a) = d.accounts.get_mut(&who.account) {
                a.ai = ai;
            }
            Ok(())
        })
    }

    /// Propose un secret de double authentification : `(secret, adresse otpauth)`. Rien n'est
    /// activé avant [`Self::confirm_totp`].
    ///
    /// # Errors
    /// Déjà activée.
    pub fn begin_totp(&self, who: &Caller) -> Res<(String, String)> {
        self.person(who)?;
        let secret = totp::to_base32(&secret::random_bytes::<20>()?);
        let mut inner = self.lock();
        let a = inner.data.account(&who.account)?;
        if a.totp.is_some() {
            return invalid("double authentification déjà active : la retirer d'abord");
        }
        let enc = |s: &str| {
            s.bytes().fold(String::new(), |mut o, b| {
                if b.is_ascii_alphanumeric() {
                    o.push(char::from(b));
                } else {
                    o.push_str(&format!("%{b:02X}"));
                }
                o
            })
        };
        let issuer = enc(&format!("SimpleEngine {}", inner.data.name));
        let url = format!(
            "otpauth://totp/{issuer}:{}?secret={secret}&issuer={issuer}",
            enc(&a.name)
        );
        inner
            .pending_totp
            .insert(who.account.clone(), secret.clone());
        Ok((secret, url))
    }

    /// Active la double authentification avec un premier code, et rend les codes de secours.
    ///
    /// # Errors
    /// Code faux, ou [`Self::begin_totp`] pas appelé.
    pub fn confirm_totp(&self, who: &Caller, code: &str) -> Res<Vec<String>> {
        self.person(who)?;
        let Some(secret) = self.lock().pending_totp.get(&who.account).cloned() else {
            return invalid("demander d'abord un secret");
        };
        let Some(step) = totp::verify(&secret, code, self.now(), 0) else {
            return invalid("code incorrect : vérifier que l'heure du téléphone est automatique");
        };
        let codes: Vec<String> = (0..8)
            .map(|_| secret::random_code(2))
            .collect::<Result<_, _>>()?;
        let recovery = codes.iter().map(|c| secret::hash_code(c)).collect();
        self.change(|d| {
            if let Some(a) = d.accounts.get_mut(&who.account) {
                a.totp = Some(Totp {
                    secret,
                    last: step,
                    recovery,
                });
            }
            Ok(())
        })?;
        self.lock().pending_totp.remove(&who.account);
        self.note(
            Some(who),
            None,
            "double authentification activée".to_owned(),
        );
        Ok(codes)
    }

    /// Retire la double authentification, après le mot de passe.
    ///
    /// # Errors
    /// Mot de passe faux.
    pub fn remove_totp(&self, who: &Caller, password: &str, ip: IpAddr) -> Res<()> {
        self.person(who)?;
        self.confirm_password(who, password, ip)?;
        self.change(|d| {
            if let Some(a) = d.accounts.get_mut(&who.account) {
                a.totp = None;
            }
            Ok(())
        })?;
        self.note(
            Some(who),
            None,
            "double authentification retirée".to_owned(),
        );
        Ok(())
    }

    // ----- Invitations -----------------------------------------------------------------

    /// Nom du compte et de l'équipe d'une invitation.
    ///
    /// # Errors
    /// Invitation inconnue, déjà utilisée ou périmée.
    pub fn invitation(&self, code: &str) -> Res<(String, String)> {
        let inner = self.lock();
        let account = find_invite(&inner.data, code, self.now())?;
        Ok((
            inner.data.account(&account)?.name.clone(),
            inner.data.name.clone(),
        ))
    }

    /// Accepte une invitation : la personne choisit son mot de passe et est connectée.
    ///
    /// # Errors
    /// Invitation refusée ou mot de passe trop faible.
    pub fn accept_invitation(&self, code: &str, password: &str, device: &str) -> Res<SignedIn> {
        let account = find_invite(&self.lock().data, code, self.now())?;
        secret::check_password(&account, password)?;
        let hash = secret::hash_password(password)?;
        let now = self.now();
        self.change(|d| {
            // Revérifié : une invitation ne sert qu'une fois, même avec deux demandes ensemble.
            let account = find_invite(d, code, now)?;
            if let Some(a) = d.accounts.get_mut(&account) {
                a.password = Some(hash);
                a.invite = None;
            }
            Ok(())
        })?;
        self.close_sessions(&account, None)?;
        let who = Caller {
            account: account.clone(),
            ai: false,
            session: String::new(),
        };
        self.note(
            Some(&who),
            None,
            "invitation acceptée, mot de passe choisi".to_owned(),
        );
        self.open_session(&account, device)
    }

    // ----- Comptes (administrateurs) ---------------------------------------------------

    /// Tous les comptes.
    ///
    /// # Errors
    /// Réservé aux administrateurs.
    pub fn accounts(&self, who: &Caller) -> Res<Value> {
        self.admin_person(who)?;
        let inner = self.lock();
        let now = self.now();
        let list: Vec<Value> = inner
            .data
            .accounts
            .iter()
            .map(|(k, a)| {
                let projects: Vec<&str> = inner
                    .data
                    .projects
                    .values()
                    .filter(|p| p.members.contains_key(k))
                    .map(|p| p.name.as_str())
                    .collect();
                let devices = inner.sessions.values().filter(|s| s.account == *k).count();
                json!({
                    "key": k, "name": a.name, "admin": a.admin, "disabled": a.disabled,
                    "totp": a.totp.is_some(), "ready": a.password.is_some(),
                    "invited": a.invite.as_ref().is_some_and(|i| i.expires >= now),
                    "last_seen": a.last_seen, "projects": projects, "devices": devices,
                })
            })
            .collect();
        Ok(json!({ "accounts": list }))
    }

    /// Crée un compte et renvoie son code d'invitation.
    ///
    /// # Errors
    /// Nom pris ou refusé, droits manquants.
    pub fn create_account(&self, who: &Caller, name: &str, admin: bool) -> Res<String> {
        self.admin_person(who)?;
        let name = check_name(name)?;
        let (code, invite) = self.new_invite()?;
        let now = self.now();
        self.change(|d| {
            if d.accounts.contains_key(&key(&name)) {
                return invalid(format!("un compte « {name} » existe déjà"));
            }
            if d.accounts.len() >= MAX_ACCOUNTS {
                return invalid(format!("{MAX_ACCOUNTS} comptes au plus"));
            }
            let mut account = new_account(&name, now);
            account.admin = admin;
            account.invite = Some(invite);
            d.accounts.insert(key(&name), account);
            Ok(())
        })?;
        let what = if admin {
            "compte administrateur"
        } else {
            "compte"
        };
        self.note(Some(who), None, format!("{what} {name} créé"));
        Ok(code)
    }

    fn new_invite(&self) -> Res<(String, OneTimeCode)> {
        let code = secret::random_code(6)?;
        let invite = OneTimeCode {
            hash: secret::hash_code(&code),
            expires: self.now() + INVITATION_SECONDS,
        };
        Ok((code, invite))
    }

    /// Nouveau lien pour choisir un mot de passe. L'ancien mot de passe marche jusqu'à ce que
    /// le lien serve ; `drop_totp` retire aussi la double authentification (téléphone perdu).
    ///
    /// # Errors
    /// Compte inconnu ou droits manquants.
    pub fn invite_again(&self, who: &Caller, account: &str, drop_totp: bool) -> Res<String> {
        self.admin_person(who)?;
        let code = self.reset(account, drop_totp)?;
        self.note(
            Some(who),
            None,
            format!("nouveau lien de connexion pour {account}"),
        );
        Ok(code)
    }

    /// Comme [`Self::invite_again`], pour la ligne de commande du serveur.
    ///
    /// # Errors
    /// Compte inconnu.
    pub fn reset(&self, account: &str, drop_totp: bool) -> Res<String> {
        let (code, invite) = self.new_invite()?;
        self.change(|d| {
            let known = list(d.accounts.values().map(|a| a.name.as_str()));
            let a = d.accounts.get_mut(&key(account)).ok_or_else(|| {
                TeamError::NotFound(format!("compte « {account} » inconnu ; comptes : {known}"))
            })?;
            a.invite = Some(invite);
            if drop_totp {
                a.totp = None;
            }
            Ok(())
        })?;
        Ok(code)
    }

    /// Change le statut d'un compte : administrateur, suspendu.
    ///
    /// # Errors
    /// Compte inconnu, ou il ne resterait aucun administrateur.
    pub fn set_account(
        &self,
        who: &Caller,
        account: &str,
        admin: Option<bool>,
        disabled: Option<bool>,
    ) -> Res<()> {
        self.admin_person(who)?;
        let name = self.change(|d| {
            let a = d
                .accounts
                .get_mut(account)
                .ok_or_else(|| TeamError::NotFound(format!("compte « {account} » inconnu")))?;
            a.admin = admin.unwrap_or(a.admin);
            a.disabled = disabled.unwrap_or(a.disabled);
            let name = a.name.clone();
            keep_an_admin(d)?;
            Ok(name)
        })?;
        if disabled == Some(true) {
            self.close_sessions(account, None)?;
        }
        for (change, yes, no) in [
            (admin, "devient administrateur", "n'est plus administrateur"),
            (disabled, "suspendu", "réactivé"),
        ] {
            if let Some(on) = change {
                self.note(
                    Some(who),
                    None,
                    format!("{name} {}", if on { yes } else { no }),
                );
            }
        }
        Ok(())
    }

    /// Supprime un compte ; ses changements restent dans l'historique des projets.
    ///
    /// # Errors
    /// Compte inconnu, ou dernier administrateur.
    pub fn delete_account(&self, who: &Caller, account: &str) -> Res<()> {
        self.admin_person(who)?;
        let name = self.change(|d| {
            let a = d
                .accounts
                .remove(account)
                .ok_or_else(|| TeamError::NotFound(format!("compte « {account} » inconnu")))?;
            for p in d.projects.values_mut() {
                p.members.remove(account);
            }
            keep_an_admin(d)?;
            Ok(a.name)
        })?;
        self.close_sessions(account, None)?;
        self.note(Some(who), None, format!("compte {name} supprimé"));
        Ok(())
    }

    // ----- Rôles -----------------------------------------------------------------------

    /// Rôles fournis et sur mesure, avec le libellé des permissions.
    ///
    /// # Errors
    /// Aucune en pratique.
    pub fn roles(&self, _who: &Caller) -> Res<Value> {
        let inner = self.lock();
        let row = |id: &str, r: &Role, custom: bool| json!({ "id": id, "name": r.name, "permissions": r.permissions, "only": r.only, "custom": custom });
        let mut roles: Vec<Value> = builtin().iter().map(|(id, r)| row(id, r, false)).collect();
        roles.extend(inner.data.roles.iter().map(|(id, r)| row(id, r, true)));
        let permissions: Vec<Value> = Permission::ALL
            .iter()
            .map(|p| json!({ "id": p, "label": p.label() }))
            .collect();
        Ok(json!({ "roles": roles, "permissions": permissions }))
    }

    /// Crée (`id` absent) ou remplace un rôle sur mesure ; renvoie son identifiant.
    ///
    /// # Errors
    /// Rôle fourni, contenu refusé ou droits manquants.
    pub fn put_role(&self, who: &Caller, id: Option<&str>, role: Role) -> Res<String> {
        self.admin_person(who)?;
        let role = Role {
            name: role.name.trim().to_owned(),
            ..role
        };
        role.check().map_err(TeamError::Invalid)?;
        let name = role.name.clone();
        let fresh = format!("role-{}", crate::hex(&secret::random_bytes::<4>()?));
        let id = self.change(|d| {
            let id = match id {
                None => fresh,
                Some(id) if d.roles.contains_key(id) => id.to_owned(),
                Some(id) => {
                    return invalid(format!(
                        "« {id} » n'est pas un rôle sur mesure : en créer un"
                    ));
                }
            };
            let taken = builtin()
                .iter()
                .any(|(_, r)| key(&r.name) == key(&role.name))
                || d.roles
                    .iter()
                    .any(|(k, r)| *k != id && key(&r.name) == key(&role.name));
            if taken {
                return invalid(format!("un rôle « {} » existe déjà", role.name));
            }
            if d.roles.len() >= 100 {
                return invalid("100 rôles sur mesure au plus");
            }
            d.roles.insert(id.clone(), role);
            Ok(id)
        })?;
        self.note(Some(who), None, format!("rôle « {name} » enregistré"));
        Ok(id)
    }

    /// Supprime un rôle sur mesure que personne n'utilise.
    ///
    /// # Errors
    /// Rôle inconnu ou utilisé.
    pub fn delete_role(&self, who: &Caller, id: &str) -> Res<()> {
        self.admin_person(who)?;
        let name = self.change(|d| {
            let used: Vec<&str> = d
                .projects
                .values()
                .filter(|p| p.members.values().any(|m| m.role == id))
                .map(|p| p.name.as_str())
                .collect();
            if !used.is_empty() {
                return invalid(format!("rôle encore utilisé dans : {}", used.join(", ")));
            }
            d.roles
                .remove(id)
                .map(|r| r.name)
                .ok_or_else(|| TeamError::NotFound(format!("rôle sur mesure « {id} » inconnu")))
        })?;
        self.note(Some(who), None, format!("rôle « {name} » supprimé"));
        Ok(())
    }

    // ----- Projets ---------------------------------------------------------------------

    /// Projets visibles par ce compte, avec ses droits dans chacun.
    ///
    /// # Errors
    /// Aucune en pratique.
    pub fn projects(&self, who: &Caller) -> Res<Value> {
        let inner = self.lock();
        let list: Vec<Value> = inner
            .data
            .projects
            .iter()
            .filter_map(|(id, p)| {
                let role = inner.data.rights(who, id)?;
                Some(json!({
                    "id": id, "name": p.name, "description": p.description,
                    "created": p.created, "members": p.members.len(),
                    "role": role.name, "permissions": role.permissions, "only": role.only,
                }))
            })
            .collect();
        Ok(json!({ "projects": list }))
    }

    /// Un projet et ses membres.
    ///
    /// # Errors
    /// Projet non partagé avec ce compte.
    pub fn project(&self, who: &Caller, id: &str) -> Res<Value> {
        // Tout membre voit l'équipe du projet, même un testeur.
        let inner = self.lock();
        let role = inner.data.rights(who, id).ok_or_else(|| {
            TeamError::NotFound(format!(
                "projet « {id} » inconnu ou non partagé avec ce compte"
            ))
        })?;
        let p = &inner.data.projects[id];
        let members: Vec<Value> = p
            .members
            .iter()
            .filter_map(|(k, m)| {
                let a = inner.data.accounts.get(k)?;
                Some(json!({
                    "key": k, "name": a.name, "role": m.role,
                    "role_name": inner.data.role(&m.role).map(|r| r.name),
                    "extra": m.extra, "disabled": a.disabled, "ready": a.password.is_some(),
                }))
            })
            .collect();
        // Qui peut ajouter quelqu'un voit les noms des comptes existants.
        let candidates: Vec<Value> = if role.permissions.contains(&Permission::Members) {
            inner
                .data
                .accounts
                .iter()
                .filter(|(k, a)| !p.members.contains_key(*k) && !a.admin && !a.disabled)
                .map(|(k, a)| json!({ "key": k, "name": a.name }))
                .collect()
        } else {
            Vec::new()
        };
        Ok(json!({
            "id": id, "name": p.name, "description": p.description, "created": p.created,
            "hold_minutes": p.hold_minutes, "tests": p.tests,
            "by": inner.data.accounts.get(&p.by).map(|a| &a.name),
            "members": members, "candidates": candidates,
            "role": role.name, "permissions": role.permissions, "only": role.only,
        }))
    }

    /// Crée un projet vide ; renvoie son identifiant.
    ///
    /// # Errors
    /// Réservé aux administrateurs ; nom refusé.
    pub fn create_project(&self, who: &Caller, new: &NewProject) -> Res<String> {
        self.admin(who)?;
        let name = check_text("nom du projet", &new.name, 1, 60)?;
        let description = check_text("description", &new.description, 0, 300)?;
        check_minutes(new.hold_minutes)?;
        new.tests.map_or(Ok(()), TestLimits::check)?;
        let now = self.now();
        let slug = se_deploy::backup::slug(&name);
        let slug: String = slug.chars().take(40).collect();
        let dir_root = self.root.clone();
        let id = self.change(|d| {
            let same = |p: &Project| p.name.to_lowercase() == name.to_lowercase();
            if d.projects.values().any(same) {
                return invalid(format!(
                    "un projet s'appelle déjà « {name} » : choisir un autre nom"
                ));
            }
            if d.projects.len() >= MAX_PROJECTS {
                return invalid(format!("{MAX_PROJECTS} projets au plus"));
            }
            // Un dossier resté d'un projet supprimé n'est jamais repris.
            let id = (1..)
                .map(|n| {
                    if n == 1 {
                        slug.clone()
                    } else {
                        format!("{slug}-{n}")
                    }
                })
                .find(|id| !d.projects.contains_key(id) && !project_dir(&dir_root, id).exists())
                .unwrap_or_default();
            let dir = project_dir(&dir_root, &id);
            std::fs::create_dir_all(&dir).map_err(|e| TeamError::file(&dir, e))?;
            d.projects.insert(
                id.clone(),
                Project {
                    name: name.clone(),
                    description,
                    created: now,
                    by: who.account.clone(),
                    members: BTreeMap::new(),
                    hold_minutes: new.hold_minutes.unwrap_or(crate::work::HOLD_MINUTES),
                    tests: new.tests.unwrap_or_default(),
                },
            );
            Ok(id)
        })?;
        self.note(Some(who), Some(&id), format!("projet « {name} » créé"));
        Ok(id)
    }

    /// Renomme ou décrit un projet.
    ///
    /// # Errors
    /// Droits manquants ou texte refusé.
    pub fn update_project(&self, who: &Caller, id: &str, new: &NewProject) -> Res<()> {
        self.require(who, id, Permission::Members)?;
        let name = check_text("nom du projet", &new.name, 1, 60)?;
        let description = check_text("description", &new.description, 0, 300)?;
        check_minutes(new.hold_minutes)?;
        if let Some(tests) = new.tests {
            tests.check()?;
            let now = self.lock().data.projects.get(id).map(|p| p.tests);
            if now != Some(tests) {
                // C'est la machine qui paie : pas le chef d'un seul projet.
                self.admin(who)?;
            }
        }
        self.change(|d| {
            let lower = name.to_lowercase();
            let taken =
                |(other, p): (&String, &Project)| other != id && p.name.to_lowercase() == lower;
            if d.projects.iter().any(taken) {
                return invalid(format!(
                    "un projet s'appelle déjà « {name} » : choisir un autre nom"
                ));
            }
            if let Some(p) = d.projects.get_mut(id) {
                p.name.clone_from(&name);
                p.description = description;
                p.hold_minutes = new.hold_minutes.unwrap_or(p.hold_minutes);
                p.tests = new.tests.unwrap_or(p.tests);
            }
            Ok(())
        })?;
        self.note(
            Some(who),
            Some(id),
            format!("projet « {name} » : fiche modifiée"),
        );
        Ok(())
    }

    /// Supprime un projet, après une sauvegarde. `name` doit répéter son nom.
    ///
    /// # Errors
    /// Réservé aux administrateurs ; nom différent ; sauvegarde impossible.
    pub fn delete_project(&self, who: &Caller, id: &str, name: &str) -> Res<()> {
        self.admin_person(who)?;
        let real = self
            .lock()
            .data
            .projects
            .get(id)
            .map(|p| p.name.clone())
            .ok_or_else(|| TeamError::NotFound(format!("projet « {id} » inconnu")))?;
        if name.trim() != real {
            return invalid(format!("pour confirmer, écrire le nom du projet : {real}"));
        }
        self.backup_now("suppression")?;
        self.change(|d| {
            d.projects.remove(id);
            Ok(())
        })?;
        let dir = project_dir(&self.root, id);
        // Le contenu des fichiers reste tant que la sauvegarde faite juste avant le cite.
        let mut repos = self.repos();
        repos.remove(id);
        self.close_hall(id);
        self.trials.close_project(id);
        // Un futur projet du même nom ne doit pas hériter des fichiers envoyés à celui-ci.
        let _ = std::fs::remove_dir_all(self.uploads_dir(id));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| TeamError::file(&dir, e))?;
        }
        self.forget_showcase(Some(id));
        drop(repos);
        self.note(
            Some(who),
            Some(id),
            format!("projet « {real} » supprimé (sauvegardé juste avant)"),
        );
        Ok(())
    }

    /// Ajoute un compte au projet ou change son rôle.
    ///
    /// # Errors
    /// Droits manquants, compte ou rôle inconnu, ou rôle plus fort que celui de l'auteur.
    pub fn set_member(&self, who: &Caller, id: &str, account: &str, member: Member) -> Res<()> {
        let mine = self.require(who, id, Permission::Members)?;
        let what = self.change(|d| {
            let role = d.member_role(&member).ok_or_else(|| {
                let known = builtin().into_iter().map(|(k, _)| k.to_owned());
                let known: Vec<String> = known.chain(d.roles.keys().cloned()).collect();
                TeamError::NotFound(format!(
                    "rôle « {} » inconnu ; rôles : {}",
                    member.role,
                    known.join(", ")
                ))
            })?;
            let a = d.account(account)?;
            if a.admin {
                return invalid(format!(
                    "{} est administrateur : il a déjà tous les droits",
                    a.name
                ));
            }
            let name = a.name.clone();
            check_reach(d, id, account, &mine)?;
            if !mine.covers(&role) {
                return forbidden(format!(
                    "le rôle « {} » donne plus de droits que le vôtre",
                    role.name
                ));
            }
            if let Some(p) = d.projects.get_mut(id) {
                p.members.insert(account.to_owned(), member);
            }
            Ok(format!("{name} : rôle « {} »", role.name))
        })?;
        self.note(Some(who), Some(id), what);
        Ok(())
    }

    /// Retire un compte du projet (ou soi-même).
    ///
    /// # Errors
    /// Droits manquants, ou membre plus fort que l'auteur.
    pub fn remove_member(&self, who: &Caller, id: &str, account: &str) -> Res<()> {
        let mine = self.require(who, id, Permission::Members)?;
        let name = self.change(|d| {
            check_reach(d, id, account, &mine)?;
            let removed = d
                .projects
                .get_mut(id)
                .and_then(|p| p.members.remove(account));
            if removed.is_none() {
                return Err(TeamError::NotFound(format!(
                    "« {account} » n'est pas membre de ce projet"
                )));
            }
            Ok(d.accounts
                .get(account)
                .map_or_else(|| account.to_owned(), |a| a.name.clone()))
        })?;
        self.note(Some(who), Some(id), format!("{name} retiré du projet"));
        Ok(())
    }

    // ----- Journal et réglages ---------------------------------------------------------

    /// Journal d'un projet (membres), ou de tout le serveur (administrateurs).
    ///
    /// # Errors
    /// Droits manquants.
    pub fn journal(&self, who: &Caller, project: Option<&str>, limit: usize) -> Res<Value> {
        match project {
            Some(p) => {
                self.require(who, p, Permission::View)?;
            }
            None => self.admin(who)?,
        }
        let entries = read_journal(&self.root, limit.clamp(1, 1000), |e| {
            project.is_none() || e.project.as_deref() == project
        })?;
        Ok(json!({ "entries": entries }))
    }

    /// Réglages de l'équipe.
    ///
    /// # Errors
    /// Réservé aux administrateurs.
    pub fn settings(&self, who: &Caller) -> Res<Value> {
        self.admin(who)?;
        let inner = self.lock();
        let d = &inner.data;
        Ok(json!({
            "name": d.name, "admins_need_totp": d.admins_need_totp, "backup_hour": d.backup_hour,
        }))
    }

    /// Change les réglages de l'équipe.
    ///
    /// # Errors
    /// Réservé aux administrateurs ; valeur refusée.
    pub fn change_settings(&self, who: &Caller, change: &SettingsChange) -> Res<()> {
        self.admin_person(who)?;
        let name = change
            .name
            .as_deref()
            .map(|n| check_text("nom de l'équipe", n, 2, 60))
            .transpose()?;
        self.change(|d| {
            if let Some(name) = name {
                d.name = name;
            }
            if let Some(on) = change.admins_need_totp {
                if on
                    && d.accounts
                        .get(&who.account)
                        .is_none_or(|a| a.totp.is_none())
                {
                    return invalid(
                        "activez d'abord la double authentification sur votre propre compte",
                    );
                }
                d.admins_need_totp = on;
            }
            if let Some(h) = change.backup_hour {
                if h > 23 {
                    return invalid("heure de sauvegarde : de 0 à 23");
                }
                d.backup_hour = h;
            }
            Ok(())
        })?;
        self.note(Some(who), None, "réglages de l'équipe modifiés".to_owned());
        Ok(())
    }

    /// Demande la mise à jour du serveur, après une sauvegarde. Le programme n'a pas le droit
    /// de se remplacer lui-même : un service système à part voit la demande et s'en charge.
    ///
    /// # Errors
    /// Réservé aux administrateurs ; sauvegarde impossible.
    pub fn request_update(&self, who: &Caller) -> Res<()> {
        self.admin_person(who)?;
        self.backup_now("mise-a-jour")?;
        let path = self.root.join(UPDATE_REQUEST);
        std::fs::write(&path, b"").map_err(|e| TeamError::file(&path, e))?;
        self.note(
            Some(who),
            None,
            "mise à jour du serveur demandée".to_owned(),
        );
        Ok(())
    }
}

/// Texte de l'erreur quand il manque le code du téléphone.
pub const NEED_CODE: &str = "code de double authentification demandé";

fn create_private(root: &Path) -> Res<()> {
    std::fs::create_dir_all(root).map_err(|e| TeamError::file(root, e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| TeamError::file(root, e))?;
    }
    Ok(())
}

fn new_account(name: &str, now: u64) -> Account {
    Account {
        name: name.to_owned(),
        admin: false,
        password: None,
        totp: None,
        invite: None,
        disabled: false,
        ai: AiAccess::Full,
        created: now,
        last_seen: 0,
    }
}

fn keep_an_admin(d: &TeamData) -> Res<()> {
    if d.active_admins() == 0 {
        return invalid(
            "il faut garder au moins un administrateur actif : en nommer un autre d'abord",
        );
    }
    Ok(())
}

/// On ne touche pas à un membre qui a plus de droits que soi.
fn check_reach(d: &TeamData, project: &str, account: &str, mine: &Role) -> Res<()> {
    let theirs = d
        .projects
        .get(project)
        .and_then(|p| p.members.get(account))
        .and_then(|m| d.member_role(m));
    if theirs.is_some_and(|r| !mine.covers(&r)) {
        return forbidden("ce membre a plus de droits que vous dans ce projet");
    }
    Ok(())
}

fn find_invite(d: &TeamData, code: &str, now: u64) -> Res<String> {
    let hash = secret::hash_code(code);
    let found = d
        .accounts
        .iter()
        .find(|(_, a)| a.invite.as_ref().is_some_and(|i| i.hash == hash));
    match found {
        Some((k, a)) if a.invite.as_ref().is_some_and(|i| i.expires >= now) && !a.disabled => {
            Ok(k.clone())
        }
        Some(_) => Err(TeamError::SignedOut(
            "cette invitation n'est plus valable (48 heures) : en demander une autre".to_owned(),
        )),
        None => Err(TeamError::SignedOut(
            "invitation inconnue ou déjà utilisée : en demander une autre".to_owned(),
        )),
    }
}
