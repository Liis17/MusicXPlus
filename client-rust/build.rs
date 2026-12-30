fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    println!("cargo:rerun-if-changed=musicx.rc");
    println!("cargo:rerun-if-changed=musicx.ico");
    embed_resource::compile("musicx.rc", embed_resource::NONE)
        .manifest_required()
        .expect("Failed to embed MusicX+ icon");
}
