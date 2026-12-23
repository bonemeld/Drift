//! Speech cut into phrases where the speaker pauses, and the words that come back put into the draft.

/// What every recognizer takes: 16 kHz, one channel, 16-bit samples.
pub const RATE: usize = 16_000;
/// A block is judged loud or quiet as a whole; 32 ms is short enough to react and long enough to be stable.
pub const BLOCK: usize = 512;

/// The level that is speech in any room, and the lowest that is in a silent one with a quiet microphone.
const LOUD: f32 = 0.012;
const FAINT: f32 = 0.004;
/// How far above the room's own hum speech is.
const ABOVE_HUM: f32 = 3.;
/// Loud blocks that make a phrase rather than a knock on the desk.
const SPOKEN: usize = 8;
/// Blocks kept from before the speech, so its first word is whole, and from after it.
const LEAD: usize = 10;
const TAIL: usize = 5;
/// Quiet blocks that end a phrase.
const PAUSE: usize = 22;
/// A speaker who never pauses is transcribed in pieces of about 25 s.
const LONGEST: usize = 780;
/// Less than this is a click, not a word.
const SHORTEST: usize = RATE * 2 / 5;

#[derive(Default)]
pub struct Phrases {
    samples: Vec<i16>,
    speaking: bool,
    loud: usize,
    quiet: usize,
    /// The room's level while nobody speaks.
    hum: Option<f32>,
}

fn level(block: &[i16]) -> f32 {
    let total: f32 = block.iter().map(|&sample| (f32::from(sample) / 32_768.).powi(2)).sum();
    (total / block.len().max(1) as f32).sqrt()
}

impl Phrases {
    /// Takes the next block; a phrase comes back once a pause ends it.
    pub fn push(&mut self, block: &[i16]) -> Option<Vec<i16>> {
        let level = level(block);
        let needed = self.hum.map_or(LOUD, |hum| (hum * ABOVE_HUM).clamp(FAINT, LOUD));
        let loud = level >= needed;
        self.samples.extend(block);
        if !self.speaking {
            self.wait(loud, level);
            return None;
        }
        self.quiet = if loud { 0 } else { self.quiet + 1 };
        (self.quiet >= PAUSE || self.samples.len() >= LONGEST * BLOCK)
            .then(|| self.finish())
            .flatten()
    }

    fn wait(&mut self, loud: bool, level: f32) {
        if loud {
            self.loud += 1;
            self.speaking = self.loud >= SPOKEN;
            return;
        }
        self.loud = 0;
        self.hum = Some(self.hum.map_or(level, |hum| hum + (level - hum) * 0.1));
        let extra = self.samples.len().saturating_sub(LEAD * BLOCK);
        self.samples.drain(..extra);
    }

    /// The phrase heard so far, if any, without the silence after it.
    pub fn finish(&mut self) -> Option<Vec<i16>> {
        let mut samples = std::mem::take(&mut self.samples);
        let silence = self.quiet.saturating_sub(TAIL) * BLOCK;
        samples.truncate(samples.len().saturating_sub(silence));
        let spoken = std::mem::take(&mut self.speaking);
        (self.loud, self.quiet) = (0, 0);
        (spoken && samples.len() >= SHORTEST).then_some(samples)
    }
}

/// What whisper writes for sounds that are not speech.
const SOUNDS: [&str; 7] = [
    "blank_audio",
    "inaudible",
    "silence",
    "music",
    "applause",
    "laughter",
    "noise",
];

/// The words of a transcript on one line; empty when it only describes sounds.
pub fn words(raw: &str) -> String {
    let mut said = String::new();
    let mut rest = raw;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']').map(|at| open + at) else {
            break;
        };
        said.push_str(&rest[..open]);
        let sound = SOUNDS.contains(&rest[open + 1..close].to_lowercase().as_str());
        said.push_str(if sound { " " } else { &rest[open..=close] });
        rest = &rest[close + 1..];
    }
    said.push_str(rest);
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    let described = said
        .strip_prefix(['[', '('])
        .and_then(|inner| inner.strip_suffix([']', ')']))
        .is_some_and(|inner| !inner.contains([']', ')']));
    if described { String::new() } else { said }
}

