//! provisoire
use wasm_bindgen::prelude::*;
unsafe extern "C" { fn __wasm_call_ctors(); }
#[wasm_bindgen] pub fn boot(){ unsafe{ __wasm_call_ctors() } let _ = client::keys::LABELS; }
