//! Push-to-talk dictation into the composer.
//!
//! Hold the dictation key (Ctrl+Space unless `"dictation_key"` in
//! `~/.crumb/settings.json` says otherwise), speak, and let go: the words land
//! in the composer for review and are never sent on their own. Tapping the key
//! instead keeps listening until it is pressed again.
//!
//! Most terminals do not report a key being let go. A held key repeats
//! though, so a pause in the repeats counts as the release; terminals with the
//! enhanced keyboard protocol report the release itself.
//!
//! The microphone opens only on the key press. Recordings stay in memory and
//! are dropped once they are transcribed. Every failure is one short notice
//! in the footer, and the composer keeps its text.

mod recorder;

use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, poll, read};
use crossterm::terminal::size;
use crumb_agent::{AgentConfig, Modality, ModelRoute};
use crumb_llm::{ProviderResult, TranscriptionRequest};
use crumb_ui::Renderer;
use tokio::sync::oneshot;

use recorder::{AudioSource, Microphone, SAMPLE_RATE, SourceState};

/// The host command the dictation key sends.
pub(crate) const HOST_COMMAND: &str = "crumb:dictate";

const SETTINGS_KEY: &str = "dictation_key";
const LANGUAGE_SETTINGS_KEY: &str = "dictation_language";

/// Let go sooner than this and the press was a tap.
const TAP: Duration = Duration::from_millis(300);
/// How long the first repeat of a held key may take; systems wait up to about
/// 700 ms before a key starts repeating.
const FIRST_REPEAT: Duration = Duration::from_secs(1);
/// A held key that stays quiet this long was let go.
const REPEAT_GAP: Duration = Duration::from_millis(300);
/// How long a microphone may take to deliver its first sound.
const MICROPHONE_START: Duration = Duration::from_secs(5);
/// Longest recording: about 10 MB of audio.
const MAX_LENGTH: Duration = Duration::from_mins(5);
/// How long a short recording may take to transcribe, retries included.
const TRANSCRIPTION_TIME: Duration = Duration::from_secs(30);
/// The spoken language unless the settings name another. Left to guess, models
/// return short recordings in the wrong language.
const DEFAULT_LANGUAGE: &str = "en";
/// How often the footer is redrawn while dictating.
const TICK: Duration = Duration::from_millis(80);
/// How long a notice stays in the footer.
const NOTICE_TIME: Duration = Duration::from_secs(10);
/// Recordings whose loudest sample stays below this hold no speech.
const SILENCE_PEAK: u16 = 64;

const NO_MICROPHONE: &str = "No microphone available";
const NO_RECORDER: &str = if cfg!(target_os = "linux") {
    "No microphone available: install parecord, pw-record, arecord or SoX"
} else if cfg!(unix) {
    "No microphone available: install SoX"
} else {
    NO_MICROPHONE
};

/// The key that starts dictation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DictationKey {
    pub(crate) modifiers: KeyModifiers,
    pub(crate) code: KeyCode,
}

const DEFAULT_KEY: DictationKey = DictationKey {
    modifiers: KeyModifiers::CONTROL,
    code: KeyCode::Char(' '),
};

impl DictationKey {
    /// Reads `ctrl+space`, `alt+k` or `f8`. A key that types text needs Ctrl
    /// or Alt, or it could no longer be typed.
    fn parse(value: &str) -> Option<Self> {
        let value = value.trim().to_ascii_lowercase();
        let mut parts = value.split('+').map(str::trim).rev();
        let code = match parts.next()? {
            "space" => KeyCode::Char(' '),
            name => {
                let mut characters = name.chars();
                match (characters.next()?, characters.as_str()) {
                    (letter, "") if letter.is_ascii_alphanumeric() => KeyCode::Char(letter),
                    ('f', number) => {
                        KeyCode::F(number.parse().ok().filter(|key| (1..=12).contains(key))?)
                    }
                    _ => return None,
                }
            }
        };
        let mut modifiers = KeyModifiers::NONE;
        for part in parts {
            modifiers |= match part {
                "ctrl" | "control" => KeyModifiers::CONTROL,
                "alt" | "meta" | "option" => KeyModifiers::ALT,
                _ => return None,
            };
        }
        (matches!(code, KeyCode::F(_)) || !modifiers.is_empty()).then_some(Self { modifiers, code })
    }

