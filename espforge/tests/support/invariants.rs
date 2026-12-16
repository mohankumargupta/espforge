//! The fifteen properties the generated projects are supposed to have, as
//! checks.
//!
//! `rewrite-solidcraft-principles.md` §5.2 lists them. They live here rather
//! than inside `emit_invariants.rs` so the checks can run over live in-memory
//! generation instead of a checked-in generated tree.
//!
//! Every check is textual or parsed, never "whatever the emitter says about
//! itself": a bug in the emitter must not be able to make its own assertion
//! pass. `invariants 1`–`14` run per generated project; `15` is catalogue-wide
//! and is exposed separately.

use std::collections::BTreeSet;

use crate::goldens::{
    GeneratedProject, block_after, brace_body, generated_projects, workspace_root,
};

/// Which artefact class a check reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    Rust,
    Cargo,
    Wokwi,
    Partitions,
}

/// What a check found on one golden.
pub struct Verdict {
    /// False when the check has nothing to assert here (a station-order check
    /// on a project with no client). Coverage counts applicable verdicts only,
    /// so a check cannot claim a golden it skipped.
    pub applicable: bool,
    pub failures: Vec<String>,
}

impl Verdict {
    fn skipped() -> Self {
        Self {
            applicable: false,
            failures: Vec::new(),
        }
    }

    fn checked(failures: Vec<String>) -> Self {
        Self {
            applicable: true,
            failures,
        }
    }
}

pub struct Invariant {
    pub number: usize,
    pub title: &'static str,
    pub class: Class,
    pub check: fn(&GeneratedProject) -> Verdict,
}

/// The per-project half of §5.2. Invariant 15 is catalogue-wide and lives in
/// [`diagnostic_exit_classes`].
pub const INVARIANTS: &[Invariant] = &[
    Invariant {
        number: 1,
        title: "emitted code carries no `unsafe` tokens",
        class: Class::Rust,
        check: no_unsafe,
    },
    Invariant {
        number: 2,
        title: "emitted code does not clone raw peripherals",
        class: Class::Rust,
        check: no_clone_unchecked,
    },
    Invariant {
        number: 3,
        title: "every bound resource has exactly one storage static",
        class: Class::Rust,
        check: one_storage_per_resource,
    },
    Invariant {
        number: 4,
        title: "the station is built before the client that borrows it",
        class: Class::Rust,
        check: station_before_client,
    },
    Invariant {
        number: 5,
        title: "every deferred factory reads every field",
        class: Class::Rust,
        check: factory_reads_every_field,
    },
    Invariant {
        number: 6,
        title: "deferred devices are wrapped by the runtime",
        class: Class::Rust,
        check: deferred_wrapping,
    },
    Invariant {
        number: 7,
        title: "every manifest names runtime features that exist",
        class: Class::Cargo,
        check: manifest_features_exist,
    },
    Invariant {
        number: 8,
        title: "every constructed device and service is a declared field",
        class: Class::Rust,
        check: fields_match_construction,
    },
    Invariant {
        number: 9,
        title: "every pin a diagram wires is a claimed peripheral",
        class: Class::Wokwi,
        check: diagram_pins_are_claimed,
    },
    Invariant {
        number: 10,
        title: "partitions exist exactly for an OTA project, in order",
        class: Class::Partitions,
        check: partitions_match_ota,
    },
    Invariant {
        number: 11,
        title: "the runtime features are exactly the emitted API's needs",
        class: Class::Cargo,
        check: runtime_features_match_usage,
    },
    Invariant {
        number: 12,
        title: "the `device!` expansion matches the runtime's device wrapper",
        class: Class::Rust,
        check: device_macro_matches_wrapper,
    },
    Invariant {
        number: 13,
        title: "`esp_hal` paths stay in `main()` and the claim parameters",
        class: Class::Rust,
        check: hal_paths_stay_in_main,
    },
    Invariant {
        number: 14,
        title: "every emitted call is a complete, parseable expression",
        class: Class::Rust,
        check: complete_expressions,
    },
];

