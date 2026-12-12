//! Build script: Tauri's own setup, plus a list of every crate linked into the app so
//! "TekWave --diagnose" can prove no network, telemetry or ASIO crate is compiled in.
use std::collections::{HashMap, HashSet};
use std::process::Command;

fn main() {
    write_linked_crates();
    tauri_build::build()
}

fn write_linked_crates() {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("linked-crates.txt");
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("Cargo.toml");
    let target = std::env::var("TARGET").unwrap();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    println!("cargo:rerun-if-changed=../Cargo.lock");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let res = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--offline", "--filter-platform", &target, "--manifest-path"])
        .arg(&manifest)
        .output();
    let lock = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../Cargo.lock");
    let mut names = match res {
        Ok(o) if o.status.success() => linked_names(&o.stdout).unwrap_or_default(),
        _ => Vec::new(),
    };
    if names.is_empty() {
        names = linked_names_from_lock(&lock, "tekwave").unwrap_or_default();
    }
    std::fs::write(out, names.join("\n")).unwrap();
}

/// Walk normal (linked) dependencies from the tekwave package through the resolved graph.
fn linked_names(json: &[u8]) -> Option<Vec<String>> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let names: HashMap<&str, &str> = v["packages"].as_array()?.iter().filter_map(|p| Some((p["id"].as_str()?, p["name"].as_str()?))).collect();
    let root = names.iter().find(|(_, n)| **n == "tekwave").map(|(id, _)| *id)?;
    let nodes: HashMap<&str, &serde_json::Value> = v["resolve"]["nodes"].as_array()?.iter().filter_map(|n| Some((n["id"].as_str()?, n))).collect();
    let mut seen = HashSet::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        for d in nodes.get(id)?["deps"].as_array()? {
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
    Some(out)
}

/// Fallback: walk Cargo.lock directly if `cargo metadata` is unavailable inside a locked CI build.
fn linked_names_from_lock(lock_path: &std::path::Path, root_name: &str) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(lock_path).ok()?;
    let mut deps_map: HashMap<String, Vec<String>> = HashMap::new();
    let mut cur_name: Option<String> = None;
    let mut in_deps = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line == "[[package]]" {
            cur_name = None;
            in_deps = false;
            continue;
        }
        if let Some(rest) = line.strip_prefix("name = \"") {
            if let Some(name) = rest.strip_suffix('"') {
                cur_name = Some(name.to_string());
                deps_map.entry(name.to_string()).or_default();
            }
            continue;
        }
        if line.starts_with("dependencies = [") {
            in_deps = true;
            if line.ends_with(']') {
                in_deps = false;
            }
            continue;
        }
        if in_deps {
            if line == "]" {
                in_deps = false;
                continue;
            }
            let trimmed = line.trim_end_matches(',').trim().trim_matches('"');
            if let Some(dep_name) = trimmed.split_whitespace().next() {
                if let Some(ref pkg) = cur_name {
                    deps_map.entry(pkg.clone()).or_default().push(dep_name.to_string());
                }
            }
        }
    }
    if !deps_map.contains_key(root_name) {
        return None;
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut stack = vec![root_name.to_string()];
    while let Some(pkg) = stack.pop() {
        if !seen.insert(pkg.clone()) {
            continue;
        }
        if let Some(children) = deps_map.get(&pkg) {
            for c in children {
                if !seen.contains(c) {
                    stack.push(c.clone());
                }
            }
        }
    }
    let mut out: Vec<String> = seen.into_iter().collect();
    out.sort();
    Some(out)
}
