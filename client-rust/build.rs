fn main() {
    println!("cargo:rerun-if-changed=musicx.rc");
    println!("cargo:rerun-if-changed=musicx.ico");
    embed_resource::compile("musicx.rc", embed_resource::NONE)
        .manifest_required()
        .expect("Failed to embed MusicX+ icon");
}