/// The suite-level half. `INVARIANTS.len() + SUITE_INVARIANTS` is the "15/15"
/// the plan asks for.
pub const SUITE_INVARIANTS: usize = 1;

// 1. The HAL seam is closed: emitted code takes every peripheral by value, so
// no `unsafe` token survives in what a project compiles.
fn no_unsafe(golden: &GeneratedProject) -> Verdict {
    let files = golden.emitted();
    if files.is_empty() {
        return Verdict::skipped();
    }
    let mut failures = Vec::new();
    for (file, text) in files {
        let found = text.matches("unsafe").count();
        if found > 0 {
            failures.push(format!("  {}/{file}: {found} `unsafe` tokens", golden.slug));
        }
    }
    Verdict::checked(failures)
}

// 2. There is no registry funnel left: no `PeripheralRegistry`, no
// `registry.peripherals` field access, no `clone_unchecked`.
fn no_clone_unchecked(golden: &GeneratedProject) -> Verdict {
    let files = golden.emitted();
    if files.is_empty() {
        return Verdict::skipped();
    }
    let mut failures = Vec::new();
    for needle in [
        "clone_unchecked",
        "registry.peripherals",
        "PeripheralRegistry",
    ] {
        for (file, text) in &files {
            let found = text.matches(needle).count();
            if found > 0 {
                failures.push(format!(
                    "  {}/{file}: `{needle}` occurs {found} times; device construction must \
                     take peripherals by value",
                    golden.slug
                ));
            }
        }
    }
    Verdict::checked(failures)
}

// 3. One `static __<ID>_STORAGE` per bound resource; none duplicated.
fn one_storage_per_resource(golden: &GeneratedProject) -> Verdict {
    let Some(text) = golden.read("src/generated.rs") else {
        return Verdict::skipped();
    };
    let mut failures = Vec::new();
    let mut seen = BTreeSet::new();
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("static ") else {
            continue;
        };
        let Some((name, _)) = rest.split_once(':') else {
            continue;
        };
        if !seen.insert(name.trim().to_string()) {
            failures.push(format!(
                "  {}: `{}` is declared twice",
                golden.slug,
                name.trim()
            ));
        }
    }
    Verdict::checked(failures)
}

// 4. `Home` (station) is constructed before each `Client` that names it.
fn station_before_client(golden: &GeneratedProject) -> Verdict {
    let Some(text) = golden.read("src/generated.rs") else {
        return Verdict::skipped();
    };
    let Some(services) = block_after(&text, "impl Services") else {
        return Verdict::skipped();
    };
    let clients: Vec<usize> = ["Client::new_in(", "Client::new("]
        .into_iter()
        .filter_map(|needle| services.find(needle))
        .collect();
    let Some(&client) = clients.iter().min() else {
        return Verdict::skipped();
    };
    let mut failures = Vec::new();
    match services.find("WifiStation::new(") {
        None => failures.push(format!(
            "  {}: a client is built with no station",
            golden.slug
        )),
        Some(station) if station > client => failures.push(format!(
            "  {}: the client is constructed before `WifiStation::new`",
            golden.slug
        )),
        Some(_) => {
            if !services[client..].contains("home.") {
                failures.push(format!(
                    "  {}: the client does not read the station it was built after",
                    golden.slug
                ));
            }
        }
    }
    Verdict::checked(failures)
}

// 5. Every deferred factory field appears in its `DeferredInit::init` body.
fn factory_reads_every_field(golden: &GeneratedProject) -> Verdict {
    let Some(text) = golden.read("src/generated.rs") else {
        return Verdict::skipped();
    };
    let mut failures = Vec::new();
    let mut applicable = false;
    for chunk in text.split("pub struct ").skip(1) {
        let name: String = chunk
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if !name.ends_with("Factory") {
            continue;
        }
        applicable = true;
        let Some(fields) = block_after(&text, &format!("pub struct {name}")) else {
            failures.push(format!("  {}: {name} has no body", golden.slug));
            continue;
        };
        let fields: Vec<&str> = fields
            .lines()
            .filter_map(|line| {
                let line = line.trim();
                let (field, _) = line.split_once(':')?;
                (!field.contains(char::is_whitespace)).then_some(field)
            })
            .collect();
        let Some(init) = block_after(&text, &format!("DeferredInit for {name}")) else {
            failures.push(format!(
                "  {}: {name} has no DeferredInit impl",
                golden.slug
            ));
            continue;
        };
        for field in fields {
            if !init.contains(&format!("self.{field}")) {
                failures.push(format!(
                    "  {}: {name}::init never reads `self.{field}`",
                    golden.slug
                ));
            }
        }
    }
    if applicable {
        Verdict::checked(failures)
    } else {
        Verdict::skipped()
    }
}

