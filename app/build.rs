//! Embeds the icon, the version shown by Windows and the manifest in the executable.

fn main() {
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    println!("cargo:rerun-if-changed=windows/app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    // windres hands its arguments to a shell, which would drop plain quotes.
    let quote = if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") { "\\\"" } else { "\"" };
    let macros = [
        format!("VERSION_NUMBERS={},0", version.replace('.', ",")),
        format!("VERSION_TEXT={quote}{version}{quote}"),
    ];
    embed_resource::compile("windows/app.rc", &macros).manifest_required().unwrap();
}
