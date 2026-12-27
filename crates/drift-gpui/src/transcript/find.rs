//! Find in the open conversation: every place the words are, whether or not its row is drawn, and a cursor through
//! them. A prompt is searched whole, a reply part by part; a tool call counts once, however often it says the words.
//! What a reply is written in and what it shows differ, so a part's count is put right once it has been drawn.

use std::cell::RefCell;
use std::collections::HashMap;

use drift_types::session::{MessageWithParts, Part, Role};
use gpui_kit::component::text::{RangeHighlight, RenderedText, TextViewState};
use gpui_kit::{AppContext as _, Context, Entity, Subscription};

use super::groups::{self, Group};
use super::{Transcript, message, orchestrated};
use crate::design::color;
use crate::search::{holds, matches};
use crate::tools::Call;

/// A prompt, or a part of a reply, that holds the words `count` times.
#[derive(Clone, Debug, PartialEq)]
struct Hit {
    /// The prompt's message, or the part.
    unit: String,
    count: usize,
}

/// Where the words are, message by message, and which of those places the cursor is on.
#[derive(Default)]
struct Tally {
    hits: Vec<Vec<Hit>>,
    /// The unit the cursor is in, and which of its matches it is on.
    active: Option<(String, usize)>,
    /// The cursor's place among all matches.
    at: usize,
    total: usize,
}

impl Tally {
    /// The match `at` places in, among the first `shown` messages.
    fn spot(&self, at: usize, shown: usize) -> Option<(String, usize)> {
        let mut before = 0;
        for hit in self.hits.iter().take(shown).flatten() {
            if at < before + hit.count {
                return Some((hit.unit.clone(), at - before));
            }
            before += hit.count;
        }
        None
    }

    /// Counts again after the matches changed, keeping the cursor where it was, or at what now takes that place.
    fn settle(&mut self, shown: usize) {
        let mut before = 0;
        let mut kept = None;
        for hit in self.hits.iter().take(shown).flatten() {
            if let Some((unit, nth)) = &self.active
                && *unit == hit.unit
                && hit.count > 0
            {
                kept = Some((before + (*nth).min(hit.count - 1), hit.unit.clone()));
            }
            before += hit.count;
        }
        self.total = before;
        if let Some((at, _)) = kept {
            self.at = at;
        }
        self.at = self.at.min(self.total.saturating_sub(1));
        if self.active.is_some() {
            self.active = self.spot(self.at, shown);
        }
    }

    fn go(&mut self, at: usize, shown: usize) {
        self.at = at;
        self.active = self.spot(at, shown);
    }

    /// The next match, or the one before, round either end.
    fn step(&mut self, forward: bool, shown: usize) {
        if self.total == 0 {
            return;
        }
        let by = if forward { 1 } else { self.total - 1 };
        let at = match (&self.active, forward) {
            (Some(_), _) => (self.at + by) % self.total,
            (None, true) => 0,
            (None, false) => by,
        };
        self.go(at, shown);
    }

    /// The first match in message `from` or after it, else the last before it.
    fn start(&mut self, from: usize, shown: usize) {
        if self.total == 0 {
            self.active = None;
            return;
        }
        let before: usize = self
            .hits
            .iter()
            .take(from.min(shown))
            .flatten()
            .map(|hit| hit.count)
            .sum();
        self.go(before.min(self.total - 1), shown);
    }
}

/// A reply part drawn with its matches marked.
struct Drawn {
    state: Entity<TextViewState>,
    length: usize,
    /// It has text to show, so it can stand in for the plain view.
    ready: bool,
    /// What was marked last, so marking, which redraws the view too, does not start another round.
    marked: Option<(RenderedText, Option<usize>)>,
    _watch: Subscription,
}

#[derive(Default)]
pub struct Find {
    needle: String,
    tally: Tally,
    /// The message a search of every conversation found, where the cursor starts once that message is read.
    start_at: Option<String>,
    /// How often a part drawn at this length shows the words.
    exact: HashMap<String, (usize, usize)>,
    drawn: HashMap<String, Drawn>,
    /// Parts drawn without a view to mark yet, with their text.
    wanted: RefCell<HashMap<String, String>>,
    /// The folded rows open while the cursor is inside them.
    opens: Vec<String>,
    /// The message the view last went to.
    row: Option<String>,
    /// The active match is still to be scrolled to within its row.
    reveal: bool,
}

