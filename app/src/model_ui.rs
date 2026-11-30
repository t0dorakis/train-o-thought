use super::*;
use engine::{Download, Transfer};

impl State {
    pub fn download_mark(
        &self,
        download: &Download,
        key: &str,
        x: f32,
        y: f32,
        cx: &mut Cx<State>,
    ) -> El {
        let status = self.model_status(&download.id);
        let size = download.size as f64 / 1e9;
        let (label, help, cancel) = match status {
            Some(Transfer::Starting) => ("…".into(), "Requesting download".into(), false),
            Some(Transfer::Queued) => ("··· ×".into(), "Queued · click to cancel".into(), true),
            Some(Transfer::Running(bytes)) => (
                format!(
                    "… {}% ×",
                    bytes
                        .saturating_mul(100)
                        .checked_div(download.size)
                        .unwrap_or(0)
                        .min(100)
                ),
                "Downloading · click to cancel".into(),
                true,
            ),
            None => (
                format!("↓ {size:.1} GB"),
                self.inspector
                    .model_errors
                    .get(&download.id)
                    .cloned()
                    .unwrap_or_else(|| format!("Download model · {size:.1} GB")),
                false,
            ),
        };
        let font = TextStyle::new(11., 400.).mono().lh(16.);
        let width = (rune::text::advance(&label, font) + 8.).max(24.);
        let edge = cx.layout_size("ground").map_or(1080., |r| r[0]);
        let mut mark = el()
            .key(key)
            .absolute(x.min(edge - width - 8.).max(0.), y)
            .size(width, 16.)
            .fill(Color::BLACK)
            .preserve_focus_on_press(true)
            .child(
                text(label)
                    .key(format!("{key}-glyph"))
                    .absolute(4., 0.)
                    .font(font)
                    .color(ink("#5C5C5C")),
            );
        if status.is_none() && self.inspector.model_errors.contains_key(&download.id) {
            mark = mark.help(&help);
        }
        if cancel || status.is_none() {
            let id = download.id.clone();
            mark = mark
                .role("button")
                .label(help)
                .cursor(rune::Cursor::Pointer)
                .on_press_tx(move |s: &mut State, tx| {
                    if cancel {
                        s.cancel_model(&id);
                    } else {
                        s.model_action(&id, false, tx);
                    }
                });
        }
        mark
    }
}
