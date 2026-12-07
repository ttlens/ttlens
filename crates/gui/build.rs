//! Embeds the application icon and version information in `ttlens-gui.exe` on Windows.

use std::path::Path;

fn main() {
    // Only Windows executables carry resources; skip on every other target.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let icon = Path::new("../../assets/ttlens.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    if !icon.exists() {
        println!("cargo:warning=assets/ttlens.ico not found; building without an icon");
        return;
    }

    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(&icon.to_string_lossy());
    resource.set("ProductName", "ttlens");
    resource.set("FileDescription", "ttlens - network path diagnostics");
    resource.set("OriginalFilename", "ttlens-gui.exe");
    if let Err(error) = resource.compile() {
        println!("cargo:warning=could not embed the icon: {error}");
    }
}
