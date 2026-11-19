//! Embeds the JSON level assets for both campaigns.
//!
//! The asset build step is intentionally separate for Watabou (it needs a
//! headless browser and network access). This script only turns the JSON files
//! that are already in `assets/original/` and `assets/watabou/` into compile-time
//! tables, so a plain `cargo build` stays offline. The original levels are
//! decoded 64x64 grids exported from the shareware `.CAT` files by
//! `tools/export_original_levels.py`; no binary level data is needed at runtime.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn absolute_source(path: &Path) -> String {
    let absolute = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    absolute.to_string_lossy().replace('\\', "/")
}

fn level_number(path: &Path) -> usize {
    path.file_stem()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("level"))
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(usize::MAX)
}

fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));

    // Ten original shareware levels, stored as decoded tile grids.
    let original_dir = PathBuf::from("assets/original");
    println!("cargo:rerun-if-changed={}", original_dir.display());
    let mut original_files: Vec<PathBuf> = fs::read_dir(&original_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with("level") && name.ends_with(".json") && path.is_file()
        })
        .collect();
    original_files.sort_by_key(|path| level_number(path));

    let mut original = format!(
        "pub const ORIGINAL_LEVEL_COUNT: usize = {};\n",
        original_files.len()
    );
    original.push_str("pub static ORIGINAL_LEVELS: &[&[u8]] = &[\n");
    for path in &original_files {
        original.push_str(&format!(
            "    include_bytes!(\"{}\"),\n",
            absolute_source(path)
        ));
    }
    original.push_str("];\n");
    fs::write(out.join("original_levels.rs"), original)
        .expect("could not write original level table");

    // Fetched Watabou JSON pool; an empty directory is valid and falls back to
    // the internal generator in WATABOU mode.
    let watabou_dir = PathBuf::from("assets/watabou");
    println!("cargo:rerun-if-changed={}", watabou_dir.display());
    let mut watabou_files: Vec<PathBuf> = fs::read_dir(&watabou_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with("dungeon_") && name.ends_with(".json") && path.is_file()
        })
        .collect();
    watabou_files.sort();

    let mut watabou = String::from("pub static WATABOU_DUNGEONS: &[&[u8]] = &[\n");
    for path in &watabou_files {
        watabou.push_str(&format!(
            "    include_bytes!(\"{}\"),\n",
            absolute_source(path)
        ));
    }
    watabou.push_str("];\n");
    fs::write(out.join("watabou_assets.rs"), watabou).expect("could not write Watabou asset table");
}
