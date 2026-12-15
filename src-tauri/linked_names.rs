// Shared by src-tauri/build.rs, crates/tekwave-cli/build.rs and the tests (via include!).
// Lists the crates compiled into a root package for one target, from "cargo tree", which resolves
// features the way the build does (resolver 2). "cargo metadata" merges the features of build
// scripts and proc-macros into the app's copy of a crate, which wrongly listed Tauri's
// compile-time HTML tools (dom_query, cssparser, selectors, dtoa-short) as linked.

/// The arguments for "cargo tree" that list what root_name links on target: normal dependencies
/// only (no build or dev), proc-macros and everything below them left out, one crate per line.
#[allow(dead_code)]
fn tree_args(target: &str, root_name: &str) -> Vec<String> {
    ["tree", "--locked", "-p", root_name, "--target", target, "-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// Sorted crate names from "cargo tree --prefix none --format {p}" output, or why not.
fn linked_names(tree: &str, root_name: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = tree
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let name = it.next()?;
            let ver = it.next()?;
            (ver.starts_with('v') && ver[1..].starts_with(|c: char| c.is_ascii_digit())).then(|| name.to_string())
        })
        .collect();
    if !out.iter().any(|n| n == root_name) {
        return Err(format!("{root_name} not found in cargo tree output"));
    }
    out.sort();
    out.dedup();
    if out.len() < 2 {
        return Err(format!("no dependencies found for {root_name}"));
    }
    Ok(out)
}

/// Runs cargo tree for manifest's workspace. Tries offline first, then online.
#[allow(dead_code)]
fn tree_linked_names(manifest: &std::path::Path, target: &str, root_name: &str) -> Result<Vec<String>, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut errors = Vec::new();
    for offline in [true, false] {
        let mut cmd = std::process::Command::new(&cargo);
        cmd.args(tree_args(target, root_name)).arg("--manifest-path").arg(manifest);
        if offline {
            cmd.arg("--offline");
        }
        // Do not share the parent build's jobserver handles with the nested cargo.
        cmd.env_remove("CARGO_MAKEFLAGS");
        cmd.env_remove("MAKEFLAGS");
        match cmd.output() {
            Ok(o) if o.status.success() => match linked_names(&String::from_utf8_lossy(&o.stdout), root_name) {
                Ok(names) => return Ok(names),
                Err(e) => errors.push(format!("cargo tree (offline={offline}) ran but {e}")),
            },
            Ok(o) => errors.push(format!("cargo tree (offline={offline}) exited with {}: {}", o.status, String::from_utf8_lossy(&o.stderr).trim())),
            Err(e) => errors.push(format!("could not start {cargo} tree (offline={offline}): {e}")),
        }
    }
    Err(errors.join(" | "))
}

/// The list for this build. If TEKWAVE_TREE_DIR holds a saved "<root_name>.txt" made with
/// tree_args for this same target (TEKWAVE_TREE_TARGET), it is used and cargo is not started
/// again from inside the build. Otherwise cargo tree runs here. Stops the build with the exact
/// reason if no correct list can be made.
#[allow(dead_code)]
fn build_linked_names(manifest: &std::path::Path, target: &str, root_name: &str) -> Vec<String> {
    println!("cargo:rerun-if-env-changed=TEKWAVE_TREE_DIR");
    println!("cargo:rerun-if-env-changed=TEKWAVE_TREE_TARGET");
    if let Ok(dir) = std::env::var("TEKWAVE_TREE_DIR") {
        if !dir.is_empty() {
            let path = std::path::Path::new(&dir).join(format!("{root_name}.txt"));
            println!("cargo:rerun-if-changed={}", path.display());
            let saved_target = std::env::var("TEKWAVE_TREE_TARGET").unwrap_or_default();
            if saved_target == target {
                match std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display())).and_then(|t| linked_names(&t, root_name)) {
                    Ok(names) => return names,
                    Err(e) => println!("cargo:warning=saved cargo tree unusable: {e}; running cargo tree instead"),
                }
            } else {
                println!("cargo:warning=saved cargo tree is for target '{saved_target}', this build is '{target}'; running cargo tree instead");
            }
        }
    }
    match tree_linked_names(manifest, target, root_name) {
        Ok(names) => names,
        Err(e) => panic!("cannot list the crates linked into {root_name} for {target}: {e}"),
    }
}
