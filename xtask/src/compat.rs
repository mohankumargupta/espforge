//! `cargo xtask compat capture|verify`: the old-vs-new compatibility harness.
//!
//! The oracle binary (built from `old/` into a temp target directory) and the
//! new binary are both run over the same corpus in throwaway work directories.
//! Outputs are normalised (work path -> `<WORK>`, SHA-256 digests -> `<SHA256>`)
//! and compared line by line. Nothing writes under `old/` or the repository
//! outside `compat/expected/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::layers::workspace_root;

const WORK: &str = "{WORK}";
const DEFAULT_OLD_BIN: &str = "/tmp/espforge-old-target/debug/espforge";

const MIN_APP: &str = "use crate::Context;\n\npub fn setup(_ctx: &mut Context) {}\n\npub fn forever(_ctx: &mut Context) {}\n";

#[derive(Clone)]
struct Setup {
    /// `(source relative to workspace root, destination relative to work dir)`
    copies: Vec<(String, String)>,
    /// `(destination relative to work dir, text)`
    files: Vec<(String, String)>,
}

impl Setup {
    fn empty() -> Self {
        Self {
            copies: Vec::new(),
            files: Vec::new(),
        }
    }

    fn copy(mut self, from: &str, to: &str) -> Self {
        self.copies.push((from.to_string(), to.to_string()));
        self
    }

    fn file(mut self, path: &str, content: &str) -> Self {
        self.files.push((path.to_string(), content.to_string()));
        self
    }

    fn project(espf: &str, app: bool) -> Self {
        let mut setup = Self::empty().file("project/project.espf", espf);
        if app {
            setup = setup.file("project/app/rust/app.rs", MIN_APP);
        }
        setup
    }
}

struct Case {
    id: String,
    args: Vec<String>,
    setup: Setup,
}

/// Discover every dir with an `example.toml` under a category dir.
fn example_keys(root: &Path) -> Vec<String> {
    let base = root.join("old/espforge-examples/src/examples");
    let mut keys = Vec::new();
    let Ok(categories) = fs::read_dir(&base) else {
        return keys;
    };
    let mut category_paths: Vec<PathBuf> = categories
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    category_paths.sort();
    for category in category_paths {
        if !category.is_dir() {
            continue;
        }
        let Some(category_name) = category.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Ok(examples) = fs::read_dir(&category) else {
            continue;
        };
        let mut example_paths: Vec<PathBuf> =
            examples.filter_map(|e| e.ok().map(|e| e.path())).collect();
        example_paths.sort();
        for example in example_paths {
            if !example.is_dir() || !example.join("example.toml").is_file() {
                continue;
            }
            let Some(name) = example.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            keys.push(format!("{category_name}/{name}"));
        }
    }
    keys
}

