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
        // Resolve from the bridge manifest: the desktop root graph can omit
        // native bridge-only dependencies. Reuse the packaging notice renderer.
        let script = |name: &str| serde_json::to_string(&rune.join("scripts").join(name));
        let (renderer, reader) = (script("third-party.ts")?, script("notice-texts.ts")?);
        let line =
            "cargo metadata --locked --format-version 1 --filter-platform {} --manifest-path {}";
        let bridge = self.layout.ios.join("bridge/Cargo.toml");
        let command = cmd(line, &[&triple, &bridge]);
        let metadata = self.run("notice-metadata", 300, command, true)?;
        let path = self.out.join("notice-metadata.json");
        fs::write(&path, metadata)?;
        // Metadata unifies features with the desktop workspace. Only the
        // bridge tree knows which optional runtime dependencies iOS builds.
        let line = "cargo tree --locked --target {} --edges normal,build --prefix none \
                    --manifest-path {}";
        let tree = self.read("notice-tree", line, &[&triple, &bridge])?;
        let packages = self.out.join("notice-tree.txt");
        fs::write(&packages, tree)?;
        let script = format!(
            "
import {{ canonicalLicenses, noticeTexts, renderNotices, shippedCrates }} from {renderer};
import {{ engineNotice, identityNotices }} from {reader};
const lines = (await Bun.file(process.argv[2]).text()).trim().split('\\n');
const built = new Set(lines.map(line => line.split(' ', 2).join(' ')));
const key = c => `${{c.name}} v${{c.version}}`;
const crates = shippedCrates(await Bun.file(process.argv[1]).text()).filter(c => built.has(key(c)));
for (const c of crates) built.delete(key(c));
if (built.size) throw new Error(`missing iOS notices: ${{[...built].join(', ')}}`);
if (!crates.some(c => c.name === 'phux-rune-ios')) throw new Error('missing bridge notices');
if (!crates.some(c => c.name === 'phux-client-runtime')) throw new Error('missing client runtime');
for (const c of crates) {{
  if (['phux-rune', 'rune', 'session-view', 'opencode-kit', 'libghostty-vt-sys'].includes(c.name))
    throw new Error(`unexpected iOS dependency: ${{c.name}}`);
}}
const canonical = canonicalLicenses();
const read = c => noticeTexts(c, canonical);
process.stdout.write(renderNotices(crates, read, 'Phux') + identityNotices() + engineNotice());
"
        );
        let notices = self.run(
            "third-party-notices",
            300,
            cmd("bun -e {} {} {}", &[&script, &path, &packages]),
            true,
        )?;
        if notices.trim().is_empty() {
            bail!("empty third-party notices");
        }
        // The strip, the pen and the ink of Show Agent (Sources/ShowAgent*.swift).
        let kit = fs::read_to_string(self.layout.ios.join("ScrawlKit-LICENSE.txt"))?;
        let notices = format!("{notices}\nScrawlKit (github.com/kitlangton/scrawl)\n\n{kit}");
        fs::write(app.join("THIRD-PARTY-NOTICES.txt"), notices)?;
        Ok(fonts
            .iter()
            .filter_map(|font| Some(font.file_name()?.arg()))
            .collect())
    }
}
