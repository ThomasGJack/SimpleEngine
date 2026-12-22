//! Archives `.semod` quelconques : octets bruts, ou zip valide dont les noms et contenus
//! viennent du fuzzer (chemins qui sortent du dossier, manifestes tordus), et correctifs JSON.
#![no_main]

use std::io::Write as _;
use std::path::PathBuf;

use libfuzzer_sys::fuzz_target;
use se_mods::ModPackage;

fn work_dir() -> PathBuf {
    let base = if std::path::Path::new("/dev/shm").is_dir() {
        PathBuf::from("/dev/shm")
    } else {
        std::env::temp_dir()
    };
    base.join(format!("se_fuzz_semod_{}", std::process::id()))
}

fn zip_of(data: &[u8]) -> Vec<u8> {
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored);
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    // Entrées séparées par un octet 0 : manifeste, puis nom, contenu, nom, contenu…
    let mut parts = data.split(|b| *b == 0);
    if let Some(manifest) = parts.next() {
        let _ = writer.start_file("mod.toml", options);
        let _ = writer.write_all(manifest);
    }
    while let (Some(name), Some(content)) = (parts.next(), parts.next()) {
        let name = String::from_utf8_lossy(name);
        if writer.start_file(name.as_ref(), options).is_ok() {
            let _ = writer.write_all(content);
        }
    }
    writer.finish().map(std::io::Cursor::into_inner).unwrap_or_default()
}

fuzz_target!(|data: &[u8]| {
    let Some((kind, rest)) = data.split_first() else {
        return;
    };
    if kind % 3 == 2 {
        let mut parts = rest
            .split(|b| *b == b'\n')
            .filter_map(|l| serde_json::from_slice::<serde_json::Value>(l).ok());
        if let (Some(mut target), Some(ops)) = (parts.next(), parts.next()) {
            let _ = se_mods::json_patch(&mut target, &ops);
            se_mods::merge_patch(&mut target, &ops);
        }
        return;
    }
    let bytes = if kind % 3 == 0 { rest.to_vec() } else { zip_of(rest) };
    let dir = work_dir();
    let inside = dir.join("a/b/c");
    let archive = inside.join("x.semod");
    let _ = std::fs::create_dir_all(&inside);
    if std::fs::write(&archive, bytes).is_err() {
        return;
    }
    if let Ok(package) = ModPackage::open(&archive, &inside.join("cache")) {
        assert!(package.files().is_ok());
    }
    // Rien n'a été écrit hors du cache.
    let outside = std::fs::read_dir(&dir).map_or(0, Iterator::count)
        + std::fs::read_dir(dir.join("a")).map_or(0, Iterator::count)
        + std::fs::read_dir(dir.join("a/b")).map_or(0, Iterator::count);
    let extra = std::fs::read_dir(&inside).map_or(0, Iterator::count);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(outside == 3 && extra <= 2, "fichier extrait hors du cache");
});
