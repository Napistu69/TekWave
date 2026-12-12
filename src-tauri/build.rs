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
    let names = match res {
        Ok(o) if o.status.success() => linked_names(&o.stdout).unwrap_or_default(),
        _ => Vec::new(),
    };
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
