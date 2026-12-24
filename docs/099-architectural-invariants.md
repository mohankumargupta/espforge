# espforge-core

These rules keep espforge-core pure, deterministic, and fast to compile on ARM64:

Strict Stage 1 / Stage 2 / Stage 3 Separation:

Stage 1 (parse) remains purely syntactic.
Stage 2 (resolve) consumes &RawProject + an explicit EnvSource (and optional CLI Overrides) and produces Result<ResolveOutcome, Vec<Diagnostic>>.
ResolvedProject is the Assembly Point: every value check, $id resolution, silicon conflict, and bus execution mode (Blocking vs. Async) is settled here.
Zero Rust syntax or espforge-runtime symbols in ResolvedProject: Stage 2 must not embed espforge_runtime::..., esp_hal::..., or Cargo feature strings inside ResolvedProject, and Stage 3 (emit) will never read KDL schemas. Keeping ResolvedProject pure hardware/config semantics lets Stage 3 change how Rust is generated (e.g., minimal using pure esp-hal vs. espforge-runtime) without touching Stage 2.
Pure Functional Core (clippy.toml & Cargo.toml):

No std::fs, std::env, std::process::Command, HashMap, or HashSet inside espforge-core production code. Use BTreeMap, BTreeSet, and Vec so diagnostic order and output IR are 100% deterministic.
Respect all workspace lints: unsafe_code = "forbid", wildcard_enum_match_arm = "deny", unwrap_used = "deny", indexing_slicing = "deny", string_slice = "deny", struct_excessive_bools = "deny", allow_attributes = "deny". Never use #[allow(...)]; use #[expect(..., reason = "...")] only when strictly justified.
Lean Dependencies on ARM64:

Keep espforge-core limited to winnow, annotate-snippets, and kdl (v6.7, configured with default-features = false, features = ["span"] so it reuses winnow 1.0 and pulls no serde).
Do not add serde, thiserror, anyhow, regex, rhai, starlark, esp-metadata-generated, build.rs codegen, or xtask codegen—keep Stage 2 simple and fast to compile.
