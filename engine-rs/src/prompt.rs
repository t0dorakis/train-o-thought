/// The separator is shared with voice assembly; shape also catches partial separators.
pub(crate) const SEPARATOR: &str = "\n\n* * *\n\n";
const DOC_CHARS: usize = 6000;
pub(crate) const MAX_SENTENCES: usize = 1;

pub(crate) struct Rendered {
    pub(crate) parts: Vec<Piece>,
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

pub(crate) fn validate_template(template: &str) -> Result<(), &'static str> {
    if template.len() > 64 * 1024
        || !template.contains("{{voice}}")
        || !template.contains("{{draft}}")
    {
        return Err("a prompt must be at most 64 KiB and include {{voice}} and {{draft}}");
    }
    Ok(())
}

pub(crate) fn render<'a>(
    mut template: &str,
    draft: &str,
    texts: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Rendered {
    let active: Vec<_> = texts.into_iter().collect();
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
            for (i, (path, cut)) in active.iter().enumerate() {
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
    Rendered { parts, prompt }
}

pub(crate) fn doc_tail(text: &str) -> &str {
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

/// Keep the first sentence on the first nonblank line, preserving a leading space.
pub(crate) fn shape(mut raw: &str, text: &str, hit_limit: bool) -> String {
    while let Some((first, rest)) = raw.split_once('\n') {
        if !first.trim_matches(is_space).is_empty() {
            break;
        }
        raw = rest;
    }
    let (line, hit_limit) = raw
        .split_once('\n')
        .map_or((raw, hit_limit), |(line, _)| (line, false));
    let mut s = line;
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
    if let Some(end) = ends.nth(MAX_SENTENCES - 1) {
        s = &s[..end];
    }
    if text.ends_with([' ', '\t', '\n']) {
        s = s.trim_start_matches(is_space);
    }
    s.trim_end_matches(is_space).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Prompt {
        samples: String,
        document: String,
        prompt: String,
        no_samples: String,
    }

    #[test]
    fn default_prompt_golden() {
        let fixture: Prompt =
            serde_json::from_str(include_str!("../tests/fixtures/prompt.json")).unwrap();
        let template = "{{voice}}\n\n* * *\n\n{{draft}}";
        assert_eq!(
            render(
                template,
                &fixture.document,
                [("sample", fixture.samples.as_str())]
            )
            .prompt,
            fixture.prompt
        );
        assert_eq!(
            render(template, &fixture.document, []).prompt,
            fixture.no_samples
        );
    }

    #[test]
    fn document_window_counts_unicode_scalars_and_drops_partial_word() {
        let chars = "é🍏".repeat(2998);
        let tail = format!("ab {chars}!"); // Exactly 6,000 scalars, no dropped prefix.
        assert_eq!(doc_tail(&tail), tail);
        assert_eq!(doc_tail(&format!("長{tail} \t")), format!("{chars}!"));
        assert_eq!(doc_tail(&"🍏".repeat(6001)), "🍏".repeat(6000));
        assert_eq!(doc_tail("word \n \t"), "word \n");
    }

    #[test]
    fn shape_golden() {
        type Case = (String, String, bool, String);
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../tests/fixtures/shape.json")).unwrap();
        for (raw, doc, hit_limit, expected) in cases {
            assert_eq!(shape(&raw, &doc, hit_limit), expected, "{raw:?}");
        }
    }
}
