//! Measure the production suggestion route on deterministic cuts of writing.

use regex::Regex;
use serde::Deserialize;
use std::{
    error::Error,
    fs, io,
    time::{Duration, Instant},
};

const CUTS: usize = 20;
const USAGE: &str = "Usage: tot-engine bench [--port PORT] [--tier fast|slow] [text files...]\n\nDrive a running local engine. Defaults: :8765, fast, bundled ferry text.\nReport first request and warm-prefix timings separately; Markdown on stdout.";

#[derive(Deserialize)]
struct Offer {
    suggestion: String,
    model: String,
    ms: u64,
}

pub async fn run(mut args: impl Iterator<Item = String>) -> Result<(), Box<dyn Error>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, USAGE);
    let mut port: u16 = std::env::var("TOT_ENGINE_PORT")
        .unwrap_or_else(|_| "8765".into())
        .parse()?;
    let mut tier = "fast".to_owned();
    let mut texts = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--port" => port = args.next().ok_or_else(invalid)?.parse()?,
            "--tier" => {
                tier = args
                    .next()
                    .filter(|t| matches!(t.as_str(), "fast" | "slow"))
                    .ok_or_else(invalid)?
            }
            flag if flag.starts_with('-') => return Err(invalid().into()),
            path => texts.push(fs::read_to_string(path)?),
        }
    }
    if texts.is_empty() {
        texts.push(include_str!("../../engine/fixtures/en-ferry.txt").into());
    }
    let points: Vec<_> = texts.iter().map(|text| cut_points(text)).collect();
    if points.iter().all(Vec::is_empty) {
        return Err(io::Error::other("no eligible cuts (need a space between words after character 800, with at least 80 characters remaining)").into());
    }

    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(245))
        .build()?;
    let url = format!("http://127.0.0.1:{port}/suggest");
    let request = async |text: &str| -> Result<(Offer, f64), Box<dyn Error>> {
        let start = Instant::now();
        let offer: Offer = client
            .post(&url)
            .json(&serde_json::json!({"text":text,"tier":tier}))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        if offer.model.is_empty() {
            return Err(io::Error::other("engine returned an inference fallback; check worker readiness and avoid concurrent editor requests").into());
        }
        Ok((offer, start.elapsed().as_secs_f64() * 1000.0))
    };

    let first_text: String = texts[0].chars().take(2000).collect();
    let (first, first_wall) = request(&first_text).await?;
    let word = Regex::new(r"[\w’'-]+").unwrap();
    let mut wall = Vec::new();
    let mut engine = Vec::new();
    let (mut first_word, mut first_three) = (0, 0);
    for (text, cuts) in texts.iter().zip(points) {
        for cut in cuts {
            let (before, after) = text.split_at(cut);
            let shorter = before.char_indices().rev().nth(39).map_or(0, |(i, _)| i);
            let (primed, _) = request(&before[..shorter]).await?;
            let (offer, elapsed) = request(before).await?;
            if primed.model != first.model || offer.model != first.model {
                return Err(io::Error::other("model changed during benchmark").into());
            }
            let (one, three) = matches(&word, &offer.suggestion, after);
            first_word += usize::from(one);
            first_three += usize::from(three);
            wall.push(elapsed);
            engine.push(offer.ms as f64);
        }
    }
    let n = wall.len();
    let (wall50, wall90) = percentiles(&mut wall);
    let (engine50, engine90) = percentiles(&mut engine);
    println!(
        "# Suggestion benchmark\n\nModel: `{}` ({tier} tier). {} text(s), up to {CUTS} deterministic cuts per text.\n\nFirst request (before priming): {:.1} ms HTTP wall, {} ms engine. This includes a model load only if the selected worker was cold.\n\n| Warm prefix | Cuts | Wall p50 | Wall p90 | Engine p50 | Engine p90 | First word match | First 3 words match |\n|---|---:|---:|---:|---:|---:|---:|---:|\n| `{}` | {n} | {wall50:.1} ms | {wall90:.1} ms | {engine50:.1} ms | {engine90:.1} ms | {:.0}% | {:.0}% |",
        first.model,
        texts.len(),
        first_wall,
        first.ms,
        first.model,
        100.0 * first_word as f64 / n as f64,
        100.0 * first_three as f64 / n as f64
    );
    Ok(())
}

fn cut_points(text: &str) -> Vec<usize> {
    let total = text.chars().count();
    let mut chars = text.char_indices().peekable();
    let mut eligible = Vec::new();
    let mut previous = ' ';
    let mut i = 0;
    while let Some((byte, ch)) = chars.next() {
        if ch == ' '
            && i > 800
            && total - i > 80
            && !previous.is_whitespace()
            && chars.peek().is_some_and(|&(_, next)| !next.is_whitespace())
        {
            eligible.push(byte + 1);
        }
        previous = ch;
        i += 1;
    }
    let count = eligible.len().min(CUTS);
    (0..count)
        .map(|i| eligible[(2 * i + 1) * eligible.len() / (2 * count)])
        .collect()
}

fn matches(word: &Regex, suggestion: &str, after: &str) -> (bool, bool) {
    let words = |text| {
        word.find_iter(text)
            .take(3)
            .map(|m| m.as_str().to_lowercase())
            .collect::<Vec<_>>()
    };
    let got = words(suggestion);
    let want = words(after);
    (
        !got.is_empty() && got.first() == want.first(),
        got.len() == 3 && got == want,
    )
}

fn percentiles(values: &mut [f64]) -> (f64, f64) {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    (
        (values[(n - 1) / 2] + values[n / 2]) / 2.0,
        values[(9 * n).div_ceil(10) - 1],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_are_stable_and_on_unicode_word_boundaries() {
        let text = "zum Überfluss ".repeat(1000);
        let cuts = cut_points(&text);
        assert_eq!(cuts.len(), CUTS);
        assert_eq!(cuts, cut_points(&text));
        assert!(cuts.windows(2).all(|p| p[0] < p[1]));
        assert!(
            cuts.iter()
                .all(|&i| text[..i].ends_with(' ') && !text[i..].starts_with(' '))
        );
        assert!(cut_points("Too short").is_empty());
    }

    #[test]
    fn counts_whole_words_not_prefixes_and_handles_small_samples() {
        let word = Regex::new(r"[\w’'-]+").unwrap();
        assert_eq!(
            matches(&word, " über DIE straße", "Über die Straße."),
            (true, true)
        );
        assert_eq!(
            matches(&word, " Straße", "Straßen sind breit."),
            (false, false)
        );
        assert_eq!(matches(&word, " Über", "über die Straße."), (true, false));
        assert_eq!(percentiles(&mut [1.0, 2.0]), (1.5, 2.0));
    }
}