    /// Whether `event` is this key. Modifiers are ignored: letting go of Ctrl
    /// a moment before Space must not look like another key.
    fn matches(self, event: &KeyEvent) -> bool {
        match (self.code, event.code) {
            (KeyCode::Char(own), KeyCode::Char(pressed)) => own.eq_ignore_ascii_case(&pressed),
            (own, pressed) => own == pressed,
        }
    }

    pub(crate) fn label(self) -> String {
        let mut label = String::new();
        if self.modifiers.contains(KeyModifiers::CONTROL) {
            label.push_str("Ctrl+");
        }
        if self.modifiers.contains(KeyModifiers::ALT) {
            label.push_str("Alt+");
        }
        match self.code {
            KeyCode::Char(' ') => label.push_str("Space"),
            KeyCode::Char(letter) => label.push(letter.to_ascii_uppercase()),
            KeyCode::F(number) => {
                let _ = write!(label, "F{number}");
            }
            _ => {}
        }
        label
    }
}

/// The key a settings value asks for: the default without one or for one that
/// cannot be read, and none for `off`.
fn configured_key(value: Option<&str>) -> Option<DictationKey> {
    match value {
        Some(value) if value.trim().eq_ignore_ascii_case("off") => None,
        Some(value) => Some(DictationKey::parse(value).unwrap_or(DEFAULT_KEY)),
        None => Some(DEFAULT_KEY),
    }
}

/// The dictation key for this session, or `None` when it is turned off.
pub(crate) fn key() -> Option<DictationKey> {
    static KEY: OnceLock<Option<DictationKey>> = OnceLock::new();
    *KEY.get_or_init(|| {
        // Unit tests must not depend on the settings of whoever runs them.
        let saved = (!cfg!(test))
            .then(|| crate::user_settings::read_string(SETTINGS_KEY))
            .flatten();
        configured_key(saved.as_deref())
    })
}

/// Binds the dictation key in the composer, unless it is turned off.
pub(crate) fn bind_key(keybindings: &mut reedline::Keybindings) {
    if let Some(key) = key() {
        keybindings.add_binding(
            key.modifiers,
            key.code,
            reedline::ReedlineEvent::ExecuteHostCommand(HOST_COMMAND.to_owned()),
        );
    }
}

/// What the footer says after a dictation that produced no text.
static NOTICE: Mutex<Option<(String, Instant)>> = Mutex::new(None);

fn set_notice(text: Option<String>) {
    *NOTICE.lock().unwrap_or_else(PoisonError::into_inner) =
        text.map(|text| (text, Instant::now()));
}

/// The latest dictation notice, for a few seconds.
pub(crate) fn notice() -> Option<String> {
    NOTICE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .filter(|(_, since)| since.elapsed() < NOTICE_TIME)
        .map(|(text, _)| text.clone())
}

/// Puts the notice on a line above the prompt of a session without a footer,
/// as with a screen reader.
pub(crate) fn notice_above(prompt: String, fullscreen: bool) -> String {
    match notice().filter(|_| !fullscreen && crate::footer_meter(80).is_none()) {
        Some(notice) => format!("  {notice}\n{prompt}"),
        None => prompt,
    }
}

