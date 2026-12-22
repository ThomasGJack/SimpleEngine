//! Ce que le client lit chez un serveur : instantanés (les trois formats), lots compressés,
//! correctifs de composants, voix.
#![no_main]

use std::cell::RefCell;

use libfuzzer_sys::fuzz_target;
use se_net::PacketCodec;
use se_net::patch::{apply_merge_patch, compose, merge_diff};
use se_net::protocol::{ServerMessage, Snapshot, decode_json};

thread_local! {
    static CODEC: RefCell<PacketCodec> = RefCell::new(PacketCodec::new());
}

fuzz_target!(|data: &[u8]| {
    let Some((kind, rest)) = data.split_first() else {
        return;
    };
    match kind % 5 {
        0 => {
            if let Ok(snapshot) = Snapshot::decode(rest) {
                assert!(snapshot.entities.len() <= rest.len() * 8);
            }
        }
        1 => CODEC.with_borrow_mut(|codec| {
            if let Ok(bytes) = codec.unpack_unreliable(rest) {
                let _ = Snapshot::decode(&bytes);
            }
        }),
        2 => CODEC.with_borrow_mut(|codec| {
            for message in codec.unpack_reliable(rest).unwrap_or_default() {
                let _ = decode_json::<ServerMessage>(&message, "message serveur");
            }
        }),
        3 => {
            let mut parts = rest
                .split(|b| *b == b'\n')
                .filter_map(|l| serde_json::from_slice::<serde_json::Value>(l).ok());
            if let (Some(old), Some(new)) = (parts.next(), parts.next()) {
                if let Some(patch) = merge_diff(&old, &new) {
                    let mut target = old.clone();
                    apply_merge_patch(&mut target, &patch);
                    assert_eq!(target, new, "correctif inexact");
                }
                let _ = compose(&old, &new);
            }
        }
        _ => {
            if let Ok(frame) = se_voice::frame::DownFrame::decode(rest) {
                if let Ok(mut voice) = se_voice::VoiceDecoder::new() {
                    let _ = voice.decode(&frame.audio);
                }
            }
        }
    }
});
