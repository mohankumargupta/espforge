//! Hostile-input properties for archive extraction.
//!
//! `extract_archive` handles bytes from the network. Any byte string must
//! return `Ok` or an error, never panic; any entry it accepts must stay inside
//! the destination directory.

use std::path::Path;

use espforge_pkg::fetch::extract_archive;
use proptest::prelude::*;

fn assert_extracted_inside(dest: &Path) {
    let root = std::fs::canonicalize(dest).expect("destination exists");
    let mut pending = vec![dest.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("read extracted dir") {
            let path = entry.expect("read entry").path();
            let metadata = std::fs::symlink_metadata(&path).expect("read metadata");
            assert!(
                !metadata.file_type().is_symlink(),
                "no symlink may survive extraction: {}",
                path.display()
            );
            let canonical = std::fs::canonicalize(&path).expect("canonicalize extracted path");
            assert!(
                canonical.starts_with(&root),
                "{} escaped {}",
                canonical.display(),
                root.display()
            );
            if metadata.is_dir() {
                pending.push(path);
            }
        }
    }
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic_and_stay_contained(bytes in any::<Vec<u8>>()) {
        let dir = tempfile::tempdir().expect("temp dir");
        match extract_archive(&bytes, dir.path()) {
            Ok(()) => assert_extracted_inside(dir.path()),
            Err(message) => prop_assert!(!message.to_string().is_empty()),
        }
    }

    #[test]
    fn hostile_entry_names_never_escape_the_destination(
        name in any::<String>(),
        payload in prop::collection::vec(any::<u8>(), 0..64),
        gzip in any::<bool>(),
    ) {
        let mut header = tar::Header::new_gnu();
        header.set_size(payload.len() as u64);
        header.set_mode(0o644);
        header.set_entry_type(tar::EntryType::Regular);
        let path_bytes = name.as_bytes();
        let copy = path_bytes.len().min(100);
        header.as_mut_bytes()[..copy].copy_from_slice(&path_bytes[..copy]);
        header.set_cksum();

        let mut raw = Vec::new();
        raw.extend_from_slice(header.as_bytes());
        raw.extend_from_slice(&payload);
        raw.resize(raw.len().div_ceil(512) * 512, 0);
        raw.resize(raw.len() + 1024, 0);

        let bytes = if gzip {
            use flate2::write::GzEncoder;
            use std::io::Write;
            let mut encoder = GzEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(&raw).expect("gzip write");
            encoder.finish().expect("gzip finish")
        } else {
            raw
        };

        let dir = tempfile::tempdir().expect("temp dir");
        match extract_archive(&bytes, dir.path()) {
            Ok(()) => assert_extracted_inside(dir.path()),
            Err(message) => prop_assert!(!message.to_string().is_empty()),
        }
    }
}
