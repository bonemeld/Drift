//! General: the language; the sidebar's day dividers; how the transcript shows commands, groups, edited files, errors and
//! summaries; which files preview; and the engine's auto-accept and compaction.

use std::rc::Rc;

use drift_types::api::EngineSettings;
use drift_types::session::compaction::CompactAt;
use gpui_kit::{AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, div};

use crate::design::px;

use super::rows::{self, Dropdown};
use crate::app::Shell;
use crate::i18n::{LANGUAGES, find, spoken, t};
use crate::prefs::{CommandRows, Look, PreviewMode};
use crate::tools::Kind;

fn copy(title: &'static str, description: &'static str) -> (SharedString, SharedString) {
    (t(title).into(), t(description).into())
}

/// A key's text when it is only known at run time.
fn said(key: &str) -> SharedString {
    find(key).map_or_else(|| key.to_string().into(), Into::into)
}

fn options<const N: usize>(keys: [(&'static str, &'static str); N]) -> Vec<(SharedString, SharedString)> {
    keys.into_iter()
        .map(|(key, label)| (key.into(), t(label).into()))
        .collect()
}

impl Shell {
    /// Changes how the transcript shows things, saves it, and shows it.
    pub fn change_look(&mut self, change: impl FnOnce(&mut Look), cx: &mut Context<Self>) {
        self.prefs.update(|prefs| change(&mut prefs.look));
        let look = self.prefs.look.clone();
        self.transcript
            .update(cx, |transcript, cx| transcript.set_look(look, cx));
        cx.notify();
    }

    fn toggle_reasoning(&mut self, cx: &mut Context<Self>) {
        self.prefs.update(|prefs| prefs.show_reasoning = !prefs.show_reasoning);
        let shown = self.prefs.show_reasoning;
        self.transcript
            .update(cx, |transcript, cx| transcript.set_reasoning(shown, cx));
        cx.notify();
    }

