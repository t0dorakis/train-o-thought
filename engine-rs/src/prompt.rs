/// The separator is shared with voice assembly; shape also catches partial separators.
pub const SEPARATOR: &str = "\n\n* * *\n\n";
const DOC_CHARS: usize = 6000;

pub fn base_prompt(samples: &str, text: &str) -> String {
    parts(samples, text).concat()
}

pub(crate) fn parts<'a>(samples: &'a str, text: &'a str) -> [&'a str; 3] {
    let separator = if samples.is_empty() { "" } else { SEPARATOR };
    [samples, separator, doc_tail(text)]
}

pub(crate) struct Rendered {
    pub(crate) parts: Vec<Piece>,
    pub(crate) voice_text: String,
    pub(crate) prompt: String,
}

#[derive(serde::Serialize)]
pub(crate) struct Piece {
    pub(crate) kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) path: Option<String>,
    pub(crate) text: String,
    pub(crate) chars: usize,
    pub(crate) tokens: Option<usize>,
}

pub(crate) fn render<'a>(
    mut template: &str,
    draft: &str,
    preview: bool,
    texts: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>,
) -> Rendered {
    let texts: Vec<_> = texts.into_iter().collect();
    let voice_text = if preview {
        texts
            .iter()
            .map(|(_, _, full)| *full)
            .collect::<Vec<_>>()
            .join(SEPARATOR)
    } else {
        String::new()
    };
    let active = texts
        .iter()
        .filter(|(_, cut, _)| !cut.is_empty())
        .collect::<Vec<_>>();
    let mut parts = Vec::new();
    let mut push = |kind, path: Option<&str>, text: &str| {
        parts.push(Piece {
            kind,
            path: path.map(str::to_owned),
            text: text.to_owned(),
            chars: text.chars().count(),
            tokens: None,
        })
    };
    // Interpret only the two literal placeholders, in a single pass. Markdown in
    // the draft or samples is never evaluated as a template.
    while let Some((i, word)) = template.match_indices("{{").find_map(|(i, _)| {
        ["{{voice}}", "{{draft}}"]
            .into_iter()
            .find(|word| template[i..].starts_with(word))
            .map(|word| (i, word))
    }) {
        if i > 0 {
            push("separator", None, &template[..i]);
        }
        template = &template[i + word.len()..];
        if word == "{{draft}}" {
            push("draft", None, doc_tail(draft));
        } else if active.is_empty() {
            template = template.strip_prefix(SEPARATOR).unwrap_or(template);
        } else {
            for (i, (path, cut, _)) in active.iter().enumerate() {
                if i > 0 {
                    push("separator", None, SEPARATOR);
                }
                push("text", Some(path), cut);
            }
        }
    }
    if !template.is_empty() {
        push("separator", None, template);
    }
    let prompt = parts.iter().map(|piece| piece.text.as_str()).collect();
    Rendered {
        parts,
        voice_text,
        prompt,
    }
}

pub fn doc_tail(text: &str) -> &str {
    let text = text.trim_end_matches([' ', '\t']);
    let mut chars = text.char_indices().rev();
    if let Some((start, _)) = chars.nth(DOC_CHARS - 1)
        && start != 0
    {
        let tail = &text[start..];
        return tail.split_once(' ').map_or(tail, |(_, rest)| rest);
    }
    text
}

// Python's str.strip / re \s include these four separators in addition to Unicode White_Space.
pub(crate) fn is_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

/// Shape raw output as in the Python engine (not a linguistic sentence parser).
pub fn shape(raw: &str, text: &str, max_sentences: usize, hit_limit: bool) -> String {
    let stop = if max_sentences == 1 { "\n" } else { "\n\n" };
    let raw = if max_sentences == 1 {
        // Skip blank lines without trimming whitespace from the first real line.
        let mut line = raw;
        while let Some((first, rest)) = line.split_once('\n') {
            if !first.trim_matches(is_space).is_empty() {
                break;
            }
            line = rest;
        }
        line
    } else {
        raw
    };
    let (line, hit_limit) = raw
        .split_once(stop)
        .map_or((raw, hit_limit), |(line, _)| (line, false));
    let line = line.replace('\n', " ");
    let mut s = &line[..];
    for (i, _) in line.match_indices('*') {
        let mut after = line[i + 1..].chars();
        let next = after.next();
        if next == Some('*') || (next.is_some_and(is_space) && after.next() == Some('*')) {
            // The separator regex also consumes at most one whitespace before the first asterisk.
            let mut before = line[..i].char_indices().rev();
            s = &line[..before
                .next()
                .filter(|&(_, c)| is_space(c))
                .map_or(i, |(i, _)| i)];
            break;
        }
    }
    if hit_limit
        && s.trim_matches(is_space).contains(' ')
        && let Some((whole, _)) = s.trim_end_matches(is_space).rsplit_once(' ')
    {
        s = whole;
    }
    let mut ends = s
        .match_indices(['.', '!', '?', '…'])
        .filter_map(|(i, punct)| {
            let after = &s[i + punct.len()..];
            let after = after.trim_start_matches(['"', '\'', '”', '’', ')']);
            match after.chars().next() {
                None | Some('A'..='Z' | 'Ä' | 'Ö' | 'Ü') => Some(s.len() - after.len()),
                Some(c) if is_space(c) => Some(s.len() - after.len()),
                _ => None,
            }
        });
    if let Some(end) = ends.nth(max_sentences.max(1) - 1) {
        s = &s[..end];
    }
    if text.ends_with([' ', '\t', '\n']) {
        s = s.trim_start_matches(is_space);
    }
    s.trim_end_matches(is_space).to_owned()
}