/// `draft` with `phrase` after it, a space between them where one belongs.
pub fn joined(draft: &str, phrase: &str) -> String {
    let phrase = phrase.trim();
    let after = draft.chars().next_back();
    let before = phrase.chars().next();
    let close = after.is_none_or(|last| last.is_whitespace() || "([{\"'@#/-_".contains(last))
        || before.is_none_or(|first| ",.!?;:)]}%'\"".contains(first));
    format!("{draft}{}{phrase}", if close { "" } else { " " })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(level: i16) -> Vec<i16> {
        (0..BLOCK).map(|at| if at % 2 == 0 { level } else { -level }).collect()
    }

    fn hear(phrases: &mut Phrases, level: i16, blocks: usize) -> Vec<usize> {
        (0..blocks)
            .filter_map(|_| phrases.push(&block(level)))
            .map(|phrase| phrase.len() / BLOCK)
            .collect()
    }

    #[test]
    fn a_pause_ends_a_phrase_and_silence_alone_never_makes_one() {
        let mut phrases = Phrases::default();
        assert!(hear(&mut phrases, 0, 200).is_empty());
        assert!(hear(&mut phrases, 3000, 30).is_empty());
        assert_eq!(hear(&mut phrases, 0, PAUSE), [LEAD + 30 + TAIL]);
        assert!(phrases.finish().is_none());
    }

    #[test]
    fn a_knock_is_not_a_phrase() {
        let mut phrases = Phrases::default();
        assert!(hear(&mut phrases, 9000, SPOKEN - 1).is_empty());
        assert!(hear(&mut phrases, 0, 60).is_empty());
        assert!(phrases.finish().is_none());
    }

    #[test]
    fn stopping_mid_word_keeps_every_word() {
        let mut phrases = Phrases::default();
        hear(&mut phrases, 3000, 40);
        assert_eq!(phrases.finish().map(|phrase| phrase.len()), Some(40 * BLOCK));
    }

    #[test]
    fn a_speaker_who_never_pauses_is_heard_in_whole_pieces() {
        let mut phrases = Phrases::default();
        assert_eq!(hear(&mut phrases, 3000, LONGEST * 2), [LONGEST, LONGEST]);
    }

    #[test]
    fn a_quiet_microphone_is_heard_in_a_silent_room_only() {
        let faint = 200;
        let mut silent = Phrases::default();
        hear(&mut silent, 5, 50);
        hear(&mut silent, faint, 30);
        assert!(silent.finish().is_some());

        let mut noisy = Phrases::default();
        assert!(hear(&mut noisy, faint, 200).is_empty());
        assert!(noisy.finish().is_none());
    }

    #[test]
    fn a_transcript_is_its_words() {
        assert_eq!(words(" Hello\n  there. [BLANK_AUDIO]\n"), "Hello there.");
        assert_eq!(words("[Music] (upbeat music)"), "");
        assert_eq!(words("[BLANK_AUDIO]"), "");
        assert_eq!(words("call items[0] twice"), "call items[0] twice");
        assert_eq!(words("(a) or (b)"), "(a) or (b)");
    }

    #[test]
    fn a_phrase_joins_the_draft_as_it_would_be_typed() {
        assert_eq!(joined("", " Hello"), "Hello");
        assert_eq!(joined("Hello", "there"), "Hello there");
        assert_eq!(joined("Hello\n", "there"), "Hello\nthere");
        assert_eq!(joined("Hello", ", you"), "Hello, you");
        assert_eq!(joined("see (", "this"), "see (this");
        assert_eq!(joined("kept", " "), "kept");
    }
}
