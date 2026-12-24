set shell:= ["bash", "-c"]

binstall:
    #!/usr/bin/env bash
    if ! command -v cargo-binstall >/dev/null 2>&1; then
            curl -L --proto '=https' --tlsv1.2 -sSf  https://raw.githubusercontent.com/cargo-bins/cargo-binstall/main/install-from-binstall-release.sh | bash
    fi

setup-environment-dev: binstall
    cargo 
    cargo binstall esp-generate

check:
    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    INSTA_UPDATE=no cargo test -- --test-threads=1

snap:
    INSTA_UPDATE=no cargo test --test snapshots -- --test-threads=1

# make sure these are the last recipes
espgenerate:
    esp-generate version




