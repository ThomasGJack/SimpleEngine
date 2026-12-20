//! Client S3 minimal (PUT, GET, LIST v2, DELETE, création de bucket), signé SigV4, en URL
//! « path-style » (`<endpoint>/<bucket>/<clé>`) : marche avec AWS, MinIO, SeaweedFS,
//! Garage, Scaleway, OVH…
//!
//! Configuration lue dans l'environnement (jamais dans un fichier versionné) :
//!
//! | Variable | Rôle | Défaut |
//! |---|---|---|
//! | `SE_S3_BUCKET` | bucket | (obligatoire) |
//! | `SE_S3_ACCESS_KEY` | clé d'accès | (obligatoire) |
//! | `SE_S3_SECRET_KEY` | clé secrète | (obligatoire) |
//! | `SE_S3_ENDPOINT` | URL du service | `https://s3.<région>.amazonaws.com` |
//! | `SE_S3_REGION` | région | `us-east-1` |
//! | `SE_S3_PREFIX` | préfixe des clés | `simpleengine/` |

use std::time::Duration;

use crate::DeployError;
use crate::clock::{Civil, now_unix};
use crate::sigv4::{Signer, canonical_query, sha256_hex, uri_encode};

/// Noms des variables d'environnement lues par [`S3Config::from_env`].
pub const S3_ENV_VARS: [&str; 6] = [
    "SE_S3_ENDPOINT",
    "SE_S3_BUCKET",
    "SE_S3_REGION",
    "SE_S3_ACCESS_KEY",
    "SE_S3_SECRET_KEY",
    "SE_S3_PREFIX",
];

/// Accès à un stockage compatible S3.
#[derive(Clone, PartialEq, Eq)]
pub struct S3Config {
    /// URL du service, sans `/` final (ex. `http://127.0.0.1:9000`).
    pub endpoint: String,
    /// Bucket.
    pub bucket: String,
    /// Région.
    pub region: String,
    /// Clé d'accès.
    pub access_key: String,
    /// Clé secrète.
    pub secret_key: String,
    /// Préfixe ajouté aux clés (ex. `simpleengine/`).
    pub prefix: String,
}

impl std::fmt::Debug for S3Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3Config")
            .field("endpoint", &self.endpoint)
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field("access_key", &self.access_key)
            .field("secret_key", &"***")
            .field("prefix", &self.prefix)
            .finish()
    }
}

impl S3Config {
    /// Lit `SE_S3_*`. `Ok(None)` si aucune n'est définie (sauvegarde locale seulement).
    ///
    /// # Errors
    /// [`DeployError::S3Config`] si la configuration est partielle (liste les variables
    /// manquantes et celles trouvées).
    pub fn from_env() -> Result<Option<Self>, DeployError> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Comme [`S3Config::from_env`] avec une source de variables donnée (tests).
    ///
    /// # Errors
    /// Voir [`S3Config::from_env`].
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Option<Self>, DeployError> {
        let get = |k: &str| {
            get(k)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let found: Vec<&str> = S3_ENV_VARS
            .iter()
            .copied()
            .filter(|k| get(k).is_some())
            .collect();
        if found.is_empty() {
            return Ok(None);
        }
        let missing: Vec<&str> = ["SE_S3_BUCKET", "SE_S3_ACCESS_KEY", "SE_S3_SECRET_KEY"]
            .into_iter()
            .filter(|k| get(k).is_none())
            .collect();
        if !missing.is_empty() {
            return Err(DeployError::S3Config(format!(
                "configuration S3 incomplète : il manque {} (variables trouvées : {})",
                missing.join(", "),
                found.join(", ")
            )));
        }
        let region = get("SE_S3_REGION").unwrap_or_else(|| "us-east-1".to_owned());
        let endpoint = get("SE_S3_ENDPOINT")
            .unwrap_or_else(|| format!("https://s3.{region}.amazonaws.com"))
            .trim_end_matches('/')
            .to_owned();
        if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
            return Err(DeployError::S3Config(format!(
                "SE_S3_ENDPOINT = « {endpoint} » : doit commencer par http:// ou https://"
            )));
        }
        let mut prefix = get("SE_S3_PREFIX").unwrap_or_else(|| "simpleengine/".to_owned());
        if !prefix.is_empty() && !prefix.ends_with('/') {
            prefix.push('/');
        }
        Ok(Some(Self {
            endpoint,
            bucket: get("SE_S3_BUCKET").unwrap_or_default(),
            region,
            access_key: get("SE_S3_ACCESS_KEY").unwrap_or_default(),
            secret_key: get("SE_S3_SECRET_KEY").unwrap_or_default(),
            prefix,
        }))
    }

    /// `host[:port]` de l'endpoint (en-tête `Host` signé).
    fn host(&self) -> &str {
        let rest = self
            .endpoint
            .split_once("://")
            .map_or(self.endpoint.as_str(), |(_, r)| r);
        rest.split('/').next().unwrap_or(rest)
    }
}

