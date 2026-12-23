## Environment & Execution Constraints
- we are running on  8GB Raspberry Pi 4 (ARM64).
- Run all exploration, builds, and tests sequentially in the main thread. Do NOT spawn parallel subagents or multi-model panels.
- never commit, human will always do it manually

- if running cargo test or cargo clippy, always run these variants:
  - `cargo clippy --all-targets`
  - `cargo test -- --test-threads=1`
