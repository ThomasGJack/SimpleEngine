//! Import Aseprite : fichier `.aseprite` minimal écrit octet par octet selon la spécification
//! officielle (2 calques, 2 frames, 1 tag), puis relu par `import_aseprite`.

use se_pixel::{Rgba, import_aseprite};

fn word(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn dword(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn string(out: &mut Vec<u8>, s: &str) {
    word(out, s.len() as u16);
    out.extend_from_slice(s.as_bytes());
}
fn chunk(kind: u16, data: &[u8]) -> Vec<u8> {
    let mut c = Vec::new();
    dword(&mut c, data.len() as u32 + 6);
    word(&mut c, kind);
    c.extend_from_slice(data);
    c
}

fn layer(name: &str, visible: bool, opacity: u8) -> Vec<u8> {
    let mut d = Vec::new();
    word(&mut d, u16::from(visible)); // drapeaux
    word(&mut d, 0); // calque d'image
    word(&mut d, 0); // niveau
    word(&mut d, 0);
    word(&mut d, 0);
    word(&mut d, 0); // mode de fusion normal
    d.push(opacity);
    d.extend_from_slice(&[0; 3]);
    string(&mut d, name);
    chunk(0x2004, &d)
}

fn cel(layer: u16, x: i16, y: i16, w: u16, h: u16, color: [u8; 4]) -> Vec<u8> {
    let mut d = Vec::new();
    word(&mut d, layer);
    d.extend_from_slice(&x.to_le_bytes());
    d.extend_from_slice(&y.to_le_bytes());
    d.push(255);
    word(&mut d, 0); // cel brute
    d.extend_from_slice(&[0; 7]);
    word(&mut d, w);
    word(&mut d, h);
    for _ in 0..(w * h) {
        d.extend_from_slice(&color);
    }
    chunk(0x2005, &d)
}

fn tags() -> Vec<u8> {
    let mut d = Vec::new();
    word(&mut d, 1);
    d.extend_from_slice(&[0; 8]);
    word(&mut d, 0);
    word(&mut d, 1);
    d.push(0); // sens : avant
    word(&mut d, 0); // répétitions
    d.extend_from_slice(&[0; 6]);
    d.extend_from_slice(&[0, 0, 0]);
    d.push(0);
    string(&mut d, "marche");
    chunk(0x2018, &d)
}

fn frame(duration: u16, chunks: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = chunks.concat();
    let mut f = Vec::new();
    dword(&mut f, body.len() as u32 + 16);
    word(&mut f, 0xF1FA);
    word(&mut f, chunks.len() as u16);
    word(&mut f, duration);
    f.extend_from_slice(&[0; 2]);
    dword(&mut f, chunks.len() as u32);
    f.extend_from_slice(&body);
    f
}

fn file() -> Vec<u8> {
    let f0 = frame(
        120,
        &[
            layer("fond", true, 255),
            layer("dessus", false, 200),
            tags(),
            cel(0, 0, 0, 4, 4, [255, 0, 0, 255]),
            cel(1, 1, 1, 1, 1, [0, 255, 0, 255]),
        ],
    );
    let f1 = frame(80, &[cel(0, 2, 2, 2, 2, [0, 0, 255, 255])]);
    let mut header = Vec::new();
    let total = 128 + f0.len() + f1.len();
    dword(&mut header, total as u32);
    word(&mut header, 0xA5E0);
    word(&mut header, 2); // frames
    word(&mut header, 4);
    word(&mut header, 4);
    word(&mut header, 32); // RGBA
    dword(&mut header, 1);
    word(&mut header, 100);
    dword(&mut header, 0);
    dword(&mut header, 0);
    header.push(0);
    header.extend_from_slice(&[0; 3]);
    word(&mut header, 0);
    header.push(1);
    header.push(1);
    header.extend_from_slice(&[0; 8]);
    header.resize(128, 0);
    [header, f0, f1].concat()
}

#[test]
fn imports_layers_frames_durations_and_tags() {
    let doc = import_aseprite(&file(), "test.aseprite").unwrap();
    assert_eq!((doc.width(), doc.height()), (4, 4));
    assert_eq!(doc.layers.len(), 2);
    assert_eq!(doc.layers[0].name, "fond");
    assert!(!doc.layers[1].visible);
    assert_eq!(doc.layers[1].opacity, 200);
    assert_eq!(doc.frames.len(), 2);
    assert_eq!(doc.frames[0].duration_ms, 120);
    assert_eq!(doc.frames[1].duration_ms, 80);
    assert_eq!(doc.cel(0, 0).unwrap().get(3, 3), Some(Rgba::rgb(255, 0, 0)));
    assert_eq!(doc.cel(0, 1).unwrap().get(1, 1), Some(Rgba::rgb(0, 255, 0)));
    assert_eq!(
        doc.cel(1, 0).unwrap().get(0, 0),
        Some(Rgba::TRANSPARENT),
        "{:?}",
        doc.cel(1, 0).unwrap().pixels()
    );
    assert_eq!(doc.cel(1, 0).unwrap().get(3, 3), Some(Rgba::rgb(0, 0, 255)));
    assert_eq!(doc.clips.len(), 1);
    assert_eq!(doc.clips[0].name, "marche");
    assert_eq!((doc.clips[0].from, doc.clips[0].to), (0, 1));
}

#[test]
fn broken_file_gives_readable_error() {
    let err = import_aseprite(b"pas un fichier", "x.ase")
        .unwrap_err()
        .to_string();
    assert!(err.contains("x.ase") && err.contains("Aseprite"), "{err}");
}

/// Un fichier abîmé est refusé avec un message ou lu quand même, jamais fatal.
#[test]
fn a_damaged_file_never_stops_the_editor() {
    let good = file();
    let mut state = 0x5E_A5E_u64;
    let mut next = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    let mut accepted = 0;
    for _ in 0..20_000 {
        let mut bytes = good.clone();
        for _ in 0..=next(3) {
            let at = next(bytes.len());
            match next(4) {
                0 => bytes[at] = [0, 1, 0x7F, 0x80, 0xFF][next(5)],
                1 => bytes[at] ^= 1 << next(8),
                2 => bytes.truncate(at.max(1)),
                _ => {
                    let end = (at + next(4) + 1).min(bytes.len());
                    bytes[at..end].fill(0xFF);
                }
            }
        }
        let start = std::time::Instant::now();
        accepted += usize::from(import_aseprite(&bytes, "abime.aseprite").is_ok());
        assert!(start.elapsed().as_secs() < 3, "trop long : {bytes:?}");
    }
    assert!(accepted > 100, "{accepted} acceptés");
}