// 6. Embassy devices are `AsyncMutex<AsyncDeferred<..>>`; blocking devices are
// `Deferred<..>` and never async.
fn deferred_wrapping(golden: &GeneratedProject) -> Verdict {
    let Some(text) = golden.read("src/generated.rs") else {
        return Verdict::skipped();
    };
    let Some(devices) = block_after(&text, "pub struct Devices") else {
        return Verdict::skipped();
    };
    let mut failures = Vec::new();
    let mut applicable = false;
    for (name, ty) in fields(devices)
        .into_iter()
        .filter(|(_, ty)| ty.contains("Deferred"))
    {
        applicable = true;
        if golden.is_embassy() {
            if !(ty.contains("AsyncMutex<") && ty.contains("AsyncDeferred<")) {
                failures.push(format!(
                    "  {}: embassy deferred `{name}` is not an AsyncMutex<AsyncDeferred<..>>",
                    golden.slug
                ));
            }
        } else if ty.contains("AsyncMutex") || !ty.contains("Deferred<") {
            failures.push(format!(
                "  {}: blocking deferred `{name}` took an async wrapper",
                golden.slug
            ));
        }
    }
    if applicable {
        Verdict::checked(failures)
    } else {
        Verdict::skipped()
    }
}

// 7. Every runtime feature a manifest asks for exists in the runtime crate.
fn manifest_features_exist(golden: &GeneratedProject) -> Verdict {
    let Some(text) = golden.read("Cargo.toml") else {
        return Verdict::skipped();
    };
    let runtime = std::fs::read_to_string(workspace_root().join("espforge-runtime/Cargo.toml"))
        .expect("the runtime manifest exists");
    let runtime: toml::Value = toml::from_str(&runtime).expect("the runtime manifest parses");
    let known: BTreeSet<&str> = runtime["features"]
        .as_table()
        .expect("the runtime declares `[features]`")
        .keys()
        .map(String::as_str)
        .collect();

    let mut failures = Vec::new();
    let manifest: toml::Value = match toml::from_str(&text) {
        Ok(manifest) => manifest,
        Err(error) => {
            return Verdict::checked(vec![format!(
                "  {}: Cargo.toml does not parse: {error}",
                golden.slug
            )]);
        }
    };
    if manifest["package"]["name"].as_str().is_none() {
        failures.push(format!("  {}: no `[package] name`", golden.slug));
    }
    let Some(runtime_dep) = manifest["dependencies"]["espforge-runtime"].as_table() else {
        failures.push(format!("  {}: does not depend on the runtime", golden.slug));
        return Verdict::checked(failures);
    };
    for feature in runtime_dep
        .get("features")
        .and_then(|features| features.as_array())
        .into_iter()
        .flatten()
        .filter_map(|feature| feature.as_str())
    {
        if !known.contains(feature) {
            failures.push(format!(
                "  {}: asks for runtime feature `{feature}`, which does not exist",
                golden.slug
            ));
        }
    }
    Verdict::checked(failures)
}

