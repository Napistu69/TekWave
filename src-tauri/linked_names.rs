// Shared by src-tauri/build.rs, crates/tekwave-cli/build.rs and the tests (via include!).
// Reads cargo metadata output (format version 1, filtered to one target platform) and lists the
// crates that are normal runtime dependencies of the root package on that target.

/// Returns the sorted crate names linked into root_name, or an error explaining why not.
fn linked_names(json: &[u8], root_name: &str) -> Result<Vec<String>, String> {
    use std::collections::{HashMap, HashSet};
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|e| format!("cargo metadata output is not JSON: {e}"))?;
    let packages = v["packages"].as_array().ok_or("cargo metadata output has no packages")?;
    let names: HashMap<&str, &str> = packages.iter().filter_map(|p| Some((p["id"].as_str()?, p["name"].as_str()?))).collect();
    let root = names
        .iter()
        .find(|(_, n)| **n == root_name)
        .map(|(id, _)| *id)
        .ok_or_else(|| format!("package {root_name} not found in cargo metadata output"))?;
    let node_list = v["resolve"]["nodes"].as_array().ok_or("cargo metadata output has no resolved dependency graph")?;
    let nodes: HashMap<&str, &serde_json::Value> = node_list.iter().filter_map(|n| Some((n["id"].as_str()?, n))).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        // A package filtered out for this target has no node; it is not linked, so skip it.
        let Some(node) = nodes.get(id) else { continue };
        let Some(deps) = node["deps"].as_array() else { continue };
        for d in deps {
            let normal = d["dep_kinds"].as_array().is_some_and(|ks| ks.iter().any(|k| k["kind"].is_null()));
            if normal {
                if let Some(p) = d["pkg"].as_str() {
                    stack.push(p);
                }
            }
        }
    }
    let mut out: Vec<String> = seen.iter().filter_map(|id| names.get(id).map(|n| n.to_string())).collect();
    out.sort();
    out.dedup();
    if out.len() < 2 {
        return Err(format!("no dependencies found for {root_name}"));
    }
    Ok(out)
}

/// Asks cargo for the resolved graph of manifest, filtered to target.
/// Tries offline first; if that fails (for example the registry index is not cached), tries online.
/// Never reads Cargo.lock directly: the lock file lists every platform's crates, including ones
/// that are not built for target.
#[allow(dead_code)]
fn metadata_linked_names(manifest: &std::path::Path, target: &str, root_name: &str) -> Result<Vec<String>, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut errors = Vec::new();
    for offline in [true, false] {
        let mut cmd = std::process::Command::new(&cargo);
        cmd.args(["metadata", "--format-version", "1", "--locked", "--filter-platform", target, "--manifest-path"]).arg(manifest);
        if offline {
            cmd.arg("--offline");
        }
        // Do not share the parent build's jobserver handles with the nested cargo.
        cmd.env_remove("CARGO_MAKEFLAGS");
        cmd.env_remove("MAKEFLAGS");
        match cmd.output() {
            Ok(o) if o.status.success() => match linked_names(&o.stdout, root_name) {
                Ok(names) => return Ok(names),
                Err(e) => errors.push(format!("cargo metadata (offline={offline}) ran but {e}")),
            },
            Ok(o) => errors.push(format!(
                "cargo metadata (offline={offline}) exited with {}: {}",
                o.status,
                String::from_utf8_lossy(&o.stderr).trim()
            )),
            Err(e) => errors.push(format!("could not start {cargo} metadata (offline={offline}): {e}")),
        }
    }
    Err(errors.join(" | "))
}

/// The list for this build. If TEKWAVE_METADATA_JSON points to a saved
/// "cargo metadata --format-version 1 --filter-platform <target>" output for this same target,
/// that file is used and cargo is not started again from inside the build. Otherwise cargo
/// metadata is run here. Stops the build with the exact reason if no correct list can be made,
/// instead of guessing from Cargo.lock.
#[allow(dead_code)]
fn build_linked_names(manifest: &std::path::Path, target: &str, root_name: &str) -> Vec<String> {
    println!("cargo:rerun-if-env-changed=TEKWAVE_METADATA_JSON");
    if let Ok(path) = std::env::var("TEKWAVE_METADATA_JSON") {
        if !path.is_empty() {
            println!("cargo:rerun-if-changed={path}");
            let saved_target = std::env::var("TEKWAVE_METADATA_TARGET").unwrap_or_default();
            println!("cargo:rerun-if-env-changed=TEKWAVE_METADATA_TARGET");
            if saved_target == target {
                match std::fs::read(&path).map_err(|e| format!("cannot read {path}: {e}")).and_then(|j| linked_names(&j, root_name)) {
                    Ok(names) => return names,
                    Err(e) => println!("cargo:warning=saved metadata {path} unusable: {e}; running cargo metadata instead"),
                }
            } else {
                println!("cargo:warning=saved metadata is for target '{saved_target}', this build is '{target}'; running cargo metadata instead");
            }
        }
    }
    match metadata_linked_names(manifest, target, root_name) {
        Ok(names) => names,
        Err(e) => panic!("cannot list the crates linked into {root_name} for {target}: {e}"),
    }
}
