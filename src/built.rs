//! Finds the programs that the project built.
//!
//! This keeps the agent on its own project. It is no guard: the sandbox is.

use std::fs::Metadata;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Where Cargo leaves the programs it builds, inside its target directory.
const PLACES: [&str; 4] = ["debug", "release", "debug/examples", "release/examples"];
/// Most names said when one isn't there.
const MAX_NAMES: usize = 20;
/// Any of the bits that let someone run a file.
const EXECUTABLE: u32 = 0o111;

/// The program called `name` that was built last, inside `target_dir`.
///
/// # Errors
/// There is none, with the names of those that are there.
pub fn find(target_dir: &Path, name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.starts_with('.') || name.contains('/') {
        return Err("`program` is the name of a program that the project builds".to_owned());
    }
    let paths = PLACES.map(|place| target_dir.join(place).join(name));
    let newest = paths
        .into_iter()
        .filter_map(|path| Some((built_at(&path)?, path)))
        .max();
    newest.map(|(_, path)| path).ok_or_else(|| {
        let names = names(target_dir);
        if names.is_empty() {
            return format!("`{name}` isn't built yet, and no other program is; build it first");
        }
        let names = names.join(", ");
        format!("`{name}` isn't built yet; build it first, or open one of these: {names}")
    })
}

fn names(target_dir: &Path) -> Vec<String> {
    let dirs = PLACES
        .iter()
        .filter_map(|place| target_dir.join(place).read_dir().ok());
    let mut names: Vec<String> = dirs
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            let is_plain = !name.starts_with('.') && !name.contains('.');
            (is_plain && built_at(&entry.path()).is_some()).then_some(name)
        })
        .collect();
    names.sort();
    names.dedup();
    names.truncate(MAX_NAMES);
    names
}

/// When the program at `path` was built. `None` when it is no program.
fn built_at(path: &Path) -> Option<SystemTime> {
    let about: Metadata = path.metadata().ok()?;
    let is_program = about.is_file() && about.permissions().mode() & EXECUTABLE != 0;
    is_program.then(|| about.modified().ok()).flatten()
}
