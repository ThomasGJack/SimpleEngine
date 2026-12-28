//! Chiffrement : certificat du serveur (toujours là) et certificat public (quand il existe).
//!
//! Le certificat du serveur est créé au premier démarrage et vaut dix ans. Les éditeurs le
//! reconnaissent à son empreinte, écrite dans les invitations. Un navigateur, lui, reçoit le
//! certificat public dès que l'autorité l'a délivré.

use std::net::IpAddr;
use std::path::Path;
use std::sync::{Arc, PoisonError, RwLock};

use rcgen::{CertificateParams, DnType, KeyPair};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::{ServerConfig, version};

use crate::config::TeamConfig;
use crate::store::{TLS_DIR, write_private};
use crate::{INTERNAL_NAME, TeamError};

pub(crate) const INTERNAL_CERT: &str = "interne.pem";
pub(crate) const INTERNAL_KEY: &str = "interne.cle.pem";
/// Protocole ALPN de la vérification ACME (RFC 8737).
pub(crate) const ACME_ALPN: &[u8] = b"acme-tls/1";

/// Certificats en service.
#[derive(Debug)]
pub(crate) struct Certificates {
    internal: Arc<CertifiedKey>,
    /// Empreinte SHA-256 du certificat du serveur.
    pub fingerprint: String,
    public: RwLock<Option<Arc<CertifiedKey>>>,
    challenge: RwLock<Option<Arc<CertifiedKey>>>,
}

fn tls_error(e: impl std::fmt::Display) -> TeamError {
    TeamError::Network(format!("certificat : {e}"))
}

pub(crate) fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// Assemble une chaîne et sa clé (PEM).
pub(crate) fn certified(chain: &[u8], key: &[u8]) -> Result<Arc<CertifiedKey>, TeamError> {
    let chain = CertificateDer::pem_slice_iter(chain)
        .collect::<Result<Vec<_>, _>>()
        .map_err(tls_error)?;
    let key = PrivateKeyDer::from_pem_slice(key).map_err(tls_error)?;
    CertifiedKey::from_der(chain, key, &provider())
        .map(Arc::new)
        .map_err(tls_error)
}

impl Certificates {
    /// Lit le certificat du serveur, ou le crée.
    pub fn load(root: &Path, config: &TeamConfig) -> Result<Self, TeamError> {
        let dir = root.join(TLS_DIR);
        std::fs::create_dir_all(&dir).map_err(|e| TeamError::file(&dir, e))?;
        let (cert, key) = (dir.join(INTERNAL_CERT), dir.join(INTERNAL_KEY));
        if !cert.exists() || !key.exists() {
            let (cert_pem, key_pem) = create_internal(config)?;
            write_private(&key, key_pem.as_bytes())?;
            write_private(&cert, cert_pem.as_bytes())?;
        }
        let read = |p: &Path| std::fs::read(p).map_err(|e| TeamError::file(p, e));
        let internal = certified(&read(&cert)?, &read(&key)?)?;
        let fingerprint = internal
            .cert
            .first()
            .map(|c| crate::sha256_hex(c))
            .ok_or_else(|| TeamError::file(&cert, "aucun certificat dans ce fichier"))?;
        Ok(Self {
            internal,
            fingerprint,
            public: RwLock::new(None),
            challenge: RwLock::new(None),
        })
    }

    pub fn set_public(&self, cert: Option<Arc<CertifiedKey>>) {
        *self.public.write().unwrap_or_else(PoisonError::into_inner) = cert;
    }

    pub fn has_public(&self) -> bool {
        self.public
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    pub fn set_challenge(&self, cert: Option<Arc<CertifiedKey>>) {
        *self
            .challenge
            .write()
            .unwrap_or_else(PoisonError::into_inner) = cert;
    }
}

/// Empreinte du certificat du serveur dont les données sont dans `root` ; il est créé s'il
/// n'existe pas.
///
/// # Errors
/// Certificat illisible.
pub fn fingerprint(root: &Path, config: &TeamConfig) -> Result<String, TeamError> {
    Certificates::load(root, config).map(|c| c.fingerprint)
}

fn create_internal(config: &TeamConfig) -> Result<(String, String), TeamError> {
    let mut names = vec![INTERNAL_NAME.to_owned()];
    // Le serveur web de la machine lit ce certificat : un autre nom dedans lui ferait croire qu'il
    // n'a plus de certificat public à demander pour lui.
    if !config.behind_proxy {
        names.extend(["localhost".to_owned(), "127.0.0.1".to_owned()]);
        if !config.address.is_empty() && !names.contains(&config.address) {
            names.push(config.address.clone());
        }
    }
    let mut params = CertificateParams::new(names).map_err(tls_error)?;
    params
        .distinguished_name
        .push(DnType::CommonName, "Serveur d'équipe SimpleEngine");
    let start = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400);
    params.not_before = start.into();
    params.not_after = (start + std::time::Duration::from_secs(3650 * 86_400)).into();
    let key = KeyPair::generate().map_err(tls_error)?;
    let cert = params.self_signed(&key).map_err(tls_error)?;
    Ok((cert.pem(), key.serialize_pem()))
}

