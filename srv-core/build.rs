//! Computes `SRV_BUILD_ID`: a hash of the source of srv-core, srv-server and srv-daemon. The daemon reports
//! it in its health check and the GUI compares it with its own, so a local server built from
//! older code (for example a `target/` binary that `cargo run -p srv-gui` didn't rebuild) is
//! noticed instead of failing with confusing errors.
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
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let dirs = [root.join("src"), root.join("../srv-server/src"), root.join("../srv-daemon/src")];
    let mut paths = Vec::new();
    for dir in dirs.iter().filter(|d| d.is_dir()) {
        println!("cargo::rerun-if-changed={}", dir.display());
        files(dir, &mut paths);
    }
    paths.sort();

    let mut hasher = DefaultHasher::new();
    for path in &paths {
        path.strip_prefix(&root).unwrap_or(path).hash(&mut hasher);
        fs::read(path).unwrap_or_default().hash(&mut hasher);
    }
    println!("cargo::rustc-env=SRV_BUILD_ID={:016x}", hasher.finish());
}
