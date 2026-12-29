//! Licenses, fonts and the bridge manifest's third-party notices.

use std::fs;
use std::path::Path;

use anyhow::{Result, bail};

use super::super::run::{Arg, Host, cmd, copy_into, glob};
use super::Build;

impl<H: Host> Build<'_, H> {
    /// Licenses, fonts and the bridge's third-party notices; the font names.
    pub(crate) fn copy_resources(&mut self, app: &Path, triple: &str) -> Result<Vec<String>> {
        let (repo, rune) = (&self.layout.repo, &self.layout.rune);
        let fonts = glob(&rune.join("assets/fonts"), |name| {
            super::has_extension(name, "ttf")
        });
        if fonts.is_empty() {
            bail!("no bundled fonts");
        }
        let licenses = glob(&rune.join("assets/fonts"), |name| {
            name.ends_with("-OFL.txt")
        });
        // The view of Blood opens this one by its path.
        let marks = repo.join("packaging/blood-desktop/PhuxMarks.ttf");
        for source in [repo.join("LICENSE"), repo.join("NOTICE"), marks]
            .iter()
            .chain(&fonts)
            .chain(&licenses)
        {
            copy_into(source, app)?;
        }
        let settings = app.join("Settings.bundle");
        fs::create_dir_all(&settings)?;
        copy_into(
            &self.layout.ios.join("Settings.bundle/Root.plist"),
            &settings,
        )?;
        // Resolve from the bridge manifest: the desktop root graph can omit
        // native bridge-only dependencies. Reuse the packaging notice renderer.
        let script = |name: &str| serde_json::to_string(&rune.join("scripts").join(name));
        let (renderer, reader) = (script("third-party.ts")?, script("notice-texts.ts")?);
        let line =
            "cargo metadata --locked --format-version 1 --filter-platform {} --manifest-path {}";
        let bridge = self.layout.ios.join("bridge/Cargo.toml");
        let mut command = cmd(line, &[&triple, &bridge]);
        if !self.features.is_empty() {
            command.push("--features".into());
            command.push(self.features.clone());
        }
        let metadata = self.run("notice-metadata", 300, command, true)?;
        let path = self.out.join("notice-metadata.json");
        fs::write(&path, metadata)?;
        let script = format!(
            "
import {{ canonicalLicenses, renderNotices, shippedCrates }} from {renderer};
import {{ engineNotice, identityNotices, runeNoticeReader }} from {reader};
const crates = shippedCrates(await Bun.file(process.argv[1]).text());
if (!crates.some(c => c.name === 'phux-rune-ios')) throw new Error('missing bridge notices');
const read = runeNoticeReader(crates, canonicalLicenses());
process.stdout.write(renderNotices(crates, read, 'Phux') + identityNotices() + engineNotice());
"
        );
        let notices = self.run(
            "third-party-notices",
            300,
            cmd("bun -e {} {}", &[&script, &path]),
            true,
        )?;
        if notices.trim().is_empty() {
            bail!("empty third-party notices");
        }
        fs::write(app.join("THIRD-PARTY-NOTICES.txt"), notices)?;
        Ok(fonts
            .iter()
            .filter_map(|font| Some(font.file_name()?.arg()))
            .collect())
    }
}
