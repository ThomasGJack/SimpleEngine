//! Accès au serveur d'équipe depuis l'éditeur.
//!
//! Le serveur est reconnu à l'empreinte de son certificat, donnée par l'invitation. Quand
//! l'adresse est tapée à la main, l'éditeur montre l'empreinte reçue ([`probe`]) et la
//! retient : un autre serveur à la même adresse est ensuite refusé.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{ACTOR_HEADER, API_VERSION, DEFAULT_PORT, INTERNAL_NAME, TeamError, sha256_hex};

type Res<T> = Result<T, TeamError>;

const TIMEOUT: Duration = Duration::from_secs(10);
/// Réponse gardée en mémoire au plus (liste des fichiers d'un gros projet).
const MAX_REPLY: u64 = 64 << 20;

fn network(e: impl std::fmt::Display) -> TeamError {
    TeamError::Network(e.to_string())
}

/// Adresse d'un serveur d'équipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerAddress {
    /// IP ou nom de domaine.
    pub host: String,
    /// Port.
    pub port: u16,
}

impl std::fmt::Display for ServerAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

impl ServerAddress {
    /// Comprend `51.15.1.2`, `equipe.exemple.fr:8443`, `[2a01::1]:443` ou `https://…`.
    ///
    /// # Errors
    /// Adresse vide ou mal écrite.
    pub fn parse(text: &str) -> Res<Self> {
        let bad = || {
            TeamError::Invalid(format!(
                "adresse « {} » incomprise : écrire une IP ou un nom, puis le port si besoin \
                 (51.15.1.2:8443)",
                text.trim()
            ))
        };
        let t = text.trim();
        let t = t.strip_prefix("https://").unwrap_or(t);
        let t = t.split(['/', '#', '?']).next().unwrap_or_default();
        let (host, port) = if let Some(rest) = t.strip_prefix('[') {
            let (host, port) = rest.split_once(']').ok_or_else(bad)?;
            (host, port.strip_prefix(':'))
        } else if t.matches(':').count() > 1 {
            (t, None)
        } else {
            t.split_once(':').map_or((t, None), |(h, p)| (h, Some(p)))
        };
        let port = match port {
            Some(p) => p.parse().ok().filter(|p| *p > 0).ok_or_else(bad)?,
            None => DEFAULT_PORT,
        };
        let ok = !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
        if !ok {
            return Err(bad());
        }
        Ok(Self {
            host: host.to_owned(),
            port,
        })
    }

    fn resolve(&self) -> Res<Vec<SocketAddr>> {
        let found: Vec<_> = (self.host.as_str(), self.port)
            .to_socket_addrs()
            .map_err(|e| network(format!("serveur {self} introuvable : {e}")))?
            .collect();
        if found.is_empty() {
            return Err(network(format!("serveur {self} introuvable")));
        }
        Ok(found)
    }
}

/// Lien d'invitation : `https://ADRESSE/#invitation=CODE&empreinte=…`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitation {
    /// Serveur.
    pub address: ServerAddress,
    /// Code à usage unique.
    pub code: String,
    /// Empreinte attendue du certificat.
    pub fingerprint: String,
}

impl Invitation {
    /// Lit un lien d'invitation.
    ///
    /// # Errors
    /// Ce n'est pas un lien complet.
    pub fn parse(link: &str) -> Res<Self> {
        let bad = || {
            TeamError::Invalid(
                "lien d'invitation incomplet : le copier en entier, de https:// jusqu'à la fin"
                    .to_owned(),
            )
        };
        let (address, fragment) = link.trim().split_once('#').ok_or_else(bad)?;
        let value = |name: &str| {
            fragment
                .split('&')
                .find_map(|p| p.strip_prefix(name)?.strip_prefix('='))
        };
        let fingerprint = value("empreinte")
            .filter(|f| f.len() == 64 && f.chars().all(|c| c.is_ascii_hexdigit()))
            .ok_or_else(bad)?;
        Ok(Self {
            address: ServerAddress::parse(address)?,
            code: value("invitation")
                .filter(|c| !c.is_empty())
                .ok_or_else(bad)?
                .to_owned(),
            fingerprint: fingerprint.to_lowercase(),
        })
    }
}

