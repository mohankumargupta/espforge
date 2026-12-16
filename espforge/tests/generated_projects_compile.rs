//! Check 2 of the slice gate: the project we generate actually compiles.
//!
//! The in-memory harness proves the tree has the expected structure; this
//! proves the tree is a real crate. It is `#[ignore]`d because it spawns cargo
//! and needs the generated project's target installed:
//!
//! ```text
//! rustup target add riscv32imc-unknown-none-elf
//! cargo test -p espforge --test generated_projects_compile -- --ignored
//! ```
//!
//! The generated `Cargo.toml` points at this checkout's `espforge-runtime`
//! (via `--runtime-path`, here passed straight to `generate_with`), so the
//! runtime is compiled by this test too.
//!
//! The matrix itself lives in `support/archetypes.rs`. Cells for a target this
//! machine has not installed are skipped and named, never silently counted;
//! that is what lets the esp32s3 and esp32c6 shapes stay in the matrix on a
//! RISC-V-only machine.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use espforge_core::answers::Overrides;
use espforge_core::project::generate_with;
use espforge_core::source::resolve_source;

#[path = "support/archetypes.rs"]
mod archetypes;

use archetypes::{CASES, Case};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("espforge/ lives inside the workspace")
        .to_path_buf()
}

/// The targets `rustup` has installed, so the matrix can say what it could not
/// compile instead of failing on a missing toolchain.
fn installed_targets() -> BTreeSet<String> {
    let output = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .expect("the compile gate needs `rustup` on PATH");
    assert!(
        output.status.success(),
        "`rustup target list --installed` failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// The `[build] target = "..."` a generated project compiles for.
fn build_target(project: &Path) -> String {
    let config = std::fs::read_to_string(project.join(".cargo/config.toml"))
        .expect("a generated project has .cargo/config.toml");
    config
        .lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix("target = "))
        .map(|value| value.trim_matches('"').to_string())
        .expect("the generated .cargo/config.toml names a build target")
}

/// Generate one cell of an example into a scratch dir and `cargo check` it,
/// with the runtime from this checkout and the shared target dir. Returns false
/// when the cell's target is not installed.
fn check_example(
    case: &Case,
    runtime: &Path,
    target_dir: &Path,
    installed: &BTreeSet<String>,
) -> bool {
    let Case {
        example,
        chip,
        runtime: async_model,
        inline,
    } = case;
    let scratch = tempfile::tempdir().expect("create scratch dir");
    let out = scratch.path().join("out");
    let mut source = resolve_source(None, Some(example), Path::new(".")).expect("embedded example");
    if let Some(text) = inline {
        source.name = format!("inline:{example}:{chip}");
        source.text = (*text).to_string();
    }
    let overrides = Overrides {
        chip: Some(chip.to_string()),
        runtime: Some(*async_model),
        ..Default::default()
    };
    generate_with(&source, &out, &overrides, Some(runtime.to_path_buf()))
        .unwrap_or_else(|e| panic!("generate {example} ({chip}): {e:?}"));

    let target = build_target(&out);
    if !installed.contains(&target) {
        eprintln!(
            "skipped {example} ({chip}, {}): `{target}` is not installed",
            case.runtime_name()
        );
        return false;
    }

    let output = Command::new("cargo")
        .args(["check", "--quiet"])
        .current_dir(&out)
        .env("CARGO_TARGET_DIR", target_dir)
        .output()
        .expect("run cargo check");
    assert!(
        output.status.success(),
        "generated {example} ({chip}) does not compile:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    true
}

#[test]
#[ignore = "spawns cargo; needs the example's target installed"]
fn examples_with_buses_compile() {
    let root = workspace_root();
    let runtime = root.join("espforge-runtime");
    // One shared target dir, so repeat runs only rebuild what changed.
    let target_dir = root.join("target").join("generated-check");
    let installed = installed_targets();

    let mut compiled = 0usize;
    for case in CASES {
        if check_example(case, &runtime, &target_dir, &installed) {
            compiled += 1;
        }
    }
    assert!(
        compiled > 0,
        "no archetype case compiled; the matrix is not running"
    );
    eprintln!("compiled {compiled} of {} archetype cases", CASES.len());
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// A project using an external `peripheral "<tag>"` package plus a companion
/// driver crates compiles on the target.
#[test]
#[ignore = "spawns cargo; needs the example's target installed"]
fn external_peripheral_package_compiles() {
    let root = workspace_root();
    let runtime = root.join("espforge-runtime");
    let scratch = tempfile::tempdir().expect("create scratch dir");
    let project = scratch.path();
    std::fs::create_dir_all(project.join("drivers")).unwrap();
    std::fs::copy(
        root.join("testing/fixtures/peripherals/fx_link.kdl"),
        project.join("drivers/fx_link.kdl"),
    )
    .unwrap();
    std::fs::copy(
        root.join("testing/fixtures/drivers/fx_link_sensor.kdl"),
        project.join("drivers/fx_link_sensor.kdl"),
    )
    .unwrap();
    copy_dir(
        &root.join("testing/fixtures/fx-link-crate"),
        &project.join("fx-link-crate"),
    );
    // The copied crate lives outside the workspace, so its path to the runtime
    // must be absolute.
    let fixture_cargo = project.join("fx-link-crate/Cargo.toml");
    let text = std::fs::read_to_string(&fixture_cargo)
        .unwrap()
        .replace("../../../espforge-runtime", &runtime.display().to_string());
    std::fs::write(&fixture_cargo, text).unwrap();
    copy_dir(
        &root.join("testing/fixtures/local-peripheral/app"),
        &project.join("app"),
    );
    let spec = project.join("project.espf");
    std::fs::copy(
        root.join("testing/fixtures/local-peripheral/project.espf"),
        &spec,
    )
    .unwrap();

    let out = project.join("out");
    let source = resolve_source(Some(&spec), None, Path::new(".")).expect("project source");
    generate_with(
        &source,
        &out,
        &Overrides::default(),
        Some(runtime.to_path_buf()),
    )
    .unwrap_or_else(|e| panic!("generate external peripheral: {e:?}"));

    let target = build_target(&out);
    let installed = installed_targets();
    if !installed.contains(&target) {
        eprintln!("skipped external peripheral: `{target}` is not installed");
        return;
    }
    let target_dir = root.join("target").join("generated-check");
    let output = Command::new("cargo")
        .args(["check", "--quiet"])
        .current_dir(&out)
        .env("CARGO_TARGET_DIR", target_dir)
        .output()
        .expect("run cargo check");
    assert!(
        output.status.success(),
        "generated external peripheral does not compile:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
