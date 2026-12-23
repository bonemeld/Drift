//! Tools: background shell commands and their time limit, how many subagents run, turns picked up again, keeping
//! prompt caches warm, loading tools on request, web search and image generation.

use std::collections::BTreeMap;
use std::rc::Rc;

use drift_engine::api::settings::EngineSettings;
use drift_engine::config::CacheTtl;
use drift_engine::session::turn::warming::PromptCache;
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};

use super::fields::{self, Look};
use super::panel::{self, Head};
use super::rows::{self, Dropdown};
use super::{Settings, images, websearch};
use crate::app::Shell;
use crate::design::control;
use crate::design::px;
use crate::i18n::{t, t_with};

const MINUTE: u64 = 60_000;
const TIMEOUTS: [(u64, &str); 4] = [
    (MINUTE, "drift.settings.shellTimeout.preset1"),
    (5 * MINUTE, "drift.settings.shellTimeout.preset5"),
    (15 * MINUTE, "drift.settings.shellTimeout.preset15"),
    (30 * MINUTE, "drift.settings.shellTimeout.preset30"),
];
/// How many subagents may be picked past 16, up to the engine's most.
const MANY: [usize; 4] = [24, 32, 48, 64];
const DEPTHS: std::ops::RangeInclusive<u8> = 1..=3;
const TAGS: &str = "tag-limits";

/// A change of the engine's settings made from a new value.
type Set<T> = fn(T) -> EngineSettings;

fn picker(id: &str, options: Vec<(SharedString, SharedString)>, selected: String) -> (SharedString, Dropdown) {
    let dropdown = Dropdown {
        options,
        selected: vec![selected.into()],
        label: None,
    };
    (format!("{id}-picker").into(), dropdown)
}

fn numbers<T: ToString>(numbers: impl IntoIterator<Item = T>) -> Vec<(SharedString, SharedString)> {
    numbers
        .into_iter()
        .map(|number| (number.to_string().into(), number.to_string().into()))
        .collect()
}

/// A switch the engine keeps; none while it has not answered, or while what it needs is off.
fn switch(
    id: &str,
    (title, description): (&'static str, &'static str),
    on: Option<bool>,
    set: Set<bool>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let next = !on.unwrap_or(false);
    rows::switch(
        id,
        (t(title).into(), t(description).into()),
        on,
        Rc::new(move |shell, cx| shell.change_engine(set(next), cx)),
        cx,
    )
}

pub fn render(settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let page = div().flex().flex_col().gap(px(20.));
    let Some(engine) = &settings.engine else {
        return page.into_any_element();
    };
    page.child(shell_group(engine, settings.custom_timeout, window, cx))
        .child(subagents(engine, settings, window, cx))
        .child(turns(engine, cx))
        .children(
            engine
                .prompt_cache
                .as_ref()
                .map(|cache| prompt_cache(cache, window, cx)),
        )
        .child(rows::group(
            t("drift.settings.toolSearch.group"),
            [switch(
                "tool-search",
                (
                    "drift.settings.toolSearch.title",
                    "drift.settings.toolSearch.description",
                ),
                engine.tool_search,
                |on| EngineSettings {
                    tool_search: Some(on),
                    ..Default::default()
                },
                cx,
            )],
        ))
        .children(websearch::render(settings, window, cx))
        .children(images::render(settings, window, cx))
        .into_any_element()
}

fn shell_group(engine: &EngineSettings, custom: bool, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let processes = engine.background_processes.unwrap_or(true);
    let hands_off = processes && engine.shell_handoff.unwrap_or(true);
    let mut lines = vec![
        switch(
            "background-processes",
            (
                "drift.settings.backgroundProcesses.title",
                "drift.settings.backgroundProcesses.description",
            ),
            Some(processes),
            |on| EngineSettings {
                background_processes: Some(on),
                ..Default::default()
            },
            cx,
        ),
        switch(
            "shell-handoff",
            (
                "drift.settings.shellHandoff.title",
                "drift.settings.shellHandoff.description",
            ),
            engine.shell_handoff.filter(|_| processes),
            |on| EngineSettings {
                shell_handoff: Some(on),
                ..Default::default()
            },
            cx,
        ),
        switch(
            "subagent-wake",
            (
                "drift.settings.subagentWake.title",
                "drift.settings.subagentWake.description",
            ),
            engine.subagent_wake.filter(|_| processes),
            |on| EngineSettings {
                subagent_wake: Some(on),
                ..Default::default()
            },
            cx,
        ),
    ];
    let limit = engine.shell_timeout_ms.unwrap_or_default();
    let custom = custom || !(limit == 0 || TIMEOUTS.iter().any(|(preset, _)| *preset == limit));
    lines.push(timeout(limit, custom, hands_off, cx));
    if custom {
        lines.push(custom_timeout(limit, window, cx));
    }
    rows::group(t("drift.settings.execution.shell"), lines)
}

