//! Find the profile directory enclosing Cargo's build-script output.
use std::path::{Path, PathBuf};

pub fn profile_dir(out: &Path) -> Option<PathBuf> {
    out.ancestors()
        .find(|path| path.file_name().is_some_and(|name| name == "build"))?
        .parent()
        .map(Path::to_path_buf)
}
