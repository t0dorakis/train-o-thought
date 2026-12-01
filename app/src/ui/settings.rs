use super::*;
use crate::{
    Cue, State,
    context::SettingsPage,
    engine::{Checkpoint, Sample, Settings, Transfer},
    graph,
    sound::Palette,
};
use rune::{Phase, ScrollSpec, text_input};
use serde_json::json;

pub fn view(s: &State, active: SettingsPage, w: f32, titlebar: El) -> El {
    let margin = if w >= 760. { 48. } else { 16. };
    let width = (w - 2. * margin).max(1.);
    let mut page = col().w(width).ml(margin).pb(32.).gap(20.);
    if let Some(error) = &s.inspector.error {
        page = page.child(copy(error, true).key("context-status"));
    } else if s.inspector.settings.is_none() {
        page = page.child(label("…", true).key("context-status"));
    }
    if active == SettingsPage::Graph {
        page = page.child(advanced(true)).child(graph::budget(s, width));
        if let Some(settings) = &s.inspector.settings {
            page = page.child(graph::graph(s, settings, width));
        }
        page = page.child(graph::switches(s));
    } else {
        page = page.child(sheet(s, width));
    }
    let key = if active == SettingsPage::Graph {
        "graph-scroll"
    } else {
        "sheet-scroll"
    };
    let scroll = s.inspector.scroll(active).clone();
    let offset = scroll.get();
    let mut viewport = col()
        .key(key)
        .w_full()
        .grow(1.)
        .scroll(ScrollSpec::default())
        .on_scroll_offset(move |pos| scroll.set(pos.offset[1]))
        .child(page);
    if s.inspector.restore_settings_scroll {
        viewport = viewport.on_layout_tx(move |s: &mut State, _, tx| {
            s.inspector.restore_settings_scroll = false;
            tx.scroll_to_instant(key, 0., offset);
        });
    }
    col()
        .key("ground")
        .w_full()
        .h_full()
        .fill(Color::WHITE)
        .on_key_preview(State::back_key)
        .child(
            col()
                .key("context-view")
                .w_full()
                .h_full()
                .pt(56.)
                .child(viewport),
        )
        .child(titlebar)
        .child(s.context_dot(w))
        .child(back(
            false,
            if active == SettingsPage::Graph {
                "Back to settings"
            } else {
                "Back to writing"
            },
        ))
}

fn advanced(on: bool) -> El {
    row()
        .w_full()
        .justify_between()
        .items_center()
        .py(GAP)
        .border_sides([1., 0., 0., 0.], rule())
        .child(label("Show as graph (advanced)", false))
        .child(toggle("Show as graph", on).key("show-graph").on_press_tx(
            move |s: &mut State, tx| {
                s.sound.play(Cue::toggle(!on));
                s.switch_settings_page(
                    if on {
                        SettingsPage::Sheet
                    } else {
                        SettingsPage::Graph
                    },
                    tx,
                );
            },
        ))
}

fn responsive(wide: bool) -> El {
    if wide { row().gap(12.) } else { col().gap(12.) }
}

fn sheet(s: &State, width: f32) -> El {
    let wide = width >= 740.;
    let card_width = if wide { (width - 24.) / 3. } else { width };
    let voice_width = if wide { (width - 12.) * 0.55 } else { width };
    let tune_width = if wide {
        width - voice_width - 12.
    } else {
        width
    };
    let catalog = s.inspector.catalog.as_deref().unwrap_or_default();
    let settings = s.inspector.settings.as_ref();
    col()
        .key("settings-sheet")
        .w_full()
        .gap(20.)
        .child(download_box(s, catalog, width))
        .child(
            responsive(wide)
                .key("features")
                .child(tab_card(s, settings, catalog, card_width))
                .child(tool_card(s, catalog, card_width, Tool::Words))
                .child(tool_card(s, catalog, card_width, Tool::Rewrite)),
        )
        .child(
            responsive(wide)
                .items_start()
                .child(voice(s, settings, voice_width))
                .child(tune(s, settings, catalog, tune_width)),
        )
        .child(graph::budget(s, width))
        .child(advanced(false))
}

fn name(model: &Checkpoint) -> &str {
    match model.id.as_str() {
        "gemma-4-E2B-Q4_K_M" | "words-gemma-4-E2B-Q4_K_M" => "Gemma 4 E2B",
        "gemma-4-E4B-Q4_K_M" => "Gemma 4 E4B",
        "lfm2.5-2.6b-base-Q4_K_M" => "Liquid LFM2.5 2.6B",
        "dream-v0-base-7b-Q4_K_M" => "Dream 7B",
        id => id,
    }
}

