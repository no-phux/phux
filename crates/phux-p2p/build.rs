//! Links blood-p2p from the prefix that `bun tools/main.ts blood-p2p DIR` prints.

fn main() {
    println!("cargo:rerun-if-env-changed=PHUX_P2P_DIR");
    // Without it a check still works, and a link names the missing symbols.
    let Some(dir) = std::env::var_os("PHUX_P2P_DIR") else {
        println!("cargo:warning=PHUX_P2P_DIR is not set: run `bun tools/main.ts blood-p2p DIR`");
        return;
    };
    let dir = std::path::Path::new(&dir);
    let lib = dir.join("lib");
    println!(
        "cargo:rerun-if-changed={}",
        lib.join("libblood_p2p.a").display()
    );
    // The tests start the relay that lies beside the library.
    println!("cargo:rustc-env=PHUX_P2P_DIR={}", dir.display());
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=static=blood_p2p");
}
