//! Comptes Discord (OAuth2) et Steam (API Web) avec un faux client HTTP : aucun réseau.

#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use se_lobby::discord::{DiscordOAuth, DiscordProvider};
use se_lobby::steam::{SteamWebApiProvider, ticket_to_hex};
use se_lobby::{
    AccountProof, Accounts, Authenticator, DevProvider, HttpClient, HttpResponse, LobbyError,
    STEAM_TEST_APP_ID,
};

/// Faux serveur HTTP : répond selon l'URL et garde les requêtes reçues.
#[derive(Default)]
struct FakeHttp {
    requests: Mutex<Vec<String>>,
}

impl FakeHttp {
    fn log(&self, line: String) {
        self.requests.lock().unwrap().push(line);
    }
    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

impl HttpClient for FakeHttp {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, LobbyError> {
        let auth = headers
            .iter()
            .find(|(k, _)| *k == "Authorization")
            .map(|(_, v)| v.to_string())
            .unwrap_or_default();
        self.log(format!("GET {url} [{auth}]"));
        if url.ends_with("/users/@me") {
            return Ok(match auth.as_str() {
                "Bearer good-token" => HttpResponse::ok(
                    r#"{"id":"80351110224678912","username":"nelly","global_name":"Nelly","avatar":null}"#,
                ),
                _ => HttpResponse {
                    status: 401,
                    body: r#"{"message":"401: Unauthorized","code":0}"#.into(),
                },
            });
        }
        if url.contains("/ISteamUserAuth/AuthenticateUserTicket/v1/") {
            assert!(url.contains("appid=480"), "{url}");
            return Ok(if url.contains("ticket=0102beef") {
                HttpResponse::ok(
                    r#"{"response":{"params":{"result":"OK","steamid":"76561198000000042","ownersteamid":"76561198000000042","vacbanned":false,"publisherbanned":false}}}"#,
                )
            } else {
                HttpResponse::ok(
                    r#"{"response":{"error":{"errorcode":101,"errordesc":"Invalid ticket"}}}"#,
                )
            });
        }
        Ok(HttpResponse {
            status: 404,
            body: "not found".into(),
        })
    }

    fn post_form(
        &self,
        url: &str,
        _headers: &[(&str, &str)],
        form: &[(&str, &str)],
    ) -> Result<HttpResponse, LobbyError> {
        let fields: Vec<String> = form.iter().map(|(k, v)| format!("{k}={v}")).collect();
        self.log(format!("POST {url} {}", fields.join("&")));
        let code = form.iter().find(|(k, _)| *k == "code").map(|(_, v)| *v);
        Ok(
            if url.ends_with("/oauth2/token") && code == Some("abc123") {
                HttpResponse::ok(
                    r#"{"access_token":"good-token","token_type":"Bearer","expires_in":604800,"refresh_token":"r","scope":"identify"}"#,
                )
            } else {
                HttpResponse {
                    status: 400,
                    body: r#"{"error":"invalid_grant"}"#.into(),
                }
            },
        )
    }