/// Objet listé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3Object {
    /// Clé complète.
    pub key: String,
    /// Taille en octets.
    pub size: u64,
    /// Date de modification (texte ISO 8601 du serveur).
    pub last_modified: String,
}

/// Client S3.
#[derive(Clone)]
pub struct S3Client {
    config: S3Config,
    agent: ureq::Agent,
}

impl std::fmt::Debug for S3Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3Client")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

struct Reply {
    status: u16,
    body: Vec<u8>,
}

impl S3Client {
    /// Client pour une configuration.
    #[must_use]
    pub fn new(config: S3Config) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(600)))
            .build()
            .into();
        Self { config, agent }
    }

    /// Configuration utilisée.
    #[must_use]
    pub fn config(&self) -> &S3Config {
        &self.config
    }

    fn request(
        &self,
        method: &str,
        key: Option<&str>,
        query: &[(&str, &str)],
        body: &[u8],
    ) -> Result<Reply, DeployError> {
        let c = &self.config;
        let mut path = format!("/{}", uri_encode(&c.bucket, false));
        if let Some(key) = key {
            path.push('/');
            path.push_str(&uri_encode(key, true));
        }
        let q = canonical_query(query);
        let url = if q.is_empty() {
            format!("{}{path}", c.endpoint)
        } else {
            format!("{}{path}?{q}", c.endpoint)
        };
        let payload_hash = sha256_hex(body);
        let amz_date = Civil::from_unix(now_unix()).amz_date();
        let signer = Signer {
            access_key: &c.access_key,
            secret_key: &c.secret_key,
            region: &c.region,
            service: "s3",
        };
        let auth = signer.authorization(
            method,
            &path,
            query,
            &[
                ("host", c.host()),
                ("x-amz-content-sha256", &payload_hash),
                ("x-amz-date", &amz_date),
            ],
            &payload_hash,
            &amz_date,
        );
        let target = key.map_or_else(|| c.bucket.clone(), |k| format!("{}/{k}", c.bucket));
        let fail = |reason: String| DeployError::S3 {
            operation: method.to_owned(),
            target: target.clone(),
            reason,
        };
        let result = match method {
            "PUT" => self
                .agent
                .put(&url)
                .header("authorization", &auth)
                .header("x-amz-content-sha256", &payload_hash)
                .header("x-amz-date", &amz_date)
                .send(body),
            "GET" => self
                .agent
                .get(&url)
                .header("authorization", &auth)
                .header("x-amz-content-sha256", &payload_hash)
                .header("x-amz-date", &amz_date)
                .call(),
            "DELETE" => self
                .agent
                .delete(&url)
                .header("authorization", &auth)
                .header("x-amz-content-sha256", &payload_hash)
                .header("x-amz-date", &amz_date)
                .call(),
            other => return Err(fail(format!("méthode {other} non gérée"))),
        };
        let mut response = result.map_err(|e| {
            let hint = if url.starts_with("https://") && !cfg!(feature = "https") {
                " (se_deploy compilé sans la feature « https »)"
            } else {
                ""
            };
            fail(format!("{} injoignable : {e}{hint}", c.endpoint))
        })?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(1 << 30)
            .read_to_vec()
            .map_err(|e| fail(format!("réponse illisible : {e}")))?;
        Ok(Reply { status, body })
    }

    fn check(
        &self,
        method: &str,
        target: &str,
        reply: &Reply,
        ok: &[u16],
    ) -> Result<(), DeployError> {
        if ok.contains(&reply.status) {
            return Ok(());
        }
        let text = String::from_utf8_lossy(&reply.body);
        let code = xml_tag(&text, "Code").unwrap_or_default();
        let message = xml_tag(&text, "Message").unwrap_or_default();
        let hint = match code.as_str() {
            "NoSuchBucket" => format!(
                " ; le bucket « {} » n'existe pas (le créer, ou corriger SE_S3_BUCKET)",
                self.config.bucket
            ),
            "SignatureDoesNotMatch" | "InvalidAccessKeyId" | "AccessDenied" => {
                " ; vérifier SE_S3_ACCESS_KEY / SE_S3_SECRET_KEY / SE_S3_REGION".to_owned()
            }
            _ => String::new(),
        };
        Err(DeployError::S3 {
            operation: method.to_owned(),
            target: target.to_owned(),
            reason: format!("HTTP {} {code} {message}{hint}", reply.status)
                .trim()
                .to_owned(),
        })
    }

    /// Crée le bucket s'il n'existe pas.
    ///
    /// # Errors
    /// [`DeployError::S3`] si le service refuse.
    pub fn ensure_bucket(&self) -> Result<(), DeployError> {
        let reply = self.request("PUT", None, &[], b"")?;
        let text = String::from_utf8_lossy(&reply.body);
        if reply.status == 409 && text.contains("BucketAlreadyOwnedByYou") {
            return Ok(());
        }
        self.check("PUT", &self.config.bucket, &reply, &[200])
    }

    /// Envoie un objet.
    ///
    /// # Errors
    /// [`DeployError::S3`] si l'envoi échoue.
    pub fn put_object(&self, key: &str, data: &[u8]) -> Result<(), DeployError> {
        let reply = self.request("PUT", Some(key), &[], data)?;
        self.check("PUT", key, &reply, &[200])
    }

    /// Télécharge un objet.
    ///
    /// # Errors
    /// [`DeployError::S3`] si l'objet est absent ou le service refuse.
    pub fn get_object(&self, key: &str) -> Result<Vec<u8>, DeployError> {
        let reply = self.request("GET", Some(key), &[], b"")?;
        self.check("GET", key, &reply, &[200])?;
        Ok(reply.body)
    }

    /// Supprime un objet.
    ///
    /// # Errors
    /// [`DeployError::S3`] si le service refuse.
    pub fn delete_object(&self, key: &str) -> Result<(), DeployError> {
        let reply = self.request("DELETE", Some(key), &[], b"")?;
        self.check("DELETE", key, &reply, &[200, 204])
    }

    /// Liste les objets dont la clé commence par `prefix` (toutes les pages), triés par clé.
    ///
    /// # Errors
    /// [`DeployError::S3`] si le service refuse.
    pub fn list_objects(&self, prefix: &str) -> Result<Vec<S3Object>, DeployError> {
        let mut objects = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut query = vec![("list-type", "2"), ("prefix", prefix)];
            if let Some(t) = &token {
                query.push(("continuation-token", t.as_str()));
            }
            let reply = self.request("GET", None, &query, b"")?;
            self.check("GET", &self.config.bucket, &reply, &[200])?;
            let text = String::from_utf8_lossy(&reply.body);
            for block in xml_blocks(&text, "Contents") {
                objects.push(S3Object {
                    key: xml_tag(block, "Key").unwrap_or_default(),
                    size: xml_tag(block, "Size")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                    last_modified: xml_tag(block, "LastModified").unwrap_or_default(),
                });
            }
            token = (xml_tag(&text, "IsTruncated").as_deref() == Some("true"))
                .then(|| xml_tag(&text, "NextContinuationToken"))
                .flatten();
            if token.is_none() {
                break;
            }
        }
        objects.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(objects)
    }
}