/// How far the press of the dictation key has got.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Press {
    /// Down, and not yet known to be a hold or a tap.
    Down,
    /// Repeating: listening until it is let go.
    Held,
    /// Tapped: listening until the next press. `may_be_down` when no repeat
    /// arrived in time, which also happens with key repeat turned off.
    Latched { may_be_down: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
    Listen,
    Finish,
    Cancel,
    Fail(&'static str),
}

/// One recording, from the key press until it ends.
struct Dictation<S> {
    source: S,
    key: DictationKey,
    press: Press,
    started: Instant,
    last_press: Instant,
}

impl<S: AudioSource> Dictation<S> {
    fn new(source: S, key: DictationKey, now: Instant) -> Self {
        Self {
            source,
            key,
            press: Press::Down,
            started: now,
            last_press: now,
        }
    }

    fn event(&mut self, event: &Event, now: Instant) -> Step {
        let Event::Key(key) = event else {
            return Step::Listen;
        };
        if self.key.matches(key) {
            return self.dictation_key(key.kind, now);
        }
        if key.kind == KeyEventKind::Release {
            return Step::Listen;
        }
        match key.code {
            KeyCode::Esc => Step::Cancel,
            KeyCode::Char('c' | 'C') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                Step::Cancel
            }
            KeyCode::Enter => Step::Finish,
            _ => Step::Listen,
        }
    }

    fn dictation_key(&mut self, kind: KeyEventKind, now: Instant) -> Step {
        match (kind, self.press) {
            (KeyEventKind::Press, Press::Latched { .. }) => return Step::Finish,
            (KeyEventKind::Repeat, Press::Latched { may_be_down: false }) => {}
            (KeyEventKind::Press | KeyEventKind::Repeat, _) => {
                self.press = Press::Held;
                self.last_press = now;
            }
            (KeyEventKind::Release, Press::Down | Press::Held) => {
                if now.duration_since(self.started) >= TAP {
                    return Step::Finish;
                }
                self.press = Press::Latched { may_be_down: false };
            }
            (KeyEventKind::Release, Press::Latched { may_be_down }) => {
                if may_be_down {
                    return Step::Finish;
                }
            }
        }
        Step::Listen
    }

    fn tick(&mut self, now: Instant) -> Step {
        let elapsed = now.duration_since(self.started);
        match self.source.state() {
            SourceState::NoRecorder => return Step::Fail(NO_RECORDER),
            SourceState::NoMicrophone => return Step::Fail(NO_MICROPHONE),
            SourceState::Starting if elapsed > MICROPHONE_START => {
                return Step::Fail(NO_MICROPHONE);
            }
            SourceState::Starting | SourceState::Listening => {}
        }
        if elapsed >= MAX_LENGTH {
            return Step::Finish;
        }
        match self.press {
            Press::Down if elapsed > FIRST_REPEAT => {
                self.press = Press::Latched { may_be_down: true };
            }
            Press::Held if now.duration_since(self.last_press) > REPEAT_GAP => {
                return Step::Finish;
            }
            _ => {}
        }
        Step::Listen
    }

    /// What the footer shows while recording.
    fn status(&self, now: Instant, meter: bool) -> String {
        if self.source.state() == SourceState::Starting {
            return "● Starting the microphone… · Esc cancel".to_owned();
        }
        let mut status = format!("● Listening {}", clock(now.duration_since(self.started)));
        if meter {
            status.push(' ');
            status.push_str(&level_meter(self.source.level()));
        }
        match self.press {
            Press::Latched { .. } => {
                let _ = write!(status, " · {} to stop", self.key.label());
            }
            Press::Down | Press::Held => status.push_str(" · let go to stop"),
        }
        status.push_str(" · Esc cancel");
        status
    }

    /// Closes the microphone and returns the recording, or why it holds
    /// nothing worth transcribing.
    fn finish(mut self) -> Result<Vec<i16>, &'static str> {
        let samples = self.source.finish();
        if samples.len() < SAMPLE_RATE as usize / 4 {
            return Err("Too short: hold the key while you speak");
        }
        if samples
            .iter()
            .all(|sample| sample.unsigned_abs() < SILENCE_PEAK)
        {
            return Err("Heard only silence: check the microphone");
        }
        Ok(samples)
    }
}

/// Minutes and seconds, as in `1:05`.
fn clock(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Eight cells that fill up with the loudness.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
fn level_meter(level: f32) -> String {
    const CELLS: usize = 8;
    let filled = (level.clamp(0.0, 1.0) * CELLS as f32).round() as usize;
    format!("{}{}", "▮".repeat(filled), "▯".repeat(CELLS - filled))
}

/// Transcribes one recording away from the terminal thread. It resolves the
/// provider while the user is still speaking, so a missing key shows early.
/// Dropping it cancels the request, even one already sent.
struct Transcriber {
    recording: Option<oneshot::Sender<Vec<i16>>>,
    _cancel: oneshot::Sender<()>,
    result: Receiver<Result<String>>,
}

impl Transcriber {
    fn start(cwd: &Path) -> io::Result<Self> {
        let cwd = cwd.to_owned();
        let (recording, recorded) = oneshot::channel();
        let (cancel, cancelled) = oneshot::channel();
        let (sender, result) = mpsc::channel();
        thread::Builder::new()
            .name("crumb-dictation".to_owned())
            .spawn(move || {
                let _ = sender.send(transcribe(&cwd, recorded, cancelled));
            })?;
        Ok(Self {
            recording: Some(recording),
            _cancel: cancel,
            result,
        })
    }

    /// A failure that happened before there was anything to transcribe.
    fn early_failure(&self) -> Option<anyhow::Error> {
        match self.result.try_recv() {
            Ok(result) => result.err(),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(anyhow!("Dictation stopped unexpectedly")),
        }
    }
}

fn transcribe(
    cwd: &Path,
    recorded: oneshot::Receiver<Vec<i16>>,
    cancelled: oneshot::Receiver<()>,
) -> Result<String> {
    let config = crate::read_session_config(cwd)?;
    let route = transcription_route(&config)
        .context("No transcription model: set one with /pack set transcription")?;
    let provider_config = config
        .providers
        .get(&route.provider)
        .with_context(|| format!("Provider `{}` is not configured", route.provider))?;
    let provider = crate::agent_runtime::native_chat_provider(&route.provider, provider_config)?;
    let language =
        configured_language(crate::user_settings::read_string(LANGUAGE_SETTINGS_KEY).as_deref());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        // The sender is dropped without a recording when dictation is cancelled.
        let samples = recorded.await.context("Dictation cancelled")?;
        let request = TranscriptionRequest {
            model: route.model.clone(),
            language,
            wav: recorder::wav(&samples),
        };
        let limit = transcription_limit(samples.len());
        drop(samples);
        answer_within(limit, cancelled, provider.transcribe(request)).await
    })
}

