#![allow(clippy::disallowed_methods, clippy::disallowed_types, clippy::disallowed_macros,
         reason = "TESTS: an integration test, never part of the app")]
//! Which of our crates each crate may depend on, read from `cargo metadata`
//! (every dependency kind, every target table, renamed ones by their package
//! name): the app never depends on the workers or the `snapflare` binary, so
//! no blocking job can run on the loop's thread; the workers depend only on
//! core and platform; and core depends on none of our crates.

use std::process::Command;

use serde_json::Value;

/// The workspace's own packages.
const OURS: [&str; 5] = ["snapflare", "snapflare-app", "snapflare-core", "snapflare-platform", "snapflare-workers"];

/// The workspace's packages as `cargo metadata` resolves them.
fn packages() -> Vec<Value> {
    let out = Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo metadata starts");
    assert!(out.status.success(), "cargo metadata failed: {}", String::from_utf8_lossy(&out.stderr));
    let meta: Value = serde_json::from_slice(&out.stdout).expect("cargo metadata prints JSON");
    meta["packages"].as_array().expect("a package list").clone()
}

/// Our packages that `name` lists as a dependency of any kind.
fn ours_listed_by(packages: &[Value], name: &str) -> Vec<String> {
    let package = packages.iter().find(|p| p["name"] == name).unwrap_or_else(|| panic!("{name} is not in the workspace"));
    let mut listed: Vec<String> = package["dependencies"].as_array().expect("a dependency list").iter()
        .filter_map(|d| d["name"].as_str())
        .filter(|n| OURS.contains(n))
        .map(str::to_owned)
        .collect();
    listed.sort();
    listed.dedup();
    listed
}

#[test]
fn every_crate_of_ours_is_checked() {
    let packages = packages();
    for name in OURS {
        ours_listed_by(&packages, name);
    }
}

#[test]
fn the_app_never_depends_on_the_workers_or_the_binary() {
    let listed = ours_listed_by(&packages(), "snapflare-app");
    assert!(!listed.iter().any(|n| n == "snapflare" || n == "snapflare-workers"), "snapflare-app lists {listed:?}");
}

#[test]
fn the_workers_depend_only_on_core_and_platform() {
    let listed = ours_listed_by(&packages(), "snapflare-workers");
    assert_eq!(listed, ["snapflare-core", "snapflare-platform"], "snapflare-workers lists {listed:?}");
}

/// The soak driver is never in a shipped build: no crate has `soak` among
/// its default features or turns it on in a crate it depends on, so only
/// `--features soak` on the command line builds it.
#[test]
fn the_default_build_has_no_soak_code() {
    let packages = packages();
    for p in &packages {
        let name = p["name"].as_str().unwrap_or("?");
        let defaults: Vec<&str> = p["features"]["default"].as_array().map(|d| d.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        assert!(!defaults.iter().any(|f| f.contains("soak")), "{name}'s default features: {defaults:?}");
        for d in p["dependencies"].as_array().expect("a dependency list") {
            let features: Vec<&str> = d["features"].as_array().map(|f| f.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            assert!(!features.contains(&"soak"), "{name} turns on soak in {}", d["name"]);
        }
    }
    let root = packages.iter().find(|p| p["name"] == "snapflare").expect("the snapflare package");
    assert!(root["features"]["soak"].is_array(), "the snapflare crate has the soak feature");
}

#[test]
fn core_depends_on_none_of_our_crates() {
    let listed = ours_listed_by(&packages(), "snapflare-core");
    assert!(listed.is_empty(), "snapflare-core lists {listed:?}");
}
