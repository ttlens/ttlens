//! Embeds the application icon and version information in `hoptrace.exe` on Windows.

use std::path::Path;

fn main() {
    // Only Windows executables carry resources; skip on every other target (and when
    // cross-compiling from another OS).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    // The icon lives in the repository's top-level `assets` folder. A crate packaged for
    // crates.io does not contain it, so build without an icon rather than fail there.
    let icon = Path::new("../../assets/hoptrace.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    if !icon.exists() {
        println!("cargo:warning=assets/hoptrace.ico not found; building without an icon");
        return;
    }

    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(&icon.to_string_lossy());
    // Product name, description and version are taken from Cargo.toml; set the rest here.
    resource.set("ProductName", "hoptrace");
    resource.set(
        "FileDescription",
        "hoptrace - traceroute and ping in one view",
    );
    resource.set("OriginalFilename", "hoptrace.exe");
    if let Err(error) = resource.compile() {
        // A missing resource compiler should not make the whole build fail.
        println!("cargo:warning=could not embed the icon: {error}");
    }
}
