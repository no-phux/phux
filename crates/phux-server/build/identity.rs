//! One build label for the CLI and its in-process server, including whoami.

pub(super) fn emit() {
    println!("cargo:rerun-if-env-changed=PHUX_BUILD_CHANNEL");
    println!("cargo:rerun-if-env-changed=PHUX_BUILD_SHA");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");

    let pkg = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| String::from("0.0.0"));
    let channel = std::env::var("PHUX_BUILD_CHANNEL").unwrap_or_default();
    let sha = std::env::var("PHUX_BUILD_SHA").unwrap_or_default();

    // phux_client_runtime::release::Build::label reads the same.
    let label = if matches!(channel.as_str(), "" | "stable") {
        println!("cargo:rustc-env=PHUX_BUILD_CHANNEL=stable");
        println!("cargo:rustc-env=PHUX_BUILD_SHA=");
        pkg
    } else if is_git_sha(&sha) {
        println!("cargo:rustc-env=PHUX_BUILD_CHANNEL={channel}");
        println!("cargo:rustc-env=PHUX_BUILD_SHA={sha}");
        format!("{pkg}+{channel}.{}", &sha[..7])
    } else {
        println!(
            "cargo::error=PHUX_BUILD_CHANNEL={channel} needs PHUX_BUILD_SHA, 40 lowercase hex digits"
        );
        return;
    };
    println!("cargo:rustc-env=PHUX_VERSION_LABEL={label}");
}

fn is_git_sha(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}
