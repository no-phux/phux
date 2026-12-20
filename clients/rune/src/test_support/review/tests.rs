//! Header-only fixtures qualify the packager and the matrix, never an image
//! decoder, a renderer or a visual judgment.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::inventory::{self, FAMILIES, Inventory, g};
use super::motion::{self, stage_of};
use super::package::{collect_cases, produce};

const SUBJECT: &str = "inbox/phone-question-dark-320x568-1x.png";

struct Fixture {
    dir: tempfile::TempDir,
    tree: Value,
}

impl Fixture {
    /// One subject frame; most tests break it and package only it.
    fn new() -> Self {
        let fixture = Self {
            dir: tempfile::TempDir::new().expect("a scratch review directory"),
            tree: json!({
                "schema": 1, "projection": "ordered geometry and accessibility",
                "viewport": [320, 568], "scale": 1, "pixels": [320, 568],
                "scenario": "exporter-owned scenario", "theme": "exporter-owned theme",
                "elements": [{"path": "same", "text": "first"}, {"path": "same", "text": "second"}],
                "accessibility": {},
            }),
        };
        fixture.frame(SUBJECT, fixture.tree.clone());
        fixture
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    /// A 320×568 header-only PNG beside `tree`.
    fn frame(&self, relative: &str, tree: Value) -> PathBuf {
        self.frame_sized(relative, tree, [320, 568])
    }

    /// A header-only PNG (placeholder CRC, no IDAT or IEND) `pixels` big
    /// beside `tree`, and the motion timing a motion stem needs.
    fn frame_sized(&self, relative: &str, mut tree: Value, pixels: [u32; 2]) -> PathBuf {
        let path = self.root().join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend(pixels[0].to_be_bytes());
        png.extend(pixels[1].to_be_bytes());
        png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
        std::fs::write(&path, png).unwrap();
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        if let Some((stage, frame)) = stage_of(&stem) {
            let scenario = &stem[..stem.len() - stage.len() - 1];
            tree["scenario"] = json!(scenario);
            let timing = json!({
                "schema": 1, "scenario": scenario, "stage": stage,
                "frame": frame, "elapsed_ms": f64::from(frame) * 1000.0 / 60.0,
            });
            std::fs::write(path.with_extension("motion.json"), timing.to_string()).unwrap();
        }
        std::fs::write(path.with_extension("json"), tree.to_string()).unwrap();
        path
    }

    fn populate(&self, cases: &Inventory) {
        for (relative, &(w, h, s)) in cases {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "pixel sizes"
            )]
            let pixels = [(w * s).round() as u32, (h * s).round() as u32];
            let mut tree = self.tree.clone();
            tree["viewport"] = json!([w, h]);
            tree["scale"] = json!(s);
            tree["pixels"] = json!(pixels);
            self.frame_sized(relative, tree, pixels);
        }
    }

    fn with(&self, key: &str, value: Value) -> Value {
        let mut tree = self.tree.clone();
        tree[key] = value;
        tree
    }

    fn produce(&self, cases: &Inventory) -> Result<Value, String> {
        let source = json!({"sourceRevision": "a".repeat(40), "currentRunePin": "b".repeat(40), "dirty": true});
        produce(self.root(), cases, source)
    }

    /// Package against the subject alone.
    fn produce_subject(&self) -> Result<Value, String> {
        self.produce(&Inventory::from([(SUBJECT.to_owned(), g(320, 568, 1))]))
    }
}

fn fails(result: Result<Value, String>, expected: &str) {
    let error = result.expect_err(expected);
    assert!(error.contains(expected), "{error}");
}

pub(super) const FAMILY_COUNTS: [usize; 6] = [426, 633, 3010, 120, 1, 78];

pub(super) fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap();
    name.strip_suffix(".png").unwrap()
}

