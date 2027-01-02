//! Sous Windows : logo SimpleEngine dans l'exécutable.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/branding/windows/simpleengine.rc");
    println!("cargo:rerun-if-changed=../../assets/branding/windows/simpleengine.ico");
    #[cfg(windows)]
    if let Err(e) = embed_resource::compile(
        "../../assets/branding/windows/simpleengine.rc",
        embed_resource::NONE,
    )
    .manifest_optional()
    {
        println!("cargo:warning=exécutable sans icône : {e}");
    }
}
