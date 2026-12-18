# Changelog

## 0.9.5 (unreleased)

### Changed

- Compiler rewritten from the ground up at the workspace root: `espforge-core`
  now uses one flat board model, hand-written ESPF/KDL/template scanners,
  build-time baked catalogue tables and direct Rust emission. The user-facing
  CLI, JSON schema 1, generated project API and 34 examples are unchanged.
  Generated Rust formatting is more compact (semantically equivalent; no
  `syn`/`quote`/`prettyplease`), bundled KDL is never parsed at runtime, and
  generated `build.rs` is trimmed to the linker argument. Dead/duplicate
  runtime APIs (`Wifi`, `NetworkInterface`, duplicate IPv4/URL/TLS helpers)
  were removed. See `docs/rewrite/compatibility.md` and
  `docs/rewrite/cutover.md`.

### Added

- `espforge mcp`: an MCP (Model Context Protocol) server over stdin/stdout. It
  exposes `espforge_examples`, `espforge_check`, `espforge_generate` and
  `espforge_doctor` as tools that return the same schema-1 JSON envelopes as
  `--format json`. See `README.md` and `docs/rewrite/architecture.md`.
- `--format json` on `check`, `gen`, `build`, `doctor` and `examples`. One
  versioned envelope (`schema: 1`) on stdout, with the project identity, the
  located `diagnostics` (byte spans, labels, suggestions), and — for `gen` and
  `build` — every written file's path and SHA-256. The exit code is unchanged,
  and the shape is pinned by `crates/espforge/tests/fixtures/json/schema-1.json`.

### Breaking

- v1 driver manifests no longer load. An `element` file that carries
  `device_recipe`, `crate` or `expose` is refused with a "removed v1 driver
  format" error naming the node; write a `driver "<tag>" { format_version 2 ... }`
  file instead, as described in
  [docs/002-external-driver-manifest.md](docs/002-external-driver-manifest.md).
- `espforge driver migrate` is removed, together with the v1 parser and the
  v1/v2 equivalence test. Projects must already be `format_version 2`; a
  project still holding a v1 `element` file must be rewritten by hand.