/// The language a settings value asks for: none for `auto`, which lets the
/// model guess, and the default without a value or for one that is no code.
fn configured_language(value: Option<&str>) -> Option<String> {
    let value = value.unwrap_or_default().trim().to_ascii_lowercase();
    if value == "auto" {
        return None;
    }
    let is_code = value.len() == 2 && value.bytes().all(|byte| byte.is_ascii_lowercase());
    Some(if is_code {
        value
    } else {
        DEFAULT_LANGUAGE.to_owned()
    })
}

/// How long to wait for a recording's text; long ones take longer to upload.
fn transcription_limit(samples: usize) -> Duration {
    let seconds = samples / SAMPLE_RATE as usize;
    TRANSCRIPTION_TIME + Duration::from_secs(seconds as u64) / 4
}

/// The answer to `request`, which is dropped at the limit or when the sender
/// of `cancelled` is.
async fn answer_within(
    limit: Duration,
    cancelled: oneshot::Receiver<()>,
    request: impl Future<Output = ProviderResult<String>>,
) -> Result<String> {
    tokio::select! {
        biased;
        _ = cancelled => Err(anyhow!("Dictation cancelled")),
        answer = tokio::time::timeout(limit, request) => {
            Ok(answer.context("Transcription timed out, try again")??)
        }
    }
}

/// The active pack's transcription model, or the first one configured.
fn transcription_route(config: &AgentConfig) -> Option<&ModelRoute> {
    config
        .active_model_pack
        .as_ref()
        .and_then(|id| config.model_packs.get(id))
        .and_then(|pack| pack.transcription.as_ref())
        .or_else(|| config.models.get(&Modality::Transcription)?.first())
}