// 8. Every `# devices`/`# services` element has a `Self { … }` field, and no
// constructor sets a field the struct does not declare.
fn fields_match_construction(golden: &GeneratedProject) -> Verdict {
    let Some(text) = golden.read("src/generated.rs") else {
        return Verdict::skipped();
    };
    let mut failures = Vec::new();
    let mut applicable = false;
    for name in ["Devices", "Services"] {
        let Some(body) = block_after(&text, &format!("pub struct {name}")) else {
            continue;
        };
        applicable = true;
        let declared: BTreeSet<String> = fields(body).into_iter().map(|(field, _)| field).collect();
        let Some(implementation) = block_after(&text, &format!("impl {name}")) else {
            // An empty struct has nothing to build and no `impl` at all.
            if !declared.is_empty() {
                failures.push(format!(
                    "  {}: `{name}` declares fields but has no `impl {name}`",
                    golden.slug
                ));
            }
            continue;
        };
        let Some(construction) = self_literal(implementation) else {
            failures.push(format!(
                "  {}: `impl {name}` never builds a `Self {{ .. }}`",
                golden.slug
            ));
            continue;
        };
        let built = construction_keys(construction);
        for field in declared.difference(&built) {
            failures.push(format!(
                "  {}: `{name}.{field}` is declared but never constructed",
                golden.slug
            ));
        }
        for field in built.difference(&declared) {
            failures.push(format!(
                "  {}: `{name}` constructor sets undeclared field `{field}`",
                golden.slug
            ));
        }
    }
    if applicable {
        Verdict::checked(failures)
    } else {
        Verdict::skipped()
    }
}

// 9. Every `esp:<n>` a diagram wires is one of the pins `Devices::new` claims,
// and the board part is the one the chip registry names.
fn diagram_pins_are_claimed(golden: &GeneratedProject) -> Verdict {
    let Some(text) = golden.read("diagram.json") else {
        return Verdict::skipped();
    };
    let mut failures = Vec::new();
    let diagram: serde_json::Value = match serde_json::from_str(&text) {
        Ok(diagram) => diagram,
        Err(error) => {
            return Verdict::checked(vec![format!(
                "  {}: diagram.json does not parse: {error}",
                golden.slug
            )]);
        }
    };
    let parts = diagram["parts"].as_array().cloned().unwrap_or_default();
    if parts.is_empty() {
        failures.push(format!("  {}: diagram has no parts", golden.slug));
    }
    let Some(board) = parts.first() else {
        return Verdict::checked(failures);
    };
    if board["id"].as_str() != Some("esp") {
        failures.push(format!(
            "  {}: the first part is not the board (`id` is {:?})",
            golden.slug, board["id"]
        ));
    }
    let expected = espforge_schema::chips::def(golden.chip())
        .map(|def| def.wokwi_board.as_str())
        .unwrap_or("<unknown chip>");
    if board["type"].as_str() != Some(expected) {
        failures.push(format!(
            "  {}: board is {:?}, the chip registry says `{expected}`",
            golden.slug, board["type"]
        ));
    }
    let mut seen_ids = BTreeSet::new();
    for part in &parts {
        match part["id"].as_str() {
            Some(id) if !seen_ids.insert(id.to_string()) => {
                failures.push(format!("  {}: part id `{id}` is used twice", golden.slug));
            }
            None => failures.push(format!("  {}: a part has no id", golden.slug)),
            _ => {}
        }
    }

    let claimed: BTreeSet<String> = golden
        .read("src/generated.rs")
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("GPIO")?;
            let (digits, _) = rest.split_once(':')?;
            digits
                .chars()
                .all(|c| c.is_ascii_digit())
                .then(|| digits.to_string())
        })
        .collect();
    for connection in diagram["connections"].as_array().into_iter().flatten() {
        for endpoint in connection.as_array().into_iter().flatten() {
            let Some(endpoint) = endpoint.as_str() else {
                continue;
            };
            let Some(pin) = esp_pin(endpoint) else {
                continue;
            };
            if !claimed.contains(pin) {
                failures.push(format!(
                    "  {}: diagram wires `esp:{pin}`, which `Devices::new` never claims",
                    golden.slug
                ));
            }
        }
    }
    Verdict::checked(failures)
}

/// The numeric pin of an `esp:<n>` endpoint. Power rails (`esp:3V3.1`) and the
/// console (`esp:TX`) are not GPIO claims.
fn esp_pin(endpoint: &str) -> Option<&str> {
    let pin = endpoint.strip_prefix("esp:")?;
    (!pin.is_empty() && pin.chars().all(|c| c.is_ascii_digit())).then_some(pin)
}

