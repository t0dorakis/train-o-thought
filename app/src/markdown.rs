use rune::Span;

// Source styling only: byte offsets always refer to the original Markdown.
pub fn spans(text: &str) -> Vec<Span> {
    let gray = rune::color::hex("#5C5C5C").unwrap();
    let mut spans = Vec::new();
    let mut base = 0;
    for line in text.split_inclusive('\n') {
        let line_end = line.trim_end_matches(['\r', '\n']).len();
        let n = line.bytes().take_while(|c| *c == b'#').count();
        let heading = (1..=6).contains(&n) && line[n..].starts_with(' ');
        let marker = if heading {
            n
        } else if line.starts_with('>') {
            1
        } else {
            0
        };
        if marker > 0 {
            spans.push(Span::new(base, base + marker).color(gray));
        }
        if heading {
            spans.push(Span::new(base + marker, base + line_end).weight(700.));
        }
        let mut i = marker;
        while let Some(delta) = line[i..].find('*') {
            let a = i + delta;
            let delim = if line[a..].starts_with("**") {
                "**"
            } else {
                "*"
            };
            i = a + delim.len();
            if let Some(delta) = line[i..].find(delim) {
                let b = i + delta;
                spans.push(Span::new(base + a, base + i).color(gray));
                let inner = Span::new(base + i, base + b);
                spans.push(if delim.len() == 2 {
                    inner.weight(700.)
                } else {
                    inner.italic()
                });
                i = b + delim.len();
                spans.push(Span::new(base + b, base + i).color(gray));
            }
        }
        base += line.len();
    }
    spans
}
