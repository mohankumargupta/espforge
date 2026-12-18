//! Developer gates for the espforge workspace. Zero runtime dependencies.
//!
//! Commands: `layers`, `ci`, `compat capture`, `compat verify`.

mod compat;
mod layers;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("");
    let code = match command {
        "layers" => layers::run(),
        "ci" => ci(),
        "compat" => compat::run(&args[1..]),
        "--help" | "-h" | "help" | "" => {
            println!(
                "usage: cargo xtask <command>\n\ncommands:\n  layers   check layer imports and dependency budget\n  ci       fmt + clippy + workspace tests + layers\n  compat   capture/verify the old-vs-new compatibility corpus"
            );
            0
        }
        other => {
            eprintln!("xtask: unknown command `{other}`");
            2
        }
    };
    std::process::exit(code);
}

/// fmt, clippy, workspace tests, layer check. Stops at the first failure.
fn ci() -> i32 {
    let root = layers::workspace_root();
    let steps: [(&str, Vec<&str>); 3] = [
        ("fmt", vec!["fmt", "--all", "--", "--check"]),
        (
            "clippy",
            vec![
                "clippy",
                "--workspace",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
        ),
        ("test", vec!["test", "--workspace"]),
    ];
    for (name, args) in steps {
        println!("xtask ci: {name}");
        let status = std::process::Command::new("cargo")
            .args(&args)
            .current_dir(&root)
            .status();
        match status {
            Ok(status) if status.success() => {}
            Ok(status) => {
                eprintln!("xtask ci: `{name}` failed with {status}");
                return status.code().unwrap_or(1);
            }
            Err(error) => {
                eprintln!("xtask ci: cannot run cargo for `{name}`: {error}");
                return 2;
            }
        }
    }
    println!("xtask ci: layers");
    let code = layers::run();
    if code != 0 {
        return code;
    }
    println!("xtask ci: ok");
    0
}
