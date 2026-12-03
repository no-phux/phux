//! The review bundle: every packaged frame checked against its projection
//! and the maintained matrix, then `manifest.json`, `index.html` and a
//! `judgments.md` to fill in.
//!
//! PNG checking is header and geometry qualification, NOT decoding, CRC
//! validation, pixel-diff analysis, a subjective visual pass, or
//! native-device qualification.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::inventory::{FAMILIES, Geometry, Inventory, exporter_for, motion_frames};

pub(crate) const LIMITS: &str = "PNG headers and geometry checked; no image decoding or chunk CRC validation. \
Ordered elements retain duplicate paths and intentional overlaps. \
Offscreen renderer evidence does not prove native window chrome, safe-area \
integration, keyboard/IME, screen-reader behavior, touch, or real-device UX. \
Source metadata is observed at packaging time, not proof of exact build \
inputs; dirty worktrees are not claimed to match sourceRevision.";

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

type Checked<T> = Result<T, String>;

fn require(condition: bool, message: impl FnOnce() -> String) -> Checked<()> {
    if condition { Ok(()) } else { Err(message()) }
}

/// `path` relative to `root`; a symlink that escapes `root` is never read.
fn safe_relative(root: &Path, path: &Path) -> Checked<String> {
    let escape = || format!("{}: outside the review directory", path.display());
    let real = path.canonicalize().map_err(|_| escape())?;
    let real_root = root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))?;
    require(real.starts_with(real_root), escape)?;
    let relative = path.strip_prefix(root).map_err(|_| escape())?;
    Ok(relative.to_string_lossy().replace('\\', "/"))
}

pub(crate) fn digest(path: &Path) -> Checked<String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(hex(&Sha256::digest(bytes)))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        _ = write!(out, "{b:02x}");
        out
    })
}

fn read_json(path: &Path) -> Checked<Value> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The pixel size from a PNG's IHDR, after checking its header fields.
fn png_size(path: &Path) -> Checked<[u32; 2]> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let at = path.display();
    let header = bytes
        .get(..33)
        .ok_or_else(|| format!("{at}: truncated PNG header"))?;
    let word =
        |i: usize| u32::from_be_bytes([header[i], header[i + 1], header[i + 2], header[i + 3]]);
    require(
        &header[..8] == PNG_SIGNATURE && word(8) == 13 && &header[12..16] == b"IHDR",
        || format!("{at}: invalid PNG signature/IHDR"),
    )?;
    let (width, height) = (word(16), word(20));
    require(
        (1..1 << 31).contains(&width) && (1..1 << 31).contains(&height),
        || format!("{at}: invalid PNG dimensions"),
    )?;
    let (depth, color) = (header[24], header[25]);
    let depths: &[u8] = match color {
        0 => &[1, 2, 4, 8, 16],
        2 | 4 | 6 => &[8, 16],
        3 => &[1, 2, 4, 8],
        _ => &[],
    };
    require(depths.contains(&depth), || {
        format!("{at}: invalid PNG color/depth")
    })?;
    require(header[26] == 0 && header[27] == 0, || {
        format!("{at}: unsupported PNG coding")
    })?;
    require(header[28] <= 1, || format!("{at}: invalid PNG interlace"))?;
    Ok([width, height])
}

fn positive(value: Option<&Value>) -> Option<f64> {
    value?.as_f64().filter(|v| v.is_finite() && *v > 0.0)
}

/// Checks a frame's projection against its PNG.
fn validate_tree(tree: &Value, physical: [u32; 2], at: &str) -> Checked<()> {
    require(tree.is_object(), || format!("{at}: tree must be an object"))?;
    require(tree["schema"].as_u64() == Some(1), || {
        format!("{at}: unknown projection schema")
    })?;
    let projection = tree["projection"].as_str();
    require(projection.is_some(), || {
        format!("{at}: missing projection description")
    })?;
    require(projection.is_some_and(|p| !p.trim().is_empty()), || {
        format!("{at}: empty projection description")
    })?;
    require(tree["pixels"] == json!(physical), || {
        format!("{at}: PNG/tree pixel dimensions differ")
    })?;
    let viewport = tree["viewport"]
        .as_array()
        .ok_or_else(|| format!("{at}: viewport must be an array"))?;
    require(viewport.len() == 2, || {
        format!("{at}: viewport must have two dimensions")
    })?;
    let logical: Vec<f64> = viewport.iter().filter_map(|v| positive(Some(v))).collect();
    let [width, height] = logical[..] else {
        return Err(format!("{at}: viewport must be positive"));
    };
    let scale =
        positive(tree.get("scale")).ok_or_else(|| format!("{at}: scale must be positive"))?;
    require(
        (width * scale - f64::from(physical[0])).abs() <= 0.5
            && (height * scale - f64::from(physical[1])).abs() <= 0.5,
        || format!("{at}: viewport × scale differs from physical pixels"),
    )?;
    let elements = tree["elements"].as_array();
    require(elements.is_some(), || {
        format!("{at}: elements must be an ordered array")
    })?;
    let elements = elements.map(Vec::as_slice).unwrap_or_default();
    require(!elements.is_empty(), || {
        format!("{at}: even empty inbox UI must have elements")
    })?;
    require(elements.iter().all(Value::is_object), || {
        format!("{at}: invalid element record")
    })?;
    require(tree.get("accessibility").is_some(), || {
        format!("{at}: missing accessibility projection")
    })
}