impl Find {
    fn hits(&self, message: &MessageWithParts, reasoning: bool) -> Vec<Hit> {
        if self.needle.is_empty() {
            return Vec::new();
        }
        if message.info.role == Role::User {
            let unit = message.info.id.clone();
            let count = match self.exact.get(&unit) {
                Some((length, count)) if *length == message::drawn_prompt(message).len() => *count,
                _ => matches(&message::text(message), &self.needle).len(),
            };
            return (count > 0).then_some(Hit { unit, count }).into_iter().collect();
        }
        let parts = message.parts.iter().filter_map(|row| {
            let count = match &row.part {
                part if !groups::part_visible(part, reasoning) => 0,
                Part::Text { text } | Part::Reasoning { text, .. } => {
                    let text = orchestrated::prose(text);
                    match self.exact.get(&row.id) {
                        Some((length, count)) if *length == message::drawn(&text).len() => *count,
                        _ => matches(&text, &self.needle).len(),
                    }
                }
                part => usize::from(Call::of(part).is_some_and(|call| says(&call, &self.needle))),
            };
            let unit = row.id.clone();
            (count > 0).then_some(Hit { unit, count })
        });
        parts.collect()
    }
}

/// Whether a call's row, or what it opens to, says the words.
fn says(call: &Call, needle: &str) -> bool {
    let label = call.label();
    holds(label.called.as_deref().unwrap_or(&label.title), needle)
        || holds(&label.subtitle, needle)
        || (call.name == "exec" && holds(call.script(), needle))
        || (!call.active() && holds(call.output(), needle))
        || call.diff().is_some_and(|diff| holds(diff, needle))
}

impl Transcript {
    pub fn finding(&self) -> bool {
        self.find.is_some()
    }

    /// Which match the cursor is on, counted from one, and how many there are; none before anything is searched for.
    pub fn found(&self) -> Option<(usize, usize)> {
        let find = self.find.as_ref().filter(|find| !find.needle.is_empty())?;
        let at = find.tally.active.as_ref().map_or(0, |_| find.tally.at + 1);
        Some((at, find.tally.total))
    }

    /// Searches the conversation for `needle`, starting at the first match in view, or in message `start_at`.
    pub fn find(&mut self, needle: &str, start_at: Option<String>, cx: &mut Context<Self>) {
        let find = self.find.get_or_insert_default();
        let needle = needle.trim().to_string();
        if find.needle == needle && start_at.is_none() {
            return cx.notify();
        }
        crate::search::seek(&needle);
        find.needle = needle;
        find.start_at = start_at;
        find.exact.clear();
        find.tally.active = None;
        find.row = None;
        for drawn in find.drawn.values_mut() {
            drawn.marked = None;
        }
        self.search_all();
        self.start_find(cx);
        self.read_for_find(cx);
    }

    pub fn close_find(&mut self, cx: &mut Context<Self>) {
        if let Some(find) = self.find.take() {
            crate::search::seek("");
            self.remeasure_units(&find.opens, cx);
            cx.notify();
        }
    }

    pub fn step_find(&mut self, forward: bool, cx: &mut Context<Self>) {
        let shown = self.rows;
        let Some(find) = &mut self.find else {
            return;
        };
        find.start_at = None;
        find.tally.step(forward, shown);
        self.go_to_match(cx);
    }

    /// Searches every message read so far.
    pub(super) fn search_all(&mut self) {
        if let Some(find) = &mut self.find {
            let hits = self
                .messages
                .iter()
                .map(|message| find.hits(message, self.fold.reasoning))
                .collect();
            find.tally.hits = hits;
            find.tally.settle(self.rows);
        }
    }

    /// Counts what is found again after more or fewer messages show.
    pub(super) fn count_found(&mut self) {
        if let Some(find) = &mut self.find {
            find.tally.settle(self.rows);
        }
    }

    /// Takes in a page of `count` older messages put above the others.
    pub(super) fn search_earlier(&mut self, count: usize, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else {
            return;
        };
        let fresh: Vec<_> = self.messages[..count]
            .iter()
            .map(|message| find.hits(message, self.fold.reasoning))
            .collect();
        find.tally.hits.splice(0..0, fresh);
        find.tally.settle(self.rows);
        if find.tally.active.is_none() {
            self.start_find(cx);
        }
        self.read_for_find(cx);
    }