fn cases(root: &Path) -> Vec<Case> {
    let mut cases = Vec::new();
    let mut push = |id: &str, args: &[&str], setup: Setup| {
        cases.push(Case {
            id: id.to_string(),
            args: args.iter().map(|a| (*a).to_string()).collect(),
            setup,
        });
    };

    // All 34 embedded examples: check and gen, JSON envelopes.
    for key in example_keys(root) {
        push(
            &format!("examples/{key}/check-json"),
            &["check", "--example", &key, "--format", "json"],
            Setup::empty(),
        );
        push(
            &format!("examples/{key}/gen-json"),
            &[
                "gen",
                "--example",
                &key,
                "--out",
                &format!("{WORK}/out"),
                "--format",
                "json",
            ],
            Setup::empty(),
        );
    }

    // External fixture projects (driver package and peripheral package).
    push(
        "fixtures/local-driver/check-json",
        &["check", &format!("{WORK}/project.espf"), "--format", "json"],
        Setup::empty()
            .copy(
                "old/testing/fixtures/local-driver/project.espf",
                "project.espf",
            )
            .copy("old/testing/fixtures/local-driver/app", "app")
            .copy(
                "old/testing/fixtures/drivers/accel.kdl",
                "drivers/accel.kdl",
            )
            .copy("old/testing/fixtures/fx-accel-driver", "fx-accel-driver"),
    );
    push(
        "fixtures/local-driver/gen-json",
        &[
            "gen",
            &format!("{WORK}/project.espf"),
            "--out",
            &format!("{WORK}/out"),
            "--format",
            "json",
        ],
        Setup::empty()
            .copy(
                "old/testing/fixtures/local-driver/project.espf",
                "project.espf",
            )
            .copy("old/testing/fixtures/local-driver/app", "app")
            .copy(
                "old/testing/fixtures/drivers/accel.kdl",
                "drivers/accel.kdl",
            )
            .copy("old/testing/fixtures/fx-accel-driver", "fx-accel-driver"),
    );
    push(
        "fixtures/local-peripheral/check-json",
        &["check", &format!("{WORK}/project.espf"), "--format", "json"],
        Setup::empty()
            .copy(
                "old/testing/fixtures/local-peripheral/project.espf",
                "project.espf",
            )
            .copy("old/testing/fixtures/local-peripheral/app", "app")
            .copy(
                "old/testing/fixtures/peripherals/fx_link.kdl",
                "drivers/fx_link.kdl",
            )
            .copy(
                "old/testing/fixtures/drivers/fx_link_sensor.kdl",
                "drivers/fx_link_sensor.kdl",
            )
            .copy("old/testing/fixtures/fx-link-crate", "fx-link-crate"),
    );

    // Fixture manifests and peripherals: validate via `driver add --dry-run`.
    for manifest in ["bh1750.kdl", "ds3231.kdl", "nxp74hc595.kdl", "sgp30.kdl"] {
        push(
            &format!("fixtures/manifests/{manifest}/validate"),
            &[
                "driver",
                "add",
                "--dry-run",
                "--local",
                &format!("{WORK}/fixtures/manifests/{manifest}"),
            ],
            Setup::empty().copy("old/testing/fixtures", "fixtures"),
        );
    }
    for (kind, path) in [
        ("drivers", "drivers/accel.kdl"),
        ("peripherals", "peripherals/fx_link.kdl"),
    ] {
        let file = path.rsplit('/').next().unwrap_or(path);
        push(
            &format!("fixtures/{kind}/{file}/validate"),
            &[
                "driver",
                "add",
                "--dry-run",
                "--local",
                &format!("{WORK}/fixtures/{path}"),
            ],
            Setup::empty().copy("old/testing/fixtures", "fixtures"),
        );
    }

    // Negative corpus: specs that old rejects with located diagnostics.
    let header = "# espforge\n  <project name=\"x\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n";
    let sections = |peripherals: &str, devices: &str, services: &str| {
        format!("{header}# peripherals\n{peripherals}# devices\n{devices}# services\n{services}")
    };

    push(
        "negative/unknown_chip",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "--format",
            "json",
        ],
        Setup::project(
            "# espforge\n  <project name=\"bad\" />\n  <chip type=\"esp99\" />\n  <runtime type=\"blocking\" />\n# peripherals\n# devices\n# services\n",
            false,
        ),
    );
    push(
        "negative/missing_section",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "--format",
            "json",
        ],
        Setup::project(
            "# espforge\n  <project name=\"x\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n# peripherals\n# devices\n",
            false,
        ),
    );
    push(
        "negative/unclosed_tag",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "--format",
            "json",
        ],
        Setup::project(
            "# espforge\n  <project name=\"x\"\n# peripherals\n# devices\n# services\n",
            false,
        ),
    );
    push(
        "negative/unknown_device",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "--format",
            "json",
        ],
        Setup::project(&sections("", "  <nope id=\"x\" />\n", ""), true),
    );
    push(
        "negative/pin_conflict",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "--format",
            "json",
        ],
        Setup::project(
            &sections(
                "",
                "  <led id=\"a\" pin=\"18\" />\n  <led id=\"b\" pin=\"18\" />\n",
                "",
            ),
            true,
        ),
    );
    push(
        "negative/missing_required_attr",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "--format",
            "json",
        ],
        Setup::project(&sections("", "  <led id=\"a\" />\n", ""), true),
    );
    push(
        "negative/undefined_substitution",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "--format",
            "json",
        ],
        Setup::project(
            "# espforge\n  <project name=\"env:ESPFORGE_COMPAT_UNDEFINED\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n# peripherals\n# devices\n# services\n",
            true,
        ),
    );
    push(
        "negative/duplicate_id",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "--format",
            "json",
        ],
        Setup::project(
            &sections(
                "",
                "  <led id=\"a\" pin=\"18\" />\n  <led id=\"a\" pin=\"19\" />\n",
                "",
            ),
            true,
        ),
    );
    push(
        "negative/bad_i2c_address",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "--format",
            "json",
        ],
        Setup::project(
            &sections(
                "  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" frequency=\"400kHz\" />\n",
                "  <ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x80\" />\n",
                "",
            ),
            true,
        ),
    );
    push(
        "negative/invalid_runtime",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "--format",
            "json",
        ],
        Setup::project(
            "# espforge\n  <project name=\"x\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"nope\" />\n# peripherals\n# devices\n# services\n",
            true,
        ),
    );
    push(
        "negative/bad_option",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "--option",
            "nope=1",
            "--format",
            "json",
        ],
        Setup::project(&sections("", "  <led id=\"a\" pin=\"18\" />\n", ""), true),
    );
    push(
        "negative/bad_manifest_kdl",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "-D",
            &format!("{WORK}/extra-drivers"),
            "--format",
            "json",
        ],
        Setup::project(&sections("", "  <led id=\"a\" pin=\"18\" />\n", ""), true)
            .file("extra-drivers/bad.kdl", "garbage {{{\n"),
    );
    push(
        "negative/v1_manifest",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "-D",
            &format!("{WORK}/extra-drivers"),
            "--format",
            "json",
        ],
        Setup::project(&sections("", "  <led id=\"a\" pin=\"18\" />\n", ""), true).file(
            "extra-drivers/old.kdl",
            "format_version 1\ndriver \"old\" {\n  bus \"i2c\" {\n    address 0x10\n  }\n}\n",
        ),
    );
    push(
        "negative/missing_app",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "--format",
            "json",
        ],
        Setup::project(&sections("", "  <led id=\"a\" pin=\"18\" />\n", ""), false),
    );
    push(
        "negative/no_sections",
        &[
            "check",
            &format!("{WORK}/project/project.espf"),
            "--format",
            "json",
        ],
        Setup::project("hello world\n", false),
    );
    push(
        "negative/unknown_example",
        &["check", "--example", "no/such", "--format", "json"],
        Setup::empty(),
    );
    push(
        "negative/missing_file",
        &["check", &format!("{WORK}/nope.espf"), "--format", "json"],
        Setup::empty(),
    );

    // CLI transcripts: help, usage, human and JSON surfaces.
    push("cli/version", &["--version"], Setup::empty());
    push("cli/help", &["--help"], Setup::empty());
    push("cli/no-command", &[], Setup::empty());
    push("cli/examples", &["examples"], Setup::empty());
    push("cli/examples-list", &["examples", "--list"], Setup::empty());
    push(
        "cli/examples-json",
        &["examples", "--format", "json"],
        Setup::empty(),
    );
    push(
        "cli/check-blink-human",
        &["check", "--example", "blink"],
        Setup::empty(),
    );
    push(
        "cli/check-chip-override-json",
        &[
            "check",
            "--example",
            "01.Basics/helloworld",
            "--chip",
            "esp32s3",
            "--format",
            "json",
        ],
        Setup::empty(),
    );
    push(
        "cli/gen-human",
        &[
            "gen",
            "--example",
            "01.Basics/helloworld",
            "--out",
            &format!("{WORK}/out"),
        ],
        Setup::empty(),
    );
    push(
        "cli/gen-chip-override-json",
        &[
            "gen",
            "--example",
            "01.Basics/helloworld",
            "--chip",
            "esp32s3",
            "--out",
            &format!("{WORK}/out"),
            "--format",
            "json",
        ],
        Setup::empty(),
    );
    push(
        "cli/check-option-json",
        &[
            "check",
            "--example",
            "01.Basics/helloworld",
            "--option",
            "alloc=false",
            "--format",
            "json",
        ],
        Setup::empty(),
    );
    push("cli/driver-list-empty", &["driver", "list"], Setup::empty());
    push("cli/usage-unknown-command", &["nope"], Setup::empty());
    push(
        "cli/usage-new-partial",
        &["new", "--example", "blink"],
        Setup::empty(),
    );
    push(
        "cli/usage-conflict",
        &["check", "file.espf", "--example", "blink"],
        Setup::empty(),
    );

    cases.sort_by(|a, b| a.id.cmp(&b.id));
    cases
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_file() {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(from, to)?;
        return Ok(());
    }
    fs::create_dir_all(to)?;
    let mut entries: Vec<PathBuf> = fs::read_dir(from)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for entry in entries {
        let name = entry.file_name().expect("a fixture entry has a name");
        copy_tree(&entry, &to.join(name))?;
    }
    Ok(())
}

