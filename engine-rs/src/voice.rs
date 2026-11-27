use crate::prompt::{SEPARATOR, is_space};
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

    pub(crate) fn load(&self, voice: &str) -> String {
        self.read(voice, false).0
    }

    pub(crate) fn inspect(&self, voice: &str) -> (String, String) {
        self.read(voice, true)
    }

    fn read(&self, voice: &str, include_full: bool) -> (String, String) {
        if voice == NONE || (self.chars == 0 && !include_full) {
            return Default::default();
        }
        let mut dirs = if voice == DEFAULT {
            vec![self.dir.clone()]
        } else {
            // A voice is one named directory; don't follow symlinks even if a selected
            // directory was subsequently replaced.
            let dir = self.dir.join(voice);
            if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
                return Default::default();
            }
            vec![dir]
        };
        let mut files = Vec::new();
        while let Some(dir) = dirs.pop() {
            for entry in entries(&dir) {
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let path = entry.path();
                if kind.is_dir() && voice != DEFAULT {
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
        // Stable tie-break for a stable prefix when timestamps are equal.
        files.sort_unstable_by(|(a, ap), (b, bp)| b.cmp(a).then_with(|| ap.cmp(bp)));
        let mut block = String::new();
        let mut full = String::new();
        let mut remaining = self.chars;
        for (_, path) in files {
            let Ok(bytes) = fs::read(path) else {
                continue;
            };
            // Match Python's errors="ignore" and universal newlines.
            let body: String = bytes.utf8_chunks().map(|chunk| chunk.valid()).collect();
            let body = body.replace("\r\n", "\n").replace('\r', "\n");
            let body = body.trim_matches(is_space);
            if body.is_empty() {
                continue;
            }
            if include_full {
                if !full.is_empty() {
                    full.push_str(SEPARATOR);
                }
                full.push_str(body);
            }
            if remaining > 0 {
                if !block.is_empty() {
                    block.push_str(SEPARATOR);
                }
                for c in body.chars().take(remaining) {
                    block.push(c);
                    remaining -= 1;
                }
            }
            if remaining == 0 && !include_full {
                break;
            }
        }
        (block, full)
    }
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
