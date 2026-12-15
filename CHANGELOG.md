# Changelog

## 0.9.5 (unreleased)

### Added

- `--format json` on `check`, `gen`, `build`, `doctor` and `examples`. One
  versioned envelope (`schema: 1`) on stdout, with the project identity, the
  located `diagnostics` (byte spans, labels, suggestions), and — for `gen` and
  `build` — every written file's path and SHA-256. The exit code is unchanged,
  and the shape is pinned by `espforge/tests/fixtures/json/schema-1.json`.

### Breaking

- v1 driver manifests no longer load. An `element` file that carries
  `device_recipe`, `crate` or `expose` is refused with a "removed v1 driver
  format" error naming the node; write a `driver "<tag>" { format_version 2 ... }`
  file instead, as described in
  [docs/002-external-driver-manifest.md](docs/002-external-driver-manifest.md).
- `espforge driver migrate` is removed, together with the v1 parser and the
  v1/v2 equivalence test. Projects must already be `format_version 2`; a
  project still holding a v1 `element` file must be rewritten by hand.
