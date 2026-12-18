# Compatibility corpus

`compat/expected/` holds normalised transcripts captured in Phase 0 by running
the frozen old oracle over the same case list the new binary will face.

- `compat/corpus.txt`: every captured case id, one per line.
- `compat/expected/<case>.txt`: exit code, normalised stdout and normalised
  stderr. Work-directory paths become `<WORK>`; SHA-256 digests become
  `<SHA256>`.

Commands:

```sh
cargo xtask compat capture    # rebuild the corpus from the old oracle
cargo xtask compat verify --bin target/debug/espforge [--filter SUBSTR]
```

The oracle binary is built outside the old tree:

```sh
CARGO_TARGET_DIR=/tmp/espforge-old-target \
    cargo build --locked --manifest-path old/Cargo.toml -p espforge
```

The harness never writes under `old/` and refuses any binary that resolves
inside it. Temporary work directories live under the system temp directory and
are deleted at the end of a run.