fn label(tree: &Value, key: &str, at: &str) -> Checked<String> {
    let value = tree[key]
        .as_str()
        .ok_or_else(|| format!("{at}: missing exporter {key}"))?;
    require(!value.trim().is_empty(), || {
        format!("{at}: empty exporter {key}")
    })?;
    Ok(value.to_owned())
}

/// One packaged frame's record.
fn case_record(root: &Path, png: &Path) -> Checked<Value> {
    let relative = safe_relative(root, png)?;
    let family = relative.split('/').next().unwrap_or_default();
    require(FAMILIES.contains(&family), || {
        format!("{relative}: PNG outside a known family")
    })?;
    let tree_path = png.with_extension("json");
    require(tree_path.is_file(), || {
        format!("{relative}: missing matching tree")
    })?;
    let tree_relative = safe_relative(root, &tree_path)?;
    let physical = png_size(png)?;
    let tree = read_json(&tree_path)?;
    validate_tree(&tree, physical, &tree_path.display().to_string())?;
    let stem = png.file_stem().unwrap_or_default().to_string_lossy();
    let at = tree_path.display().to_string();
    let mut case = json!({
        "family": family, "png": relative, "tree": tree_relative,
        "exporter": exporter_for(family, &stem),
        "scenario": label(&tree, "scenario", &at)?,
        "theme": label(&tree, "theme", &at)?,
        "pngSha256": digest(png)?, "treeSha256": digest(&tree_path)?,
        "physical": physical, "logical": tree["viewport"], "scale": tree["scale"],
        "elementCount": tree["elements"].as_array().map_or(0, Vec::len),
    });
    if motion_frames(&stem).is_some() {
        let (path, sha) = motion_record(root, png, &stem, &tree)?;
        case["motion"] = json!(path);
        case["motionSha256"] = json!(sha);
    }
    Ok(case)
}

/// A motion frame's `.motion.json`: its stage, frame and clock match the stem.
fn motion_record(root: &Path, png: &Path, stem: &str, tree: &Value) -> Checked<(String, String)> {
    let frames = motion_frames(stem).unwrap_or_default();
    let path = png.with_extension("motion.json");
    let at = path.display();
    require(path.is_file(), || {
        format!("{}: missing motion timing", png.display())
    })?;
    let relative = safe_relative(root, &path)?;
    let motion = read_json(&path)?;
    require(motion.is_object(), || {
        format!("{at}: motion must be an object")
    })?;
    let stage = motion["stage"]
        .as_str()
        .and_then(|s| frames.iter().find(|(stage, _)| *stage == s));
    let &(stage, frame) = stage.ok_or_else(|| format!("{at}: unknown motion stage"))?;
    let scenario = motion["scenario"].as_str().unwrap_or_default();
    require(
        motion["schema"].as_u64() == Some(1)
            && motion["scenario"] == tree["scenario"]
            && stem == format!("{scenario}-{stage}"),
        || format!("{at}: wrong motion case"),
    )?;
    require(motion["frame"].as_u64() == Some(u64::from(frame)), || {
        format!("{at}: wrong motion frame")
    })?;
    let clock = f64::from(frame) * 1000.0 / 60.0;
    let elapsed = motion["elapsed_ms"].as_f64();
    require(elapsed.is_some_and(|ms| (ms - clock).abs() < 1e-8), || {
        format!("{at}: wrong motion clock")
    })?;
    Ok((relative, digest(&path)?))
}

/// A required case must keep its maintained logical size and scale.
pub(crate) fn validate_required_geometry(case: &Value, expected: Option<Geometry>) -> Checked<()> {
    let Some((width, height, scale)) = expected else {
        return Ok(());
    };
    let logical: Vec<Option<f64>> = case["logical"]
        .as_array()
        .map_or_else(Vec::new, |v| v.iter().map(Value::as_f64).collect());
    require(
        logical == [Some(width), Some(height)] && case["scale"].as_f64() == Some(scale),
        || {
            format!(
                "{}: geometry differs from maintained required case",
                case["png"].as_str().unwrap_or_default()
            )
        },
    )
}

