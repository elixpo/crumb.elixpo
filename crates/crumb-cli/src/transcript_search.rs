//! Ctrl+F: search the full-screen transcript.
//!
//! Crumb runs in the alternate screen, so the terminal's own search cannot
//! see the conversation. While searching, every match is shown in reverse
//! video and the current one in yellow, the view keeps the current match
//! near the middle, and the composer's status row shows the query and
//! "match 3 of 12". Matching ignores case and colour codes. Matches inside a
//! collapsed tool output expand it the first time you move between matches.
//!
//! Keys: type to search; Enter or ↑ goes to the previous (older) match, ↓ to
//! the next (newer) one; Ctrl+F closes and stays at the match; Esc closes
//! and returns to where you were.

use std::borrow::Cow;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, PoisonError};

use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, read};
use crumb_ui::Renderer;

use crate::{RawModeGuard, TranscriptState};

/// Host command the Ctrl+F binding sends.
pub(crate) const HOST_COMMAND: &str = "crumb:transcript-search";

/// One match: the transcript line and the character where it starts in the
/// line's text without colour codes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Match {
    pub(crate) line: usize,
    pub(crate) start: usize,
}

/// What the transcript view needs to draw matches.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Highlight {
    /// The query, lower-cased character by character.
    query: Vec<char>,
    current: Option<Match>,
}

fn fold(character: char) -> char {
    character.to_lowercase().next().unwrap_or(character)
}

fn folded(text: &str) -> Vec<char> {
    text.chars().map(fold).collect()
}

/// Where `query` (already folded) starts in `text`, by character, without
/// overlaps. Colour codes in `text` are ignored.
pub(crate) fn find_in(text: &str, query: &[char]) -> Vec<usize> {
    if query.is_empty() {
        return Vec::new();
    }
    let haystack = folded(&crumb_ui::strip_sgr(text));
    let mut starts = Vec::new();
    let mut index = 0;
    while index + query.len() <= haystack.len() {
        if haystack[index..index + query.len()] == *query {
            starts.push(index);
            index += query.len();
        } else {
            index += 1;
        }
    }
    starts
}

/// Every match in `lines`, oldest first.
pub(crate) fn find_all<'a>(lines: impl Iterator<Item = &'a str>, query: &[char]) -> Vec<Match> {
    lines
        .enumerate()
        .flat_map(|(line, text)| {
            find_in(text, query)
                .into_iter()
                .map(move |start| Match { line, start })
        })
        .collect()
}

/// The line as it is drawn while searching. A line with a match loses its
/// own colours, so the matches stand out; widths do not change.
pub(crate) fn decorate<'a>(text: &'a str, line: usize, highlight: &Highlight) -> Cow<'a, str> {
    let starts = find_in(text, &highlight.query);
    if starts.is_empty() {
        return Cow::Borrowed(text);
    }
    let plain = crumb_ui::strip_sgr(text).chars().collect::<Vec<_>>();
    let length = highlight.query.len();
    let mut output = String::with_capacity(plain.len() + starts.len() * 12);
    let mut position = 0;
    for start in starts {
        output.extend(&plain[position..start]);
        let current = highlight.current == Some(Match { line, start });
        output.push_str(if current { "\x1b[30;43m" } else { "\x1b[7m" });
        output.extend(&plain[start..start + length]);
        output.push_str("\x1b[0m");
        position = start + length;
    }
    output.extend(&plain[position..]);
    Cow::Owned(output)
}

/// The match to show first for a new query: the newest one at or above
/// `anchor` (the line that was at the bottom of the view), else the newest.
fn first_match(matches: &[Match], anchor: usize) -> Option<usize> {
    matches
        .iter()
        .rposition(|found| found.line <= anchor)
        .or_else(|| matches.len().checked_sub(1))
}

/// "match 3 of 12", "no matches", or a prompt to type.
fn count_text(query: &str, matches: &[Match], current: Option<usize>) -> String {
    match (query.is_empty(), current) {
        (true, _) => "type to search".to_owned(),
        (false, Some(index)) => format!("match {} of {}", index + 1, matches.len()),
        (false, None) => "no matches".to_owned(),
    }
}

