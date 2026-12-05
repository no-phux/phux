use super::super::load_plugin_manifest;
use super::*;

pub(super) fn package(root: &Path, name: &str) -> PathBuf {
    let directory = root.join(name);
    std::fs::create_dir_all(&directory).expect("package");
    std::fs::write(
        directory.join("phux-plugin.toml"),
        format!(
            "id = 'test.{name}'\nname = '{name}'\nversion = '0.1.0'\nmin_phux_version = '0.0.2'\n"
        ),
    )
    .expect("manifest");
    directory.canonicalize().expect("canonical package")
}

#[test]
#[cfg(unix)]
fn atomic_pointer_swap_after_read_never_pairs_bytes_with_another_root() {
    use std::os::unix::fs::symlink;
    for directory_pointer in [false, true] {
        let temp = tempfile::tempdir().expect("fixture");
        let a = package(temp.path(), "a");
        let b = package(temp.path(), "b");
        let pointer = temp.path().join("current");
        let replacement = temp.path().join("next");
        if directory_pointer {
            symlink(&a, &pointer).expect("package pointer A");
            symlink(&b, &replacement).expect("package pointer B");
        } else {
            symlink(a.join("phux-plugin.toml"), &pointer).expect("manifest pointer A");
            symlink(b.join("phux-plugin.toml"), &replacement).expect("manifest pointer B");
        }
        let swap = pointer.clone();
        AFTER_MANIFEST_READ.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(move || {
                std::fs::rename(replacement, swap)
                    .expect("atomic pointer switch at old race boundary");
            }));
        });
        let manifest = load_plugin_manifest(&pointer).expect("fixed source remains readable");
        assert_eq!(manifest.id, "test.a");
        assert_eq!(
            manifest.plugin_root, a,
            "bytes from A must not be paired with root B"
        );
        assert_eq!(manifest.manifest_path, a.join("phux-plugin.toml"));
        assert_eq!(
            pointer.canonicalize().expect("pointer now B"),
            if directory_pointer {
                b
            } else {
                b.join("phux-plugin.toml")
            }
        );
    }
}
