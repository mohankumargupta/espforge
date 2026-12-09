# Changelog

## 0.9.5 (unreleased)

### Breaking

- v1 driver manifests no longer load. An `element` file that carries
  `device_recipe`, `crate` or `expose` is refused with a "removed v1 driver
  format" error naming the node; write a `driver "<tag>" { format_version 2 ... }`
  file instead, as described in
  [docs/002-external-driver-manifest.md](docs/002-external-driver-manifest.md).
- `espforge driver migrate` is removed, together with the v1 parser and the
  v1/v2 equivalence test. Projects must already be `format_version 2`; a
  project still holding a v1 `element` file must be rewritten by hand.