fn save_timeout(shell: &mut Shell, millis: u64, cx: &mut Context<Shell>) {
    let change = EngineSettings {
        shell_timeout_ms: Some(millis),
        ..Default::default()
    };
    shell.change_engine(change, cx);
}

/// With hand-off on, the limit is when a command moves to the background rather than when it stops.
fn timeout(limit: u64, custom: bool, hands_off: bool, cx: &mut Context<Shell>) -> AnyElement {
    let (title, description) = match hands_off {
        true => (
            "drift.settings.shellHandoff.limitTitle",
            "drift.settings.shellHandoff.limitDescription",
        ),
        false => (
            "drift.settings.shellTimeout.title",
            "drift.settings.shellTimeout.description",
        ),
    };
    let presets = TIMEOUTS
        .iter()
        .map(|(millis, label)| (millis.to_string().into(), t(label).into()));
    let options = [("0".into(), t("drift.settings.shellTimeout.noTimeout").into())]
        .into_iter()
        .chain(presets)
        .chain([("custom".into(), t("drift.settings.shellTimeout.custom").into())])
        .collect();
    let selected = if custom { "custom".into() } else { limit.to_string() };
    let (id, dropdown) = picker("shell-timeout", options, selected);
    rows::row("shell-timeout", t(title), t(description))
        .child(rows::dropdown(
            &id,
            dropdown,
            Rc::new(|shell, key, cx| {
                let picked = key.parse().ok();
                if let Some(settings) = shell.settings() {
                    settings.custom_timeout = picked.is_none();
                }
                match picked {
                    Some(millis) => save_timeout(shell, millis, cx),
                    None => cx.notify(),
                }
            }),
            cx,
        ))
        .into_any_element()
}

fn custom_timeout(limit: u64, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let minutes = match limit {
        0 => String::new(),
        limit => (limit / MINUTE).to_string(),
    };
    let look = Look {
        width: Some(96.),
        code: true,
        ..Look::default()
    };
    let input = fields::saved(
        "shell-timeout-minutes",
        (&minutes, look),
        Rc::new(|shell, text, cx| match text.parse::<u64>() {
            Ok(minutes) if (1..=1_440).contains(&minutes) => save_timeout(shell, minutes * MINUTE, cx),
            _ => shell.settings_error(t("drift.settings.shellTimeout.invalid"), cx),
        }),
        window,
        cx,
    );
    rows::row(
        "shell-timeout-custom",
        t("drift.settings.shellTimeout.customMinutes"),
        t("drift.settings.shellTimeout.customDescription"),
    )
    .child(input)
    .into_any_element()
}

fn subagents(engine: &EngineSettings, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let pick = |id: &'static str,
                copy: (&'static str, &'static str),
                (options, selected): (Vec<(SharedString, SharedString)>, String),
                set: Set<usize>,
                cx: &mut Context<Shell>| {
        let (picker_id, dropdown) = picker(id, options, selected);
        let pick = Rc::new(move |shell: &mut Shell, key: &str, cx: &mut Context<Shell>| {
            if let Ok(number) = key.parse() {
                shell.change_engine(set(number), cx);
            }
        });
        rows::row(id, t(copy.0), t(copy.1))
            .child(rows::dropdown(&picker_id, dropdown, pick, cx))
            .into_any_element()
    };
    let limit = pick(
        "background-limit",
        (
            "drift.settings.backgroundLimit.title",
            "drift.settings.backgroundLimit.description",
        ),
        (
            numbers((1..=16).chain(MANY)),
            engine.background_task_limit.unwrap_or_default().to_string(),
        ),
        |limit| EngineSettings {
            background_task_limit: Some(limit),
            ..Default::default()
        },
        cx,
    );
    let depth = pick(
        "delegation-depth",
        (
            "drift.settings.delegationDepth.title",
            "drift.settings.delegationDepth.description",
        ),
        (numbers(DEPTHS), engine.delegation_depth.unwrap_or_default().to_string()),
        |depth| EngineSettings {
            delegation_depth: Some(depth as u8),
            ..Default::default()
        },
        cx,
    );
    let limits = engine.task_tag_limits.clone().unwrap_or_default();
    let tags = tag_limits(limits, settings.unfolded.contains(TAGS), window, cx);
    rows::group(t("drift.settings.execution.subagents"), [limit, depth, tags])
}

