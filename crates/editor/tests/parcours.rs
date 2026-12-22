#![allow(clippy::unwrap_used)]
use editor::journey::Journey;
#[test]
fn dump() {
    let verbose = std::env::var("V").is_ok();
    for file in std::env::var("J").unwrap().split_whitespace() {
        let text = std::fs::read_to_string(file).unwrap();
        let dir = std::env::temp_dir().join(format!("se_p_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        match Journey::parse(&text).and_then(|j| j.play(&dir)) {
            Err(e) => println!("KO {file} {e}"),
            Ok((r, mut e)) => {
                println!(
                    "{} {file} {}/{} {:.1}s {}",
                    if r.ok { "ok" } else { "KO" },
                    r.done,
                    r.total,
                    r.seconds,
                    r.error.unwrap_or_default()
                );
                if verbose {
                    for w in e.widgets() {
                        println!(
                            "{:?} {:?} {:?} {} {:?} {:?}",
                            w.role, w.label, w.rect, w.enabled, w.on, w.value
                        );
                    }
                }
                let name = std::path::Path::new(file)
                    .file_stem()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                e.save_screenshot(std::path::Path::new(&format!("/tmp/shot_{name}.png")))
                    .unwrap();
            }
        }
    }
}