// 10. `partitions.csv` is present exactly for an OTA project, and its offsets
// are strictly increasing.
fn partitions_match_ota(golden: &GeneratedProject) -> Verdict {
    let text: String = golden
        .rust_files()
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    let ota = text.contains("espforge_runtime::Ota");
    let present = golden.has("partitions.csv");
    let mut failures = Vec::new();
    if ota != present {
        failures.push(format!(
            "  {}: the project {} OTA, but partitions.csv is {}",
            golden.slug,
            if ota { "declares" } else { "does not declare" },
            if present { "written" } else { "missing" }
        ));
    }
    if present {
        let table = golden.read("partitions.csv").expect("read partitions.csv");
        let mut previous: Option<u64> = None;
        for line in table.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some(field) = line.split(',').nth(3) else {
                failures.push(format!(
                    "  {}: partition row `{line}` has 3 fields",
                    golden.slug
                ));
                continue;
            };
            let offset = field
                .trim()
                .strip_prefix("0x")
                .and_then(|hex| u64::from_str_radix(hex, 16).ok());
            let Some(offset) = offset else {
                failures.push(format!(
                    "  {}: partition row `{line}` has no hex offset",
                    golden.slug
                ));
                continue;
            };
            if let Some(previous) = previous
                && offset <= previous
            {
                failures.push(format!(
                    "  {}: partition offset {offset:#x} does not follow {previous:#x}",
                    golden.slug
                ));
            }
            previous = Some(offset);
        }
    }
    Verdict::checked(failures)
}

// 11. The manifest's runtime features are exactly the union the emitted API
// needs: nothing speculative, nothing missing. Derived from the emitted text,
// not from the lowering that also produced the manifest, so this is not
// circular.
fn runtime_features_match_usage(golden: &GeneratedProject) -> Verdict {
    let Some(text) = golden.read("Cargo.toml") else {
        return Verdict::skipped();
    };
    let manifest: toml::Value = match toml::from_str(&text) {
        Ok(manifest) => manifest,
        Err(error) => {
            return Verdict::checked(vec![format!(
                "  {}: Cargo.toml does not parse: {error}",
                golden.slug
            )]);
        }
    };
    let listed: BTreeSet<String> = manifest["dependencies"]["espforge-runtime"]
        .get("features")
        .and_then(|features| features.as_array())
        .into_iter()
        .flatten()
        .filter_map(|feature| feature.as_str())
        .map(str::to_string)
        .collect();

    let code: String = golden
        .rust_files()
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    let mut needed = BTreeSet::new();
    if golden.is_embassy() {
        needed.insert("embassy".to_string());
    }
    for (feature, needle) in [
        ("wifi", "WifiStation"),
        ("http-client", "HttpClient"),
        ("https-client", "HttpsClient"),
        ("ws-client", "WsClient"),
        ("wss-client", "WssClient"),
        ("ntp", "NtpClient"),
        ("ota", "espforge_runtime::Ota"),
        ("rmt", "espforge_runtime::Rmt"),
        ("pcnt", "espforge_runtime::Pcnt"),
    ] {
        if code.contains(needle) {
            needed.insert(feature.to_string());
        }
    }

    let mut failures = Vec::new();
    for missing in needed.difference(&listed) {
        failures.push(format!(
            "  {}: emitted code needs runtime feature `{missing}`, which Cargo.toml omits",
            golden.slug
        ));
    }
    for extra in listed.difference(&needed) {
        failures.push(format!(
            "  {}: Cargo.toml asks for `{extra}`, which no emitted API uses",
            golden.slug
        ));
    }
    Verdict::checked(failures)
}