fn model_help(model: &Checkpoint) -> &str {
    match model.id.as_str() {
        "gemma-4-E2B-Q4_K_M" => "The recommended model for fast Tab suggestions.",
        "gemma-4-E4B-Q4_K_M" => "A larger Gemma model for Tab suggestions.",
        "lfm2.5-2.6b-base-Q4_K_M" => "An experimental compact model for Tab suggestions.",
        _ => "A local model for Tab suggestions.",
    }
}

fn size(model: &Checkpoint) -> String {
    model.size.map_or_else(
        || "—".into(),
        |bytes| format!("{:.1} GB", bytes as f64 / 1e9),
    )
}

fn download_id(model: &Checkpoint) -> &str {
    model.download_id.as_deref().unwrap_or(&model.id)
}

fn download_box(s: &State, catalog: &[Checkpoint], width: f32) -> El {
    let mut active: Vec<_> = catalog
        .iter()
        .filter(|m| m.id == download_id(m) && !m.installed)
        .filter_map(|m| Some((m, s.model_status(&m.id)?)))
        .collect();
    active.sort_by_key(|(_, status)| match status {
        Transfer::Running(_) => 0,
        Transfer::Starting => 1,
        Transfer::Queued => 2,
    });
    let entries: Vec<_> = active
        .into_iter()
        .map(|(model, status)| {
            let id = model.id.clone();
            let (symbol, detail, action) = match status {
                Transfer::Starting => ("…", "Starting".into(), None),
                Transfer::Queued => ("···", "In line".into(), Some("Cancel")),
                Transfer::Running(bytes) => (
                    "↓",
                    format!("{:.1} / {}", bytes as f64 / 1e9, size(model)),
                    Some("Stop"),
                ),
            };
            let mut line = row().w_full().gap(GAP).items_center().child(
                col()
                    .grow(1.)
                    .child(copy(format!("{symbol} {}", name(model)), false))
                    .child(label(detail, true)),
            );
            if let Some(action) = action {
                line = line.child(
                    button(action, Button::Outline)
                        .key(format!("cancel-{id}"))
                        .label(format!("{action} {} download", name(model)))
                        .on_press_tx(move |s: &mut State, _| s.cancel_model(&id)),
                );
            }
            let mut entry = col()
                .w_full()
                .gap(4.)
                .key(format!("transfer-{}", model.id))
                .child(line);
            if let (Transfer::Running(bytes), Some(total)) = (status, model.size)
                && total > 0
            {
                entry = entry.child(progress(
                    format!("progress-{}", model.id),
                    width - 2. * PAD - 2.,
                    bytes as f32 / total as f32,
                ));
            }
            entry
        })
        .collect();
    let queue = downloads(entries);
    if let Some(error) = &s.inspector.model_error {
        queue.child(copy(error, true).key("model-error"))
    } else {
        queue
    }
}

fn get_model(model: &Checkpoint, feature: &str, caption: &str) -> El {
    let id = download_id(model).to_owned();
    button(format!("↓ {caption} · {}", size(model)), Button::Primary)
        .label(format!("{caption} {feature} · {}", size(model)))
        .key(format!("get-{feature}"))
        .on_press_tx(move |s: &mut State, tx| s.download_model(&id, tx))
}

fn removal(s: &State, model: &Checkpoint) -> Option<El> {
    if !model.removable || s.model_status(&model.id).is_some() {
        return None;
    }
    let id = model.id.clone();
    if s.inspector.confirm_model.as_deref() == Some(&id) {
        Some(
            col()
                .gap(4.)
                .child(label(format!("Remove {}?", size(model)), false))
                .child(
                    row()
                        .gap(4.)
                        .child(
                            button("Yes", Button::Primary)
                                .key(format!("remove-yes-{id}"))
                                .on_press_tx(move |s: &mut State, tx| {
                                    s.model_action(&id, true, tx)
                                }),
                        )
                        .child(
                            button("Keep", Button::Outline)
                                .key(format!("remove-keep-{}", model.id))
                                .on_press_tx(|s: &mut State, tx| {
                                    s.sound.play(Cue::Keep);
                                    s.inspector.confirm_model = None;
                                    tx.instant();
                                }),
                        ),
                ),
        )
    } else {
        Some(
            button("Remove", Button::Quiet)
                .key(format!("remove-{id}"))
                .label(format!("Remove {}", name(model)))
                .on_press_tx(move |s: &mut State, tx| s.model_action(&id, true, tx)),
        )
    }
}

