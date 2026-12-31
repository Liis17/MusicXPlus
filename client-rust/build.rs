fn main() {
    // The VK keys for QR sign-in stay in a local file ignored by Git.
    println!("cargo:rerun-if-changed=.env");
    for line in std::fs::read_to_string(".env").unwrap_or_default().lines() {
        if line.starts_with("MUSICX_QR_CLIENT_") {
            println!("cargo:rustc-env={line}");
        }
    }
    // A release takes its version from the tag, other builds from Cargo.toml.
    println!("cargo:rerun-if-env-changed=MUSICX_VERSION");
    let version = std::env::var("MUSICX_VERSION")
        .or_else(|_| std::env::var("CARGO_PKG_VERSION"))
        .unwrap();
    println!("cargo:rustc-env=MUSICX_VERSION={version}");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    println!("cargo:rerun-if-changed=musicx.rc");
    println!("cargo:rerun-if-changed=musicx.ico");
    embed_resource::compile("musicx.rc", embed_resource::NONE)
        .manifest_required()
        .expect("Failed to embed MusicX+ icon");
}