fn normalize(text: &str, work: &Path) -> String {
    let mut normalized = text.replace("\r\n", "\n");
    let work_text = work.to_string_lossy();
    if !work_text.is_empty() {
        normalized = normalized.replace(work_text.as_ref(), WORK);
    }
    if let Ok(canonical) = fs::canonicalize(work) {
        let canonical_text = canonical.to_string_lossy();
        if canonical_text != work_text {
            normalized = normalized.replace(canonical_text.as_ref(), WORK);
        }
    }
    mask_sha256(&normalized)
}

fn mask_sha256(text: &str) -> String {
    let needle = "\"sha256\": \"";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find(needle) {
        out.push_str(&rest[..pos + needle.len()]);
        rest = &rest[pos + needle.len()..];
        let hex = rest.bytes().take_while(|b| b.is_ascii_hexdigit()).count();
        if hex == 64 {
            out.push_str("<SHA256>");
            rest = &rest[64..];
        }
    }
    out.push_str(rest);
    out
}

struct Transcript {
    exit: String,
    stdout: String,
    stderr: String,
}

impl Transcript {
    fn render(&self, id: &str) -> String {
        format!(
            "case: {id}\nexit: {}\n--- stdout\n{}\n--- stderr\n{}\n",
            self.exit, self.stdout, self.stderr
        )
    }
}