fn transfer_label(status: Transfer) -> El {
    label(
        match status {
            Transfer::Queued => "··· In line",
            Transfer::Starting => "… Starting",
            Transfer::Running(_) => "↓ See Downloads",
        },
        true,
    )
}

fn tab_card(s: &State, settings: Option<&Settings>, catalog: &[Checkpoint], width: f32) -> El {
    let mut card = feature_card(
        "Tab suggestions",
        "⇥",
        "Tab to keep · Esc to skip",
        "Grey words after the cursor, in your style.",
        example("The ferry │", "stayed just above"),
    )
    .w(width)
    .key("feature-tab");
    let mut found = false;
    for model in catalog.iter().filter(|m| m.kind == "completion") {
        found = true;
        let id = &model.id;
        let selected = model.installed && settings.is_some_and(|s| s.model == *id);
        let (symbol, control) = if let Some(status) = s.model_status(id) {
            (
                if matches!(status, Transfer::Queued) {
                    "···"
                } else {
                    "…"
                },
                transfer_label(status),
            )
        } else if selected {
            ("●", label("In use", false))
        } else if model.installed {
            let id = id.clone();
            (
                "○",
                button("Use", Button::Primary)
                    .key(format!("use-{id}"))
                    .label(format!("Use {}", name(model)))
                    .on_press_tx(move |s: &mut State, tx| {
                        s.inspector.confirm_model = None;
                        s.use_model(&id, tx);
                    }),
            )
        } else {
            ("↓", get_model(model, id, "Get it"))
        };
        let meta = [
            model.size.is_some().then(|| size(model)),
            model.license.clone(),
            model
                .recommended
                .then(|| "recommended".into())
                .or_else(|| model.trial.then(|| "new".into())),
        ];
        let mut entry = model_row(
            symbol,
            name(model),
            &meta.into_iter().flatten().collect::<Vec<_>>().join(" · "),
            control,
        )
        .key(format!("checkpoint-{id}"))
        .help(model_help(model));
        if let Some(remove) = removal(s, model) {
            entry = entry.child(row().child(remove));
        }
        card = card.child(entry);
    }
    if !found {
        if let Some(settings) = settings {
            for model in &settings.models {
                let id = model.id.clone();
                let chosen = id == settings.model;
                card = card.child(
                    button(
                        format!(
                            "{} {id}{}",
                            if chosen { "●" } else { "○" },
                            if model.trial { " · new" } else { "" }
                        ),
                        Button::Quiet,
                    )
                    .key(format!("fallback-{id}"))
                    .on_press_tx(move |s: &mut State, tx| s.use_model(&id, tx)),
                );
            }
        } else {
            card = card.child(label("…", true));
        }
    }
    card
}

#[derive(Clone, Copy)]
enum Tool {
    Words,
    Rewrite,
}
fn tool_card(s: &State, catalog: &[Checkpoint], width: f32, tool: Tool) -> El {
    let (key, kind, title, symbol, shortcut, help, line, ghost) = match tool {
        Tool::Words => (
            "words",
            "words",
            "Word choices",
            "w%",
            "Click a word · Cmd+P for surprise",
            "Other words for the one you clicked, with how likely each is.",
            "waiting 16%  ",
            "lingering 9%",
        ),
        Tool::Rewrite => (
            "rewrite",
            "diffusion",
            "Rewrite selection",
            "▒",
            "Select a sentence · press Tab",
            "Up to three rewrites of what you selected.",
            "░▒▓ ▒░▓▒ █▒ ",
            "above the water.",
        ),
    };
    let card = feature_card(title, symbol, shortcut, help, example(line, ghost))
        .w(width)
        .key(format!("feature-{key}"));
    let Some(model) = catalog.iter().find(|m| m.kind == kind) else {
        return card.child(label("— Model status unavailable", true));
    };
    if model.installed {
        let mut status = col().gap(4.).child(label("○ Ready", false));
        if let Some(remove) = removal(s, model) {
            status = status.child(remove);
        }
        card.child(status)
    } else if let Some(status) = s.model_status(download_id(model)) {
        card.child(transfer_label(status))
    } else {
        card.child(get_model(model, key, "Get it"))
            .child(copy(model.license.as_deref().unwrap_or_default(), true))
    }
}

