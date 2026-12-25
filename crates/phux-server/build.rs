#[path = "build/identity.rs"]
mod identity;

fn main() {
    identity::emit();
    web_bundle();
}

/// `PHUX_WEB_PKG` names a built `wasm-pack --target web` package (absolute,
/// or relative to the workspace root); the listener then serves the browser
/// client from it (`transport::web_page`). Unset, nothing is embedded and an
/// ordinary build never needs the wasm toolchain.
fn web_bundle() {
    println!("cargo::rustc-check-cfg=cfg(phux_web_bundle)");
    println!("cargo:rerun-if-env-changed=PHUX_WEB_PKG");
    let Some(pkg) = std::env::var_os("PHUX_WEB_PKG").filter(|value| !value.is_empty()) else {
        return;
    };
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default();
    let pkg = std::path::Path::new(&manifest).join("../..").join(pkg);
    for file in ["phux_web.js", "phux_web_bg.wasm"] {
        let path = pkg.join(file);
        if !path.is_file() {
            println!(
                "cargo::error=PHUX_WEB_PKG has no {}: build it with `cd clients/phux-web && wasm-pack build --target web --release --out-dir pkg`",
                path.display()
            );
            return;
        }
        println!("cargo:rerun-if-changed={}", path.display());
    }
    println!("cargo:rustc-env=PHUX_WEB_PKG_DIR={}", pkg.display());
    println!("cargo:rustc-cfg=phux_web_bundle");
}
