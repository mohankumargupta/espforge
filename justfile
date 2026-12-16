# Default shell setup
set shell := ["bash", "-uc"]

# Default settings
default_out := env("ESPFORGE_OUT", "/tmp/espforge-demo")
default_example := "01.Basics/helloworld"
runtime_dir := justfile_directory() / "espforge-runtime"

# Default recipe: generates the default example and compiles it
default: (demo default_example default_out)

# Generate an example and build it in one step
demo example=default_example out=default_out *flags="": (gen example out flags) (build out)

# Alias for demo
run-example example=default_example out=default_out *flags="": (demo example out flags)

# Generate firmware project from an embedded example
gen example=default_example out=default_out *flags="":
    @echo "==> [espforge gen] Generating '{{ example }}' into '{{ out }}'..."
    cargo run -q -p espforge -- gen \
        --example "{{ example }}" \
        --out "{{ out }}" \
        --runtime-path "{{ runtime_dir }}" \
        {{ flags }}

# Build the generated project in the target directory using Cargo
build out=default_out *cargo_flags="":
    @echo "==> [cargo build] Compiling generated project in '{{ out }}'..."
    cd "{{ out }}" && cargo build {{ cargo_flags }}

# Clean the generated output directory
clean out=default_out:
    @echo "==> Cleaning '{{ out }}'..."
    rm -rf "{{ out }}"

# List all embedded examples available in the workspace
list-examples:
    @echo "Available embedded examples:"
    @find espforge-examples/src/examples -maxdepth 3 -name "example.espf.txt" 2>/dev/null \
        | sed -E 's|espforge-examples/src/examples/(.*)/example\.espf\.txt|  - \1|' \
        | sort

# Bump the workspace version: rewrites the root Cargo.toml (the
# #[workspace.package] version and the ten `[workspace.dependencies]` pins) and
# refreshes Cargo.lock. No member manifest carries a version of its own.
bump version:
    @echo "==> [bump] {{ version }}"
    @sed -E \
        -e 's/^version = "[^"]*"$/version = "{{ version }}"/' \
        -e 's/^([A-Za-z0-9_-]+) = \{ path = ("[^"]*"), version = "[^"]*" \}$/\1 = { path = \2, version = "{{ version }}" }/' \
        Cargo.toml > Cargo.toml.tmp
    @mv Cargo.toml.tmp Cargo.toml
    @cargo update --workspace --quiet
    @echo "==> [bump] Cargo.toml and Cargo.lock updated."
    echo "Now do cargo build, push to github, before you tag"
tag version:
    #!/usr/bin/env bash
    TAG="v{{ version }}"
    git tag "$TAG"
    git push origin "$TAG"

cratesio:
    cargo ws publish --from-git  --no-verify --allow-dirty --publish-interval 120


# Compile the ignored compile-fail harness (riscv; runs in the release gate)
test-compile-fail:
    @echo "==> [compile-fail] Mutating and compiling the two guard cases..."
    cargo test -p espforge --test compile_fail -- --ignored

# Fast local gate: formatting plus clippy on the whole workspace, all targets.
# Per-crate `clippy.toml` files carry the host-runtime and library boundaries;
# test-only panics/prints are allowed inside `#[cfg(test)]` (see lib.rs attrs).
check-fast:
    @echo "==> [check-fast] fmt + workspace clippy (warnings are errors)"
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings

# The two cores the examples target: catches a `cfg` that only exists on riscv.
check-target:
    @echo "==> [check-target] check runtime and drivers on riscv32"
    cargo check -q -p espforge-runtime -p espforge-drivers --target riscv32imc-unknown-none-elf -F esp-hal/esp32c3 -F esp-println/esp32c3 -F esp-println/auto
    cargo check -q -p espforge-runtime -p espforge-drivers --target riscv32imc-unknown-none-elf -F esp-hal/esp32c3 -F esp-println/esp32c3 -F esp-println/auto -F espforge-runtime/embassy
    cargo check -q -p espforge-runtime -p espforge-drivers --target riscv32imac-unknown-none-elf -F esp-hal/esp32c6 -F esp-println/esp32c6 -F esp-println/auto
    cargo check -q -p espforge-runtime -p espforge-drivers --target riscv32imac-unknown-none-elf -F esp-hal/esp32c6 -F esp-println/esp32c6 -F esp-println/auto -F espforge-runtime/embassy

# Mutation testing (weekly, opt-in: needs `cargo install cargo-mutants`).
mutants:
    @command -v cargo-mutants >/dev/null || { echo "==> [mutants] cargo-mutants is not installed: cargo install cargo-mutants"; exit 1; }
    @echo "==> [mutants] espf, espforge-schema, espforge-elements, espforge-core"
    cargo mutants -p espf -p espforge-schema -p espforge-elements -p espforge-core

# The manual CI workflow's steps, run locally. Safe by construction: AGENTS.md
# forbids editing .github/workflows, so this recipe is the per-change gate and
# the workflow stays the release-day one.
check-full: check-fast check-target
    @echo "==> [check-full] workspace tests + generated-project compile"
    cargo test --workspace
    cargo test -p espforge --test golden_projects -- --ignored

# Every gate CI can run, in the order CI runs them. `cargo test --workspace`
# already covers `boundaries` and the in-memory generated-project checks; the
# dedicated invocations below are the ratchets and the generated-project build.
gates: check-fast check-target
    @echo "==> [gates] host suite"
    cargo test --workspace
    cargo test -p espforge --test panic_budget
    cargo test -p espforge --test emit_invariants
    cargo test -p espforge --test golden_projects -- --ignored

# Gates CI cannot run: negative/archetype compiles plus the manual Xtensa check
# (`.github/workflows` targets riscv32 only). Run at every phase close.
gates-slow: gates
    @echo "==> [gates-slow] negative and archetype compiles"
    cargo test -p espforge --test compile_fail -- --ignored
    cargo test -p espforge --test generated_projects_compile -- --ignored
    @echo "then: check one esp32s3 generated project by hand (gate 9)"

# Install the pre-push hook that runs `check-full`.
install-hooks:
    @mkdir -p .git/hooks
    @printf '#!/bin/sh\nexec just check-full\n' > .git/hooks/pre-push
    @chmod +x .git/hooks/pre-push
    @echo "==> installed .git/hooks/pre-push -> just check-full"