fn sample_row(s: &State, sample: &Sample, i: usize, width: f32) -> El {
    let path = &sample.path;
    let on = sample.on;
    let share = s
        .inspector
        .share_drag
        .as_ref()
        .filter(|(p, _)| p == path)
        .map_or(sample.share, |(_, v)| *v);
    let id = path.clone();
    let switch = toggle(&format!("Use {path}"), on)
        .key(format!("text-on-{i}"))
        .on_press_tx(move |s: &mut State, tx| {
            s.set_text_on(&id, !on, tx);
        });
    let id = path.clone();
    let mut actions = row().gap(4.).items_center().child(
        button("Open", Button::Quiet)
            .key(format!("open-text-{i}"))
            .on_press_tx(move |s: &mut State, tx| s.open_sample(&id, tx)),
    );
    let id = path.clone();
    if s.inspector.confirm_delete.as_deref() == Some(path) {
        actions = actions
            .child(label("Delete?", false))
            .child(
                button("Yes", Button::Primary)
                    .key(format!("delete-yes-{i}"))
                    .on_press_tx(move |s: &mut State, tx| s.delete_sample(&id, tx)),
            )
            .child(
                button("Keep", Button::Outline)
                    .key(format!("delete-keep-{i}"))
                    .on_press_tx(|s: &mut State, tx| {
                        s.sound.play(Cue::Keep);
                        s.inspector.confirm_delete = None;
                        tx.instant();
                    }),
            );
    } else {
        actions = actions.child(
            button("Delete", Button::Quiet)
                .key(format!("delete-text-{i}"))
                .on_press_tx(move |s: &mut State, tx| s.delete_sample(&id, tx)),
        );
    }
    let title = if s.inspector.settings.as_ref().is_some_and(|settings| {
        settings
            .texts
            .iter()
            .any(|t| t.path != *path && t.name == sample.name)
    }) {
        path
    } else {
        &sample.name
    };
    let mut tokens = row().gap(8.).items_center();
    if sample.sealed {
        tokens = tokens.child(
            text("A")
                .font(crate::seals::INDEX)
                .color(quiet())
                .key(format!("text-seal-{i}")),
        );
    }
    text_row(
        title,
        tokens.child(
            label(format!("{} tokens", graph::count(sample.tokens)), true)
                .key(format!("text-tokens-{i}")),
        ),
        switch,
        row()
            .gap(GAP)
            .items_center()
            .child(sample_share(path, i, width - 45., share, on))
            .child(label(format!("{:.0}%", share * 100.), true)),
        actions,
    )
    .key(format!("sample:{path}"))
}

pub(crate) fn sample_share(path: &str, i: usize, track: f32, share: f32, on: bool) -> El {
    let drag_path = path.to_owned();
    let key_path = path.to_owned();
    share_line(
        format!("text-share-{i}"),
        track,
        share,
        on,
        move |s: &mut State, d, tx| {
            s.inspector.confirm_delete = None;
            if d.phase == Phase::Down {
                s.sound.play(Cue::Share);
            }
            let value = ((d.x / track).clamp(0.05, 1.) * 100.).round() / 100.;
            if d.phase == Phase::Up {
                s.inspector.share_drag = None;
                if !d.cancelled() {
                    s.update_setting(json!({"texts":[{"path":drag_path,"share":value}]}), tx);
                }
            } else {
                s.inspector.share_drag = Some((drag_path.clone(), value));
            }
            tx.instant();
        },
        move |s: &mut State, value, tx| {
            s.sound.play(Cue::Share);
            s.update_setting(json!({"texts":[{"path":key_path,"share":value}]}), tx)
        },
    )
}

fn voice(s: &State, settings: Option<&Settings>, width: f32) -> El {
    let mut voice = section(
        "Your voice",
        "Texts you wrote. Drag the line to use less of a text.",
    )
    .key("your-voice")
    .w(width);
    if let Some(settings) = settings {
        if settings.texts.is_empty() {
            voice = voice.child(copy("No texts yet. Add something you wrote.", true));
        }
        for (i, sample) in settings.texts.iter().enumerate() {
            voice = voice.child(sample_row(s, sample, i, width));
        }
        voice = voice
            .child(
                row().gap(GAP).child(
                    button("+ New text", Button::Outline)
                        .key("add-text")
                        .on_press_tx(State::add_sample),
                ),
            )
            .child(setting_row(
                "Instructions",
                "prompt.md tells the model how to read your texts.",
                button("Open prompt.md", Button::Outline)
                    .key("open-prompt")
                    .on_press_tx(State::open_prompt),
            ));
    }
    let seed = text_input(&s.inspector.seed, FONT)
        .key("trial-seed")
        .label_static("Preview seed")
        .single_line()
        .w_full()
        .color(Color::WHITE)
        .caret(Color::WHITE, quiet())
        .placeholder(crate::context::TRIAL_SEED, muted())
        .no_focus_ring()
        .on_edit(|s: &mut State| &mut s.inspector.seed)
        .on_input_change(State::seed_changed)
        .on_submit(|_: &mut State, _| ());
    let continuation = match s.inspector.trial.as_deref() {
        Some("—") => "No preview yet.",
        Some(line) if line.trim().is_empty() => "(nothing)",
        Some(line) => line.trim_start(),
        None => "…",
    };
    voice
        .child(preview().child(trial_line(
            seed,
            copy(continuation, true).color(muted()).key("trial-text"),
        )))
        .child(copy(
            "Live preview. Edit the first line to try your own words.",
            true,
        ))
}

