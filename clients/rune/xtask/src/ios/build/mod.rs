//! `ios build`, `ios package-ota`, `ios serve-ota` and `ios license-sources`:
//! the native iOS app's build and over-the-air delivery drivers.

mod app;
mod license_sources;
mod ota;
mod ota_documents;
mod run;
mod serve;
mod steps;
mod tailnet;

#[cfg(test)]
mod tests;

pub(crate) fn main(args: Vec<String>) -> anyhow::Result<u8> {
    app::main(args)
}

pub(crate) fn package_ota_main(args: Vec<String>) -> anyhow::Result<u8> {
    ota::main(args)
}

pub(crate) fn ota_documents_main(args: Vec<String>) -> anyhow::Result<u8> {
    ota_documents::main(args)
}

pub(crate) fn serve_ota_main(args: Vec<String>) -> anyhow::Result<u8> {
    serve::main(args)
}

pub(crate) fn license_sources_main(args: Vec<String>) -> anyhow::Result<u8> {
    license_sources::main(args)
}
