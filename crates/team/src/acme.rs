//! Certificat public gratuit et automatique (ACME, RFC 8555), pour un nom de domaine ou une
//! simple adresse IP (RFC 8738). L'autorité vérifie l'adresse sur le port 443 par
//! TLS-ALPN-01 : aucun autre port n'est à ouvrir.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, ChallengeType, Identifier, NewAccount,
    NewOrder, OrderStatus, RetryPolicy,
};

use crate::config::TeamConfig;
use crate::store::{TLS_DIR, read_json, write_json, write_private};
use crate::tls::{Certificates, certified, challenge_certificate, expiry};
use crate::{TeamError, sha256_hex};

const PUBLIC_CERT: &str = "public.pem";
const PUBLIC_KEY: &str = "public.cle.pem";

fn acme_error(e: impl std::fmt::Display) -> TeamError {
    TeamError::Network(format!("certificat public : {e}"))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Obtient le certificat public et le renouvelle tant que le serveur tourne.
pub(crate) async fn keep_public_certificate(
    config: TeamConfig,
    root: PathBuf,
    certs: Arc<Certificates>,
) {
    let dir = root.join(TLS_DIR);
    let mut expires = load(&dir, &config.address, &certs);
    let mut failures = 0u32;
    loop {
        // Les certificats d'adresse IP durent six jours : on renouvelle à trois jours de la fin,
        // et à trente pour un certificat de trois mois.
        let left = expires.saturating_sub(now());
        let margin = if left > 7 * 86_400 {
            30 * 86_400
        } else {
            3 * 86_400
        };
        if left > margin {
            tokio::time::sleep(Duration::from_secs((left - margin).min(6 * 3600))).await;
            continue;
        }
        match renew(&config, &dir, &certs).await {
            Ok(end) => {
                failures = 0;
                expires = end;
                println!("certificat public reçu pour {}", config.address);
                // Un certificat très court serait redemandé sans fin.
                tokio::time::sleep(Duration::from_secs(3600)).await;
            }
            Err(e) => {
                failures += 1;
                eprintln!("{e} ; le certificat du serveur reste en service");
                if expires <= now() {
                    certs.set_public(None);
                }
                // 1 min, 2 min, 4 min… jusqu'à 6 h : sous les limites de l'autorité.
                let wait = 60u64.saturating_mul(1 << failures.min(9)) / 2;
                tokio::time::sleep(Duration::from_secs(wait.min(6 * 3600))).await;
            }
        }
        certs.set_challenge(None);
    }
}

/// Reprend le certificat du disque ; renvoie sa fin de validité (0 : aucun).
fn load(dir: &Path, address: &str, certs: &Certificates) -> u64 {
    let (Ok(chain), Ok(key)) = (
        std::fs::read(dir.join(PUBLIC_CERT)),
        std::fs::read(dir.join(PUBLIC_KEY)),
    ) else {
        return 0;
    };
    let Some(end) = expiry(&chain, address).filter(|end| *end > now()) else {
        return 0;
    };
    match certified(&chain, &key) {
        Ok(c) => {
            certs.set_public(Some(c));
            end
        }
        Err(_) => 0,
    }
}

async fn account(config: &TeamConfig, dir: &Path) -> Result<Account, TeamError> {
    // Un compte par autorité, réutilisé d'un démarrage à l'autre.
    let id: String = sha256_hex(config.acme_directory.as_bytes())
        .chars()
        .take(12)
        .collect();
    let path = dir.join(format!("acme-{id}.json"));
    let builder = match &config.acme_root {
        Some(root) => Account::builder_with_root(root),
        None => Account::builder(),
    }
    .map_err(acme_error)?;
    if let Some(saved) = read_json::<AccountCredentials>(&path)? {
        return builder.from_credentials(saved).await.map_err(acme_error);
    }
    let (account, credentials) = builder
        .create(
            &NewAccount {
                contact: &[],
                terms_of_service_agreed: true,
                only_return_existing: false,
            },
            config.acme_directory.clone(),
            None,
        )
        .await
        .map_err(acme_error)?;
    write_json(&path, &credentials)?;
    Ok(account)
}

async fn renew(config: &TeamConfig, dir: &Path, certs: &Certificates) -> Result<u64, TeamError> {
    let account = account(config, dir).await?;
    let identifiers = [match config.address.parse() {
        Ok(ip) => Identifier::Ip(ip),
        Err(_) => Identifier::Dns(config.address.clone()),
    }];
    let mut new = NewOrder::new(&identifiers);
    // Seul le profil court accepte les adresses IP chez Let's Encrypt.
    let ip = matches!(identifiers[0], Identifier::Ip(_));
    if ip && account.profiles().any(|p| p.name == "shortlived") {
        new = new.profile("shortlived");
    }
    let mut order = account.new_order(&new).await.map_err(acme_error)?;
    let mut authorizations = order.authorizations();
    while let Some(next) = authorizations.next().await {
        let mut authorization = next.map_err(acme_error)?;
        if authorization.status == AuthorizationStatus::Valid {
            continue;
        }
        let mut challenge = authorization
            .challenge(ChallengeType::TlsAlpn01)
            .ok_or_else(|| acme_error("l'autorité ne propose pas la vérification TLS-ALPN-01"))?;
        let digest = challenge.key_authorization().digest();
        certs.set_challenge(Some(challenge_certificate(
            &config.address,
            digest.as_ref(),
        )?));
        challenge.set_ready().await.map_err(acme_error)?;
    }
    let policy = RetryPolicy::new().timeout(Duration::from_secs(90));
    let status = order.poll_ready(&policy).await.map_err(acme_error)?;
    if status != OrderStatus::Ready {
        return Err(acme_error(format!(
            "l'autorité n'a pas pu joindre {} sur le port 443 (état {status:?}) : ouvrir ce port \
             dans le pare-feu et chez l'hébergeur",
            config.address
        )));
    }
    let key = order.finalize().await.map_err(acme_error)?;
    let chain = order.poll_certificate(&policy).await.map_err(acme_error)?;
    let cert = certified(chain.as_bytes(), key.as_bytes())?;
    let end = expiry(chain.as_bytes(), &config.address)
        .ok_or_else(|| acme_error("certificat reçu pour une autre adresse"))?;
    write_private(&dir.join(PUBLIC_KEY), key.as_bytes())?;
    write_private(&dir.join(PUBLIC_CERT), chain.as_bytes())?;
    certs.set_public(Some(cert));
    Ok(end)
}