pub(crate) fn creativity(settings: &Settings, compact: bool) -> El {
    let mut choices = segment().gap(if compact { 8. } else { 1. });
    for (i, label) in ["0", ".2", ".4", ".6", ".8", "1", "1.2"]
        .into_iter()
        .enumerate()
    {
        let value = i as f64 / 5.;
        choices = choices.child(
            choice(
                label,
                (f64::from(settings.temperature) - value).abs() < 0.01,
                compact,
            )
            .key(format!("temperature-{i}"))
            .on_press_tx(move |s: &mut State, tx| {
                s.sound.play(Cue::Creativity);
                s.update_setting(json!({"temperature":value}), tx)
            }),
        );
    }
    choices
}

pub(crate) fn length(settings: &Settings, compact: bool) -> El {
    let mut choices = segment().gap(if compact { 12. } else { 1. });
    for (n, name) in [(4, "tiny"), (8, "short"), (12, "mid"), (24, "long")] {
        choices = choices.child(
            choice(
                if compact {
                    n.to_string()
                } else {
                    format!("{name} {n}")
                },
                settings.tokens == n,
                compact,
            )
            .key(format!("tokens-{n}"))
            .on_press_tx(move |s: &mut State, tx| {
                s.sound.play(Cue::Length);
                s.update_setting(json!({"tokens":n}), tx);
            }),
        );
    }
    choices
}

fn tune(s: &State, settings: Option<&Settings>, catalog: &[Checkpoint], width: f32) -> El {
    let mut tune = section(
        "Fine-tune",
        "Shape the suggestions and choose what the editor shows.",
    )
    .key("fine-tune")
    .w(width);
    if let Some(settings) = settings {
        tune = tune
            .child(setting_row(
                "Creativity",
                "Low stays close to your words.",
                creativity(settings, false),
            ))
            .child(setting_row(
                "Length",
                "How far each suggestion runs.",
                length(settings, false),
            ));
    }
    let grammar = toggle("Grammar marks", s.inspector.prefs.grammar)
        .key("grammar-toggle")
        .on_press_tx(State::toggle_grammar);
    let sound = toggle("Typing sound", s.sound.enabled())
        .key("sound-toggle")
        .on_press_tx(|s: &mut State, tx| {
            let on = !s.sound.enabled();
            s.set_sound(on);
            tx.instant();
        });
    let palettes = [Palette::Warm, Palette::Rough]
        .into_iter()
        .fold(segment(), |row, palette| {
            let label = palette.label();
            let selected = s.inspector.prefs.sound_palette == palette;
            row.child(
                choice(label, selected, false)
                    .key(format!("sound-{label}"))
                    .on_press_tx(move |s: &mut State, tx| {
                        if s.inspector.prefs.sound_palette != palette {
                            s.set_sound_palette(palette);
                            tx.instant();
                        }
                    }),
            )
        });
    let surprise = match catalog.iter().find(|m| m.kind == "words") {
        Some(model) if !model.installed => match s.model_status(download_id(model)) {
            Some(status) => transfer_label(status),
            None => get_model(model, "surprise", "Get it"),
        },
        _ => toggle("Surprise view", s.inspector.prefs.surprise)
            .key("surprise-toggle")
            .on_press_tx(|s: &mut State, tx| {
                s.set_surprise(!s.inspector.prefs.surprise, tx);
            }),
    };
    tune.child(setting_row(
        "Grammar marks",
        "Dotted lines under mistakes. Cmd+G.",
        grammar,
    ))
    .child(setting_row(
        "Surprise view",
        "Shows how expected each word was. Cmd+P.",
        surprise,
    ))
    .child(setting_row(
        "Typing sound",
        "Mute or restore all editor sounds.",
        row().gap(12.).items_center().child(sound).child(palettes),
    ))
    .child(setting_row(
        "Let agents read my draft",
        "Local agents can read the saved draft, but never edit it.",
        toggle(
            "Let agents read my draft",
            s.inspector.prefs.agent_draft_read,
        )
        .key("agent-draft-read-toggle")
        .on_press_tx(State::toggle_agent_draft_read),
    ))
}
