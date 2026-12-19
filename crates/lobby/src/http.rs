//! Client HTTP injectable : `ureq` en vrai, une fausse implémentation dans les tests
//! (Discord, API Web Steam, serveur maître testés sans réseau).

use std::time::Duration;

use crate::LobbyError;

/// Réponse HTTP (statut + corps texte).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// Code de statut.
    pub status: u16,
    /// Corps de la réponse.
    pub body: String,
}

impl HttpResponse {
    /// Réponse `200` avec ce corps.
    #[must_use]
    pub fn ok(body: impl Into<String>) -> Self {
        Self {
            status: 200,
            body: body.into(),
        }
    }

    /// Vrai pour un statut 2xx.
    #[must_use]
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Client HTTP minimal utilisé par le lobby.
pub trait HttpClient: Send + Sync {
    /// `GET url` avec ces en-têtes.
    ///
    /// # Errors
    /// [`LobbyError::Http`] si la requête n'aboutit pas (pas pour un statut 4xx/5xx).
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, LobbyError>;
    /// `POST url` avec un formulaire `application/x-www-form-urlencoded`.
    ///
    /// # Errors
    /// Comme [`HttpClient::get`].
    fn post_form(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        form: &[(&str, &str)],
    ) -> Result<HttpResponse, LobbyError>;
    /// `POST url` avec un corps JSON.
    ///
    /// # Errors
    /// Comme [`HttpClient::get`].
    fn post_json(&self, url: &str, body: &str) -> Result<HttpResponse, LobbyError>;
}

/// Retire la requête (`?…`) d'une URL avant de l'afficher (clés d'API, jetons).
#[must_use]
pub fn redact(url: &str) -> String {
    url.split_once('?')
        .map_or_else(|| url.to_owned(), |(base, _)| format!("{base}?…"))
}

/// Encode un composant d'URL (RFC 3986, caractères non réservés gardés).
#[must_use]
pub fn url_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(b));
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Décode un composant d'URL (`%xx` et `+`).
#[must_use]
pub fn url_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Client `ureq` (sans proxy système, délai global de 10 s). Sans la feature `https`, les
/// URL `https://` échouent avec un message qui l'explique.
#[derive(Debug, Clone)]
pub struct UreqHttp {
    agent: ureq::Agent,
}

impl Default for UreqHttp {
    fn default() -> Self {
        Self::new(Duration::from_secs(10))
    }
}

impl UreqHttp {
    /// Client avec ce délai global par requête.
    #[must_use]
    pub fn new(timeout: Duration) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .build()
            .into();
        Self { agent }
    }

    fn check_scheme(url: &str) -> Result<(), LobbyError> {
        if url.starts_with("https://") && !cfg!(feature = "https") {
            return Err(LobbyError::Http {
                url: redact(url),
                reason: "HTTPS non compilé : active la feature `https` de se_lobby (ex. `cargo build -p server --features https`)".into(),
            });
        }
        Ok(())
    }

    fn finish(
        url: &str,
        result: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<HttpResponse, LobbyError> {
        let err = |e: &dyn std::fmt::Display| LobbyError::Http {
            url: redact(url),
            reason: e.to_string(),
        };
        let mut response = result.map_err(|e| err(&e))?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|e| err(&e))?;
        Ok(HttpResponse { status, body })
    }
}

impl HttpClient for UreqHttp {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, LobbyError> {
        Self::check_scheme(url)?;
        let mut request = self.agent.get(url);
        for (k, v) in headers {
            request = request.header(*k, *v);
        }
        Self::finish(url, request.call())
    }

    fn post_form(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        form: &[(&str, &str)],
    ) -> Result<HttpResponse, LobbyError> {
        Self::check_scheme(url)?;
        let mut request = self.agent.post(url);
        for (k, v) in headers {
            request = request.header(*k, *v);
        }
        Self::finish(url, request.send_form(form.iter().copied()))
    }

    fn post_json(&self, url: &str, body: &str) -> Result<HttpResponse, LobbyError> {
        Self::check_scheme(url)?;
        let request = self
            .agent
            .post(url)
            .header("content-type", "application/json");
        Self::finish(url, request.send(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_roundtrip() {
        let s = "a b&c=é/~";
        assert_eq!(url_encode(s), "a%20b%26c%3D%C3%A9%2F~");
        assert_eq!(url_decode(&url_encode(s)), s);
        assert_eq!(url_decode("a+b%2"), "a b%2");
        assert_eq!(redact("http://x/y?key=secret"), "http://x/y?…");
    }
}