type Limits = BTreeMap<String, usize>;

fn save_limits(shell: &mut Shell, limits: Limits, cx: &mut Context<Shell>) {
    let change = EngineSettings {
        task_tag_limits: Some(limits),
        ..Default::default()
    };
    shell.change_engine(change, cx);
}

fn tag_limits(limits: Limits, open: bool, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let summary = match limits.is_empty() {
        true => t("drift.settings.tagLimits.none").to_string(),
        false => limits
            .iter()
            .map(|(tag, limit)| {
                let limit = limit.to_string();
                t_with("drift.settings.tagLimits.entry", &[("tag", tag), ("limit", &limit)])
            })
            .collect::<Vec<_>>()
            .join(", "),
    };
    let head = Head {
        id: TAGS.into(),
        title: t("drift.settings.tagLimits.title").into(),
        description: summary.into(),
        actions: Vec::new(),
        open: Some(open),
    };
    let body = open.then(|| {
        div()
            .children(
                limits
                    .iter()
                    .map(|(tag, limit)| tag_line(tag, *limit, &limits, window, cx))
                    .collect::<Vec<_>>(),
            )
            .child(panel::foot(tag_form(&limits, window, cx)))
            .child(panel::note(t("drift.settings.tagLimits.description")))
            .into_any_element()
    });
    panel::disclosure(head, body, cx)
}

fn tag_line(tag: &str, limit: usize, limits: &Limits, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let (name, all) = (tag.to_string(), limits.clone());
    let input = fields::saved(
        format!("tag-limit-{tag}"),
        (
            &limit.to_string(),
            Look {
                width: Some(64.),
                code: true,
                ..Look::default()
            },
        ),
        Rc::new(move |shell, text, cx| {
            let mut limits = all.clone();
            limits.insert(name.clone(), text.parse().unwrap_or_default());
            save_limits(shell, limits, cx);
        }),
        window,
        cx,
    );
    let mut without = limits.clone();
    without.remove(tag);
    let remove = panel::line_button(
        format!("tag-remove-{tag}"),
        "icons/trash.svg",
        t_with("drift.settings.tagLimits.remove", &[("tag", tag)]),
    )
    .on_click(cx.listener(move |shell, _, _, cx| save_limits(shell, without.clone(), cx)));
    panel::line()
        .child(div().flex_1().min_w_0().truncate().child(tag.to_string()))
        .child(input)
        .child(t("drift.settings.tagLimits.atOnce"))
        .child(remove)
        .into_any_element()
}

fn tag_form(limits: &Limits, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let tag_look = Look {
        placeholder: t("drift.settings.tagLimits.tag").into(),
        ..Look::default()
    };
    let limit_look = Look {
        width: Some(96.),
        placeholder: t("drift.settings.tagLimits.limit").into(),
        ..Look::default()
    };
    let tag = fields::draft("tag-limit-name", &tag_look, window, cx);
    let limit = fields::draft("tag-limit-count", &limit_look, window, cx);
    let ready = !fields::text(&tag, cx).is_empty() && !fields::text(&limit, cx).is_empty();
    let boxes = [fields::boxed(&tag, &tag_look), fields::boxed(&limit, &limit_look)];
    let limits = limits.clone();
    let submit: fields::Submit = Rc::new(move |shell, window, cx| {
        let (name, count) = (fields::text(&tag, cx), fields::text(&limit, cx));
        if name.is_empty() || count.is_empty() {
            return;
        }
        let mut limits = limits.clone();
        limits.insert(name, count.parse().unwrap_or_default());
        save_limits(shell, limits, cx);
        fields::clear(&tag, window, cx);
        fields::clear(&limit, window, cx);
    });
    let add = submit_button("tag-limit-add", "drift.settings.tagLimits.add", ready, &submit, cx);
    fields::form(boxes.into_iter().chain([add]), submit, cx)
}

/// The button that ends a form, faded until there is something to submit.
pub fn submit_button(
    id: &'static str,
    label: &'static str,
    ready: bool,
    submit: &fields::Submit,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let button = rows::button(id, t(label));
    let submit = submit.clone();
    match ready {
        true => button.on_click(cx.listener(move |shell, _, window, cx| submit(shell, window, cx))),
        false => control::disabled(button),
    }
    .into_any_element()
}

