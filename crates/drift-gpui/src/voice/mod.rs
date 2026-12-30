//! Voice: dictation into the composer, and replies read aloud.

pub mod capture;
pub mod phrases;
mod reading;
mod speakable;

use std::collections::VecDeque;

use base64::Engine as _;
use drift_types::voice::{LOCAL, Transcription};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, prelude::FluentBuilder as _, svg,
};
use web_time::Instant;

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, motion, px, text_px, type_};
use crate::host::microphone;
use crate::i18n::t;
use crate::settings::Section;
use capture::{Heard, Trouble};
use phrases::Phrases;

#[derive(Default)]
pub struct Voice {
    listening: Option<Listening>,
    /// What was said and is not written yet, in the order it was spoken.
    said: VecDeque<Said>,
    /// The first of `said` is being transcribed.
    sending: bool,
    /// The first of `said` could not be transcribed; it and the rest wait for the user to try again.
    held: bool,
    error: Option<String>,
    reading: Option<reading::Reading>,
}

/// A microphone at work; dropping it closes the microphone.
struct Listening {
    /// When it began to hear; none while it opens.
    since: Option<Instant>,
    shown: u64,
    phrases: Phrases,
    draft: String,
    _task: Task<()>,
}

struct Said {
    samples: Vec<i16>,
    /// The draft it was spoken into.
    draft: String,
}

impl Voice {
    /// What was said for the draft `from` goes to `to`.
    pub fn moved(&mut self, from: &str, to: &str) {
        for said in self.said.iter_mut().filter(|said| said.draft == from) {
            said.draft = to.to_string();
        }
    }
}

fn trouble(trouble: Trouble) -> String {
    t(match trouble {
        Trouble::Denied => "drift.voice.error.permission",
        Trouble::Missing => "drift.voice.error.noMicrophone",
        Trouble::Failed => "drift.voice.error.microphone",
    })
    .into()
}

