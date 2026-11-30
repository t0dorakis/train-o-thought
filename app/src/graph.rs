use crate::{State, engine, ink};
use rune::{
    Color, Cursor, El, Phase, ScrollSpec, Shape, TextStyle, Tx, canvas, col, el, row, text,
    text_input,
};
use serde_json::json;

const FONT: TextStyle = TextStyle::new(12., 400.).mono().lh(20.);
const INSET: f32 = 12.;
const TEXT_H: f32 = 72.;
const TEXT_GAP: f32 = 8.;
const ADD_H: f32 = 36.;
const TRIAL_H: f32 = 124.;

fn label(value: impl Into<String>, quiet: bool) -> El {
    text(value.into())
        .font(FONT)
        .color(if quiet { ink("#606060") } else { Color::BLACK })
}

fn count(tokens: Option<usize>) -> String {
    tokens.map_or_else(|| "—".into(), grouped)
}

fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn button(value: impl Into<String>, quiet: bool) -> El {
    label(value, quiet).role("button").cursor(Cursor::Pointer)
}

pub fn view(s: &State, w: f32, titlebar: El) -> El {
    let margin = if w >= 760. { 48. } else { 20. };
    let width = (w - 2. * margin).max(1.);
    let mut page = col().pl(margin).pt(64.).pb(36.).child(budget(s, width));
    // Failures sit above the graph, where a long text column cannot push them off screen.
    if let Some(error) = &s.inspector.error {
        page = page.child(
            label(error, true)
                .key("context-status")
                .mt(20.)
                .w(width)
                .wrap(),
        );
    } else if s.inspector.settings.is_none() {
        page = page.child(label("…", true).key("context-status").mt(20.));
    }
    if let Some(settings) = &s.inspector.settings {
        page = page.child(graph(s, settings, width));
    }
    page = page.child(switches(s).mt(20.));
    let scroll = s.inspector.graph_scroll.clone();
    let mut viewport = col()
        .key("context-view")
        .w_full()
        .h_full()
        .scroll(ScrollSpec::default())
        .on_scroll_offset(move |pos| scroll.set(pos.offset[1]))
        .child(page);
    if s.inspector.restore_graph_scroll {
        let offset = s.inspector.graph_scroll.get();
        viewport = viewport.on_layout_tx(move |s: &mut State, _, tx| {
            s.inspector.restore_graph_scroll = false;
            tx.scroll_to_instant("context-view", 0., offset);
        });
    }
    col()
        .key("ground")
        .w_full()
        .h_full()
        .fill(Color::WHITE)
        .child(viewport)
        .child(titlebar)
        .child(s.context_dot(w))
}

fn budget(s: &State, width: f32) -> El {
    let (mut total, mut voice, mut draft, mut window) = (None, None, None, None);
    if let Some(snapshot) = &s.inspector.snapshot {
        total = snapshot.tokens;
        window = snapshot.context_window;
        if total.is_some() {
            voice = snapshot
                .parts
                .iter()
                .filter(|p| p.path.is_some())
                .map(|p| p.tokens)
                .sum();
            draft = snapshot
                .parts
                .iter()
                .filter(|p| p.kind == "draft")
                .map(|p| p.tokens)
                .sum();
        }
    }
    // The bar fills by total / context window; the draft's share is grey inside the fill.
    let mut bar = row().w(width).h(3.).fill(ink("#E6E6E6"));
    if let (Some(total), Some(window)) = (total, window)
        && total > 0
        && window > 0
    {
        let fill = (width * total as f32 / window as f32).max(2.).min(width);
        let draft = fill * draft.unwrap_or(0).min(total) as f32 / total as f32;
        bar = bar.child(
            row()
                .key("budget-fill")
                .w(fill)
                .h_full()
                .fill(Color::BLACK)
                .child(el().w(fill - draft).h_full())
                .child(el().w(draft).h_full().fill(ink("#999999"))),
        );
    }
    let used = match window {
        Some(window) => format!("{} / {} tokens", count(total), grouped(window)),
        None => format!("{} tokens", count(total)),
    };
    // A narrow window stacks the voice/draft split under the context window line.
    let stacked = width < 600.;
    let header = if stacked {
        col().gap(8.)
    } else {
        row().justify_between()
    };
    let mut budget = col()
        .w(width)
        .h(if stacked { 87. } else { 59. })
        .gap(8.)
        .key("context-budget")
        .child(
            header
                .child(
                    row()
                        .gap(16.)
                        .child(label("context window", true))
                        .child(label(used, false).key("budget-total")),
                )
                .child(
                    row()
                        .gap(16.)
                        .child(label(format!("voice {}", count(voice)), true).key("budget-voice"))
                        .child(label(format!("draft {}", count(draft)), true).key("budget-draft")),
                ),
        )
        .child(bar);
    if matches!((voice, draft), (Some(v), Some(d)) if v > d) {
        budget = budget.child(label("hint: voice outweighs draft", true).key("budget-note"));
    }
    budget
}