fn run_case(bin: &Path, root: &Path, work_root: &Path, case: &Case) -> Result<Transcript, String> {
    let slug = case.id.replace(['/', '\\'], "__");
    let work = work_root.join(&slug);
    if work.exists() {
        fs::remove_dir_all(&work).map_err(|e| format!("remove work dir: {e}"))?;
    }
    fs::create_dir_all(&work).map_err(|e| format!("create work dir: {e}"))?;
    for (from, to) in &case.setup.copies {
        copy_tree(&root.join(from), &work.join(to))
            .map_err(|e| format!("copy {from} -> {to}: {e}"))?;
    }
    for (path, content) in &case.setup.files {
        let dest = work.join(path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create {path} parent: {e}"))?;
        }
        fs::write(&dest, content).map_err(|e| format!("write {path}: {e}"))?;
    }
    let args: Vec<String> = case
        .args
        .iter()
        .map(|arg| arg.replace(WORK, &work.to_string_lossy()))
        .collect();
    let output: Output = Command::new(bin)
        .args(&args)
        .current_dir(&work)
        .env_remove("ESPFORGE_RUNTIME_PATH")
        .env_remove("ESPFORGE_COMPAT_UNDEFINED")
        .env("NO_COLOR", "1")
        .env("ESPFORGE_NO_PROMPT", "1")
        .output()
        .map_err(|e| format!("run {}: {e}", bin.display()))?;
    let exit = output
        .status
        .code()
        .map(|code| code.to_string())
        .unwrap_or_else(|| "signal".to_string());
    Ok(Transcript {
        exit,
        stdout: normalize(&String::from_utf8_lossy(&output.stdout), &work),
        stderr: normalize(&String::from_utf8_lossy(&output.stderr), &work),
    })
}

