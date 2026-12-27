//! Voice: dictation with its microphone, recognizer, model and words, and replies read aloud.

use std::rc::Rc;
use std::time::Duration;

use drift_types::voice::{LOCAL, LocalModel, LocalVoice, ModelDownload, SpeechVoice, VoiceGroup, VoiceProvider};
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Task, Window, div, relative,
};

use super::fields::{self, Look};
use super::rows::{self, Dropdown};
use super::{Settings, tools};
use crate::app::Shell;
use crate::attach::size_label;
use crate::design::{color, corner_px, px, text_px, type_};
use crate::host::{microphone, sound};
use crate::i18n::{t, t_with};
use crate::prefs::Voice as Chosen;
use crate::sound::Speaker;
use crate::voice::capture::Device;

const LANGUAGES: [(&str, &str); 11] = [
    ("auto", ""),
    ("en", "English"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("hi", "हिन्दी"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("nl", "Nederlands"),
    ("pt", "Português"),
    ("ru", "Русский"),
];
/// OpenAI's built-in voices.
const OPENAI: [&str; 13] = [
    "marin", "cedar", "alloy", "ash", "ballad", "coral", "echo", "fable", "nova", "onyx", "sage", "shimmer", "verse",
];
const ELEVENLABS: &str = "elevenlabs";
/// How often a running download is asked how far it is.
const POLL: Duration = Duration::from_millis(500);
const MOST_TERMS: usize = 50;
const LONGEST_TERM: usize = 80;

#[derive(Default)]
pub struct Voice {
    providers: Vec<VoiceProvider>,
    local: Option<LocalVoice>,
    microphones: Vec<Device>,
    speakers: Vec<Speaker>,
    library: Library,
    following: Option<Task<()>>,
}

/// The voices of the ElevenLabs account behind the saved key.
#[derive(Default)]
enum Library {
    #[default]
    Unread,
    Reading,
    Read(Vec<SpeechVoice>),
    Failed(String),
}

/// The words typed, separated by commas, each once.
fn terms(text: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for term in text.split([',', '\n']) {
        let term: String = term.trim().chars().take(LONGEST_TERM).collect();
        let known = terms.iter().any(|known| known.to_lowercase() == term.to_lowercase());
        if !term.is_empty() && !known && terms.len() < MOST_TERMS {
            terms.push(term);
        }
    }
    terms
}

fn model_label(id: &str) -> SharedString {
    match id {
        "large-v3-turbo-q5_0" => t("drift.voice.model.best").into(),
        "small-q5_1" => t("drift.voice.model.balanced").into(),
        "base-q5_1" => t("drift.voice.model.fastest").into(),
        other => other.to_string().into(),
    }
}

impl Shell {
    pub fn read_voice(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.ask(
            async move { client.voice_providers().await },
            |settings, providers| settings.voice.providers = providers,
            cx,
        );
        let client = self.client.clone();
        let asked = cx.spawn(async move |this, cx| {
            let local = client.local_voice().await;
            this.update(cx, |shell, cx| match local {
                Ok(local) => shell.put_local_voice(local, cx),
                Err(error) => shell.settings_error(error.to_string(), cx),
            })
            .ok();
        });
        asked.detach();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async { (microphone::devices().await, sound::speakers().await) })
                .await;
            this.update(cx, |shell, cx| {
                if let Some(settings) = shell.settings() {
                    (settings.voice.microphones, settings.voice.speakers) = found;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Shows what this computer can do now, asking again while a model downloads.
    fn put_local_voice(&mut self, local: LocalVoice, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(settings) = self.settings() else { return };
        settings.voice.following = local.download.is_some().then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(POLL).await;
                if let Ok(local) = client.local_voice().await {
                    this.update(cx, |shell, cx| shell.put_local_voice(local, cx)).ok();
                }
            })
        });
        settings.voice.local = Some(local);
        cx.notify();
    }

    /// Downloads the model `id`, or with `keep` off stops its download or deletes it.
    fn change_voice_model(&mut self, id: String, keep: bool, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let changed = match keep {
                true => client.download_voice_model(&id).await,
                false => client.remove_voice_model(&id).await,
            };
            // A stopped download takes a moment to let go.
            if !keep {
                cx.background_executor().timer(POLL / 5).await;
            }
            let local = match changed {
                Ok(_) => client.local_voice().await,
                Err(error) => Err(error),
            };
            this.update(cx, |shell, cx| match local {
                Ok(local) => shell.put_local_voice(local, cx),
                Err(error) => shell.settings_error(error.to_string(), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Saves `key` for `provider`, or removes the one it has.
    fn change_voice_key(&mut self, provider: String, key: Option<String>, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.ask(
            async move {
                match key {
                    Some(key) => client.set_voice_key(&provider, &key).await,
                    None => client.remove_voice_key(&provider).await,
                }
            },
            |settings, providers| {
                settings.voice.providers = providers;
                settings.voice.library = Library::Unread;
            },
            cx,
        );
    }

    fn change_voice(&mut self, change: impl FnOnce(&mut Chosen), cx: &mut Context<Self>) {
        self.prefs.update(|prefs| change(&mut prefs.voice));
        self.share_voice(cx);
    }

    /// Asks for the ElevenLabs account's voices the first time they are to be shown.
    fn read_library(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(settings) = self.settings() else { return };
        settings.voice.library = Library::Reading;
        cx.spawn(async move |this, cx| {
            let voices = client.speech_voices(ELEVENLABS).await;
            this.update(cx, |shell, cx| {
                if let Some(settings) = shell.settings() {
                    settings.voice.library = match voices {
                        Ok(voices) => Library::Read(voices),
                        Err(error) => Library::Failed(error.to_string()),
                    };
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

type Pair = (SharedString, SharedString);
type Set = fn(&mut Chosen, &str);

/// A row whose dropdown sets one of the preferences.
fn picked(
    id: &'static str,
    (title, description): (&'static str, SharedString),
    (options, selected): (Vec<Pair>, &str),
    set: Set,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let pick: rows::Pick = Rc::new(move |shell, key, cx| shell.change_voice(|voice| set(voice, key), cx));
    let picker = rows::dropdown(
        &format!("{id}-picker"),
        Dropdown::one(options, selected.to_string()),
        pick,
        cx,
    );
    rows::row(id, t(title), description).child(picker).into_any_element()
}

fn switched(
    id: &str,
    (title, description): (&'static str, &'static str),
    on: bool,
    change: rows::Change,
    cx: &mut Context<Shell>,
) -> AnyElement {
    rows::switch(id, (t(title).into(), t(description).into()), Some(on), change, cx)
}

pub fn render(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let (chosen, state) = (&shell.prefs.voice, &settings.voice);
    div()
        .flex()
        .flex_col()
        .gap(px(rows::APART))
        .child(dictation(chosen, state, window, cx))
        .children(dictation_notes(chosen, state))
        .child(reading(chosen, state, window, cx))
        .children(reading_note(chosen, state))
        .into_any_element()
}

fn dictation(chosen: &Chosen, state: &Voice, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let toggle = switched(
        "dictation",
        (
            "drift.voice.dictation.enabled.title",
            "drift.voice.dictation.enabled.description",
        ),
        chosen.dictation,
        Rc::new(|shell, cx| {
            shell.change_voice(|voice| voice.dictation = !voice.dictation, cx);
            if !shell.prefs.voice.dictation {
                shell.drop_dictation(cx);
            }
        }),
        cx,
    );
    let mut lines = vec![toggle];
    if chosen.dictation {
        lines.push(microphone_row(chosen, state, cx));
        lines.push(recognizer_row(chosen, state, cx));
        match chosen.provider.as_str() {
            LOCAL => lines.extend(local_rows(chosen, state, cx)),
            id => lines.extend(cloud(state, id).map(|provider| key_row("dictation", provider, window, cx))),
        }
        lines.push(language_row(chosen, cx));
        lines.push(terms_row(chosen, window, cx));
    }
    rows::group(t("drift.voice.dictation"), lines)
}

fn cloud<'a>(state: &'a Voice, id: &str) -> Option<&'a VoiceProvider> {
    state.providers.iter().find(|provider| provider.id == id)
}

fn microphone_row(chosen: &Chosen, state: &Voice, cx: &mut Context<Shell>) -> AnyElement {
    let there = |id: &String| state.microphones.iter().any(|device| device.id == *id);
    let selected = chosen.microphone.as_ref().filter(|id| there(id));
    let missing = chosen.microphone.is_some() && selected.is_none() && !state.microphones.is_empty();
    let description = t(match missing {
        true => "drift.voice.input.missing",
        false => "drift.voice.input.description",
    });
    let named = state.microphones.iter().enumerate().map(|(at, device)| {
        let label = match device.name.is_empty() {
            true => t_with("drift.voice.input.unnamed", &[("index", &(at + 1).to_string())]),
            false => device.name.clone(),
        };
        (device.id.clone().into(), label.into())
    });
    let options = [(SYSTEM.into(), t("drift.voice.input.systemDefault").into())];
    picked(
        "voice-input",
        ("drift.voice.input.title", description.into()),
        (
            options.into_iter().chain(named).collect(),
            selected.map_or(SYSTEM, String::as_str),
        ),
        |voice, id| voice.microphone = (id != SYSTEM).then(|| id.to_string()),
        cx,
    )
}

/// The key of a dropdown's choice to leave it to the system; an empty key would be a heading.
const SYSTEM: &str = "system";

fn recognizer_row(chosen: &Chosen, state: &Voice, cx: &mut Context<Shell>) -> AnyElement {
    let offered = state.providers.iter().filter(|provider| provider.transcription);
    picked(
        "voice-provider",
        (
            "drift.voice.provider.title",
            t("drift.voice.provider.description").into(),
        ),
        (providers("drift.voice.provider.local", offered), &chosen.provider),
        |voice, id| voice.provider = id.into(),
        cx,
    )
}

fn providers<'a>(local: &'static str, offered: impl Iterator<Item = &'a VoiceProvider>) -> Vec<Pair> {
    [(LOCAL.into(), t(local).into())]
        .into_iter()
        .chain(offered.map(|provider| (provider.id.clone().into(), provider.name.clone().into())))
        .collect()
}

/// The key a provider is paid with: typed once, then shown only by its last characters.
fn key_row(what: &str, provider: &VoiceProvider, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let id = format!("voice-key-{what}-{}", provider.id);
    let description = t(match provider.key {
        Some(_) => "drift.voice.key.description",
        None => "drift.voice.key.none",
    });
    let title = t_with("drift.voice.key.title", &[("provider", &provider.name)]);
    let row = rows::row(id.clone(), title, description);
    let name = provider.id.clone();
    if let Some(key) = &provider.key {
        let shown = div()
            .rounded(corner_px(6.))
            .bg(color::raised())
            .px(px(8.))
            .py(px(4.))
            .font_family(type_::code_font())
            .text_size(text_px(12.))
            .text_color(color::ink_muted())
            .child(key.clone());
        let remove = rows::button(format!("{id}-remove"), t("drift.voice.key.remove"))
            .on_click(cx.listener(move |shell, _, _, cx| shell.change_voice_key(name.clone(), None, cx)));
        return row.child(shown).child(remove).into_any_element();
    }
    let look = Look {
        width: Some(160.),
        placeholder: t("drift.voice.key.placeholder").into(),
        masked: true,
        ..Look::default()
    };
    let input = fields::draft(format!("{id}-field"), &look, window, cx);
    let ready = !fields::text(&input, cx).is_empty();
    let field = fields::boxed(&input, &look);
    let submit: fields::Submit = Rc::new(move |shell, window, cx| {
        let key = fields::text(&input, cx);
        if !key.is_empty() {
            shell.change_voice_key(name.clone(), Some(key), cx);
            fields::clear(&input, window, cx);
        }
    });
    let save = tools::submit_button("voice-key-save", "drift.voice.key.save", ready, &submit, cx);
    row.child(fields::form([field, save], submit, cx)).into_any_element()
}

/// The speech model, its file, and what it runs on.
fn local_rows(chosen: &Chosen, state: &Voice, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let Some(local) = &state.local else {
        return Vec::new();
    };
    let options = local.models.iter().map(|model| {
        let label = format!("{} \u{b7} {}", model_label(&model.id), size_label(model.bytes as usize));
        (model.id.clone().into(), label.into())
    });
    let mut lines = vec![picked(
        "voice-model",
        ("drift.voice.model.title", t("drift.voice.model.description").into()),
        (options.collect(), &chosen.model),
        |voice, id| voice.model = id.into(),
        cx,
    )];
    lines.extend(
        local
            .models
            .iter()
            .find(|model| model.id == chosen.model)
            .map(|model| file_row(local, model, cx)),
    );
    let (description, label, ink) = match local.accelerated {
        true => (
            "drift.voice.acceleration.gpu",
            "drift.voice.acceleration.on",
            color::ok(),
        ),
        false => (
            "drift.voice.acceleration.cpu",
            "drift.voice.acceleration.off",
            color::ink_faint(),
        ),
    };
    let runs_on = div()
        .flex_shrink_0()
        .text_size(text_px(12.))
        .text_color(ink)
        .child(t(label));
    lines.push(
        rows::row(
            "voice-acceleration",
            t("drift.voice.acceleration.title"),
            t(description),
        )
        .child(runs_on)
        .into_any_element(),
    );
    lines
}

fn file_row(local: &LocalVoice, model: &LocalModel, cx: &mut Context<Shell>) -> AnyElement {
    let description = match model.installed {
        true => t("drift.voice.model.storage.ready").into(),
        false => t_with(
            "drift.voice.model.storage.missing",
            &[("size", &size_label(model.bytes as usize))],
        ),
    };
    let coming = local
        .download
        .as_ref()
        .is_some_and(|download| download.model == model.id);
    let (label, keep) = match (coming, model.installed) {
        (true, _) => ("common.cancel", false),
        (false, true) => ("drift.voice.model.remove", false),
        (false, false) => ("drift.voice.model.download", true),
    };
    let button = rows::button("voice-model-file-button", t(label));
    // One download at a time, and none for a recognizer this build lacks.
    let button = match keep && (local.download.is_some() || !local.supported) {
        true => crate::design::control::disabled(button),
        false => {
            let id = model.id.clone();
            button.on_click(cx.listener(move |shell, _, _, cx| shell.change_voice_model(id.clone(), keep, cx)))
        }
    };
    rows::row("voice-model-file", t("drift.voice.model.storage.title"), description)
        .child(button)
        .into_any_element()
}

fn language_row(chosen: &Chosen, cx: &mut Context<Shell>) -> AnyElement {
    let options = LANGUAGES.iter().map(|&(id, name)| {
        let label = match name {
            "" => t("drift.voice.dictation.language.auto"),
            name => name,
        };
        (id.into(), label.into())
    });
    picked(
        "voice-language",
        (
            "drift.voice.dictation.language.title",
            t("drift.voice.dictation.language.description").into(),
        ),
        (options.collect(), &chosen.language),
        |voice, id| voice.language = id.into(),
        cx,
    )
}

fn terms_row(chosen: &Chosen, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let look = Look {
        width: Some(224.),
        placeholder: t("drift.voice.dictation.keyterms.placeholder").into(),
        ..Look::default()
    };
    let save: fields::Save = Rc::new(|shell, text, cx| shell.change_voice(|voice| voice.keyterms = terms(&text), cx));
    let field = fields::saved(
        "voice-terms-field",
        (&chosen.keyterms.join(", "), look),
        save,
        window,
        cx,
    );
    rows::row(
        "voice-terms",
        t("drift.voice.dictation.keyterms.title"),
        t("drift.voice.dictation.keyterms.description"),
    )
    .child(field)
    .into_any_element()
}

/// How far a download is, what this build lacks, why a download failed, and where the speech goes.
fn dictation_notes(chosen: &Chosen, state: &Voice) -> Vec<AnyElement> {
    if !chosen.dictation {
        return Vec::new();
    }
    if chosen.provider != LOCAL {
        let named = cloud(state, &chosen.provider);
        let privacy = named.map(|provider| t_with("drift.voice.cloud.privacy", &[("provider", &provider.name)]));
        return privacy.map(note).into_iter().collect();
    }
    let local = state.local.as_ref();
    let mut notes = Vec::new();
    notes.extend(local.and_then(|local| local.download.as_ref()).map(progress));
    if local.is_some_and(|local| !local.supported) {
        notes.push(said(t("drift.voice.error.unsupported"), color::warn()));
    }
    if let Some(failed) = local.and_then(|local| local.failed.as_ref()) {
        let why = format!("{} {failed}", t("drift.voice.error.download"));
        notes.push(said(why, color::danger()));
    }
    notes.push(note(t("drift.voice.dictation.privacy")));
    notes
}

fn said(text: impl Into<SharedString>, ink: gpui_kit::Hsla) -> AnyElement {
    div()
        .px(px(rows::EDGE))
        .text_size(text_px(12.))
        .text_color(ink)
        .child(text.into())
        .into_any_element()
}

fn note(text: impl Into<SharedString>) -> AnyElement {
    said(text, color::ink_faint())
}

fn progress(download: &ModelDownload) -> AnyElement {
    let sizes = format!(
        "{} / {}",
        size_label(download.received as usize),
        size_label(download.total as usize)
    );
    let part = download.received as f32 / download.total.max(1) as f32;
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .px(px(rows::EDGE))
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(text_px(12.))
                .text_color(color::ink_faint())
                .child(t("drift.voice.model.downloading"))
                .child(div().font_family(type_::code_font()).child(sizes)),
        )
        .child(
            div().h(px(4.)).rounded_full().bg(color::raised()).child(
                div()
                    .h_full()
                    .w(relative(part.clamp(0., 1.)))
                    .rounded_full()
                    .bg(color::accent()),
            ),
        )
        .into_any_element()
}

fn reading(chosen: &Chosen, state: &Voice, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let toggle = switched(
        "read-aloud",
        ("drift.voice.read.enabled.title", "drift.voice.read.enabled.description"),
        chosen.read_aloud,
        Rc::new(|shell, cx| {
            shell.change_voice(|voice| voice.read_aloud = !voice.read_aloud, cx);
            if !shell.prefs.voice.read_aloud {
                shell.stop_reading(cx);
            }
        }),
        cx,
    );
    let mut lines = vec![toggle];
    if chosen.read_aloud {
        let offered = state.providers.iter().filter(|provider| provider.speech);
        lines.push(picked(
            "read-provider",
            (
                "drift.voice.read.provider.title",
                t("drift.voice.read.provider.description").into(),
            ),
            (providers("drift.voice.read.provider.local", offered), &chosen.speech),
            |voice, id| voice.speech = id.into(),
            cx,
        ));
        lines.extend(cloud(state, &chosen.speech).map(|provider| key_row("speech", provider, window, cx)));
        lines.push(match chosen.speech.as_str() {
            ELEVENLABS => library_row(chosen, state, window, cx),
            _ => voice_row(chosen, state, cx),
        });
        lines.push(switched(
            "read-all",
            ("drift.voice.read.auto.title", "drift.voice.read.auto.description"),
            chosen.read_all,
            Rc::new(|shell, cx| shell.change_voice(|voice| voice.read_all = !voice.read_all, cx)),
            cx,
        ));
    }
    rows::group(t("drift.voice.read"), lines)
}

/// The voice of the provider chosen; the system's choice is none.
fn set_voice(voice: &mut Chosen, id: &str) {
    let provider = voice.speech.clone();
    match id {
        SYSTEM | "" => voice.voices.remove(&provider),
        id => voice.voices.insert(provider, id.to_string()),
    };
}

fn voice_row(chosen: &Chosen, state: &Voice, cx: &mut Context<Shell>) -> AnyElement {
    let kept = chosen.voices.get(&chosen.speech).map(String::as_str);
    let (options, first): (Vec<Pair>, &str) = match chosen.speech.as_str() {
        LOCAL => {
            let system = (SYSTEM.into(), t("drift.voice.read.voice.system").into());
            let own = state.speakers.iter().map(|speaker| {
                let label = format!("{} \u{b7} {}", speaker.name, speaker.language);
                (speaker.id.clone().into(), label.into())
            });
            (std::iter::once(system).chain(own).collect(), SYSTEM)
        }
        _ => {
            let named = |id: &&str| {
                let (first, rest) = id.split_at(1);
                (
                    (*id).to_string().into(),
                    format!("{}{rest}", first.to_uppercase()).into(),
                )
            };
            (OPENAI.iter().map(named).collect(), OPENAI[0])
        }
    };
    let selected = kept
        .filter(|kept| options.iter().any(|(id, _)| id.as_ref() == *kept))
        .unwrap_or(first);
    picked(
        "read-voice",
        (
            "drift.voice.read.voice.title",
            t("drift.voice.read.voice.description").into(),
        ),
        (options, selected),
        set_voice,
        cx,
    )
}

/// The account's voices under where they come from, with a chosen one that is not among them kept on top.
fn library(voices: &[SpeechVoice], kept: Option<&str>) -> Vec<Pair> {
    let mut options = vec![(SYSTEM.into(), t("common.default").into())];
    if let Some(kept) = kept.filter(|kept| !voices.iter().any(|voice| voice.id == *kept)) {
        options.push((kept.to_string().into(), kept.to_string().into()));
    }
    for (group, label) in [
        (VoiceGroup::Custom, "drift.voice.read.voice.group.custom"),
        (VoiceGroup::Community, "drift.voice.read.voice.group.community"),
        (VoiceGroup::Workspace, "drift.voice.read.voice.group.workspace"),
        (VoiceGroup::Default, "drift.voice.read.voice.group.default"),
    ] {
        let mut listed: Vec<_> = voices.iter().filter(|voice| voice.group == group).collect();
        listed.sort_by_key(|voice| voice.name.to_lowercase());
        if !listed.is_empty() {
            options.push((SharedString::default(), t(label).into()));
        }
        options.extend(listed.into_iter().map(|voice| {
            let label = match &voice.detail {
                Some(detail) => format!("{} \u{b7} {detail}", voice.name),
                None => voice.name.clone(),
            };
            (voice.id.clone().into(), label.into())
        }));
    }
    options
}

/// ElevenLabs' voices need the account's key; one that may speak but not list takes a voice's id typed in.
fn library_row(chosen: &Chosen, state: &Voice, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let keyed = cloud(state, ELEVENLABS).is_some_and(|provider| provider.key.is_some());
    if keyed && matches!(state.library, Library::Unread) {
        cx.defer_in(window, |shell, _, cx| shell.read_library(cx));
    }
    let kept = chosen.voices.get(ELEVENLABS).map(String::as_str);
    let title = "drift.voice.read.voice.title";
    let (description, voices): (SharedString, &[SpeechVoice]) = match &state.library {
        _ if !keyed => (t("drift.voice.read.voice.needsKey").into(), &[]),
        Library::Unread | Library::Reading => (t("drift.voice.read.voice.loading").into(), &[]),
        Library::Read(voices) => (t("drift.voice.read.voice.library").into(), voices),
        Library::Failed(reason) => {
            let look = Look {
                width: Some(224.),
                placeholder: t("drift.voice.read.voice.idPlaceholder").into(),
                ..Look::default()
            };
            let save: fields::Save = Rc::new(|shell, id, cx| shell.change_voice(|voice| set_voice(voice, &id), cx));
            let field = fields::saved("read-voice-id", (kept.unwrap_or_default(), look), save, window, cx);
            let failed = t_with("drift.voice.read.voice.failed", &[("reason", reason)]);
            return rows::row("read-voice", t(title), failed)
                .child(field)
                .into_any_element();
        }
    };
    picked(
        "read-voice",
        (title, description),
        (library(voices, kept), kept.unwrap_or(SYSTEM)),
        set_voice,
        cx,
    )
}

fn reading_note(chosen: &Chosen, state: &Voice) -> Option<AnyElement> {
    chosen.read_aloud.then(|| {
        note(match cloud(state, &chosen.speech) {
            Some(provider) => t_with("drift.voice.read.privacy.cloud", &[("provider", &provider.name)]),
            None => t("drift.voice.read.privacy.local").into(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_kept_once_each_and_not_without_end() {
        assert_eq!(
            terms(" Drift, tauri,\nDRIFT, , SolidJS "),
            ["Drift", "tauri", "SolidJS"]
        );
        let many = (0..90).map(|n| n.to_string()).collect::<Vec<_>>().join(",");
        assert_eq!(terms(&many).len(), MOST_TERMS);
        assert_eq!(terms(&"é".repeat(200))[0].chars().count(), LONGEST_TERM);
    }

    #[test]
    fn a_library_lists_the_accounts_own_voices_first() {
        let voice = |id: &str, name: &str, group| SpeechVoice {
            id: id.into(),
            name: name.into(),
            group,
            detail: None,
        };
        let voices = [
            voice("d", "Dan", VoiceGroup::Default),
            voice("z", "Zed", VoiceGroup::Custom),
            voice("a", "amy", VoiceGroup::Custom),
        ];
        let ids: Vec<_> = library(&voices, Some("gone"))
            .into_iter()
            .map(|(id, _)| id.to_string())
            .collect();
        assert_eq!(ids, [SYSTEM, "gone", "", "a", "z", "", "d"]);
        assert_eq!(library(&voices, Some("d"))[1].0.as_ref(), "");
    }

    #[test]
    fn each_provider_keeps_its_own_voice() {
        let mut voice = Chosen::default();
        set_voice(&mut voice, "one");
        voice.speech = "openai".into();
        set_voice(&mut voice, "coral");
        set_voice(&mut voice, SYSTEM);
        assert_eq!(voice.voices.get(LOCAL).map(String::as_str), Some("one"));
        assert_eq!(voice.voices.len(), 1);
    }
}