#[derive(Clone, Copy)]
struct Node {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Node {
    fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    fn right(self) -> [f32; 2] {
        [self.x + self.w, self.y + self.h * 0.5]
    }
    fn left(self) -> [f32; 2] {
        [self.x, self.y + self.h * 0.5]
    }
    fn top(self) -> [f32; 2] {
        [self.x + self.w * 0.5, self.y]
    }
    fn bottom(self) -> [f32; 2] {
        [self.x + self.w * 0.5, self.y + self.h]
    }

    fn position(mut self, s: &State, id: &str, width: f32) -> Self {
        let offset = s
            .inspector
            .node_drag
            .as_ref()
            .filter(|(key, _)| key == id)
            .map(|(_, delta)| *delta)
            .or_else(|| s.inspector.prefs.positions.get(id).copied())
            .unwrap_or_default();
        self.x = (self.x + offset[0]).clamp(0., (width - self.w).max(0.));
        self.y = (self.y + offset[1]).max(0.);
        self
    }

    fn card(self, id: &str, title: &str, quiet: bool) -> El {
        col()
            .key(format!("node-{id}"))
            .absolute(self.x, self.y)
            .size(self.w, self.h)
            .fill(Color::WHITE)
            .border(1., ink(if quiet { "#B0B0B0" } else { "#333333" }))
            .px(INSET)
            .py(8.)
            .child(handle(id, title, quiet))
    }
}

fn handle(id: &str, title: &str, quiet: bool) -> El {
    let key = id.to_owned();
    label(title, quiet)
        .key(format!("move-{id}"))
        .w_full()
        .truncate()
        .cursor(Cursor::Grab)
        .on_drag(move |s: &mut State, d, tx| {
            move_node(s, &key, d, tx);
        })
}

fn move_node(s: &mut State, id: &str, d: &mut rune::Drag, tx: &mut Tx) {
    let [x, y] = s
        .inspector
        .prefs
        .positions
        .get(id)
        .copied()
        .unwrap_or_default();
    s.inspector.confirm_delete = None;
    match d.phase {
        Phase::Down => (),
        Phase::Move => s.inspector.node_drag = Some((id.to_owned(), [x + d.dx, y + d.dy])),
        Phase::Up => {
            s.inspector.node_drag = None;
            if !d.cancelled() && (d.dx.abs() > 1. || d.dy.abs() > 1.) {
                s.inspector
                    .prefs
                    .positions
                    .insert(id.to_owned(), [x + d.dx, y + d.dy]);
                s.inspector.persist();
            }
        }
    }
    tx.instant();
}

fn wire(mut shape: Shape, from: [f32; 2], to: [f32; 2], weight: f32, off: bool) -> Shape {
    if !off {
        return shape.stroke(vec![from, to], weight, ink("#5C5C5C"));
    }
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let length = dx.hypot(dy);
    let point = |n: f32| [from[0] + dx * n / length, from[1] + dy * n / length];
    let mut start = 0.;
    while start < length {
        shape = shape.stroke(
            vec![point(start), point((start + 4.).min(length))],
            1.,
            ink("#B0B0B0"),
        );
        start += 8.;
    }
    shape
}

fn graph(s: &State, settings: &engine::Settings, width: f32) -> El {
    let compact = width < 670.;
    let text_w = if compact {
        (width - 16.).max(1.)
    } else {
        (width * 0.26).clamp(170., 248.)
    };
    let n = settings.texts.len() as f32;
    let rows = s
        .inspector
        .catalog
        .as_ref()
        .map_or(settings.models.len(), Vec::len);
    let model_h = 86.
        + rows as f32 * 20.
        + if s.inspector.model_error.is_some() {
            40.
        } else {
            0.
        };
    let (prompt, model, trial) = if compact {
        let y = n * (TEXT_H + TEXT_GAP) + ADD_H + 32.;
        (
            Node::new(0., y, width, 64.),
            Node::new(0., y + 84., width, model_h),
            Node::new(0., y + 104. + model_h, width, TRIAL_H),
        )
    } else {
        let model_w = 264.;
        let model_x = width - model_w;
        let middle_x = text_w + (model_x - text_w - 128.) * 0.5;
        (
            Node::new(middle_x, 44., 128., 64.),
            Node::new(model_x, 0., model_w, model_h),
            Node::new(model_x, model_h + 28., model_w, TRIAL_H),
        )
    };
    let prompt = prompt.position(s, "prompt", width);
    let model = model.position(s, "model", width);
    let trial = trial.position(s, "trial", width);
    let add = Node::new(
        if compact { 16. } else { 0. },
        n * (TEXT_H + TEXT_GAP),
        if compact { 124. } else { text_w },
        ADD_H,
    )
    .position(s, "add", width);
    let mut height = (add.y + add.h)
        .max(prompt.y + prompt.h)
        .max(model.y + model.h)
        .max(trial.y + trial.h);
    let mut wires = Shape::new();
    let mut cards = Vec::new();
    let mut names = std::collections::HashMap::new();
    for sample in &settings.texts {
        *names.entry(sample.name.as_str()).or_insert(0) += 1;
    }
    for (i, sample) in settings.texts.iter().enumerate() {
        let id = format!("text:{}", sample.path);
        let default_x = if compact { 16. } else { 0. };
        let node = Node::new(
            default_x,
            i as f32 * (TEXT_H + TEXT_GAP),
            text_w - default_x,
            TEXT_H,
        )
        .position(s, &id, width);
        height = height.max(node.y + node.h);
        let share = s
            .inspector
            .share_drag
            .as_ref()
            .filter(|(path, _)| path == &sample.path)
            .map_or(sample.share, |(_, value)| *value);
        let (a, b) = if compact {
            (node.left(), [prompt.x + 8., prompt.y])
        } else {
            (node.right(), prompt.left())
        };
        if compact {
            let lane = if sample.on { 3. } else { 10. };
            let weight = 0.8 + 2.8 * share;
            wires = wire(wires, a, [lane, a[1]], weight, !sample.on);
            wires = wire(wires, [lane, a[1]], [lane, b[1]], weight, !sample.on);
        } else {
            wires = wire(wires, a, b, 0.8 + 2.8 * share, !sample.on);
        }
        let title = if names[sample.name.as_str()] > 1 {
            std::path::Path::new(&sample.path)
                .parent()
                .and_then(std::path::Path::to_str)
                .filter(|name| !name.is_empty())
                .unwrap_or(&sample.path)
        } else {
            &sample.name
        };
        let confirm = s.inspector.confirm_delete.as_deref() == Some(sample.path.as_str());
        cards.push(sample_card(node, &id, i, sample, title, share, confirm));
    }
    let (a, b) = if compact {
        (prompt.bottom(), model.top())
    } else {
        (prompt.right(), model.left())
    };
    wires = wire(wires, a, b, 1., false);
    wires = wire(wires, model.bottom(), trial.top(), 1., false);
    let mut graph = el()
        .key("context-graph")
        .size(width, height)
        .mt(28.)
        .child(canvas(wires).absolute(0., 0.).size(width, height));
    for card in cards {
        graph = graph.child(card);
    }
    graph
        .child(
            add.card("add", "+ text", true).border_dash(4., 4.).child(
                el().key("add-text")
                    .label_static("Add text")
                    .role("button")
                    .absolute(0., 0.)
                    .size(add.w, add.h)
                    .cursor(Cursor::Pointer)
                    .on_press_tx(State::add_sample)
                    .on_drag(|s: &mut State, d, tx| move_node(s, "add", d, tx)),
            ),
        )
        .child(
            prompt.card("prompt", "prompt.md", false).child(
                button("open", true)
                    .key("open-prompt")
                    .on_press_tx(State::open_prompt),
            ),
        )
        .child(model_card(s, model, settings))
        .child(trial_card(s, trial))
}

/// The seed line is editable; the model's continuation follows it in ink.
fn trial_card(s: &State, node: Node) -> El {
    let seed = text_input(&s.inspector.seed, FONT)
        .key("trial-seed")
        .label_static("Trial line")
        .single_line()
        .w_full()
        .color(ink("#606060"))
        .caret(Color::BLACK, ink("#D6D6D6"))
        .placeholder(crate::context::TRIAL_SEED, ink("#B0B0B0"))
        .no_focus_ring()
        .border_sides([0., 0., 1., 0.], ink("#E0E0E0"))
        .on_edit(|s: &mut State| &mut s.inspector.seed)
        .on_input_change(State::seed_changed)
        .on_submit(|_: &mut State, _| ());
    let continuation = match &s.inspector.trial {
        None => label("…", true),
        Some(text) if text.trim().is_empty() => label("(nothing)", true),
        Some(text) => label(text.trim_start(), false),
    };
    node.card("trial", "trial", false).child(seed).child(
        continuation
            .key("trial-text")
            .mt(4.)
            .w_full()
            .wrap()
            .max_lines(3),
    )
}

fn sample_card(
    node: Node,
    id: &str,
    i: usize,
    sample: &engine::Sample,
    title: &str,
    share: f32,
    confirm: bool,
) -> El {
    let track = node.w - INSET * 2.;
    let path = sample.path.clone();
    let path_toggle = path.clone();
    let path_open = path.clone();
    let path_delete = path.clone();
    let on = sample.on;
    let dot = el()
        .size(8., 8.)
        .radius(4.)
        .border(1., ink("#5C5C5C"))
        .fill(if on { Color::BLACK } else { Color::WHITE });
    node.card(id, title, !on)
        .help(&sample.path)
        .child(
            el().key(format!("text-on-{i}"))
                .role("button")
                .label_static(if on { "Turn text off" } else { "Turn text on" })
                .size(28., 28.)
                .center()
                .absolute(node.w - 33., 4.)
                .cursor(Cursor::Pointer)
                .child(dot)
                .on_press_tx(move |s: &mut State, tx| {
                    s.update_setting(json!({"texts":[{"path": path_toggle, "on": !on}]}), tx);
                }),
        )
        .child(
            row()
                .justify_between()
                .child(
                    label(format!("{} tokens", count(sample.tokens)), true)
                        .key(format!("text-tokens-{i}")),
                )
                .child(
                    row()
                        .gap(12.)
                        .child(
                            button("open", true)
                                .key(format!("open-text-{i}"))
                                .on_press_tx(move |s: &mut State, tx| {
                                    s.open_sample(&path_open, tx)
                                }),
                        )
                        .child(
                            button(if confirm { "sure?" } else { "delete" }, !confirm)
                                .key(format!("delete-text-{i}"))
                                .label(if confirm {
                                    format!("Confirm delete {}", sample.path)
                                } else {
                                    format!("Delete {}", sample.path)
                                })
                                .on_press_tx(move |s: &mut State, tx| {
                                    s.delete_sample(&path_delete, tx);
                                }),
                        ),
                ),
        )
        .child(
            el().key(format!("text-share-{i}"))
                .label(format!("Share {:.0}%", share * 100.))
                .role("slider")
                .size(track, 16.)
                .cursor(Cursor::ResizeEw)
                .child(el().absolute(0., 7.).size(track, 2.).fill(ink("#E0E0E0")))
                .child(
                    el().absolute(0., 7.)
                        .size(track * share, 2.)
                        .fill(ink(if on { "#222222" } else { "#999999" })),
                )
                .on_drag(move |s: &mut State, d, tx| {
                    s.inspector.confirm_delete = None;
                    let value = ((d.x / track).clamp(0.05, 1.) * 100.).round() / 100.;
                    if d.phase == Phase::Up {
                        s.inspector.share_drag = None;
                        if !d.cancelled() {
                            s.update_setting(json!({"texts":[{"path": path, "share": value}]}), tx);
                        }
                    } else {
                        s.inspector.share_drag = Some((path.clone(), value));
                    }
                    tx.instant();
                }),
        )
}

fn model_card(s: &State, node: Node, settings: &engine::Settings) -> El {
    let mut card = node.card("model", "model", false);
    if let Some(catalog) = &s.inspector.catalog {
        for (i, model) in catalog.iter().enumerate() {
            card = card.child(model_row(s, model, &settings.model, i, node.w - 2. * INSET));
        }
    } else {
        for (i, model) in settings.models.iter().enumerate() {
            let id = model.id.clone();
            card = card.child(
                button(
                    format!(
                        "{} {}{}",
                        if model.id == settings.model {
                            "●"
                        } else {
                            "○"
                        },
                        model.id,
                        if model.trial { " · new" } else { "" }
                    ),
                    model.id != settings.model,
                )
                .truncate()
                .w_full()
                .key(format!("model-{i}"))
                .help(&model.id)
                .on_press_tx(move |s: &mut State, tx| s.update_setting(json!({"model":id}), tx)),
            );
        }
    }
    if let Some(error) = &s.inspector.model_error {
        card = card.child(
            label(error, true)
                .key("model-error")
                .w_full()
                .wrap()
                .max_lines(2)
                .h(40.),
        );
    }
    let mut temperature = row().gap(8.).child(label("temperature", true));
    for (i, name) in ["0", ".2", ".4", ".6", ".8", "1", "1.2"]
        .into_iter()
        .enumerate()
    {
        let value = i as f64 / 5.;
        temperature = temperature.child(
            choice(name, (f64::from(settings.temperature) - value).abs() < 0.01)
                .key(format!("temperature-{i}"))
                .on_press_tx(move |s: &mut State, tx| {
                    s.update_setting(json!({"temperature":value}), tx)
                }),
        );
    }
    let mut tokens = row().gap(12.).child(label("tokens", true));
    for n in [4, 8, 12, 24] {
        tokens = tokens.child(
            choice(n.to_string(), settings.tokens == n)
                .key(format!("tokens-{n}"))
                .on_press_tx(move |s: &mut State, tx| s.update_setting(json!({"tokens":n}), tx)),
        );
    }
    card.child(temperature).child(tokens)
}

fn model_row(s: &State, model: &engine::Checkpoint, selected: &str, i: usize, width: f32) -> El {
    let id = &model.id;
    let completion = model.kind == "completion";
    let selected = completion && id == selected;
    let download_id = model.download_id.as_deref().unwrap_or(id);
    let transfer = s.model_status(download_id);
    let progress = match transfer {
        Some(engine::Transfer::Running(bytes)) => Some(bytes),
        _ => None,
    };
    let state = if model.installed {
        "installed"
    } else if matches!(transfer, Some(engine::Transfer::Queued)) {
        "queued"
    } else if transfer.is_some() {
        "downloading"
    } else {
        "not installed · click to download"
    };
    let symbol = match (state, selected) {
        ("downloading", _) => "…",
        ("queued", _) => "···",
        ("installed", true) => "●",
        ("installed", false) => "○",
        _ => "↓",
    };
    let title = match model.kind.as_str() {
        "words" => "words · Gemma E2B",
        "diffusion" => "diffusion · Dream 7B",
        _ => id,
    };
    let size = model.size.map_or(String::new(), |bytes| {
        format!(" · {:.2} GB", bytes as f64 / 1e9)
    });
    let license = model
        .license
        .as_ref()
        .map_or(String::new(), |license| format!(" · {license}"));
    let help = format!("{id} · {state}{size}{license}");
    let title = format!(
        "{symbol} {title}{}",
        if model.trial { " · new" } else { "" }
    );
    let clickable =
        (model.installed && completion && !selected) || (!model.installed && transfer.is_none());
    let mut name = label(title, !selected)
        .key(format!("model-{i}"))
        .w((width - 24.).max(1.))
        .truncate()
        .help(&help);
    if clickable {
        let id = download_id.to_owned();
        let installed = model.installed;
        name = name
            .role("button")
            .label(&help)
            .cursor(Cursor::Pointer)
            .on_press_tx(move |s: &mut State, tx| {
                if installed {
                    s.update_setting(json!({"model": id}), tx);
                } else {
                    s.model_action(&id, false, tx);
                }
            });
    }
    let mut line = row().w_full().h(20.).child(name);
    if let (Some(bytes), Some(total)) = (progress, model.size)
        && !model.installed
        && total > 0
    {
        line = line.child(
            el().absolute(0., 18.)
                .w(width)
                .h(2.)
                .fill(ink("#E6E6E6"))
                .child(
                    el().key(format!("model-progress-{i}"))
                        .w(width * (bytes.min(total) as f32 / total as f32))
                        .h(2.)
                        .fill(ink("#888888")),
                ),
        );
    }
    if download_id == id
        && !model.installed
        && matches!(
            transfer,
            Some(engine::Transfer::Queued | engine::Transfer::Running(_))
        )
    {
        let id = download_id.to_owned();
        line = line.child(
            button("×", true)
                .w(24.)
                .key(format!("model-cancel-{i}"))
                .label("Cancel download")
                .help("Cancel download")
                .on_press_tx(move |s: &mut State, _| s.cancel_model(&id)),
        );
    }
    if model.removable && s.inspector.model_transfers.is_empty() {
        let confirm = s.inspector.confirm_model.as_deref() == Some(id);
        let help = format!(
            "{} {id}",
            if confirm {
                "Confirm removal of"
            } else {
                "Remove"
            }
        );
        let id = id.clone();
        line = line.child(
            button(if confirm { "×?" } else { "×" }, true)
                .w(24.)
                .key(format!("model-delete-{i}"))
                .help(&help)
                .label(&help)
                .on_press_tx(move |s: &mut State, tx| s.model_action(&id, true, tx)),
        );
    }
    line
}

fn choice(value: impl Into<String>, selected: bool) -> El {
    let choice = button(value, !selected);
    if selected {
        choice.border_sides([0., 0., 1., 0.], Color::BLACK)
    } else {
        choice
    }
}

fn switches(s: &State) -> El {
    let mut switches = col().key("context-switches").gap(4.);
    for (name, enabled, set) in [
        (
            "grammar",
            s.inspector.prefs.grammar,
            (|s: &mut State, on, tx: &mut Tx| {
                if s.grammar.enabled != on {
                    s.toggle_grammar(tx);
                }
            }) as fn(&mut State, bool, &mut Tx),
        ),
        ("sound", s.sound.enabled(), |s, on, _| {
            s.sound.enable(on);
            s.inspector.prefs.sound = on;
            s.inspector.persist();
        }),
        ("surprise", s.inspector.prefs.surprise, State::set_surprise),
    ] {
        let mut line = row().gap(12.).child(label(name, true).w(64.));
        for (i, name_value) in ["off", "on"].into_iter().enumerate() {
            let on = i == 1;
            line = line.child(
                choice(name_value, enabled == on)
                    .key(format!("{name}-{i}"))
                    .on_press_tx(move |s: &mut State, tx| {
                        s.inspector.confirm_delete = None;
                        set(s, on, tx);
                        tx.instant();
                    }),
            );
        }
        switches = switches.child(line);
    }
    switches
}
