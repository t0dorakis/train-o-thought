//! Extract a compact writing sample, without starting inference.

use crate::config::{engine_home, samples_dir};
use regex::Regex;
use std::{
    cmp::Reverse,
    env,
    error::Error,
    fs, io,
    io::Write as _,
    path::{Path, PathBuf},
    process::Command,
};

const END_MARKERS: [&str; 6] = [
    "Quellenverzeichnis",
    "Literaturverzeichnis",
    "Bibliography",
    "References",
    "Eidesstattliche",
    "Eidestattliche",
];
const USAGE: &str = "Usage: tot-engine voice <file.pdf|md|txt> --name NAME [--budget CHARS]\n\nDefault budget: 10000 characters. PDF import requires pdftotext.";

pub fn run(mut args: impl Iterator<Item = String>) -> Result<(), Box<dyn Error>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, USAGE);
    let source = args.next().ok_or_else(invalid)?;
    if source == "--help" || source == "-h" {
        println!("{USAGE}");
        return Ok(());
    }
    let mut name = None;
    let mut budget = 10_000;
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(invalid)?;
        match flag.as_str() {
            "--name" if name.is_none() => name = Some(value),
            "--budget" => budget = value.parse()?,
            _ => return Err(invalid().into()),
        }
    }
    let name = name.filter(|name| valid_name(name)).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "--name must be one visible folder name other than none or default",
        )
    })?;
    let source = if let Some(path) = source.strip_prefix("~/") {
        env::home_dir()
            .ok_or_else(|| io::Error::other("cannot expand ~/"))?
            .join(path)
    } else {
        PathBuf::from(source)
    };
    let paras = paragraphs(&extract(&source)?);
    let picked = select(&paras, budget);
    if picked.is_empty() {
        return Err(io::Error::other("no qualifying prose paragraphs fit the voice budget").into());
    }
    let dir = samples_dir(&engine_home()?).join(&name);
    fs::create_dir_all(&dir)?;
    if !fs::symlink_metadata(&dir)?.is_dir() {
        return Err(io::Error::other("voice folder must not be a symlink").into());
    }
    let dest = dir.join(format!("{name}.md"));
    let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
    writeln!(temp, "{}", picked.join("\n\n"))?;
    temp.persist(&dest)?;
    println!(
        "{} prose paragraphs ({} chars) -> {} kept ({} chars) in {}",
        paras.len(),
        paras.iter().map(|p| p.chars().count()).sum::<usize>(),
        picked.len(),
        picked.iter().map(|p| p.chars().count()).sum::<usize>(),
        dest.display()
    );
    Ok(())
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
        && !matches!(name.to_ascii_lowercase().as_str(), "none" | "default")
}

fn extract(path: &Path) -> io::Result<String> {
    let bytes = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
    {
        // Canonicalize so an input filename can never be interpreted as a flag.
        let output = Command::new("pdftotext")
            .arg("-nopgbrk")
            .arg(path.canonicalize()?)
            .arg("-")
            .output()
            .map_err(|err| match err.kind() {
                io::ErrorKind::NotFound => io::Error::new(
                    io::ErrorKind::NotFound,
                    "PDF import needs pdftotext (Poppler). Export the PDF as .txt and import that instead, or install Poppler.",
                ),
                _ => io::Error::other(format!("could not run pdftotext: {err}")),
            })?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "pdftotext: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        output.stdout
    } else {
        fs::read(path)?
    };
    let text: String = bytes.utf8_chunks().map(|chunk| chunk.valid()).collect();
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

fn paragraphs(mut raw: &str) -> Vec<String> {
    for marker in END_MARKERS {
        if let Some(i) = raw.rfind(&format!("\n{marker}"))
            && raw[..i].chars().count() > raw.chars().count() * 3 / 5
        {
            raw = &raw[..i];
        }
    }
    let hyphen = Regex::new(r"(\w)-\n(\w)").unwrap();
    let raw = hyphen.replace_all(raw, "$1$2");
    // Keep the following delimiter; regex has no lookaround.
    let notes = Regex::new(r"([A-Za-zäöüß.,;:]) ?\p{Nd}{1,2}([ .,;:])").unwrap();
    Regex::new(r"\n\s*\n")
        .unwrap()
        .split(&raw)
        .filter_map(|block| {
            let text = block.split_whitespace().collect::<Vec<_>>().join(" ");
            let text = notes.replace_all(&text, "$1$2");
            let count = text.split_whitespace().count();
            if count < 40
                || text.contains("http")
                || !text.ends_with(['.', '!', '?'])
                || !text.starts_with(char::is_uppercase)
                || text
                    .split_whitespace()
                    .filter(|word| word.starts_with(char::is_numeric))
                    .count()
                    > count / 10
            {
                None
            } else {
                Some(text.into_owned())
            }
        })
        .collect()
}

fn select(paras: &[String], budget: usize) -> Vec<&str> {
    let chars: Vec<_> = paras.iter().map(|p| p.chars().count()).collect();
    if chars.iter().sum::<usize>() <= budget {
        return paras.iter().map(String::as_str).collect();
    }
    let mut buckets: [Vec<usize>; 8] = Default::default();
    for i in 0..paras.len() {
        buckets[i * 8 / paras.len()].push(i);
    }
    for bucket in &mut buckets {
        bucket.sort_by_key(|&i| (Reverse(chars[i]), i));
    }
    let (mut chosen, mut used) = (Vec::new(), 0);
    // Round-robin across the source, longest first in each bucket. Like the old
    // importer, allow up to 5% slack for a whole paragraph, excluding separators.
    for rank in 0..buckets.iter().map(Vec::len).max().unwrap_or(0) {
        for bucket in &buckets {
            if let Some(&i) = bucket.get(rank)
                && used < budget
                && used + chars[i] <= budget.saturating_add(budget / 20)
            {
                chosen.push(i);
                used += chars[i];
            }
        }
    }
    chosen.sort_unstable();
    chosen.into_iter().map(|i| paras[i].as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_furniture_and_cleans_running_prose() {
        let raw = format!(
            "Page 6\n\nÄlter und viel\n stim-\nmiger als zuvor.12 {} Ende.\n\nReferences\n\nAnother {} ending.",
            "In the quiet room ".repeat(20),
            "a ".repeat(40)
        );
        let paras = paragraphs(&raw);
        assert_eq!(paras.len(), 1);
        assert!(paras[0].starts_with("Älter und viel stimmiger als zuvor. In the quiet room"));
    }

    #[test]
    fn selects_long_prose_across_buckets_in_source_order() {
        let paras: Vec<_> = (0..16)
            .map(|i| format!("{i:02}{}", "ä".repeat(if i % 2 == 0 { 100 } else { 125 })))
            .collect();
        let picked = select(&paras, 1016);
        assert_eq!(
            picked,
            (1..16)
                .step_by(2)
                .map(|i| paras[i].as_str())
                .collect::<Vec<_>>()
        );
        assert!(select(&paras, 10).is_empty());
    }

    #[test]
    fn voice_names_must_be_discoverable() {
        assert!(valid_name("Über fiction"));
        for name in [
            "..",
            ".hidden",
            "../elsewhere",
            "a/b",
            "none",
            "Default",
            " ",
        ] {
            assert!(!valid_name(name), "{name}");
        }
    }
}
