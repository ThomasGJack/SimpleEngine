//! Petit complément C de Luau pour le navigateur (`luau/wasm_rt.c`), et la bibliothèque C++.

fn main() {
    println!("cargo:rerun-if-changed=luau");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("wasm32") {
        return;
    }
    cc::Build::new()
        .file("luau/wasm_rt.c")
        .include("luau")
        .include("/usr/include/wasm32-wasi")
        .flag("-mexception-handling")
        .flag("-mllvm")
        .flag("-wasm-enable-sjlj")
        .compile("se_wasm_rt");
    println!("cargo:rustc-link-lib=static=c++");
    println!("cargo:rustc-link-lib=static=c++abi");
}
