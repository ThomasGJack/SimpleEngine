//! Sous Windows : icône, manifeste (pas de demande d'administrateur, DPI par écran) et
//! propriétés du binaire (« SimpleGames », « SimpleEngine Setup », version).

fn main() {
    println!("cargo:rerun-if-changed=windows/setup.rc.in");
    println!("cargo:rerun-if-changed=windows/setup.ico");
    println!("cargo:rerun-if-changed=windows/setup.manifest");
    #[cfg(windows)]
    windows_resources();
}

#[cfg(windows)]
fn windows_resources() {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let nums: Vec<u32> = version
        .split(['.', '-'])
        .take(3)
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    let (a, b, c) = (
        nums.first().copied().unwrap_or(0),
        nums.get(1).copied().unwrap_or(0),
        nums.get(2).copied().unwrap_or(0),
    );
    let template = match std::fs::read_to_string("windows/setup.rc.in") {
        Ok(t) => t,
        Err(e) => {
            println!("cargo:warning=windows/setup.rc.in illisible : {e}");
            return;
        }
    };
    let rc = template
        .replace("@VERSION@", &version)
        .replace("@V1@", &a.to_string())
        .replace("@V2@", &b.to_string())
        .replace("@V3@", &c.to_string());
    let Ok(out) = std::env::var("OUT_DIR") else {
        return;
    };
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let rc = rc.replace("@DIR@", &manifest_dir.replace('\\', "/"));
    let path = std::path::Path::new(&out).join("setup.rc");
    if std::fs::write(&path, rc).is_ok() {
        let _ = embed_resource::compile(&path, embed_resource::NONE);
    }
}