    /// Searches message `index` again after it changed.
    pub(super) fn search_again(&mut self, index: usize) {
        let (Some(find), Some(message)) = (&mut self.find, self.messages.get(index)) else {
            return;
        };
        let hits = find.hits(message, self.fold.reasoning);
        find.tally.hits.resize(self.messages.len(), Vec::new());
        if find.tally.hits[index] != hits {
            find.tally.hits[index] = hits;
            find.tally.settle(self.rows);
        }
    }

    /// While a search is open the whole conversation is read, so its count is of all of it.
    pub(super) fn read_for_find(&mut self, cx: &mut Context<Self>) {
        if self.find.as_ref().is_some_and(|find| !find.needle.is_empty()) {
            self.read_earlier(cx);
        }
    }

    /// Puts a new search's cursor on its first match, once the message it is to start in is read.
    pub(super) fn start_find(&mut self, cx: &mut Context<Self>) {
        let top = self.scroller.read(cx).logical_scroll_top().item_ix;
        self.show_copy(true, cx);
        let Some(find) = &mut self.find else {
            return;
        };
        let asked = find
            .start_at
            .as_ref()
            .map(|id| self.messages.iter().position(|message| message.info.id == *id));
        match asked {
            Some(None) if self.earlier => return,
            Some(Some(at)) => find.tally.start(at, self.rows),
            _ => find.tally.start(top.min(self.rows.saturating_sub(1)), self.rows),
        }
        find.start_at = None;
        self.go_to_match(cx);
    }

