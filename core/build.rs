//! Computes `SRV_BUILD_ID`: a hash of the source of srv-core, srv-server and srv-daemon. The daemon reports
//! it in its health check and the GUI compares it with its own, so a local server built from
//! older code (for example a `target/` binary that `cargo run -p srv-gui` didn't rebuild) is
//! noticed instead of failing with confusing errors.
//!
//! Released builds are identified by their version instead, as the same release can be downloaded, or
//! compiled by `cargo install`, where the other crates' source isn't beside this one.
use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash as _, Hasher as _},
    path::{Path, PathBuf},
};

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn main() {
    println!("cargo::rerun-if-env-changed=SRV_RELEASE");
    println!("cargo::rustc-env=SRV_BUILD_ID={}", build_id());
}

fn build_id() -> String {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let others = [root.join("../server/src"), root.join("../apps/daemon/src")];
    let here = others.iter().filter(|dir| dir.is_dir()).count();
    if std::env::var_os("SRV_RELEASE").is_some() || here == 0 {
        return format!("v{}", std::env::var("CARGO_PKG_VERSION").expect("set by cargo"));
    }
    // Or an outdated server would stop being noticed, with nothing to say so.
    assert!(here == others.len(), "core/build.rs needs to know where the server and daemon are: {others:?}");

    let mut paths = Vec::new();
    for dir in [root.join("src")].iter().chain(&others) {
        println!("cargo::rerun-if-changed={}", dir.display());
        files(dir, &mut paths);
    }
    paths.sort();

    let mut hasher = DefaultHasher::new();
    for path in &paths {
        path.strip_prefix(&root).unwrap_or(path).hash(&mut hasher);
        fs::read(path).unwrap_or_default().hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}
