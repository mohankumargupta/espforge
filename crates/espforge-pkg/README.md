# espforge-pkg

Host-side package management for driver manifests. Only `espforge driver`
commands call this crate. Normal `check`, `gen` and `build` runs stay offline
and read the lockfile and cache through `espforge-core`.

This crate owns the network and archive dependencies: `ureq`, `flate2`, `tar`
and `sha2`.

## Reading order

1. `src/lib.rs` — the package lifecycle in public function order:
   - `manifest_element` / `manifest_element_text` — load and validate one
     manifest, then extract its declared element.
   - `add` — copy or record a local manifest and update the lockfile.
   - `add_spec` — dispatch for a local path, HTTPS archive, pinned Git revision
     or registry entry.
   - `fetch_archive` and `fetch_git` — download, verify checksum, extract and
     find the manifest.
   - `install_cache` — move a validated package into the cache and record both
     hashes in the lock.
   - `update` — re-fetch an existing entry and update the lock.
   - `verify_cache` — check cached payloads against the lock.
   - `remove` — remove a lock entry and optionally prune its cache directory.
2. `src/fetch.rs` — the lower-level sources and safety rules:
   - `Spec` and `parse_source` — what sources are allowed.
   - `check_url`, `download`, `extract_archive`, `git_checkout`,
     `registry_entry` — fetching and unpacking.
   - `payload_hash`, `copy_tree`, `find_manifest` — cache hashing, copying and
     manifest discovery.

## Safety rules to notice

- Downloads are capped at 32 MiB.
- Extraction is capped at 64 MiB and 4096 entries, and archive paths must stay
  inside the destination directory.
- An archive can be pinned by SHA-256; a mismatch fails with a named error.
- The lockfile records both the manifest hash and the payload hash.
- Only `driver add` and `driver update` write the lock or fetch packages.

The lockfile types and verification live in
`crates/espforge-core/src/l3/drivers.rs`. Read `LockEntry`, `DriversLock`,
`used`, `verify` and `write_lock` there after reading `src/lib.rs`.

## Tests

- `tests/drivers_fetch.rs` — end-to-end fetch, cache, lock upgrade, checksum
  mismatch, tampered cache and registry tests.
- `tests/properties.rs` — property tests for archive extraction staying inside
  the destination.
- Run `cargo test -p espforge-pkg`.

## Common tasks

- Add a new source kind: extend `fetch::Spec` and `parse_source`, then add the
  matching branch in `lib.rs::add_spec`.
- Change cache layout or verification: read `lib.rs::install_cache`,
  `verify_cache`, and `fetch::payload_hash` together with the lock types in
  `espforge-core`.
- Change the lockfile format: edit `espforge-core/src/l3/drivers.rs` and update
  the tests here.

## Read next

- `crates/espforge/src/commands/driver.rs` — the CLI surface over this crate.
- `docs/002-external-driver-manifest.md` — manifest and driver package format.