fn pngs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
        if path.is_dir() && !path.is_symlink() {
            pngs(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "png") {
            out.push(path);
        }
    }
}

/// Every packaged family's frames, checked. Other families are painted
/// alongside but never packaged.
pub(crate) fn collect_cases(root: &Path, inventory: &Inventory) -> Checked<Vec<Value>> {
    let mut paths = Vec::new();
    for family in FAMILIES {
        pngs(&root.join(family), &mut paths);
    }
    paths.sort();
    let present: std::collections::BTreeSet<String> = paths
        .iter()
        .filter_map(|path| {
            Some(
                path.strip_prefix(root)
                    .ok()?
                    .to_string_lossy()
                    .replace('\\', "/"),
            )
        })
        .collect();
    let missing: Vec<&str> = inventory
        .keys()
        .filter(|case| !present.contains(*case))
        .map(String::as_str)
        .collect();
    require(missing.is_empty(), || {
        format!("missing required cases: {}", missing.join(", "))
    })?;
    let cases = paths
        .iter()
        .map(|png| case_record(root, png))
        .collect::<Checked<Vec<_>>>()?;
    for case in &cases {
        validate_required_geometry(
            case,
            case["png"]
                .as_str()
                .and_then(|png| inventory.get(png))
                .copied(),
        )?;
    }
    Ok(cases)
}

/// Writes the bundle into `root`, an absolute directory holding the frames,
/// with `source` describing the checkout; never overwrites one.
pub(crate) fn produce(root: &Path, inventory: &Inventory, source: Value) -> Checked<Value> {
    require(root.is_absolute(), || {
        "output path must be absolute".to_owned()
    })?;
    require(root.is_dir(), || {
        "output directory does not exist".to_owned()
    })?;
    let outputs = ["manifest.json", "index.html", "judgments.md"].map(|name| root.join(name));
    require(
        !outputs
            .iter()
            .any(|path| path.exists() || path.is_symlink()),
        || "refusing to overwrite an existing review bundle".to_owned(),
    )?;
    let cases = collect_cases(root, inventory)?;
    let page = super::page::gallery(&cases);
    let mut manifest = json!({ "schema": 1, "reviewStatus": "NOT REVIEWED", "limits": LIMITS });
    if let (Some(fields), Value::Object(source)) = (manifest.as_object_mut(), source) {
        fields.extend(source);
    }
    manifest["cases"] = Value::Array(cases);
    let json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())? + "\n";
    for (path, content) in outputs
        .iter()
        .zip([json.as_str(), &page, super::page::JUDGMENTS])
    {
        use std::io::Write as _;
        std::fs::File::create_new(path)
            .and_then(|mut file| file.write_all(content.as_bytes()))
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(manifest)
}

fn git(repo: &Path, args: &[&str]) -> Checked<Vec<u8>> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    require(output.status.success(), || {
        format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        )
    })?;
    Ok(output.stdout)
}

/// What the checkout looked like at packaging time; not an attestation of
/// the exact build inputs.
pub(crate) fn source_metadata(repo: &Path) -> Checked<Value> {
    let cargo =
        std::fs::read_to_string(repo.join("clients/rune/Cargo.toml")).map_err(|e| e.to_string())?;
    let manifest: toml::Table = cargo
        .parse()
        .map_err(|e| format!("clients/rune/Cargo.toml: {e}"))?;
    let pin = manifest["dependencies"]
        .get("rune")
        .and_then(|rune| rune.get("rev"))
        .and_then(toml::Value::as_str);
    let pin = pin.ok_or_else(|| "cannot find current Rune pin".to_owned())?;
    let untracked = git(
        repo,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            "clients/rune/src",
            "clients/rune/tests",
            "clients/rune/scripts",
        ],
    )?;
    let mut sources = Vec::new();
    for name in String::from_utf8_lossy(&untracked)
        .split('\0')
        .filter(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|ext| ext == "rs" || ext == "py" || ext == "sh")
        })
    {
        sources.push(json!({ "path": name, "sha256": digest(&repo.join(name))? }));
    }
    let diff = git(
        repo,
        &[
            "diff",
            "--binary",
            "--no-ext-diff",
            "--no-textconv",
            "HEAD",
            "--",
        ],
    )?;
    Ok(json!({
        "sourceRevision": String::from_utf8_lossy(&git(repo, &["rev-parse", "HEAD"])?).trim(),
        "currentRunePin": pin,
        "dirty": !git(repo, &["status", "--porcelain", "--untracked-files=all"])?.is_empty(),
        "gitDiffHeadSha256": hex(&Sha256::digest(diff)),
        "untrackedSourceFiles": sources,
        "sourceQualification": "Observed at packaging time; not an exact build-input attestation.",
    }))
}