#[test]
fn the_full_matrix_packages_every_family_with_hashes_and_honest_status() {
    let fixture = Fixture::new();
    let required = inventory::required();
    fixture.populate(&required);
    // A family the galleries paint but the review never packages.
    std::fs::create_dir_all(fixture.root().join("gallery")).unwrap();
    std::fs::write(
        fixture.root().join("gallery/unpackaged.png"),
        "not a reviewed frame",
    )
    .unwrap();
    let manifest = fixture.produce(&required).unwrap();
    let cases = manifest["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 4268);
    let per_family =
        FAMILIES.map(|family| cases.iter().filter(|case| case["family"] == family).count());
    assert_eq!(per_family, FAMILY_COUNTS);
    let case = cases.iter().find(|case| case["png"] == SUBJECT).unwrap();
    assert_eq!(case["physical"], json!([320, 568]));
    assert_eq!(case["scenario"], "exporter-owned scenario");
    assert_eq!(case["theme"], "exporter-owned theme");
    assert_eq!(case["exporter"], "phone_inbox_visual_review_frames");
    assert_eq!(case["treeSha256"].as_str().unwrap().len(), 64);
    assert_eq!(manifest["reviewStatus"], "NOT REVIEWED");
    assert_eq!(manifest["dirty"], true);
    assert!(
        manifest["limits"]
            .as_str()
            .unwrap()
            .contains("no image decoding")
    );
    let judgments = std::fs::read_to_string(fixture.root().join("judgments.md")).unwrap();
    for line in [
        "Selected UX category",
        "Independent fresh-context reviewer",
        "8. Accessibility and contrast",
    ] {
        assert!(
            judgments.starts_with("NOT REVIEWED") && judgments.contains(line),
            "{line}"
        );
    }
    let mut timed = 0;
    for case in cases.iter().filter(|case| case.get("motion").is_some()) {
        assert_eq!(case["motionSha256"].as_str().unwrap().len(), 64, "{case}");
        timed += 1;
    }
    assert_eq!(
        timed,
        required
            .keys()
            .filter(|p| p.starts_with("navigation/"))
            .filter(|p| motion::frames(stem(p)).is_some())
            .count()
    );
    // Taking away a selected flow's case, or a whole family, is incomplete.
    for gone in [
        "inbox/acp-form-native-small-long-ax5-dark-final-action-320x340-2x.png",
        "inbox/acp-ask-owner-native-small-dark-b-open-320x340-2x.png",
    ] {
        std::fs::remove_file(fixture.root().join(gone)).unwrap();
        let error = collect_cases(fixture.root(), &required).unwrap_err();
        assert!(
            error.starts_with("missing required cases: ") && error.contains(gone),
            "{error}"
        );
    }
}

#[test]
fn one_case_per_family_is_not_complete_and_writes_nothing() {
    let fixture = Fixture::new();
    let required = inventory::required();
    let mut representatives = Inventory::new();
    for family in FAMILIES {
        let (path, geometry) = required
            .iter()
            .find(|(path, _)| path.starts_with(&format!("{family}/")))
            .unwrap();
        representatives.insert(path.clone(), *geometry);
    }
    fixture.populate(&representatives);
    let error = fixture.produce(&required).unwrap_err();
    assert!(error.contains("missing required cases: inbox/"), "{error}");
    assert!(error.contains("navigation/folded-dark-320.png"));
    assert!(error.contains("navigation/menu-folded-dark-320.png"));
    assert!(error.contains("navigation/actions-light-393.png"));
    assert!(error.contains("navigation/loading-dark-768.png"));
    assert!(error.contains("navigation/crowded-sessions-320.png"));
    assert!(!fixture.root().join("manifest.json").exists());
}

/// Each selected matrix keeps its size and its exporter.
#[test]
fn a_frame_must_match_its_projection() {
    let fixture = Fixture::new();
    let tree_path = fixture.root().join(SUBJECT).with_extension("json");
    for (key, value, error) in [
        ("pixels", json!([21, 40]), "pixel dimensions differ"),
        ("viewport", json!([160, 284]), "viewport × scale differs"),
        (
            "viewport",
            json!([320.501, 568]),
            "viewport × scale differs",
        ),
        ("elements", json!({}), "elements must be an ordered array"),
        ("elements", json!([]), "must have elements"),
        ("scale", json!(0), "scale must be positive"),
        ("scale", json!(-1), "scale must be positive"),
        ("scale", json!(true), "scale must be positive"),
        ("schema", json!(true), "unknown projection schema"),
    ] {
        fixture.frame(SUBJECT, fixture.with(key, value));
        fails(fixture.produce_subject(), error);
    }
    for key in ["scenario", "theme"] {
        for value in [Value::Null, json!(""), json!("   "), json!(1)] {
            fixture.frame(SUBJECT, fixture.with(key, value));
            fails(fixture.produce_subject(), &format!("exporter {key}"));
        }
    }
    fixture.frame(
        "inbox/rounding.png",
        fixture.with("viewport", json!([320.5, 568])),
    );
    fixture.frame(SUBJECT, fixture.tree.clone());
    collect_cases(fixture.root(), &Inventory::new()).unwrap();
    std::fs::remove_file(&tree_path).unwrap();
    fails(fixture.produce_subject(), "missing matching tree");
    fixture.frame(SUBJECT, fixture.tree.clone());
    std::fs::write(fixture.root().join(SUBJECT), "not a png").unwrap();
    fails(fixture.produce_subject(), "truncated PNG");
}

#[test]
fn a_required_case_keeps_its_maintained_geometry() {
    let fixture = Fixture::new();
    // Internally consistent, but not the maintained 320×568 at 1×.
    let mut tree = fixture.with("viewport", json!([160, 284]));
    tree["scale"] = json!(2);
    fixture.frame(SUBJECT, tree);
    fails(
        fixture.produce_subject(),
        "geometry differs from maintained",
    );
}

#[test]
fn ordered_duplicates_survive_and_a_bundle_is_never_overwritten() {
    let fixture = Fixture::new();
    let manifest = fixture.produce_subject().unwrap();
    assert_eq!(manifest["cases"][0]["elementCount"], 2);
    let manifest_path = fixture.root().join("manifest.json");
    let before = std::fs::read(&manifest_path).unwrap();
    fails(fixture.produce_subject(), "refusing to overwrite");
    assert_eq!(std::fs::read(&manifest_path).unwrap(), before);
}

#[test]
fn the_page_escapes_captions_and_encodes_relative_urls() {
    let fixture = Fixture::new();
    let mut tree = fixture.with("scenario", json!("<script>alert(\"scenario\")</script>"));
    tree["theme"] = json!("light & \"theme\"");
    fixture.frame("inbox/space & <tag> \"quote\" #?.png", tree);
    fixture.produce_subject().unwrap();
    let page = std::fs::read_to_string(fixture.root().join("index.html")).unwrap();
    assert!(page.contains("space &amp; &lt;tag&gt;"));
    assert!(page.contains("inbox/space%20%26%20%3Ctag%3E%20%22quote%22%20%23%3F.png"));
    assert!(page.contains("&lt;script&gt;") && page.contains("light &amp; &quot;theme&quot;"));
    assert!(!page.contains("<tag>") && !page.contains("<script>") && !page.contains("https://"));
    assert!(!page.contains(&fixture.root().display().to_string()));
}

#[cfg(unix)]
#[test]
fn a_symlink_escape_is_never_read() {
    let fixture = Fixture::new();
    let outside = tempfile::TempDir::new().unwrap();
    let png = fixture.root().join(SUBJECT);
    std::fs::remove_file(&png).unwrap();
    std::os::unix::fs::symlink(outside.path().join("private.png"), &png).unwrap();
    assert!(fixture.produce_subject().is_err());
}

#[test]
fn motion_timing_is_bound_to_its_case_frame_and_clock() {
    let fixture = Fixture::new();
    let (relative, geometry) = motion::pane().into_iter().next().unwrap();
    let cases = Inventory::from([(relative.clone(), geometry)]);
    fixture.populate(&cases);
    let path = fixture.root().join(&relative).with_extension("motion.json");
    let original: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    std::fs::remove_file(&path).unwrap();
    fails(fixture.produce(&cases), "missing motion timing");
    std::fs::write(&path, "[]").unwrap();
    fails(fixture.produce(&cases), "motion must be an object");
    for (key, value, error) in [
        ("schema", json!(true), "wrong motion case"),
        ("scenario", json!("another case"), "wrong motion case"),
        ("stage", json!("unknown"), "unknown motion stage"),
        ("stage", json!([]), "unknown motion stage"),
        ("frame", json!(999), "wrong motion frame"),
        ("elapsed_ms", json!(999), "wrong motion clock"),
    ] {
        let mut timing = original.clone();
        timing[key] = value;
        std::fs::write(&path, timing.to_string()).unwrap();
        fails(fixture.produce(&cases), error);
    }
    std::fs::write(&path, original.to_string()).unwrap();
    let manifest = fixture.produce(&cases).unwrap();
    let case = manifest["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["png"] == relative.as_str())
        .unwrap();
    assert_eq!(case["motion"], relative.replace(".png", ".motion.json"));
}

#[test]
fn source_metadata_describes_this_checkout() {
    let source = super::package::source_metadata(&super::snap::checkout()).unwrap();
    assert_eq!(source["sourceRevision"].as_str().unwrap().len(), 40);
    assert_eq!(source["currentRunePin"].as_str().unwrap().len(), 40);
    assert_eq!(source["gitDiffHeadSha256"].as_str().unwrap().len(), 64);
    assert!(source["dirty"].is_boolean() && source["untrackedSourceFiles"].is_array());
    assert!(
        source["sourceQualification"]
            .as_str()
            .unwrap()
            .contains("not an exact")
    );
}