fn resolve_binary(
    root: &Path,
    explicit: Option<&str>,
    env_name: &str,
    default: Option<&str>,
) -> Result<PathBuf, String> {
    let candidate = explicit
        .map(str::to_string)
        .or_else(|| std::env::var(env_name).ok())
        .or_else(|| default.map(str::to_string))
        .ok_or_else(|| format!("missing binary: pass --bin PATH or set {env_name}"))?;
    let path = PathBuf::from(&candidate);
    let path = if path.is_absolute() {
        path
    } else {
        root.join(path)
    };
    if !path.is_file() {
        return Err(format!("binary `{}` does not exist", path.display()));
    }
    if let (Ok(binary), Ok(old)) = (fs::canonicalize(&path), fs::canonicalize(root.join("old")))
        && binary.starts_with(old)
    {
        return Err(format!(
            "refusing to run `{}` from inside old/; build the oracle with CARGO_TARGET_DIR=/tmp/espforge-old-target",
            path.display()
        ));
    }
    Ok(path)
}

struct Options {
    bin: Option<String>,
    old_bin: Option<String>,
    filter: Option<String>,
}

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut bin = None;
    let mut old_bin = None;
    let mut filter = None;
    let mut i = 0;
    while i < args.len() {
        let slot = match args[i].as_str() {
            "--bin" => &mut bin,
            "--old-bin" => &mut old_bin,
            "--filter" => &mut filter,
            other => return Err(format!("unknown option `{other}`")),
        };
        let flag = args[i].clone();
        i += 1;
        *slot = Some(
            args.get(i)
                .ok_or_else(|| format!("{flag} needs a value"))?
                .clone(),
        );
        i += 1;
    }
    Ok(Options {
        bin,
        old_bin,
        filter,
    })
}

fn filter_cases(mut cases: Vec<Case>, filter: Option<&str>) -> Vec<Case> {
    if let Some(pattern) = filter {
        cases.retain(|case| case.id.contains(pattern));
    }
    cases
}

fn expected_path(root: &Path, id: &str) -> PathBuf {
    root.join("compat/expected").join(format!("{id}.txt"))
}

/// `cargo xtask compat capture [--old-bin PATH]`
fn capture(args: &[String]) -> i32 {
    let root = workspace_root();
    let options = match parse_options(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("compat: {error}");
            return 2;
        }
    };
    let old_bin = options.old_bin;
    let filter = options.filter;
    let binary = match resolve_binary(
        &root,
        old_bin.as_deref(),
        "ESPFORGE_OLD_BIN",
        Some(DEFAULT_OLD_BIN),
    ) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("compat: {error}");
            return 2;
        }
    };
    let cases = filter_cases(cases(&root), filter.as_deref());
    let expected = root.join("compat/expected");
    if let Err(error) = fs::remove_dir_all(&expected)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("compat: cannot clear {}: {error}", expected.display());
        return 2;
    }
    let work_root = std::env::temp_dir().join(format!("espforge-compat-{}", std::process::id()));
    if work_root.exists() {
        let _ = fs::remove_dir_all(&work_root);
    }
    let mut index = String::new();
    let mut failures = 0;
    for case in &cases {
        match run_case(&binary, &root, &work_root, case) {
            Ok(transcript) => {
                let path = expected_path(&root, &case.id);
                if let Some(parent) = path.parent()
                    && let Err(error) = fs::create_dir_all(parent)
                {
                    eprintln!("compat: cannot create {}: {error}", parent.display());
                    failures += 1;
                    continue;
                }
                let text = transcript.render(&case.id);
                if let Err(error) = fs::write(&path, &text) {
                    eprintln!("compat: cannot write {}: {error}", path.display());
                    failures += 1;
                }
                index.push_str(&case.id);
                index.push('\n');
            }
            Err(error) => {
                eprintln!("compat: {}: {error}", case.id);
                failures += 1;
            }
        }
    }
    let corpus = root.join("compat/corpus.txt");
    if let Err(error) = fs::write(&corpus, index) {
        eprintln!("compat: cannot write {}: {error}", corpus.display());
        failures += 1;
    }
    let _ = fs::remove_dir_all(&work_root);
    if failures > 0 {
        eprintln!("compat: capture finished with {failures} failure(s)");
        1
    } else {
        println!(
            "compat: captured {} cases from {}",
            cases.len(),
            binary.display()
        );
        0
    }
}