fn turns(engine: &EngineSettings, cx: &mut Context<Shell>) -> AnyElement {
    rows::group(
        t("drift.settings.execution.turns"),
        [
            switch(
                "resume-turns",
                (
                    "drift.settings.resumeTurns.title",
                    "drift.settings.resumeTurns.description",
                ),
                engine.resume_turns,
                |on| EngineSettings {
                    resume_turns: Some(on),
                    ..Default::default()
                },
                cx,
            ),
            switch(
                "retry-refusals",
                (
                    "drift.settings.retryRefusals.title",
                    "drift.settings.retryRefusals.description",
                ),
                engine.retry_refusals,
                |on| EngineSettings {
                    retry_refusals: Some(on),
                    ..Default::default()
                },
                cx,
            ),
        ],
    )
}

fn save_cache(shell: &mut Shell, cache: PromptCache, cx: &mut Context<Shell>) {
    let change = EngineSettings {
        prompt_cache: Some(cache),
        ..Default::default()
    };
    shell.change_engine(change, cx);
}

fn prompt_cache(cache: &PromptCache, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let flipped = PromptCache {
        warming: !cache.warming,
        ..cache.clone()
    };
    let mut lines = vec![rows::switch(
        "cache-warming",
        (
            t("drift.settings.promptCache.warming.title").into(),
            t("drift.settings.promptCache.warming.description").into(),
        ),
        Some(cache.warming),
        Rc::new(move |shell, cx| save_cache(shell, flipped.clone(), cx)),
        cx,
    )];
    if cache.warming {
        lines.extend(warming(cache, window, cx));
    }
    let now = match cache.subagent {
        CacheTtl::Auto => "auto",
        CacheTtl::Short => "5m",
        CacheTtl::Hour => "1h",
    };
    let kept = cache.clone();
    let lifetime = rows::segmented(
        "subagent-cache-picker",
        vec![
            ("auto".into(), t("drift.settings.promptCache.subagent.auto").into()),
            ("5m".into(), t("drift.settings.promptCache.subagent.short").into()),
            ("1h".into(), t("drift.settings.promptCache.subagent.hour").into()),
        ],
        now,
        Rc::new(move |shell, key, cx| {
            let subagent = match key {
                "5m" => CacheTtl::Short,
                "1h" => CacheTtl::Hour,
                _ => CacheTtl::Auto,
            };
            let cache = PromptCache {
                subagent,
                ..kept.clone()
            };
            save_cache(shell, cache, cx);
        }),
        cx,
    );
    lines.push(
        rows::row(
            "subagent-cache",
            t("drift.settings.promptCache.subagent.title"),
            t("drift.settings.promptCache.subagent.description"),
        )
        .child(lifetime)
        .into_any_element(),
    );
    rows::group(t("drift.settings.promptCache"), lines)
}

/// How often, how long and with what idle conversations are kept warm.
fn warming(cache: &PromptCache, window: &mut Window, cx: &mut Context<Shell>) -> [AnyElement; 3] {
    let mut line = |id: &'static str,
                    copy: (&'static str, &'static str),
                    (given, look): (String, Look),
                    set: fn(&mut PromptCache, String)| {
        let kept = cache.clone();
        let save = Rc::new(move |shell: &mut Shell, text: String, cx: &mut Context<Shell>| {
            let mut cache = kept.clone();
            set(&mut cache, text);
            save_cache(shell, cache, cx);
        });
        rows::row(id, t(copy.0), t(copy.1))
            .child(fields::saved(format!("{id}-field"), (&given, look), save, window, cx))
            .into_any_element()
    };
    let minutes = Look {
        width: Some(80.),
        code: true,
        ..Look::default()
    };
    [
        line(
            "cache-interval",
            (
                "drift.settings.promptCache.interval.title",
                "drift.settings.promptCache.interval.description",
            ),
            (cache.interval_minutes.to_string(), minutes.clone()),
            |cache, text| cache.interval_minutes = text.parse().unwrap_or_default(),
        ),
        line(
            "cache-window",
            (
                "drift.settings.promptCache.window.title",
                "drift.settings.promptCache.window.description",
            ),
            (cache.window_minutes.to_string(), minutes),
            |cache, text| cache.window_minutes = text.parse().unwrap_or_default(),
        ),
        line(
            "cache-prompt",
            (
                "drift.settings.promptCache.prompt.title",
                "drift.settings.promptCache.prompt.description",
            ),
            (
                cache.prompt.clone(),
                Look {
                    width: Some(256.),
                    placeholder: t("drift.settings.promptCache.prompt.placeholder").into(),
                    ..Look::default()
                },
            ),
            |cache, text| cache.prompt = text,
        ),
    ]
}