    /// The action that opens to this hit and the row that draws it, possibly in an earlier step.
    fn holder<'a>(&'a self, unit: &'a str) -> Option<(&'a str, usize)> {
        let hits = &self.find.as_ref()?.tally.hits;
        let message = hits.iter().position(|hits| hits.iter().any(|hit| hit.unit == unit))?;
        let reply = &self.messages[message];
        let unit = reply
            .parts
            .iter()
            .find(|part| part.id == unit)
            .and_then(|part| groups::script_action(reply, &part.part))
            .map_or(unit, |action| action.id.as_str());
        let holds = |group: &Group| {
            group
                .members()
                .iter()
                .any(|at| self.part(*at).is_some_and(|row| row.id == unit))
        };
        let row = (0..=message)
            .rev()
            .take_while(|at| *at == message || self.messages[*at].info.role == Role::Assistant)
            .find(|at| self.groups.get(*at).is_some_and(|groups| groups.iter().any(holds)));
        Some((unit, row.unwrap_or(message)))
    }

    /// What must be open for `unit`, drawn in row `row`, to be seen: itself, its group, and a summary's fold.
    fn folds_over(&self, unit: &str, row: usize) -> Vec<String> {
        let mut folds = vec![unit.to_string()];
        let message = &self.messages[row];
        if message.info.role == Role::User {
            folds.extend(message.parts.iter().map(|part| part.id.clone()));
        }
        if message.info.summary {
            folds.push(format!("summary-{}", message.info.id));
        }
        for group in self.groups.get(row).into_iter().flatten() {
            let ids: Vec<&str> = group
                .members()
                .iter()
                .filter_map(|at| self.part(*at))
                .map(|part| part.id.as_str())
                .collect();
            if ids.contains(&unit) {
                match group {
                    Group::Explored(_) => folds.push(format!("explored:{}", ids[0])),
                    Group::Run(_) => folds.push(format!("run:{}", ids[0])),
                    Group::Part(_) => {}
                }
            }
        }
        folds
    }

    /// Shows the active match: opens what folds it away, goes to its row, and marks it apart from the others.
    fn go_to_match(&mut self, cx: &mut Context<Self>) {
        let row = self.open_for_find(cx);
        if let Some(row) = row {
            let id = self.messages[row].info.id.clone();
            let find = self.find.as_mut().expect("a search is open");
            find.reveal = true;
            if find.row.as_ref() != Some(&id) {
                find.row = Some(id);
                self.scroller.update(cx, |scroller, cx| {
                    scroller.scroll_to_item(row, cx);
                });
            }
        }
        self.mark_all(cx);
        cx.notify();
    }

    /// Opens the folds over the active match and lets go of those over the last one; the row the match is in.
    fn open_for_find(&mut self, cx: &mut Context<Self>) -> Option<usize> {
        let unit = self
            .find
            .as_ref()
            .and_then(|find| find.tally.active.as_ref())
            .map(|(unit, _)| unit.clone());
        let holder = unit.as_deref().and_then(|unit| self.holder(unit));
        let row = holder.map(|(_, row)| row);
        let mut opens = holder.map_or_else(Vec::new, |(action, row)| self.folds_over(action, row));
        if let Some(unit) = unit
            && !opens.contains(&unit)
        {
            opens.push(unit);
        }
        let find = self.find.as_mut()?;
        if find.opens != opens {
            let closed = std::mem::replace(&mut find.opens, opens.clone());
            self.remeasure_units(&closed, cx);
            self.remeasure_units(&opens, cx);
        }
        row
    }

    fn remeasure_units(&self, units: &[String], cx: &mut Context<Self>) {
        let held: Vec<usize> = (0..self.messages.len())
            .filter(|index| {
                let message = &self.messages[*index];
                units.contains(&message.info.id) || message.parts.iter().any(|part| units.contains(&part.id))
            })
            .collect();
        for index in held {
            self.remeasure_flow(index, cx);
        }
    }

    /// Whether the search holds the row `key` open.
    pub(super) fn find_opens(&self, key: &str) -> bool {
        self.find
            .as_ref()
            .is_some_and(|find| find.opens.iter().any(|open| open == key))
    }

    /// Lets the user close a row the search opened.
    pub(super) fn find_lets_go(&mut self, key: &str) {
        if let Some(find) = &mut self.find {
            find.opens.retain(|open| open != key);
        }
    }

    pub(super) fn reveals_match(&self) -> bool {
        self.find.as_ref().is_some_and(|find| find.reveal)
    }

    /// The active match, inside a call, has been scrolled to, or its box has and the conversation is next.
    pub(super) fn match_shown(&mut self, done: bool, cx: &mut Context<Self>) {
        if let Some(find) = &mut self.find {
            find.reveal &= !done;
        }
        cx.notify();
    }

    /// Whether the active match is in the prompt or the call `unit`, whose row is then tinted.
    pub(super) fn found_in(&self, unit: &str) -> bool {
        self.active_in(unit).is_some()
    }

    fn active_in(&self, unit: &str) -> Option<usize> {
        let active = self.find.as_ref()?.tally.active.as_ref()?;
        (active.0 == unit).then_some(active.1)
    }

    /// The view that draws prompt or reply part `id` with its matches marked, once it can stand in for the plain one.
    pub(super) fn marked_view(&self, id: &str, text: &str) -> Option<&Entity<TextViewState>> {
        let find = self.find.as_ref().filter(|find| !find.needle.is_empty())?;
        let drawn = find.drawn.get(id);
        if drawn.is_none_or(|drawn| drawn.length != text.len()) {
            find.wanted.borrow_mut().insert(id.to_string(), text.to_string());
        }
        drawn.filter(|drawn| drawn.ready).map(|drawn| &drawn.state)
    }

    pub(super) fn wants_views(&self) -> bool {
        self.find.as_ref().is_some_and(|find| !find.wanted.borrow().is_empty())
    }

    /// Makes or refreshes the views rows drew without.
    pub(super) fn make_views(&mut self, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else {
            return;
        };
        let wanted = std::mem::take(find.wanted.get_mut());
        for (id, text) in wanted {
            match find.drawn.get_mut(&id) {
                Some(drawn) => {
                    drawn.length = text.len();
                    drawn.state.update(cx, |state, cx| state.set_text(&text, cx));
                }
                None => {
                    let state = cx.new(|cx| TextViewState::markdown(&text, cx).hit_testable(true));
                    let watched = id.clone();
                    let watch = cx.observe(&state, move |this: &mut Self, _, cx| this.mark(&watched, cx));
                    let drawn = Drawn {
                        state,
                        length: text.len(),
                        ready: false,
                        marked: None,
                        _watch: watch,
                    };
                    find.drawn.insert(id.clone(), drawn);
                }
            }
        }
        self.mark_all(cx);
        cx.notify();
    }

    fn mark_all(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.find.iter().flat_map(|find| find.drawn.keys().cloned()).collect();
        for id in ids {
            self.mark(&id, cx);
        }
    }

    /// Marks the matches in the part `id` as it shows now, counts them, and scrolls to the active one when asked.
    fn mark(&mut self, id: &str, cx: &mut Context<Self>) {
        let active = self.active_in(id);
        let Some(find) = &mut self.find else {
            return;
        };
        let Some(drawn) = find.drawn.get_mut(id) else {
            return;
        };
        let rendered = drawn.state.read(cx).rendered_text();
        if rendered.is_empty() {
            return;
        }
        drawn.ready = true;
        let ranges = matches(rendered.as_str(), &find.needle);
        let revealed = active
            .filter(|_| find.reveal)
            .and_then(|nth| ranges.get(nth.min(ranges.len().saturating_sub(1))).cloned());
        find.reveal &= revealed.is_none();
        let now = Some((rendered, active));
        if drawn.marked != now || revealed.is_some() {
            drawn.marked = now;
            let marks: Vec<RangeHighlight> = ranges
                .iter()
                .enumerate()
                .map(|(nth, range)| RangeHighlight::new(range.clone(), color::mark(active == Some(nth))))
                .collect();
            drawn.state.update(cx, |state, cx| {
                state.set_range_highlights(marks, cx).ok();
                if let Some(range) = revealed {
                    state.reveal_range(range, cx).ok();
                }
            });
        }
        let exact = (drawn.length, ranges.len());
        if find.exact.get(id) != Some(&exact) {
            find.exact.insert(id.to_string(), exact);
            let holds =
                |message: &MessageWithParts| message.info.id == id || message.parts.iter().any(|part| part.id == id);
            if let Some(index) = self.messages.iter().rposition(holds) {
                self.search_again(index);
                cx.notify();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tally(counts: &[&[(&str, usize)]]) -> Tally {
        let hits = counts.iter().map(|hits| {
            let hits = hits.iter().map(|(unit, count)| Hit {
                unit: unit.to_string(),
                count: *count,
            });
            hits.collect()
        });
        let mut tally = Tally {
            hits: hits.collect(),
            ..Default::default()
        };
        tally.settle(counts.len());
        tally
    }

    fn active(tally: &Tally) -> Option<(&str, usize)> {
        tally.active.as_ref().map(|(unit, nth)| (unit.as_str(), *nth))
    }

    #[test]
    fn the_cursor_walks_every_match_and_wraps() {
        let mut tally = tally(&[&[("a", 2)], &[], &[("b", 1), ("c", 1)]]);
        tally.start(1, 3);
        assert_eq!((active(&tally), tally.at), (Some(("b", 0)), 2));
        tally.step(true, 3);
        tally.step(true, 3);
        assert_eq!(active(&tally), Some(("a", 0)));
        tally.step(false, 3);
        assert_eq!(active(&tally), Some(("c", 0)));
    }

    #[test]
    fn a_start_past_the_last_match_takes_the_last() {
        let mut tally = tally(&[&[("a", 2)], &[]]);
        tally.start(1, 2);
        assert_eq!(active(&tally), Some(("a", 1)));
    }

    #[test]
    fn the_cursor_keeps_its_match_when_others_come_and_go() {
        let mut tally = tally(&[&[("a", 1)], &[("b", 3)]]);
        tally.start(1, 2);
        tally.step(true, 2);
        tally.hits.insert(
            0,
            vec![Hit {
                unit: "z".into(),
                count: 4,
            }],
        );
        tally.settle(3);
        assert_eq!((active(&tally), tally.at, tally.total), (Some(("b", 1)), 6, 8));
        tally.hits[2][0].count = 1;
        tally.settle(3);
        assert_eq!((active(&tally), tally.at), (Some(("b", 0)), 5));
        tally.hits.pop();
        tally.settle(2);
        assert_eq!(active(&tally), Some(("a", 0)));
        tally.hits.clear();
        tally.settle(0);
        assert_eq!((active(&tally), tally.total), (None, 0));
    }
}
