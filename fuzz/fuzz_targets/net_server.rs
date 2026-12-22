//! Ce que le serveur lit chez un client : messages fiables, entrées, voix, état de véhicule.
#![no_main]

use libfuzzer_sys::fuzz_target;
use se_net::protocol::{ClientMessage, InputFrame, decode_json, encode_json};

fuzz_target!(|data: &[u8]| {
    let Some((kind, rest)) = data.split_first() else {
        return;
    };
    match kind % 4 {
        0 => {
            if let Ok(message) = decode_json::<ClientMessage>(rest, "message") {
                // Ce qui a été lu se réécrit et se relit.
                // (Une visée hors de portée d'un f32 devient infinie : le combat la refuse.)
                if let ClientMessage::Fire { aim, .. } = &message
                    && !aim.iter().all(|v| v.is_finite())
                {
                    return;
                }
                let back = encode_json(&message);
                assert!(decode_json::<ClientMessage>(&back, "message").is_ok());
            }
        }
        1 => {
            if let Ok(frame) = InputFrame::decode(rest) {
                assert_eq!(InputFrame::decode(&frame.encode()).ok(), Some(frame));
            }
        }
        2 => {
            if let Ok(frame) = se_voice::frame::UpFrame::decode(rest) {
                if let Ok(mut voice) = se_voice::VoiceDecoder::new() {
                    let _ = voice.decode(&frame.audio);
                }
            }
        }
        _ => {
            let _ = se_vehicle::VehicleState::decode(rest);
        }
    }
});