    fn post_json(&self, url: &str, _body: &str) -> Result<HttpResponse, LobbyError> {
        self.log(format!("POST {url}"));
        Ok(HttpResponse {
            status: 404,
            body: String::new(),
        })
    }
}

#[test]
fn discord_oauth_flow_with_fake_http() {
    let http = Arc::new(FakeHttp::default());
    let mut app = DiscordOAuth::new("1234", "s3cr3t", "http://127.0.0.1:53134/callback");
    app.api_base = "http://discord.test/api/v10".into();
    let url = app.authorize_url("etat-42");
    assert!(url.starts_with("https://discord.com/oauth2/authorize?response_type=code&client_id=1234&scope=identify&state=etat-42"));
    assert!(
        url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A53134%2Fcallback"),
        "{url}"
    );

    let tokens = app.exchange_code(http.as_ref(), "abc123").unwrap();
    assert_eq!(tokens.access_token, "good-token");
    let err = app
        .exchange_code(http.as_ref(), "vieux")
        .unwrap_err()
        .to_string();
    assert!(err.contains("code expiré"), "{err}");

    let user = app.fetch_user(http.as_ref(), &tokens.access_token).unwrap();
    assert_eq!(
        user.account().unwrap().id.as_str(),
        "discord:80351110224678912"
    );
    assert_eq!(user.account().unwrap().display_name, "Nelly");

    // Côté serveur : le jeton joint au hello suffit, le secret ne quitte pas le lanceur.
    let mut provider = DiscordProvider::with_api(http.clone(), "http://discord.test/api/v10");
    let mut accounts = Accounts::new().with(DevProvider::new());
    accounts.add(Box::new(DiscordProvider::with_api(
        http.clone(),
        "http://discord.test/api/v10",
    )));
    let proof = AccountProof {
        provider: "discord".into(),
        credential: "good-token".into(),
        user: None,
    };
    let account = accounts.verify(&proof).unwrap();
    assert_eq!(account.id.as_str(), "discord:80351110224678912");
    let bad = AccountProof {
        credential: "expired".into(),
        ..proof
    };
    let err = se_lobby::IdentityProvider::verify(&mut provider, &bad)
        .unwrap_err()
        .to_string();
    assert!(err.contains("reconnecte-toi"), "{err}");
    let requests = http.requests();
    assert!(
        requests
            .iter()
            .any(|r| r.contains("client_secret=s3cr3t") && r.contains("/oauth2/token")),
        "{requests:?}"
    );
    assert!(
        !requests
            .iter()
            .any(|r| r.contains("users/@me") && r.contains("s3cr3t")),
        "le secret ne doit jamais partir avec /users/@me"
    );
    println!("requêtes Discord simulées : {requests:#?}");
}

#[test]
fn steam_web_api_ticket_with_fake_http() {
    let http = Arc::new(FakeHttp::default());
    let mut accounts = Accounts::new().with(
        SteamWebApiProvider::new(http.clone(), "CLE", STEAM_TEST_APP_ID)
            .with_api("http://steam.test"),
    );
    let ticket = ticket_to_hex(&[0x01, 0x02, 0xbe, 0xef]);
    let proof = AccountProof {
        provider: "steam".into(),
        credential: ticket.clone(),
        user: Some("76561198000000042".into()),
    };
    assert_eq!(
        accounts.verify(&proof).unwrap().id.as_str(),
        "steam:76561198000000042"
    );
    // Ticket d'un autre joueur que celui annoncé.
    let liar = AccountProof {
        user: Some("76561198000000043".into()),
        ..proof.clone()
    };
    let err = accounts.verify(&liar).unwrap_err().to_string();
    assert!(err.contains("appartient à 76561198000000042"), "{err}");
    let invalid = AccountProof {
        credential: "00ff".into(),
        ..proof
    };
    let err = accounts.verify(&invalid).unwrap_err().to_string();
    assert!(err.contains("Invalid ticket"), "{err}");
    // La clé n'apparaît jamais dans un message d'erreur.
    assert!(!err.contains("CLE"), "{err}");
}

#[test]
fn authenticator_runs_providers_off_thread() {
    let http = Arc::new(FakeHttp::default());
    let accounts = Accounts::new()
        .with(DevProvider::new())
        .with(DiscordProvider::with_api(
            http,
            "http://discord.test/api/v10",
        ));
    let auth = Authenticator::start(accounts).unwrap();
    assert_eq!(auth.providers(), ["dev", "discord"]);
    auth.submit(
        1,
        AccountProof {
            provider: "discord".into(),
            credential: "good-token".into(),
            user: None,
        },
    );
    auth.submit(
        2,
        AccountProof {
            provider: "steam".into(),
            credential: "00".into(),
            user: None,
        },
    );
    let mut got = Vec::new();
    for _ in 0..400 {
        got.extend(auth.poll());
        if got.len() == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        got[0].1.as_ref().unwrap().id.as_str(),
        "discord:80351110224678912"
    );
    let err = got[1].1.as_ref().unwrap_err();
    assert!(err.contains("fournisseurs actifs : dev, discord"), "{err}");
}