/// A transcript as one line of plain text. It comes from a server, so control
/// characters never reach the terminal.
fn clean_transcript(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `transcript` with the spaces it needs between the text around `cursor`.
pub(crate) fn spaced(transcript: &str, buffer: &str, cursor: usize) -> String {
    let (before, after) = buffer.split_at_checked(cursor).unwrap_or((buffer, ""));
    let gap = |character: Option<char>| match character {
        Some(character) if !character.is_whitespace() => " ",
        _ => "",
    };
    format!(
        "{}{transcript}{}",
        gap(before.chars().next_back()),
        gap(after.chars().next())
    )
}

/// The footer while dictation owns the keyboard: the bottom row in full
/// screen, and the rows below the input inline.
struct Footer {
    /// Set in full screen.
    renderer: Option<Renderer>,
    shown: String,
}

impl Footer {
    fn draw(&mut self, status: &str) -> io::Result<()> {
        // Full screen redraws every time, over whatever else painted the row.
        // Nothing else paints inline, and screen readers repeat what is redrawn.
        if self.renderer.is_none() && self.shown == status {
            return Ok(());
        }
        status.clone_into(&mut self.shown);
        let (columns, rows) = size()?;
        let indented = |row: String| {
            if row.is_empty() {
                row
            } else {
                format!("  {row}")
            }
        };
        let frame = if let Some(renderer) = self.renderer {
            crate::fixed_footer_frame(rows, &indented(renderer.composer_status(status)))
        } else if let Some((renderer, meter)) = crate::footer_meter(columns) {
            inline_frame(&meter, &indented(renderer.composer_status(status)))
        } else {
            crate::fixed_footer_frame(rows, &indented(status.to_owned()))
        };
        let _frame = crumb_ui::lock_terminal_output();
        let mut stdout = io::stdout();
        write!(stdout, "{frame}")?;
        stdout.flush()
    }
}

/// Draws the inline footer's two rows below the cursor and returns to it. The
/// composer's own footer made room for them, so this never scrolls the input.
fn inline_frame(meter: &str, status: &str) -> String {
    format!("\x1b7\x1b[?7l\x1b[1B\r\x1b[2K{meter}\x1b[1B\r\x1b[2K{status}\x1b[?7h\x1b8")
}

/// Records and transcribes one dictation. Returns the text for the composer;
/// anything else leaves a notice and `None`.
pub(crate) fn run(cwd: &Path, renderer: Option<Renderer>) -> Option<String> {
    set_notice(None);
    let mut footer = Footer {
        renderer,
        shown: String::new(),
    };
    let outcome = dictate(cwd, &mut footer);
    let _ = footer.draw("");
    match outcome {
        Ok(Some(text)) if !text.is_empty() => Some(text),
        Ok(Some(_)) => {
            set_notice(Some("No words recognized".to_owned()));
            None
        }
        Ok(None) => None,
        Err(error) => {
            // One footer row: the outermost message, without its causes.
            set_notice(Some(clean_transcript(&error.to_string())));
            None
        }
    }
}

fn dictate(cwd: &Path, footer: &mut Footer) -> Result<Option<String>> {
    let Some(key) = key() else {
        return Ok(None);
    };
    let _raw = crate::RawModeGuard::enable()?;
    let _keyboard = crate::KeyboardEnhancementGuard::enable().ok();
    let mut keys = KeyDrain {
        key,
        last_seen: Instant::now(),
    };
    let result = record_and_transcribe(cwd, key, &mut keys, footer);
    // A key still held after a failure or the time limit would start the next
    // dictation, or type spaces.
    keys.drain();
    result
}

fn record_and_transcribe(
    cwd: &Path,
    key: DictationKey,
    keys: &mut KeyDrain,
    footer: &mut Footer,
) -> Result<Option<String>> {
    let meter = std::env::var_os("CRUMB_REDUCED_MOTION").is_none()
        && std::env::var_os("CRUMB_SCREEN_READER").is_none();
    let mut dictation = Dictation::new(Microphone::open()?, key, Instant::now());
    let mut transcriber = Transcriber::start(cwd)?;
    loop {
        footer.draw(&dictation.status(Instant::now(), meter))?;
        let mut step = Step::Listen;
        if poll(TICK)? {
            let event = read()?;
            keys.note(&event);
            step = dictation.event(&event, Instant::now());
        }
        if step == Step::Listen {
            step = dictation.tick(Instant::now());
        }
        match step {
            Step::Listen => {}
            Step::Finish => break,
            Step::Cancel => return Ok(None),
            Step::Fail(reason) => return Err(anyhow!(reason)),
        }
        if let Some(error) = transcriber.early_failure() {
            return Err(error);
        }
    }
    let samples = dictation.finish().map_err(|reason| anyhow!(reason))?;
    if let Some(recording) = transcriber.recording.take() {
        // A failed worker reports through `result` below.
        let _ = recording.send(samples);
    }
    let sent = Instant::now();
    loop {
        let elapsed = clock(sent.elapsed());
        footer.draw(&format!("◌ Transcribing… {elapsed} · Esc cancel"))?;
        match transcriber.result.recv_timeout(TICK) {
            Ok(text) => return Ok(Some(clean_transcript(&text?))),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(anyhow!("Dictation stopped unexpectedly"));
            }
        }
        while poll(Duration::ZERO)? {
            let event = read()?;
            keys.note(&event);
            if is_cancel(&event) {
                return Ok(None);
            }
        }
    }
}

fn is_cancel(event: &Event) -> bool {
    matches!(event, Event::Key(key) if key.kind != KeyEventKind::Release
        && (key.code == KeyCode::Esc
            || matches!(key.code, KeyCode::Char('c' | 'C'))
                && key.modifiers.contains(KeyModifiers::CONTROL)))
}

/// Swallows what is left of a held dictation key.
struct KeyDrain {
    key: DictationKey,
    last_seen: Instant,
}

impl KeyDrain {
    fn note(&mut self, event: &Event) {
        if matches!(event, Event::Key(key) if self.key.matches(key)) {
            self.last_seen = Instant::now();
        }
    }

    fn drain(&mut self) {
        while let Some(wait) = REPEAT_GAP.checked_sub(self.last_seen.elapsed()) {
            if !poll(wait).unwrap_or(false) {
                return;
            }
            let Ok(event) = read() else { return };
            self.note(&event);
        }
    }
}

#[cfg(test)]
mod tests;