/// The scroll offset that puts `line` about half a screen above the bottom
/// of the view, measured in wrapped rows.
fn offset_showing(state: &TranscriptState, line: usize, height: usize, width: usize) -> usize {
    let rows = |index: usize| crumb_ui::wrap_styled_line(&state.lines[index].text, width).len();
    let mut below = 0;
    let mut end = line + 1;
    while end < state.lines.len() && below + rows(end) <= height / 2 {
        below += rows(end);
        end += 1;
    }
    state
        .lines
        .len()
        .saturating_sub(end)
        .min(state.max_scroll_offset(height, width))
}

/// Expands every collapsed tool output whose hidden lines contain `query`,
/// and reports whether any did.
fn expand_hidden_matches(state: &mut TranscriptState, query: &[char]) -> bool {
    let hidden = state
        .tool_outputs
        .iter()
        .filter(|(_, block)| !block.expanded)
        .filter(|(_, block)| {
            block
                .body
                .iter()
                .any(|line| !find_in(line, query).is_empty())
        })
        .map(|(id, _)| *id)
        .collect::<Vec<_>>();
    let mut expanded = false;
    for id in hidden {
        if let Some(index) = state
            .lines
            .iter()
            .position(|line| line.tool_output == Some(crate::ToolOutputLine::Header(id)))
        {
            expanded |= state.toggle_tool_output_line(index);
        }
    }
    expanded
}

/// The search session's own state, between keys.
struct Session {
    query: String,
    matches: Vec<Match>,
    current: Option<usize>,
    /// Whether hidden tool output was already expanded for this query.
    expanded_for_query: bool,
}

impl Session {
    fn refresh(&mut self, state: &TranscriptState, anchor: usize) {
        let query = folded(&self.query);
        self.matches = find_all(state.lines.iter().map(|line| line.text.as_str()), &query);
        self.current = first_match(&self.matches, anchor);
    }

    fn step(&mut self, older: bool) {
        let Some(current) = self.current else {
            return;
        };
        let count = self.matches.len();
        self.current = Some(if older {
            current.checked_sub(1).unwrap_or(count - 1)
        } else {
            (current + 1) % count
        });
    }

    fn highlight(&self) -> Highlight {
        Highlight {
            query: folded(&self.query),
            current: self.current.map(|index| self.matches[index]),
        }
    }
}

/// Runs a search until Esc or Ctrl+F. The transcript lock is taken per
/// redraw, never across a key read.
pub(crate) fn run(
    transcript: &Arc<Mutex<TranscriptState>>,
    renderer: Renderer,
    header_rows: u16,
) -> io::Result<()> {
    let _raw_mode = RawModeGuard::enable()?;
    let lock = || transcript.lock().unwrap_or_else(PoisonError::into_inner);
    let (saved_offset, anchor) = {
        let state = lock();
        let anchor = state
            .lines
            .len()
            .saturating_sub(state.scroll_offset)
            .saturating_sub(1);
        (state.scroll_offset, anchor)
    };
    let mut session = Session {
        query: String::new(),
        matches: Vec::new(),
        current: None,
        expanded_for_query: false,
    };
    let keep_position = loop {
        draw(&mut lock(), &session, renderer, header_rows)?;
        let key = match read()? {
            Event::Key(key) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
                key
            }
            _ => continue,
        };
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => break false,
            KeyCode::Char('c') if control => break false,
            KeyCode::Char('f') if control => break true,
            KeyCode::Enter | KeyCode::Up | KeyCode::Down => {
                let older = key.code == KeyCode::Up
                    || (key.code == KeyCode::Enter && !key.modifiers.contains(KeyModifiers::SHIFT));
                let mut state = lock();
                if !session.expanded_for_query && !session.query.is_empty() {
                    session.expanded_for_query = true;
                    let at = session.current.map(|index| session.matches[index]);
                    if expand_hidden_matches(&mut state, &folded(&session.query)) {
                        session.refresh(&state, anchor);
                        // Stay on the same match after lines moved.
                        session.current = at
                            .and_then(|at| session.matches.iter().position(|found| *found == at))
                            .or(session.current);
                    }
                }
                session.step(older);
            }
            KeyCode::Backspace => {
                session.query.pop();
                session.expanded_for_query = false;
                session.refresh(&lock(), anchor);
            }
            KeyCode::Char(character) if !control => {
                session.query.push(character);
                session.expanded_for_query = false;
                session.refresh(&lock(), anchor);
            }
            _ => {}
        }
    };
    let mut state = lock();
    state.search = None;
    if !keep_position {
        state.scroll_offset = saved_offset;
    }
    crate::render_transcript_view(&state, renderer, header_rows)
}