/// Blocs `<tag>…</tag>` d'un document XML simple.
fn xml_blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find(&open) {
        let after = &rest[start + open.len()..];
        let Some(end) = after.find(&close) else { break };
        out.push(&after[..end]);
        rest = &after[end + close.len()..];
    }
    out
}

/// Texte du premier `<tag>…</tag>`, entités XML décodées.
fn xml_tag(xml: &str, tag: &str) -> Option<String> {
    xml_blocks(xml, tag).first().map(|v| {
        v.replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: std::collections::HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn config_from_env() {
        assert!(S3Config::from_lookup(env(&[])).unwrap().is_none());
        let err = S3Config::from_lookup(env(&[("SE_S3_BUCKET", "b")]))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("SE_S3_ACCESS_KEY") && err.contains("trouvées : SE_S3_BUCKET"),
            "{err}"
        );
        let c = S3Config::from_lookup(env(&[
            ("SE_S3_BUCKET", "b"),
            ("SE_S3_ACCESS_KEY", "a"),
            ("SE_S3_SECRET_KEY", "s"),
            ("SE_S3_REGION", "eu-west-3"),
            ("SE_S3_PREFIX", "prod"),
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(c.endpoint, "https://s3.eu-west-3.amazonaws.com");
        assert_eq!(c.prefix, "prod/");
        assert_eq!(c.host(), "s3.eu-west-3.amazonaws.com");
        assert!(!format!("{c:?}").contains("\"s\""), "secret masqué");
        let c = S3Config::from_lookup(env(&[
            ("SE_S3_BUCKET", "b"),
            ("SE_S3_ACCESS_KEY", "a"),
            ("SE_S3_SECRET_KEY", "s"),
            ("SE_S3_ENDPOINT", "http://127.0.0.1:9000/"),
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(c.host(), "127.0.0.1:9000");
    }

    #[test]
    fn xml_parsing() {
        let xml = "<ListBucketResult><IsTruncated>false</IsTruncated>\
            <Contents><Key>a&amp;b.zip</Key><Size>12</Size><LastModified>2026</LastModified></Contents>\
            <Contents><Key>c.zip</Key><Size>3</Size></Contents></ListBucketResult>";
        let blocks = xml_blocks(xml, "Contents");
        assert_eq!(blocks.len(), 2);
        assert_eq!(xml_tag(blocks[0], "Key").unwrap(), "a&b.zip");
        assert_eq!(xml_tag(xml, "IsTruncated").unwrap(), "false");
    }
}
