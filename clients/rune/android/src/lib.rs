//! The Android entry: Rune's `dev.rune.RuneView` loads this library and
//! `JNI_OnLoad` (from `rune::android_main!`) runs the phone app. Everything
//! the app does is `phux_rune::handset`.
#[cfg(target_os = "android")]
phux_rune::mobile::rune::android_main!(phux_rune::handset::run);
