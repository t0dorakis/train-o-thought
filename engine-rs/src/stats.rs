//! Reporting over the Python-compatible event log. No inference or server needed.

use crate::{config::event_log_path, events::unix_now};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    error::Error,
    fmt::Write as _,
    fs::File,
    io::{self, BufRead, BufReader},
};

const DEFAULT_HOURS: f64 = 24.0 * 365.0;
const USAGE: &str = "Usage: tot-engine stats [--since HOURS]\n\nReport on displayed suggestions. The written-character denominator is an\nestimate: max(doc_chars) - min(doc_chars), with a minimum of 1.\n\n  --since HOURS  Hours back (default: 8760)";

pub fn run(args: impl IntoIterator<Item = String>) -> Result<(), Box<dyn Error>> {
    let mut args = args.into_iter();
    let since = match args.next().as_deref() {
        None => DEFAULT_HOURS,
        Some("--help" | "-h") => {
            println!("{USAGE}");
            return Ok(());
        }
        Some("--since") => args.next().ok_or_else(usage_error)?.parse()?,
        Some(flag) => flag
            .strip_prefix("--since=")
            .ok_or_else(usage_error)?
            .parse()?,
    };
    if !since.is_finite() || args.next().is_some() {
        return Err(usage_error().into());
    }
    let cutoff = unix_now() - since * 3600.0;
    let log = BufReader::new(File::open(event_log_path()?)?);
    print!("{}", summarize(log, cutoff)?);
    Ok(())
}

fn usage_error() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, USAGE)
}

#[derive(Deserialize)]
struct Generated {
    tier: String,
    model: String,
    voice: Option<String>,
    #[serde(default)]
    suggestion: String,
    doc_chars: u64,
}

fn summarize(log: impl BufRead, cutoff: f64) -> Result<String, Box<dyn Error>> {
    let mut generated = HashMap::new();
    let mut shown = HashSet::new();
    let mut done = HashMap::new();
    for (index, line) in log.lines().enumerate() {
        let parse_error = |err| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("event log line {}: {err}", index + 1),
            )
        };
        let row: Value = serde_json::from_str(&line?).map_err(parse_error)?;
        if row["ts"].as_f64().unwrap_or_default() < cutoff {
            continue;
        }
        let Some(id) = row["id"].as_str().filter(|id| !id.is_empty()) else {
            continue; // Rows written before IDs existed.
        };
        match row["kind"].as_str() {
            Some("generated") => {
                let id = id.to_owned();
                generated.insert(
                    id,
                    serde_json::from_value::<Generated>(row).map_err(parse_error)?,
                );
            }
            Some("displayed") => {
                shown.insert(id.to_owned());
            }
            Some("feedback") => {
                let outcome = row["outcome"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("open");
                done.insert(id.to_owned(), outcome.to_owned());
            }
            _ => {}
        }
    }
    let mut displayed = 0;
    let mut accepted_chars = 0;
    let mut groups = BTreeMap::new();
    for id in shown {
        let Some(g) = generated.get(&id) else {
            continue;
        };
        let outcome = done.get(&id).map_or("open", String::as_str);
        if matches!(outcome, "tab" | "typed") {
            accepted_chars += g.suggestion.chars().count();
        }
        let (n, counts) = groups
            .entry((&g.tier, &g.model, g.voice.as_deref()))
            .or_insert_with(|| (0, HashMap::new()));
        *n += 1;
        *counts.entry(outcome).or_insert(0) += 1;
        displayed += 1;
    }
    if displayed == 0 {
        return Ok("no displayed suggestions with ids yet\n".into());
    }
    let docs = || generated.values().map(|g| g.doc_chars);
    let written = (docs().max().unwrap_or_default() - docs().min().unwrap_or_default()).max(1);
    let estimate = 1000.0 * accepted_chars as f64 / written as f64;
    let mut output = format!(
        "displayed {displayed}  accepted chars {accepted_chars}  per 1000 written ≈ {estimate:.0}\n"
    );
    for ((tier, model, voice), (n, counts)) in groups {
        let count = |key| counts.get(key).copied().unwrap_or_default();
        let rate = |c| format!("{:.0}%", c as f64 / n as f64 * 100.0);
        let voice = voice.unwrap_or("None");
        writeln!(
            output,
            "{tier:5} {model:22} voice={voice:8} n={n:4}  accept {:>5}  esc {:>5}  deviated {:>5}  superseded {:>5}  open {:>5}",
            rate(count("tab") + count("typed")),
            rate(count("escape")),
            rate(count("deviated")),
            rate(count("superseded")),
            rate(count("open")),
        )?;
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_within_window_and_counts_unicode_and_all_generated_doc_lengths() {
        let log = include_bytes!("../tests/fixtures/stats-events.jsonl");
        let expected = include_str!("../tests/fixtures/stats-output.txt");
        assert_eq!(summarize(&log[..], 2.0).unwrap(), expected);
    }

    #[test]
    fn handles_legacy_events_without_ids_or_voice() {
        let legacy = br#"{"ts":10,"kind":"generated","suggestion":"old"}
{"ts":10,"kind":"feedback","accepted":true}
"#;
        assert_eq!(
            summarize(&legacy[..], 0.0).unwrap(),
            "no displayed suggestions with ids yet\n"
        );
        let mixed =
            br#"{"ts":10,"kind":"generated","id":"x","tier":"fast","model":"test","doc_chars":1}
{"ts":10,"kind":"displayed","id":"x"}
"#;
        let result = summarize(&mixed[..], 0.0).unwrap();
        assert!(result.contains("voice=None"));
        assert!(result.ends_with("open  100%\n"));
    }
}