// 12. The `device!` macro expands to the accessor its devices actually have:
// `&mut` for blocking, `lock().await` for an embassy `AsyncMutex`, and the
// shared-reference spelling on a board with no devices.
fn device_macro_matches_wrapper(golden: &GeneratedProject) -> Verdict {
    let (Some(lib), Some(generated)) = (golden.read("src/lib.rs"), golden.read("src/generated.rs"))
    else {
        return Verdict::skipped();
    };
    let mut failures = Vec::new();
    let has_devices = block_after(&generated, "pub struct Devices")
        .map(|body| !fields(body).is_empty())
        .unwrap_or(false);
    let Some(mac) = block_after(&lib, "macro_rules! device") else {
        return Verdict::checked(vec![format!("  {}: no `device!` macro", golden.slug)]);
    };
    if !mac.contains("($ctx:expr, $name:ident)") {
        failures.push(format!(
            "  {}: `device!` does not take `($ctx:expr, $name:ident)`",
            golden.slug
        ));
    }
    let expansion = mac.split("=>").nth(1).unwrap_or("");
    match (has_devices, golden.is_embassy()) {
        (true, true) => {
            if !(expansion.contains("lock()") && expansion.contains("await")) {
                failures.push(format!(
                    "  {}: an embassy board's `device!` does not await the AsyncMutex",
                    golden.slug
                ));
            }
        }
        (true, false) => {
            if !expansion.contains("& mut") {
                failures.push(format!(
                    "  {}: a blocking board's `device!` does not hand out `&mut`",
                    golden.slug
                ));
            }
        }
        (false, _) => {
            if expansion.contains("mut") || expansion.contains("lock") {
                failures.push(format!(
                    "  {}: a board with no devices uses a mutable/async accessor",
                    golden.slug
                ));
            }
            if !expansion.contains("& $ctx") {
                failures.push(format!(
                    "  {}: a board with no devices should share `&$ctx`",
                    golden.slug
                ));
            }
        }
    }
    Verdict::checked(failures)
}

// 13. `esp_hal` spelling is confined to `main()`'s entry points and the
// `Devices::new` claim parameters. Phase B's landing shape keeps the handle
// types in that signature; nothing else may name the HAL.
const MAIN_HAL_PATHS: [&str; 6] = [
    "esp_hal::init",
    "esp_hal::Config::default",
    "esp_hal::peripherals::",
    "esp_hal::delay::Delay::new",
    "esp_hal::timer::timg::TimerGroup",
    "esp_hal::main",
];

fn hal_paths_stay_in_main(golden: &GeneratedProject) -> Verdict {
    let mut failures = Vec::new();
    let mut applicable = false;
    if let Some(generated) = golden.read("src/generated.rs") {
        applicable = true;
        for (offset, _) in generated.match_indices("esp_hal::") {
            let path = rust_path(&generated[offset..]);
            if !path.starts_with("esp_hal::peripherals::") {
                failures.push(format!(
                    "  {}/src/generated.rs: `{path}` is outside the claim parameters",
                    golden.slug
                ));
            }
        }
    }
    if let Some(main) = golden.read("src/bin/main.rs") {
        applicable = true;
        for (offset, _) in main.match_indices("esp_hal::") {
            let path = rust_path(&main[offset..]);
            if !MAIN_HAL_PATHS
                .iter()
                .any(|allowed| path.starts_with(allowed))
            {
                failures.push(format!(
                    "  {}/src/bin/main.rs: `{path}` is not an allowed entry point",
                    golden.slug
                ));
            }
        }
    }
    if applicable {
        Verdict::checked(failures)
    } else {
        Verdict::skipped()
    }
}

/// A Rust path as spelled in the source: the run of identifier/`::` characters
/// at the front of `text`.
fn rust_path(text: &str) -> &str {
    let end = text
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'))
        .unwrap_or(text.len());
    &text[..end]
}

// 14. Every catalogue-derived call is a complete expression: no template hole
// survives into the output, and every emitted Rust file parses. Parsing is the
// check the whole-file `prettyplease` round trip cannot make — a stray `}` in
// one hole would still parse as some other program.
const UNFILLED_HOLES: [&str; 6] = [
    "{peripheral}",
    "{pin:",
    "{param:",
    "{resource",
    "{slot",
    "{id}",
];

