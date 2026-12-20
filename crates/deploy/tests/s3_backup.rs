//! Sauvegardes S3 de bout en bout : archive → envoi → liste → rétention → relecture.
//!
//! Par défaut contre un faux serveur S3 en mémoire (ce fichier). Contre un vrai service
//! compatible S3 (vérification réelle de la signature SigV4), définir :
//!
//! ```text
//! docker run -d --name se-s3 -p 127.0.0.1:7070:7070 -e ROOT_ACCESS_KEY=seadmin \
//!     -e ROOT_SECRET_KEY=sesecret123 versity/versitygw --port :7070 posix /tmp
//! SE_TEST_S3_ENDPOINT=http://127.0.0.1:7070 SE_TEST_S3_ACCESS_KEY=seadmin \
//!     SE_TEST_S3_SECRET_KEY=sesecret123 cargo test -p se_deploy --test s3_backup -- --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use se_deploy::{BackupOptions, DeployError, S3Client, S3Config, list_backups, run_backup};

type Store = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// Faux S3 « path-style » : PUT / GET / DELETE d'objets, LIST v2, PUT de bucket. Refuse
/// toute requête sans en-tête `Authorization` SigV4.
fn fake_s3() -> (String, Store) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let store: Store = Arc::default();
    let shared = store.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let store = shared.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut stream = stream;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let mut parts = line.split_whitespace();
                    let method = parts.next().unwrap_or_default().to_owned();
                    let target = parts.next().unwrap_or_default().to_owned();
                    let mut len = 0;
                    let mut auth = false;
                    loop {
                        let mut h = String::new();
                        reader.read_line(&mut h).unwrap();
                        let h = h.trim_end();
                        if h.is_empty() {
                            break;
                        }
                        let lower = h.to_ascii_lowercase();
                        if let Some(v) = lower.strip_prefix("content-length:") {
                            len = v.trim().parse().unwrap();
                        }
                        if lower.starts_with("authorization: aws4-hmac-sha256 credential=") {
                            auth = true;
                        }
                    }
                    let mut body = vec![0; len];
                    reader.read_exact(&mut body).unwrap();
                    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
                    let mut segs = path.trim_start_matches('/').splitn(2, '/');
                    let _bucket = segs.next();
                    let key = segs.next().map(|k| k.replace("%20", " "));
                    let (status, reply): (u16, Vec<u8>) = if !auth {
                        (403, b"<Error><Code>AccessDenied</Code></Error>".to_vec())
                    } else {
                        let mut s = store.lock().unwrap();
                        match (method.as_str(), key) {
                            ("PUT", None) => (200, Vec::new()),
                            ("PUT", Some(k)) => {
                                s.insert(k, body);
                                (200, Vec::new())
                            }
                            ("GET", Some(k)) => match s.get(&k) {
                                Some(v) => (200, v.clone()),
                                None => (404, b"<Error><Code>NoSuchKey</Code></Error>".to_vec()),
                            },
                            ("DELETE", Some(k)) => {
                                s.remove(&k);
                                (204, Vec::new())
                            }
                            ("GET", None) => {
                                let prefix = query
                                    .split('&')
                                    .find_map(|p| p.strip_prefix("prefix="))
                                    .unwrap_or_default()
                                    .replace("%2F", "/");
                                let mut xml = String::from(
                                    "<ListBucketResult><IsTruncated>false</IsTruncated>",
                                );
                                for (k, v) in s.iter().filter(|(k, _)| k.starts_with(&prefix)) {
                                    xml.push_str(&format!(
                                        "<Contents><Key>{k}</Key><Size>{}</Size></Contents>",
                                        v.len()
                                    ));
                                }
                                xml.push_str("</ListBucketResult>");
                                (200, xml.into_bytes())
                            }
                            _ => (400, Vec::new()),
                        }
                    };
                    let head = format!(
                        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n",
                        reply.len()
                    );
                    if stream.write_all(head.as_bytes()).is_err()
                        || stream.write_all(&reply).is_err()
                    {
                        return;
                    }
                }
            });
        }
    });
    (format!("http://{addr}"), store)
}