fn clock(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

impl Shell {
    pub fn toggle_dictation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.voice.listening.is_some() {
            true => self.stop_dictation(window, cx),
            false if self.writable(cx) => self.start_dictation(window, cx),
            false => {}
        }
    }

    /// Listens until stopped; without the speech model it needs, opens where to get one instead.
    fn start_dictation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let voice = &self.prefs.voice;
        let model = (voice.provider == LOCAL).then(|| voice.model.clone());
        let device = voice.microphone.clone();
        let client = self.client.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            if let Some(model) = model {
                let ready = client.local_voice().await.map(|local| {
                    let mut models = local.models.iter();
                    models.any(|known| known.id == model && known.installed)
                });
                let gone = this.update_in(cx, |shell, window, cx| match ready {
                    Ok(true) => false,
                    Ok(false) => {
                        shell.stop_dictation(window, cx);
                        shell.open_settings(Section::Voice, window, cx);
                        true
                    }
                    Err(error) => {
                        shell.voice.error = Some(error.to_string());
                        shell.stop_dictation(window, cx);
                        true
                    }
                });
                if gone.unwrap_or(true) {
                    return;
                }
            }
            let (_mic, mut heard) = microphone::listen(device);
            while let Some(heard) = heard.recv().await {
                if this
                    .update_in(cx, |shell, window, cx| shell.hear(heard, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        if !self.voice.held {
            self.voice.error = None;
        }
        self.voice.listening = Some(Listening {
            since: None,
            shown: 0,
            phrases: Phrases::default(),
            draft: self.drafts.at().to_string(),
            _task: task,
        });
        cx.notify();
    }

    fn hear(&mut self, heard: Heard, window: &mut Window, cx: &mut Context<Self>) {
        let Some(listening) = &mut self.voice.listening else {
            return;
        };
        match heard {
            Heard::Started => {
                listening.since = Some(Instant::now());
                cx.notify();
            }
            Heard::Block(block) => {
                let seconds = listening.since.map_or(0, |since| since.elapsed().as_secs());
                if seconds != listening.shown {
                    listening.shown = seconds;
                    cx.notify();
                }
                if let Some(samples) = listening.phrases.push(&block) {
                    let draft = listening.draft.clone();
                    self.say(Said { samples, draft }, window, cx);
                }
            }
            Heard::Lost(why) => {
                self.voice.error = Some(trouble(why));
                self.stop_dictation(window, cx);
            }
        }
    }

    /// Closes the microphone; what was said until now is still written.
    pub fn stop_dictation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut listening) = self.voice.listening.take() else {
            return;
        };
        if let Some(samples) = listening.phrases.finish() {
            let draft = listening.draft;
            self.say(Said { samples, draft }, window, cx);
        }
        cx.notify();
    }

    /// Dictation was turned off: the microphone closes and what it heard is dropped.
    pub fn drop_dictation(&mut self, cx: &mut Context<Self>) {
        self.voice.listening = None;
        cx.notify();
    }

    fn say(&mut self, said: Said, window: &mut Window, cx: &mut Context<Self>) {
        self.voice.said.push_back(said);
        self.write_said(window, cx);
        cx.notify();
    }

    /// Transcribes what was said one phrase at a time, so the words arrive in the order they were spoken.
    fn write_said(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.voice.sending || self.voice.held {
            return;
        }
        let Some(said) = self.voice.said.front() else {
            return;
        };
        let bytes: Vec<u8> = said.samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
        let prefs = &self.prefs.voice;
        let request = Transcription {
            provider: prefs.provider.clone(),
            model: Some(prefs.model.clone()),
            audio: base64::engine::general_purpose::STANDARD.encode(bytes),
            language: Some(prefs.language.clone()),
            keyterms: prefs.keyterms.clone(),
        };
        self.voice.sending = true;
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let written = client.transcribe(&request).await;
            this.update_in(cx, |shell, window, cx| {
                shell.voice.sending = false;
                match written {
                    Ok(text) => shell.put_said(&text, window, cx),
                    Err(error) => {
                        shell.voice.held = true;
                        shell.voice.error = Some(error.to_string());
                    }
                }
                shell.write_said(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn put_said(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let words = phrases::words(text);
        if let Some(said) = self.voice.said.pop_front()
            && !words.is_empty()
        {
            self.edit_draft(&said.draft, |draft| phrases::joined(draft, &words), window, cx);
        }
    }

    /// Tries what could not be transcribed again, with the provider chosen now.
    fn retry_said(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.voice.held = false;
        self.voice.error = None;
        self.write_said(window, cx);
        cx.notify();
    }

    fn drop_said(&mut self, cx: &mut Context<Self>) {
        if self.voice.held {
            self.voice.said.clear();
        }
        self.voice.held = false;
        self.voice.error = None;
        cx.notify();
    }

    /// Tells the transcript whether replies have a button to read them, and which is being read.
    pub fn share_voice(&mut self, cx: &mut Context<Self>) {
        let reading = self.voice.reading.as_ref().map(|reading| reading.message.clone());
        let offered = self.prefs.voice.read_aloud;
        self.transcript
            .update(cx, |transcript, cx| transcript.set_reading(offered, reading, cx));
        cx.notify();
    }

    /// Speech heard from a file instead of the microphone, for a snapshot.
    #[cfg(feature = "snapshot")]
    pub fn stage_dictation(&mut self, samples: &[i16], window: &mut Window, cx: &mut Context<Self>) {
        self.voice.listening = Some(Listening {
            since: Some(Instant::now()),
            shown: 0,
            phrases: Phrases::default(),
            draft: self.drafts.at().to_string(),
            _task: Task::ready(()),
        });
        for block in samples.as_chunks::<{ phrases::BLOCK }>().0 {
            self.hear(Heard::Block(block.to_vec()), window, cx);
        }
    }

    #[cfg(feature = "snapshot")]
    pub fn stage_dictation_failure(&mut self, cx: &mut Context<Self>) {
        let draft = self.drafts.at().to_string();
        self.voice.said.push_back(Said {
            samples: Vec::new(),
            draft,
        });
        self.voice.held = true;
        self.voice.error = Some("OpenAI has no key; add one in Settings > Voice".into());
        cx.notify();
    }
}

/// The microphone button beside the paperclip, once dictation is on.
pub fn button(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if !shell.prefs.voice.dictation {
        return None;
    }
    let on = shell.voice.listening.is_some();
    if !on && !shell.writable(cx) {
        return None;
    }
    let button = div()
        .id("dictate")
        .flex()
        .items_center()
        .justify_center()
        .w(crate::design::reach(28., 30.))
        .h(crate::design::reach(28., 40.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::hover()))
        .child(svg().path("icons/mic.svg").size(icon_px(16.)).text_color(match on {
            true => color::danger(),
            false => color::ink_faint(),
        }))
        .on_click(cx.listener(|shell, _, window, cx| shell.toggle_dictation(window, cx)));
    let hint = if on { "drift.voice.stop" } else { "drift.voice.start" };
    Some(control::hinted(button, t(hint)).into_any_element())
}

/// The line over the draft: how long it has listened and what it is doing, or what went wrong.
pub fn status(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let voice = &shell.voice;
    let line = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(16.))
        .pt(px(10.))
        .text_size(text_px(12.));
    let busy = voice.listening.is_some() || !voice.said.is_empty();
    if let Some(error) = voice.error.clone().filter(|_| voice.held || !busy) {
        return Some(line.children(failure(voice, error, cx)).into_any_element());
    }
    if !busy {
        return None;
    }
    let listening = voice.listening.as_ref();
    let doing = match listening {
        Some(listening) if listening.since.is_none() => "drift.voice.starting",
        _ if !voice.said.is_empty() => "drift.voice.transcribing",
        _ => "drift.voice.listening",
    };
    let dot = div().size(px(6.)).flex_shrink_0().rounded_full().bg(color::danger());
    let time = listening.map(|listening| {
        div()
            .font_family(type_::code_font())
            .text_color(color::ink_faint())
            .child(clock(listening.shown))
    });
    let line = line
        .child(motion::breathe(dot, "dictating"))
        .children(time)
        .child(div().italic().text_color(color::ink_faint()).child(t(doing)));
    Some(line.into_any_element())
}

fn failure(voice: &Voice, error: String, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let said = div()
        .id("dictation-error")
        .min_w_0()
        .truncate()
        .cursor_pointer()
        .text_color(color::danger())
        .child(error)
        .when(!voice.held, |said| {
            said.on_click(cx.listener(|shell, _, _, cx| shell.drop_said(cx)))
        });
    let mut line = vec![said.into_any_element()];
    if voice.held {
        let choice = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex_shrink_0()
                .cursor_pointer()
                .text_color(color::ink_muted())
                .hover(|choice| choice.text_color(color::ink()))
                .child(t(label))
        };
        let retry = choice("dictation-retry", "drift.voice.retry")
            .on_click(cx.listener(|shell, _, window, cx| shell.retry_said(window, cx)));
        let discard = choice("dictation-discard", "drift.voice.discard")
            .on_click(cx.listener(|shell, _, _, cx| shell.drop_said(cx)));
        line.extend([retry.into_any_element(), discard.into_any_element()]);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minute_is_counted_as_a_clock_does() {
        assert_eq!(clock(5), "0:05");
        assert_eq!(clock(125), "2:05");
    }

    #[test]
    fn what_was_said_follows_its_draft_into_the_new_conversation() {
        let said = |draft: &str| Said {
            samples: Vec::new(),
            draft: draft.into(),
        };
        let mut voice = Voice {
            said: [said("new:w"), said("s1")].into(),
            ..Voice::default()
        };
        voice.moved("new:w", "s2");
        let drafts: Vec<_> = voice.said.iter().map(|said| said.draft.as_str()).collect();
        assert_eq!(drafts, ["s2", "s1"]);
    }
}