fn complete_expressions(golden: &GeneratedProject) -> Verdict {
    let files = golden.rust_files();
    if files.is_empty() {
        return Verdict::skipped();
    }
    let mut failures = Vec::new();
    for (file, text) in files {
        for hole in UNFILLED_HOLES {
            if text.contains(hole) {
                failures.push(format!(
                    "  {}/{file}: unfilled template hole `{hole}`",
                    golden.slug
                ));
            }
        }
        if let Err(error) = syn::parse_file(&text) {
            failures.push(format!(
                "  {}/{file}: does not parse as Rust: {error}",
                golden.slug
            ));
        }
    }
    Verdict::checked(failures)
}

/// Invariant 15 (suite-level, not per golden): every diagnostic code classifies
/// into exactly one exit class. `E…` is a user error (exit 1), `W…` is a
/// warning (exit 0), and exactly one `E13xx` code is the internal failure that
/// `generate` reports instead of aborting (exit 2).
pub fn diagnostic_exit_classes() -> Vec<String> {
    let mut failures = Vec::new();
    let mut internal = 0usize;
    for code in espforge_diagnostics::codes::ALL {
        let spelling = code.as_str();
        let bytes = spelling.as_bytes();
        if bytes.len() != 5 || !bytes[1..].iter().all(u8::is_ascii_digit) {
            failures.push(format!("  `{spelling}` is not `E`/`W` + four digits"));
            continue;
        }
        match bytes[0] {
            b'E' => {}
            b'W' => {}
            other => failures.push(format!("  `{spelling}` starts with `{}`", other as char)),
        }
        if spelling.starts_with("E13") {
            internal += 1;
        }
    }
    if internal != 1 {
        failures.push(format!(
            "  {internal} internal (`E13xx`) codes; the exit-2 class must have exactly one"
        ));
    }
    if !espforge_diagnostics::codes::ALL
        .iter()
        .any(|code| code.as_str() == "E1301")
    {
        failures.push("  `E1301` (`INTERNAL`) is missing".to_string());
    }
    failures
}

// -- helpers ---------------------------------------------------------------

/// `(name, type)` for every `pub name: Type` line of a struct body.
fn fields(body: &str) -> Vec<(String, String)> {
    body.lines()
        .filter_map(|line| line.trim().strip_prefix("pub "))
        .filter_map(|line| {
            let (name, ty) = line.split_once(':')?;
            let name = name.trim();
            (!name.is_empty() && !name.contains(char::is_whitespace))
                .then(|| (name.to_string(), ty.trim().to_string()))
        })
        .collect()
}

/// The body of the `Self { … }` literal in an `impl` block. The function
/// signature spells `-> Self {` first, so that occurrence is skipped.
fn self_literal(implementation: &str) -> Option<&str> {
    for (offset, _) in implementation.match_indices("Self {") {
        let before = implementation[..offset].trim_end();
        if before.ends_with("->") {
            continue;
        }
        let body = brace_body(&implementation[offset + "Self ".len()..])?;
        return Some(body);
    }
    None
}

/// The keys of a `Self { … }` literal, including the shorthand form
/// (`Self { home }`), skipping nested struct literals and calls.
fn construction_keys(body: &str) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    let mut depth = 0usize;
    let mut current = String::new();
    for ch in body.chars() {
        match ch {
            '(' | '[' | '{' => {
                depth += 1;
                current.push(ch);
            }
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                current.push(ch);
            }
            ',' if depth == 0 => {
                push_key(&current, &mut keys);
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    push_key(&current, &mut keys);
    keys
}

fn push_key(part: &str, keys: &mut BTreeSet<String>) {
    let name = part.split(':').next().unwrap_or("").trim();
    if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        keys.insert(name.to_string());
    }
}

/// Run one invariant over every generated project, naming the project on each
/// failure. A check that does not apply to a project contributes nothing.
pub fn failures(invariant: &Invariant) -> Vec<String> {
    let mut failures = Vec::new();
    for project in generated_projects() {
        let verdict = (invariant.check)(&project);
        if !verdict.applicable {
            continue;
        }
        failures.extend(verdict.failures);
    }
    failures
}