/// Accepte tout certificat, mais vérifie que le serveur en possède la clé : on compare ensuite
/// son empreinte.
#[derive(Debug)]
struct AnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// Certificat présenté par un serveur : `(certificat, adresse qui a répondu)`.
fn fetch_certificate(address: &ServerAddress) -> Res<(CertificateDer<'static>, SocketAddr)> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(network)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
        .with_no_client_auth();
    let mut last = network(format!("serveur {address} injoignable"));
    for addr in address.resolve()? {
        let mut stream = match TcpStream::connect_timeout(&addr, TIMEOUT) {
            Ok(s) => s,
            Err(e) => {
                last = network(format!(
                    "serveur {address} injoignable ({e}) : vérifier l'adresse, le port et le \
                     pare-feu"
                ));
                continue;
            }
        };
        stream.set_read_timeout(Some(TIMEOUT)).map_err(network)?;
        stream.set_write_timeout(Some(TIMEOUT)).map_err(network)?;
        let name = ServerName::try_from(INTERNAL_NAME).map_err(network)?;
        let mut tls = ClientConnection::new(Arc::new(config.clone()), name).map_err(network)?;
        while tls.is_handshaking() {
            tls.complete_io(&mut stream).map_err(|e| {
                network(format!(
                    "{address} répond, mais pas en connexion chiffrée ({e})"
                ))
            })?;
        }
        let cert = tls
            .peer_certificates()
            .and_then(<[_]>::first)
            .map(|c| c.clone().into_owned())
            .ok_or_else(|| network(format!("{address} n'a pas présenté de certificat")))?;
        tls.send_close_notify();
        let _ = tls.write_tls(&mut stream);
        let _ = stream.flush();
        return Ok((cert, addr));
    }
    Err(last)
}

/// Empreinte du serveur à cette adresse, à faire confirmer par la personne la première fois.
///
/// # Errors
/// Serveur injoignable.
pub fn probe(address: &ServerAddress) -> Res<String> {
    fetch_certificate(address).map(|(cert, _)| sha256_hex(&cert))
}

/// Empreinte en groupes de quatre, à comparer à l'œil.
#[must_use]
pub fn readable_fingerprint(fingerprint: &str) -> String {
    fingerprint
        .as_bytes()
        .chunks(4)
        .map(String::from_utf8_lossy)
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug)]
struct Fixed(SocketAddr);

impl ureq::unversioned::resolver::Resolver for Fixed {
    fn resolve(
        &self,
        _: &ureq::http::Uri,
        _: &ureq::config::Config,
        _: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let mut out = self.empty();
        out.push(self.0);
        Ok(out)
    }
}

/// Connexion gardée d'une ouverture à l'autre de l'éditeur. Le jeton est un secret : fichier
/// lisible seulement par la personne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedConnection {
    /// Serveur.
    pub address: ServerAddress,
    /// Empreinte du certificat.
    pub fingerprint: String,
    /// Compte.
    pub name: String,
    /// Jeton de session.
    pub token: String,
}

/// Client d'un serveur d'équipe.
#[derive(Debug, Clone)]
pub struct TeamClient {
    agent: ureq::Agent,
    base: String,
    address: ServerAddress,
    fingerprint: String,
    token: Option<String>,
    ai: bool,
}