/// Certificat présenté à l'autorité pendant sa vérification (RFC 8737, section 3).
pub(crate) fn challenge_certificate(
    address: &str,
    digest: &[u8],
) -> Result<Arc<CertifiedKey>, TeamError> {
    let mut params = CertificateParams::new(vec![address.to_owned()]).map_err(tls_error)?;
    params.custom_extensions = vec![rcgen::CustomExtension::new_acme_identifier(digest)];
    let key = KeyPair::generate().map_err(tls_error)?;
    let cert = params.self_signed(&key).map_err(tls_error)?;
    let private =
        PrivateKeyDer::from_pem_slice(key.serialize_pem().as_bytes()).map_err(tls_error)?;
    let signer = provider()
        .key_provider
        .load_private_key(private)
        .map_err(tls_error)?;
    // Pas `CertifiedKey::from_der` : il refuse l'extension critique que la norme impose ici.
    Ok(Arc::new(CertifiedKey::new(
        vec![cert.der().clone()],
        signer,
    )))
}

impl ResolvesServerCert for Certificates {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let read = |c: &RwLock<Option<Arc<CertifiedKey>>>| {
            c.read().unwrap_or_else(PoisonError::into_inner).clone()
        };
        if hello
            .alpn()
            .is_some_and(|mut all| all.any(|p| p == ACME_ALPN))
        {
            return read(&self.challenge);
        }
        if hello.server_name() == Some(INTERNAL_NAME) {
            return Some(self.internal.clone());
        }
        Some(read(&self.public).unwrap_or_else(|| self.internal.clone()))
    }
}

/// Configuration TLS du serveur : 1.3 et 1.2 seulement.
pub(crate) fn server_config(certs: Arc<Certificates>) -> Result<Arc<ServerConfig>, TeamError> {
    let mut config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&version::TLS13, &version::TLS12])
        .map_err(tls_error)?
        .with_no_client_auth()
        .with_cert_resolver(certs);
    config.alpn_protocols = vec![b"http/1.1".to_vec(), ACME_ALPN.to_vec()];
    Ok(Arc::new(config))
}

/// Fin de validité du premier certificat d'une chaîne PEM (secondes Unix), et vérification
/// qu'il porte bien `address`.
pub(crate) fn expiry(chain: &[u8], address: &str) -> Option<u64> {
    let der = CertificateDer::pem_slice_iter(chain).next()?.ok()?;
    let (_, cert) = x509_parser::parse_x509_certificate(&der).ok()?;
    let san = cert.subject_alternative_name().ok()??;
    let ip = address.parse::<IpAddr>().ok();
    let bytes = ip.map(|ip| match ip {
        IpAddr::V4(v4) => v4.octets().to_vec(),
        IpAddr::V6(v6) => v6.octets().to_vec(),
    });
    san.value
        .general_names
        .iter()
        .any(|n| match n {
            x509_parser::extensions::GeneralName::DNSName(d) => {
                ip.is_none() && d.eq_ignore_ascii_case(address)
            }
            x509_parser::extensions::GeneralName::IPAddress(b) => bytes.as_deref() == Some(*b),
            _ => false,
        })
        .then(|| u64::try_from(cert.validity().not_after.timestamp()).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn behind_a_web_server_the_certificate_only_names_the_team() {
        let mut config = TeamConfig {
            address: "equipe.exemple.fr".into(),
            ..TeamConfig::default()
        };
        for behind_proxy in [false, true] {
            config.behind_proxy = behind_proxy;
            let (cert, _) = create_internal(&config).unwrap();
            assert!(expiry(cert.as_bytes(), INTERNAL_NAME).is_some());
            for name in ["equipe.exemple.fr", "localhost"] {
                let named = expiry(cert.as_bytes(), name).is_some();
                assert_eq!(named, !behind_proxy, "{name}");
            }
        }
    }
}
