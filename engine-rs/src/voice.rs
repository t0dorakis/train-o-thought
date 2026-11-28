use crate::prompt::is_space;
use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub(crate) const NONE: &str = "none";
const DEFAULT: &str = "default";

#[derive(Clone)]
pub(crate) struct Samples {
    pub(crate) dir: PathBuf,
    pub(crate) chars: usize,
}

impl Samples {
    pub(crate) fn voices(&self) -> Vec<String> {
        let mut named = Vec::new();
        let mut loose = false;
        for entry in entries(&self.dir) {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_file() && is_sample(&entry.path()) {
                loose = true;
            } else if kind.is_dir()
                && let Ok(name) = entry.file_name().into_string()
                && !name.starts_with('.')
                && name != NONE
                && name != DEFAULT
            {
                named.push(name);
            }
        }
        named.sort_unstable();
        let mut voices = vec![NONE.into()];
        if loose {
            voices.push(DEFAULT.into());
        }
        voices.extend(named);
        voices
    }

    pub(crate) fn read(&self, voice: &str) -> Vec<(String, String, String)> {
        if voice == NONE {
            return Default::default();
        }
        let dir = if voice == DEFAULT {
            self.dir.clone()
        } else {
            // A voice is one named directory; don't follow symlinks even if a selected
            // directory was subsequently replaced.
            let dir = self.dir.join(voice);
            if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
                return Default::default();
            }
            dir
        };
        let mut files = files(&dir, voice != DEFAULT);
        // Keep legacy voices newest-first and capped, until the first node edit.
        files.sort_unstable_by(|(a, ap), (b, bp)| b.cmp(a).then_with(|| ap.cmp(bp)));
        let mut remaining = self.chars;
        files
            .into_iter()
            .filter_map(|(_, path)| {
                let relative = path.strip_prefix(&self.dir).ok()?.to_str()?.to_owned();
                let body = body(&path).ok()?;
                if body.is_empty() {
                    return None;
                }
                let cut: String = body.chars().take(remaining).collect();
                remaining -= cut.chars().count();
                Some((relative, cut, body))
            })
            .collect()
    }
}

pub(crate) fn includes(voice: &str, path: &str) -> bool {
    let folder = path.split_once('/').map(|(first, _)| first);
    match voice {
        NONE => false,
        DEFAULT => folder.is_none(),
        voice => folder == Some(voice),
    }
}

pub(crate) fn body(path: &Path) -> std::io::Result<String> {
    let bytes = fs::read(path)?;
    // Match Python's errors="ignore" and universal newlines.
    let body: String = bytes.utf8_chunks().map(|chunk| chunk.valid()).collect();
    Ok(body
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim_matches(is_space)
        .to_owned())
}

pub(crate) fn files(root: &Path, recursive: bool) -> Vec<(SystemTime, PathBuf)> {
    let mut files = Vec::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in entries(&dir) {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() && recursive {
                dirs.push(path);
            } else if kind.is_file() && is_sample(&path) {
                let modified = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                files.push((modified, path));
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

fn is_sample(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| matches!(ext, "md" | "txt"))
}