impl TeamClient {
    /// Se relie au serveur, qui doit présenter le certificat attendu.
    ///
    /// # Errors
    /// Serveur injoignable, autre certificat ([`TeamError::WrongServer`]) ou version
    /// incompatible.
    pub fn connect(address: &ServerAddress, fingerprint: &str) -> Res<Self> {
        let (cert, addr) = fetch_certificate(address)?;
        let found = sha256_hex(&cert);
        if !found.eq_ignore_ascii_case(fingerprint.trim()) {
            return Err(TeamError::WrongServer {
                found,
                expected: fingerprint.trim().to_owned(),
            });
        }
        // Ce certificat devient la seule autorité reconnue : la connexion reste chiffrée et
        // vérifiée même avec une simple adresse IP.
        let root = ureq::tls::Certificate::from_der(&cert).to_owned();
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::new_with_certs(&[root]))
            .unversioned_rustls_crypto_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .proxy(None)
            .https_only(true)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(TIMEOUT))
            // Un morceau de 8 Mo doit passer sur une connexion lente ; un serveur muet, lui, est
            // abandonné plus tôt.
            .timeout_global(Some(Duration::from_secs(3600)))
            .timeout_send_body(Some(Duration::from_secs(600)))
            .timeout_recv_response(Some(Duration::from_secs(120)))
            .build();
        let client = Self {
            agent: ureq::Agent::with_parts(
                config,
                ureq::unversioned::transport::DefaultConnector::default(),
                Fixed(addr),
            ),
            base: format!("https://{INTERNAL_NAME}:{}/v1", address.port),
            address: address.clone(),
            fingerprint: found,
            token: None,
            ai: false,
        };
        let api = client.get("/info")?["api"].as_u64().unwrap_or(0);
        if api != u64::from(API_VERSION) {
            return Err(TeamError::Invalid(format!(
                "ce serveur parle la version {api} de l'interface, cet éditeur la version \
                 {API_VERSION} : mettre à jour le plus ancien des deux"
            )));
        }
        Ok(client)
    }

    /// Adresse du serveur.
    #[must_use]
    pub fn address(&self) -> &ServerAddress {
        &self.address
    }

    /// Reprend une connexion enregistrée.
    ///
    /// # Errors
    /// Voir [`Self::connect`].
    pub fn resume(saved: &SavedConnection) -> Res<Self> {
        let mut client = Self::connect(&saved.address, &saved.fingerprint)?;
        client.token = Some(saved.token.clone());
        Ok(client)
    }

    /// Même connexion, dont les demandes sont signalées comme faites par l'IA de la personne.
    #[must_use]
    pub fn for_ai(&self) -> Self {
        Self {
            ai: true,
            ..self.clone()
        }
    }

    /// Connecte un compte. L'erreur [`TeamError::SignedOut`] dit s'il manque le code du
    /// téléphone ([`Self::needs_code`]).
    ///
    /// # Errors
    /// Identifiants refusés, trop d'essais, réseau.
    pub fn sign_in(
        &mut self,
        name: &str,
        password: &str,
        code: &str,
        device: &str,
    ) -> Res<SavedConnection> {
        let body = json!({ "name": name, "password": password, "code": code, "device": device });
        let reply = self.call("POST", "/session", Some(&body))?;
        self.keep(&reply)
    }

    /// Accepte une invitation avec le mot de passe choisi.
    ///
    /// # Errors
    /// Invitation périmée, mot de passe trop faible, réseau.
    pub fn accept(&mut self, code: &str, password: &str, device: &str) -> Res<SavedConnection> {
        let body = json!({ "code": code, "password": password, "device": device });
        let reply = self.call("POST", "/invitation", Some(&body))?;
        self.keep(&reply)
    }

    fn keep(&mut self, reply: &Value) -> Res<SavedConnection> {
        let text = |k: &str| {
            reply[k]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| network(format!("réponse du serveur sans « {k} »")))
        };
        let token = text("token")?;
        self.token = Some(token.clone());
        Ok(SavedConnection {
            address: self.address.clone(),
            fingerprint: self.fingerprint.clone(),
            name: text("name")?,
            token,
        })
    }

    /// `true` si l'erreur demande le code du téléphone.
    #[must_use]
    pub fn needs_code(e: &TeamError) -> bool {
        matches!(e, TeamError::SignedOut(m) if m.starts_with("code de double authentification"))
    }

    /// Demande de lecture.
    ///
    /// # Errors
    /// Voir [`Self::call`].
    pub fn get(&self, path: &str) -> Res<Value> {
        self.call("GET", path, None)
    }

    /// Appelle l'interface du serveur (`path` commence par `/`, sans `/v1`).
    ///
    /// # Errors
    /// Le message du serveur, tel quel, ou une erreur de réseau.
    pub fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Res<Value> {
        let text = body.map(Value::to_string);
        let body = text.as_ref().map(|t| ("application/json", t.as_bytes()));
        let bytes = self.read(self.request(method, path, body)?)?;
        Ok(serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// Envoie des octets (morceau ou lot de fichiers).
    ///
    /// # Errors
    /// Voir [`Self::call`].
    pub fn send_bytes(&self, method: &str, path: &str, bytes: &[u8]) -> Res<Value> {
        let body = Some(("application/octet-stream", bytes));
        let reply = self.read(self.request(method, path, body)?)?;
        Ok(serde_json::from_slice(&reply).unwrap_or(Value::Null))
    }

    /// Demande un lot de petits fichiers.
    ///
    /// # Errors
    /// Voir [`Self::call`].
    pub fn fetch_lot(&self, path: &str, body: &Value) -> Res<Vec<u8>> {
        let text = body.to_string();
        self.read(self.request("POST", path, Some(("application/json", text.as_bytes())))?)
    }

    /// Lit une réponse entière qui n'est pas du JSON (capture d'un bug).
    ///
    /// # Errors
    /// Voir [`Self::call`].
    pub fn get_bytes(&self, path: &str) -> Res<Vec<u8>> {
        self.read(self.request("GET", path, None)?)
    }

    /// Ouvre un gros fichier, à lire au fur et à mesure.
    ///
    /// # Errors
    /// Voir [`Self::call`].
    pub fn open_stream(&self, path: &str) -> Res<impl Read + use<>> {
        Ok(self.request("GET", path, None)?.into_body().into_reader())
    }

    fn read(&self, mut response: ureq::http::Response<ureq::Body>) -> Res<Vec<u8>> {
        let mut bytes = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(MAX_REPLY)
            .read_to_end(&mut bytes)
            .map_err(|e| network(format!("serveur {} : {e}", self.address)))?;
        Ok(bytes)
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<(&str, &[u8])>,
    ) -> Res<ureq::http::Response<ureq::Body>> {
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.base));
        if let Some(token) = &self.token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        if self.ai {
            request = request.header(ACTOR_HEADER, "ia");
        }
        let lost = |e: ureq::Error| network(format!("serveur {} : {e}", self.address));
        let response = match body {
            Some((kind, bytes)) => {
                let request = request
                    .header("Content-Type", kind)
                    .body(bytes)
                    .map_err(network)?;
                self.agent.run(request)
            }
            None => self.agent.run(request.body(()).map_err(network)?),
        }
        .map_err(lost)?;
        let status = response.status().as_u16();
        if status < 300 {
            return Ok(response);
        }
        let value: Value = serde_json::from_slice(&self.read(response)?).unwrap_or(Value::Null);
        let message = value["error"]
            .as_str()
            .map_or_else(|| format!("réponse {status} du serveur"), str::to_owned);
        Err(match status {
            401 => TeamError::SignedOut(message),
            403 => TeamError::Forbidden(message),
            404 => TeamError::NotFound(message),
            409 => TeamError::Conflict(message),
            429 => TeamError::TooMany {
                seconds: value["seconds"].as_u64().unwrap_or(60),
            },
            500..=599 => TeamError::Network(message),
            _ => TeamError::Invalid(message),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresses() {
        let ok = |t: &str| ServerAddress::parse(t).unwrap().to_string();
        assert_eq!(ok(" 51.15.1.2 "), "51.15.1.2:443");
        assert_eq!(
            ok("https://equipe.exemple.fr:8443/#x"),
            "equipe.exemple.fr:8443"
        );
        assert_eq!(ok("[2a01:4f8::1]:8443"), "[2a01:4f8::1]:8443");
        assert_eq!(ok("2a01:4f8::1"), "[2a01:4f8::1]:443");
        for bad in ["", "a b", "x:0", "x:99999", "http://x", "[::1"] {
            assert!(ServerAddress::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn invitations() {
        let print = "ab".repeat(32);
        let i = Invitation::parse(&format!(
            "https://51.15.1.2:8443/#invitation=K7QF-9MXA&empreinte={print}"
        ))
        .unwrap();
        assert_eq!((i.address.port, i.code.as_str()), (8443, "K7QF-9MXA"));
        assert_eq!(i.fingerprint, print);
        assert!(Invitation::parse("https://51.15.1.2/#invitation=K7QF").is_err());
    }
}