/// `cargo xtask compat verify --bin PATH`
/// Differences approved as intentional changes (see `docs/rewrite/compatibility.md`).
///
/// The old `kdl` crate's recovery emits one diagnostic per malformed token;
/// the hand-written KDL reader reports one error for the bad node name and one
/// for the unclosed child block. The message, exit code and user-facing text
/// stay the same.
fn approved_difference(id: &str, expected: &str, actual: &str) -> Option<&'static str> {
    if matches!(id, "cli/help" | "cli/no-command") {
        // Phase 9 added the `espforge mcp` subcommand. The help output gains
        // one command line; every other line stays identical.
        let without_mcp: String = actual
            .lines()
            .filter(|line| !line.starts_with("  mcp "))
            .map(|line| format!("{line}\n"))
            .collect();
        if without_mcp == expected {
            return Some("Phase 9: the new `espforge mcp` subcommand adds one help line");
        }
    }
    if id == "negative/bad_manifest_kdl"
        && expected.contains("  8: invalid KDL")
        && actual.contains("  9: invalid KDL")
        && actual.contains("  11: invalid KDL")
    {
        return Some("hand-written KDL parser error recovery (2 errors instead of 8)");
    }
    None
}

fn verify(args: &[String]) -> i32 {
    let root = workspace_root();
    let options = match parse_options(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("compat: {error}");
            return 2;
        }
    };
    let bin = options.bin;
    let filter = options.filter;
    let binary = match resolve_binary(&root, bin.as_deref(), "ESPFORGE_NEW_BIN", None) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("compat: {error}");
            return 2;
        }
    };
    let cases = filter_cases(cases(&root), filter.as_deref());
    let work_root = std::env::temp_dir().join(format!("espforge-compat-{}", std::process::id()));
    if work_root.exists() {
        let _ = fs::remove_dir_all(&work_root);
    }
    let mut differences = 0;
    for case in &cases {
        let path = expected_path(&root, &case.id);
        let expected = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                eprintln!(
                    "compat: {}: missing expected file {}: {error}",
                    case.id,
                    path.display()
                );
                differences += 1;
                continue;
            }
        };
        match run_case(&binary, &root, &work_root, case) {
            Ok(transcript) => {
                let actual = transcript.render(&case.id);
                if actual != expected {
                    if let Some(reason) = approved_difference(&case.id, &expected, &actual) {
                        println!("compat: {}: approved difference: {reason}", case.id);
                        continue;
                    }
                    differences += 1;
                    eprintln!("compat: {}: DIFF", case.id);
                    for (index, (want, got)) in expected.lines().zip(actual.lines()).enumerate() {
                        if want != got {
                            eprintln!("  line {}: expected: {want}", index + 1);
                            eprintln!("  line {}: actual:   {got}", index + 1);
                            break;
                        }
                    }
                    let want_lines = expected.lines().count();
                    let got_lines = actual.lines().count();
                    if want_lines != got_lines {
                        eprintln!("  line counts: expected {want_lines}, actual {got_lines}");
                    }
                }
            }
            Err(error) => {
                eprintln!("compat: {}: {error}", case.id);
                differences += 1;
            }
        }
    }
    let _ = fs::remove_dir_all(&work_root);
    if differences > 0 {
        eprintln!(
            "compat: {} case(s) differ from compat/expected/",
            differences
        );
        1
    } else {
        println!("compat: {} cases match {}", cases.len(), binary.display());
        0
    }
}

pub fn run(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("capture") => capture(&args[1..]),
        Some("verify") => verify(&args[1..]),
        _ => {
            eprintln!(
                "usage:\n  cargo xtask compat capture [--old-bin PATH] [--filter SUBSTR]\n  cargo xtask compat verify --bin PATH [--filter SUBSTR]"
            );
            2
        }
    }
}