    /// The engine's settings, as Settings last read them.
    pub fn read_engine_settings(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let read = client.settings().await;
            this.update(cx, |this, cx| {
                if let Some(settings) = this.settings() {
                    match read {
                        Ok(engine) => settings.engine = Some(engine),
                        Err(error) => settings.error = Some(error.to_string()),
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Saves `change` to the engine, which answers with every setting as it now stands.
    pub fn change_engine(&mut self, change: EngineSettings, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let saved = client.put_settings(&change).await;
            this.update(cx, |this, cx| {
                if let Ok(engine) = &saved {
                    this.accept_all = engine.auto_accept_all.unwrap_or_default();
                }
                if let Some(settings) = this.settings() {
                    match saved {
                        Ok(engine) => {
                            settings.engine = Some(engine);
                            settings.error = None;
                        }
                        Err(error) => settings.error = Some(error.to_string()),
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

fn language(cx: &mut Context<Shell>) -> AnyElement {
    let options = LANGUAGES.iter().map(|it| (it.id.into(), it.label.into())).collect();
    rows::row(
        "language",
        t("settings.general.row.language.title"),
        t("settings.general.row.language.description"),
    )
    .child(rows::dropdown(
        "language-pick",
        Dropdown::one(options, spoken().id),
        Rc::new(|shell, id, cx| {
            shell.prefs.update(|prefs| prefs.language = Some(id.to_string()));
            shell.restyle(cx);
        }),
        cx,
    ))
    .into_any_element()
}

pub fn render(shell: &Shell, engine: Option<&EngineSettings>, cx: &mut Context<Shell>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(rows::APART))
        .child(rows::group(
            t("settings.general.section.display"),
            [
                language(cx),
                rows::switch(
                    "day-dividers",
                    copy(
                        "drift.settings.dayDividers.title",
                        "drift.settings.dayDividers.description",
                    ),
                    Some(shell.prefs.day_dividers),
                    Rc::new(|shell, cx| {
                        shell.prefs.update(|prefs| prefs.day_dividers = !prefs.day_dividers);
                        cx.notify();
                    }),
                    cx,
                ),
            ]
            .into_iter()
            .chain(reveal(&shell.prefs.look, cx)),
        ))
        .child(transcript(&shell.prefs.look, cx))
        .child(previews(&shell.prefs.look, cx))
        .child(agents(shell, engine, cx))
        .child(summaries(shell, engine, cx))
        .children(crate::host::UPDATES.then(|| updates(shell, cx)))
        .into_any_element()
}

fn updates(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    rows::group(
        t("settings.general.section.updates"),
        [rows::switch(
            "updates",
            copy(
                "settings.updates.row.startup.title",
                "settings.updates.row.startup.description",
            ),
            Some(!shell.prefs.updates_off),
            Rc::new(|shell, cx| {
                shell.prefs.update(|prefs| prefs.updates_off = !prefs.updates_off);
                cx.notify();
            }),
            cx,
        )],
    )
}

/// How a reply's words come into view, and how fast.
fn reveal(look: &Look, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    const SPEEDS: [u32; 5] = [60, 150, 300, 450, 600];
    let mut lines = vec![rows::switch(
        "reveal",
        copy(
            "drift.settings.responseAnimation.title",
            "drift.settings.responseAnimation.description",
        ),
        Some(look.reveal),
        Rc::new(|shell, cx| shell.change_look(|look| look.reveal = !look.reveal, cx)),
        cx,
    )];
    if look.reveal {
        let nearest = SPEEDS.into_iter().min_by_key(|speed| speed.abs_diff(look.reveal_speed));
        let speeds = SPEEDS.map(|speed| (speed.to_string().into(), speed.to_string().into()));
        let pick = rows::segmented(
            "reveal-speed-pick",
            speeds.to_vec(),
            &nearest.unwrap_or_default().to_string(),
            Rc::new(|shell, key, cx| {
                if let Ok(speed) = key.parse() {
                    shell.change_look(|look| look.reveal_speed = speed, cx);
                }
            }),
            cx,
        );
        let line = rows::row(
            "reveal-speed",
            t("drift.settings.responseAnimation.speed.title"),
            t("drift.settings.responseAnimation.speed.description"),
        );
        lines.push(line.child(pick).into_any_element());
    }
    lines
}

fn transcript(look: &Look, cx: &mut Context<Shell>) -> AnyElement {
    let rows_key = match look.command_rows {
        CommandRows::Collapsed => "collapsed",
        CommandRows::Running => "running",
        CommandRows::Open => "open",
    };
    let commands = rows::row(
        "command-rows",
        t("drift.settings.collapseCommands.title"),
        t("drift.settings.collapseCommands.description"),
    )
    .child(rows::dropdown(
        "command-rows-picker",
        Dropdown {
            options: options([
                ("collapsed", "drift.settings.collapseCommands.collapsed"),
                ("running", "drift.settings.collapseCommands.running"),
                ("open", "drift.settings.collapseCommands.open"),
            ]),
            selected: vec![rows_key.into()],
            label: None,
            ..Dropdown::default()
        },
        Rc::new(|shell, key, cx| {
            let rows = match key {
                "running" => CommandRows::Running,
                "open" => CommandRows::Open,
                _ => CommandRows::Collapsed,
            };
            shell.change_look(|look| look.command_rows = rows, cx);
        }),
        cx,
    ));
    let kinds: Vec<(SharedString, SharedString)> = Kind::ALL
        .iter()
        .map(|kind| {
            let label = said(&format!("drift.settings.groupTools.{}", kind.key()));
            (kind.key().into(), label)
        })
        .collect();
    let chosen: Vec<SharedString> = look.grouped.iter().map(|key| key.clone().into()).collect();
    let summary = match chosen.len() {
        0 => t("drift.settings.groupTools.none").to_string(),
        all if all == Kind::ALL.len() => t("drift.settings.groupTools.all").to_string(),
        _ => kinds
            .iter()
            .filter(|(key, _)| chosen.contains(key))
            .map(|(_, label)| label.to_string())
            .collect::<Vec<_>>()
            .join(", "),
    };
    let grouping = rows::row(
        "group-tools",
        t("drift.settings.groupTools.title"),
        t("drift.settings.groupTools.description"),
    )
    .child(rows::dropdown(
        "group-tools-picker",
        Dropdown {
            options: kinds,
            selected: chosen,
            label: Some(summary.into()),
            several: Some(Rc::new(|shell, key| {
                shell.prefs.look.grouped.iter().any(|kind| kind == key)
            })),
            ..Dropdown::default()
        },
        Rc::new(|shell, key, cx| {
            let key = key.to_string();
            shell.change_look(
                |look| match look.grouped.iter().position(|kind| *kind == key) {
                    Some(at) => {
                        look.grouped.remove(at);
                    }
                    None => look.grouped.push(key),
                },
                cx,
            );
        }),
        cx,
    ));
    rows::group(
        t("drift.settings.transcript"),
        [
            commands.into_any_element(),
            grouping.into_any_element(),
            rows::switch(
                "edited-files",
                copy(
                    "drift.settings.editedFiles.title",
                    "drift.settings.editedFiles.description",
                ),
                Some(look.edited_files),
                Rc::new(|shell, cx| shell.change_look(|look| look.edited_files = !look.edited_files, cx)),
                cx,
            ),
        ],
    )
}

fn previews(look: &Look, cx: &mut Context<Shell>) -> AnyElement {
    let mode = match look.previews {
        PreviewMode::All => "all",
        PreviewMode::None => "none",
        PreviewMode::Custom => "custom",
    };
    let picker = rows::segmented(
        "preview-mode",
        options([
            ("all", "drift.preview.mode.all"),
            ("none", "drift.preview.mode.none"),
            ("custom", "drift.preview.mode.custom"),
        ]),
        mode,
        Rc::new(|shell, key, cx| {
            let mode = match key {
                "none" => PreviewMode::None,
                "custom" => PreviewMode::Custom,
                _ => PreviewMode::All,
            };
            shell.change_look(|look| look.previews = mode, cx);
        }),
        cx,
    );
    let mut lines = vec![
        rows::row(
            "preview-mode-row",
            t("drift.preview.settings.mode"),
            t("drift.preview.settings.description"),
        )
        .child(picker)
        .into_any_element(),
    ];
    if look.previews == PreviewMode::Custom {
        lines.extend(crate::preview::Kind::ALL.into_iter().map(|kind| {
            let key = kind.key();
            let on = !look.unpreviewed.iter().any(|off| off == key);
            rows::switch(
                &format!("preview-{key}"),
                (said(&format!("drift.preview.type.{key}")), SharedString::default()),
                Some(on),
                Rc::new(move |shell, cx| {
                    shell.change_look(
                        |look| match look.unpreviewed.iter().position(|off| off == key) {
                            Some(at) => {
                                look.unpreviewed.remove(at);
                            }
                            None => look.unpreviewed.push(key.to_string()),
                        },
                        cx,
                    )
                }),
                cx,
            )
        }));
    }
    rows::group(t("drift.preview.settings.title"), lines)
}

fn agents(shell: &Shell, engine: Option<&EngineSettings>, cx: &mut Context<Shell>) -> AnyElement {
    let accept = engine.map(|engine| engine.auto_accept_all.unwrap_or(false));
    rows::group(
        t("settings.agents.title"),
        [
            rows::switch(
                "auto-accept",
                copy(
                    "command.permissions.autoaccept.enable",
                    "toast.permissions.autoaccept.on.description",
                ),
                accept,
                Rc::new(move |shell, cx| {
                    let change = EngineSettings {
                        auto_accept_all: Some(!accept.unwrap_or(false)),
                        ..Default::default()
                    };
                    shell.change_engine(change, cx);
                }),
                cx,
            ),
            rows::switch(
                "show-reasoning",
                copy(
                    "settings.general.row.reasoningSummaries.title",
                    "settings.general.row.reasoningSummaries.description",
                ),
                Some(shell.prefs.show_reasoning),
                Rc::new(|shell, cx| shell.toggle_reasoning(cx)),
                cx,
            ),
            rows::switch(
                "tool-errors",
                copy(
                    "drift.settings.toolErrors.title",
                    "drift.settings.toolErrors.description",
                ),
                Some(shell.prefs.look.errors_open),
                Rc::new(|shell, cx| shell.change_look(|look| look.errors_open = !look.errors_open, cx)),
                cx,
            ),
        ],
    )
}

fn summaries(shell: &Shell, engine: Option<&EngineSettings>, cx: &mut Context<Shell>) -> AnyElement {
    let look = &shell.prefs.look;
    let about = [
        Some(t("drift.settings.compactAt.description").to_string()),
        crate::model_details::compaction_examples(&shell.providers),
    ];
    let auto = engine.map(|engine| engine.auto_compact.unwrap_or(true));
    let at = engine.map(|engine| engine.compact_at.unwrap_or_default());
    let at_key = match at.unwrap_or_default() {
        CompactAt::Auto => "auto",
        CompactAt::Later => "later",
        CompactAt::Earlier => "earlier",
    };
    let compact_at = rows::row(
        "compact-at",
        t("drift.settings.compactAt.title"),
        about.into_iter().flatten().collect::<Vec<_>>().join(" "),
    )
    .child(rows::dropdown(
        "compact-at-picker",
        Dropdown {
            options: options([
                ("earlier", "drift.settings.compactAt.earlier"),
                ("auto", "drift.settings.compactAt.auto"),
                ("later", "drift.settings.compactAt.later"),
            ]),
            selected: vec![at_key.into()],
            label: None,
            ..Dropdown::default()
        },
        Rc::new(|shell, key, cx| {
            let at = match key {
                "earlier" => CompactAt::Earlier,
                "later" => CompactAt::Later,
                _ => CompactAt::Auto,
            };
            let change = EngineSettings {
                compact_at: Some(at),
                ..Default::default()
            };
            shell.change_engine(change, cx);
        }),
        cx,
    ));
    rows::group(
        t("drift.settings.summaries"),
        [
            rows::switch(
                "auto-compact",
                copy(
                    "drift.settings.autoCompact.title",
                    "drift.settings.autoCompact.description",
                ),
                auto,
                Rc::new(move |shell, cx| {
                    let change = EngineSettings {
                        auto_compact: Some(!auto.unwrap_or(true)),
                        ..Default::default()
                    };
                    shell.change_engine(change, cx);
                }),
                cx,
            ),
            compact_at.into_any_element(),
            rows::switch(
                "summaries-fold",
                copy(
                    "drift.settings.summaries.collapsible.title",
                    "drift.settings.summaries.collapsible.description",
                ),
                Some(look.summaries_fold),
                Rc::new(|shell, cx| shell.change_look(|look| look.summaries_fold = !look.summaries_fold, cx)),
                cx,
            ),
            rows::switch(
                "summaries-folded",
                copy(
                    "drift.settings.summaries.collapsed.title",
                    "drift.settings.summaries.collapsed.description",
                ),
                look.summaries_fold.then_some(look.summaries_folded),
                Rc::new(|shell, cx| shell.change_look(|look| look.summaries_folded = !look.summaries_folded, cx)),
                cx,
            ),
        ],
    )
}