fn draw(
    state: &mut TranscriptState,
    session: &Session,
    renderer: Renderer,
    header_rows: u16,
) -> io::Result<()> {
    let (top, bottom, composer_row, _) = crate::fullscreen_rows(header_rows)?;
    let height = bottom.saturating_sub(top) as usize + 1;
    if let Some(found) = session.current.map(|index| session.matches[index]) {
        state.scroll_offset = offset_showing(state, found.line, height, crate::transcript_width());
    }
    state.search = Some(session.highlight());
    crate::render_transcript_view(state, renderer, header_rows)?;
    let (columns, _) = crossterm::terminal::size()?;
    let line = format!(
        "  Search: {}▏ · {} · Enter/↑ older · ↓ newer · Ctrl+F stay · Esc back",
        session.query,
        count_text(&session.query, &session.matches, session.current)
    );
    let line = line
        .chars()
        .take(usize::from(columns.saturating_sub(1)))
        .collect::<String>();
    let row = crate::composer_status_row(composer_row).saturating_add(1);
    let _frame = crumb_ui::lock_terminal_output();
    let mut stdout = io::stdout();
    write!(
        stdout,
        "\x1b7\x1b[?7l\x1b[{row};1H\x1b[2K{}\x1b[?7h\x1b8",
        renderer.composer_status(&line)
    )?;
    stdout.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(text: &str) -> Vec<char> {
        folded(text)
    }

    #[test]
    fn finds_matches_ignoring_case_and_colour() {
        assert_eq!(find_in("Error: error ERROR", &query("error")), [0, 7, 13]);
        assert_eq!(find_in("\x1b[31mFAILED\x1b[0m test", &query("failed")), [0]);
        assert_eq!(find_in("aaaa", &query("aa")), [0, 2]);
        assert!(find_in("nothing here", &query("absent")).is_empty());
        assert!(find_in("anything", &[]).is_empty());
    }

    #[test]
    fn finds_matches_across_lines_oldest_first() {
        let lines = ["first error", "none", "error and error"];
        assert_eq!(
            find_all(lines.into_iter(), &query("error")),
            [
                Match { line: 0, start: 6 },
                Match { line: 2, start: 0 },
                Match { line: 2, start: 10 },
            ]
        );
    }

    #[test]
    fn decorate_marks_matches_and_the_current_one() {
        let highlight = Highlight {
            query: query("ab"),
            current: Some(Match { line: 4, start: 3 }),
        };
        assert_eq!(
            decorate("\x1b[1mab-ab\x1b[0m", 4, &highlight),
            "\x1b[7mab\x1b[0m-\x1b[30;43mab\x1b[0m"
        );
        assert!(matches!(
            decorate("no match", 4, &highlight),
            Cow::Borrowed("no match")
        ));
        assert_eq!(
            crumb_ui::strip_sgr(&decorate("x AB y", 0, &highlight)),
            "x AB y"
        );
    }

    #[test]
    fn the_first_match_is_the_newest_at_or_above_the_view() {
        let matches = [
            Match { line: 2, start: 0 },
            Match { line: 9, start: 0 },
            Match { line: 20, start: 0 },
        ];
        assert_eq!(first_match(&matches, 15), Some(1));
        assert_eq!(first_match(&matches, 1), Some(2));
        assert_eq!(first_match(&[], 5), None);
    }

    #[test]
    fn stepping_wraps_around() {
        let mut session = Session {
            query: "x".to_owned(),
            matches: vec![Match { line: 0, start: 0 }, Match { line: 1, start: 0 }],
            current: Some(0),
            expanded_for_query: true,
        };
        session.step(true);
        assert_eq!(session.current, Some(1));
        session.step(false);
        assert_eq!(session.current, Some(0));
        session.current = None;
        session.step(true);
        assert_eq!(session.current, None);
    }

    #[test]
    fn count_text_reads_naturally() {
        let matches = [Match { line: 0, start: 0 }; 12];
        assert_eq!(count_text("", &[], None), "type to search");
        assert_eq!(count_text("x", &matches, Some(2)), "match 3 of 12");
        assert_eq!(count_text("x", &[], None), "no matches");
    }
}
