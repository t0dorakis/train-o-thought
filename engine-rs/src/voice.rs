use crate::prompt::is_space;
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub(crate) fn body(path: &Path) -> std::io::Result<String> {
    let bytes = fs::read(path)?;
    // Ignore malformed UTF-8 and normalize newlines.
    let body: String = bytes.utf8_chunks().map(|chunk| chunk.valid()).collect();
    Ok(body
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim_matches(is_space)
        .to_owned())
}

pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || fs::metadata(a)
            .ok()
            .zip(fs::metadata(b).ok())
            .is_some_and(|(a, b)| a.dev() == b.dev() && a.ino() == b.ino())
}

pub(crate) fn files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in entries(&dir) {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                dirs.push(path);
            } else if kind.is_file() && is_sample(&path) {
                files.push(path);
            }
        }
    }
    files
}

fn entries(dir: &Path) -> impl Iterator<Item = fs::DirEntry> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
}

pub(crate) fn relative_path(root: &Path, path: &Path) -> Option<String> {
    let path = path.canonicalize().ok()?;
    let root = root.canonicalize().ok()?;
    Some(path.strip_prefix(root).ok()?.to_str()?.into())
}

pub(crate) fn is_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "md")
}

pub(crate) fn is_sample(path: &Path) -> bool {
    is_markdown(path) || path.extension().is_some_and(|ext| ext == "txt")
}