fn client() -> (S3Client, Option<Store>) {
    let real = std::env::var("SE_TEST_S3_ENDPOINT").ok();
    let (endpoint, store, access, secret) = match real {
        Some(e) => (
            e,
            None,
            std::env::var("SE_TEST_S3_ACCESS_KEY").unwrap(),
            std::env::var("SE_TEST_S3_SECRET_KEY").unwrap(),
        ),
        None => {
            let (e, s) = fake_s3();
            (e, Some(s), "cle".into(), "secret".into())
        }
    };
    let bucket = format!("se-test-{}", std::process::id());
    let config = S3Config::from_lookup(|k| match k {
        "SE_S3_ENDPOINT" => Some(endpoint.clone()),
        "SE_S3_BUCKET" => Some(bucket.clone()),
        "SE_S3_ACCESS_KEY" => Some(access.clone()),
        "SE_S3_SECRET_KEY" => Some(secret.clone()),
        "SE_S3_PREFIX" => Some("tests".into()),
        _ => None,
    })
    .unwrap()
    .unwrap();
    println!("S3 : {} (bucket {bucket})", config.endpoint);
    (S3Client::new(config), store)
}

#[test]
fn backup_upload_list_retention_restore() {
    let (s3, store) = client();
    s3.ensure_bucket().unwrap();
    // Deuxième création : idempotente.
    s3.ensure_bucket().unwrap();

    let root = std::env::temp_dir().join(format!("se_deploy_s3_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let save = root.join("save");
    std::fs::create_dir_all(&save).unwrap();
    std::fs::write(
        save.join("world.sescene"),
        "{\"version\":1,\"entities\":[]}",
    )
    .unwrap();
    let mut opts = BackupOptions::new(&save, "Arène test");
    opts.keep = 2;

    let mut keys = Vec::new();
    for _ in 0..3 {
        let report = run_backup(&opts, Some(&s3)).unwrap();
        println!("{}", report.summary());
        keys.push(report.uploaded_key.clone().unwrap());
        // Une archive par seconde au plus (nom horodaté à la seconde).
        std::thread::sleep(std::time::Duration::from_millis(1100));
    }
    assert!(
        keys[0].starts_with("tests/ar-ne-test/backup-"),
        "{}",
        keys[0]
    );

    let all = list_backups(&opts, Some(&s3)).unwrap();
    let remote: Vec<_> = all.iter().filter(|b| b.location == "s3").collect();
    let local: Vec<_> = all.iter().filter(|b| b.location == "local").collect();
    assert_eq!(remote.len(), 2, "rétention distante : {all:?}");
    assert_eq!(local.len(), 2, "rétention locale : {all:?}");
    assert_eq!(remote[1].path, keys[2]);
    assert!(
        !remote.iter().any(|b| b.path == keys[0]),
        "la plus ancienne est supprimée"
    );

    // Relecture : l'archive téléchargée contient le monde.
    let data = s3.get_object(&keys[2]).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).unwrap();
    let mut world = String::new();
    zip.by_name("save/world.sescene")
        .unwrap()
        .read_to_string(&mut world)
        .unwrap();
    assert!(world.contains("entities"));
    if let Some(store) = store {
        assert_eq!(store.lock().unwrap().len(), 2);
    }

    // Erreur lisible : mauvaise clé secrète (faux serveur : pas d'en-tête → 403 aussi).
    let mut bad = s3.config().clone();
    bad.secret_key = "mauvaise".into();
    if std::env::var("SE_TEST_S3_ENDPOINT").is_ok() {
        let err = S3Client::new(bad).put_object("x", b"x").unwrap_err();
        let text = err.to_string();
        assert!(matches!(err, DeployError::S3 { .. }), "{text}");
        assert!(text.contains("SE_S3_SECRET_KEY"), "{text}");
        println!("erreur attendue : {text}");
    }
    for b in remote {
        s3.delete_object(&b.path).unwrap();
    }
    let _ = std::fs::remove_dir_all(&root);
}
