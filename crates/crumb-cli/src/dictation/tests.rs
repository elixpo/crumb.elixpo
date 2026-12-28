use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::recorder::{AudioSource, SourceState};
use super::{
    DEFAULT_KEY, Dictation, DictationKey, MAX_LENGTH, MICROPHONE_START, NO_MICROPHONE, NO_RECORDER,
    Press, Step, TRANSCRIPTION_TIME, answer_within, clean_transcript, configured_key,
    configured_language, inline_frame, level_meter, spaced, transcription_limit,
    transcription_route,
};

struct FakeSource {
    state: SourceState,
    samples: Vec<i16>,
}

impl AudioSource for FakeSource {
    fn state(&self) -> SourceState {
        self.state
    }

    fn level(&self) -> f32 {
        0.5
    }

    fn finish(&mut self) -> Vec<i16> {
        std::mem::take(&mut self.samples)
    }
}

/// A dictation with a clock the test moves by hand.
struct Rig {
    dictation: Dictation<FakeSource>,
    start: Instant,
}

impl Rig {
    fn new() -> Self {
        let start = Instant::now();
        let source = FakeSource {
            state: SourceState::Listening,
            samples: vec![1_000; 16_000],
        };
        Self {
            dictation: Dictation::new(source, DEFAULT_KEY, start),
            start,
        }
    }

    fn key(&mut self, at: u64, code: KeyCode, modifiers: KeyModifiers, kind: KeyEventKind) -> Step {
        let event = Event::Key(KeyEvent::new_with_kind(code, modifiers, kind));
        self.dictation
            .event(&event, self.start + Duration::from_millis(at))
    }

    fn space(&mut self, at: u64, kind: KeyEventKind) -> Step {
        self.key(at, KeyCode::Char(' '), KeyModifiers::CONTROL, kind)
    }

    fn tick(&mut self, at: u64) -> Step {
        self.dictation.tick(self.start + Duration::from_millis(at))
    }
}

#[test]
fn a_pause_in_the_repeats_ends_a_hold_without_release_events() {
    let mut rig = Rig::new();
    // The system waits before it repeats a key.
    assert_eq!(rig.tick(600), Step::Listen);
    for at in (660..3_000).step_by(30) {
        assert_eq!(rig.space(at, KeyEventKind::Press), Step::Listen);
        assert_eq!(rig.tick(at + 20), Step::Listen);
    }
    assert_eq!(rig.dictation.press, Press::Held);
    assert_eq!(rig.tick(3_200), Step::Listen);
    assert_eq!(rig.tick(3_400), Step::Finish);
}

#[test]
fn a_reported_release_ends_a_hold_at_once() {
    let mut rig = Rig::new();
    assert_eq!(rig.space(500, KeyEventKind::Repeat), Step::Listen);
    // Ctrl went up first, so the release carries no modifier.
    assert_eq!(
        rig.key(
            540,
            KeyCode::Char(' '),
            KeyModifiers::NONE,
            KeyEventKind::Release
        ),
        Step::Finish
    );
}

#[test]
fn a_tap_listens_until_the_next_press() {
    for release_reported in [true, false] {
        let mut rig = Rig::new();
        if release_reported {
            assert_eq!(rig.space(90, KeyEventKind::Release), Step::Listen);
        }
        assert_eq!(rig.tick(1_100), Step::Listen);
        assert!(matches!(rig.dictation.press, Press::Latched { .. }));
        assert_eq!(rig.tick(20_000), Step::Listen);
        assert_eq!(rig.space(20_010, KeyEventKind::Press), Step::Finish);
    }
}

#[test]
fn letting_go_still_ends_a_hold_when_key_repeat_is_off() {
    let mut rig = Rig::new();
    assert_eq!(rig.tick(1_100), Step::Listen);
    assert_eq!(rig.space(4_000, KeyEventKind::Release), Step::Finish);
}

#[test]
fn escape_cancels_enter_finishes_and_other_keys_are_ignored() {
    let mut rig = Rig::new();
    let none = KeyModifiers::NONE;
    let press = KeyEventKind::Press;
    assert_eq!(rig.key(50, KeyCode::Char('x'), none, press), Step::Listen);
    assert_eq!(rig.key(60, KeyCode::Enter, none, press), Step::Finish);
    assert_eq!(rig.key(70, KeyCode::Esc, none, press), Step::Cancel);
    let ctrl_c = rig.key(80, KeyCode::Char('c'), KeyModifiers::CONTROL, press);
    assert_eq!(ctrl_c, Step::Cancel);
}

#[test]
fn a_missing_microphone_is_one_notice() {
    let mut rig = Rig::new();
    rig.dictation.source.state = SourceState::NoMicrophone;
    assert_eq!(rig.tick(10), Step::Fail(NO_MICROPHONE));
    assert_eq!(NO_MICROPHONE, "No microphone available");

    rig.dictation.source.state = SourceState::NoRecorder;
    assert_eq!(rig.tick(10), Step::Fail(NO_RECORDER));
    assert!(NO_RECORDER.starts_with(NO_MICROPHONE), "{NO_RECORDER}");

    rig.dictation.source.state = SourceState::Starting;
    assert_eq!(rig.tick(1_500), Step::Listen);
    let late = MICROPHONE_START + Duration::from_millis(1);
    assert_eq!(
        rig.dictation.tick(rig.start + late),
        Step::Fail(NO_MICROPHONE)
    );
}

#[test]
fn recordings_end_at_the_time_limit() {
    let mut rig = Rig::new();
    assert_eq!(rig.tick(1_100), Step::Listen);
    assert_eq!(rig.dictation.tick(rig.start + MAX_LENGTH), Step::Finish);
}

#[test]
fn short_and_silent_recordings_are_not_transcribed() {
    assert_eq!(Rig::new().dictation.finish(), Ok(vec![1_000; 16_000]));
    for samples in [vec![1_000; 100], vec![0; 16_000]] {
        let mut rig = Rig::new();
        rig.dictation.source.samples = samples;
        assert!(rig.dictation.finish().is_err());
    }
}

#[test]
fn the_footer_shows_time_level_and_how_to_stop() {
    let mut rig = Rig::new();
    let at = rig.start + Duration::from_secs(65);
    assert_eq!(
        rig.dictation.status(at, true),
        "● Listening 1:05 ▮▮▮▮▯▯▯▯ · let go to stop · Esc cancel"
    );
    rig.dictation.press = Press::Latched { may_be_down: false };
    assert_eq!(
        rig.dictation.status(at, false),
        "● Listening 1:05 · Ctrl+Space to stop · Esc cancel"
    );
    assert_eq!(level_meter(2.0), "▮▮▮▮▮▮▮▮");
}

#[test]
fn the_key_is_configurable_but_never_one_that_types_text() {
    let key = |modifiers, code| Some(DictationKey { modifiers, code });
    assert_eq!(configured_key(None), Some(DEFAULT_KEY));
    assert_eq!(configured_key(Some("off")), None);
    assert_eq!(configured_key(Some("nonsense")), Some(DEFAULT_KEY));
    assert_eq!(
        DictationKey::parse("Alt+K"),
        key(KeyModifiers::ALT, KeyCode::Char('k'))
    );
    assert_eq!(
        DictationKey::parse("f8"),
        key(KeyModifiers::NONE, KeyCode::F(8))
    );
    for refused in ["k", "space", "f13", "ctrl+", "shift+k", ""] {
        assert_eq!(DictationKey::parse(refused), None, "{refused}");
    }
}

#[test]
fn speech_is_english_unless_the_settings_name_another_language() {
    assert_eq!(configured_language(None).as_deref(), Some("en"));
    assert_eq!(configured_language(Some(" HI ")).as_deref(), Some("hi"));
    assert_eq!(configured_language(Some("auto")), None);
    for refused in ["", "english", "e1", "é"] {
        assert_eq!(
            configured_language(Some(refused)).as_deref(),
            Some("en"),
            "{refused}"
        );
    }
}

#[test]
fn the_dictation_key_is_bound_in_the_composer() {
    let bindings = crate::crumb_keybindings();
    assert_eq!(
        bindings.find_binding(DEFAULT_KEY.modifiers, DEFAULT_KEY.code),
        Some(reedline::ReedlineEvent::ExecuteHostCommand(
            super::HOST_COMMAND.to_owned()
        ))
    );
}

#[test]
fn transcripts_are_plain_text_spaced_into_the_line() {
    assert_eq!(
        clean_transcript(" run\n the \x1b[31mtests\u{7} "),
        "run the [31mtests"
    );
    assert_eq!(spaced("tests", "", 0), "tests");
    assert_eq!(spaced("the", "run tests", 3), " the");
    assert_eq!(spaced("the", "run tests", 4), "the ");
    assert_eq!(spaced("é", "né", 3), " é");
}

#[test]
fn a_request_ends_with_its_answer_the_time_limit_or_a_cancel() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let minute = Duration::from_mins(1);
        let (_cancel, cancelled) = tokio::sync::oneshot::channel();
        let answer = answer_within(minute, cancelled, async { Ok("hello".to_owned()) }).await;
        assert_eq!(answer.expect("answer"), "hello");

        let (_cancel, cancelled) = tokio::sync::oneshot::channel();
        let limit = Duration::from_millis(5);
        let late = answer_within(limit, cancelled, std::future::pending()).await;
        assert_eq!(
            late.expect_err("time limit").to_string(),
            "Transcription timed out, try again"
        );

        let (cancel, cancelled) = tokio::sync::oneshot::channel();
        drop(cancel);
        let stopped = answer_within(minute, cancelled, std::future::pending()).await;
        assert!(stopped.is_err());
    });
    assert_eq!(transcription_limit(0), TRANSCRIPTION_TIME);
    assert_eq!(
        transcription_limit(16_000 * 40),
        TRANSCRIPTION_TIME + Duration::from_secs(10)
    );
}

#[test]
fn the_inline_footer_is_drawn_below_the_input_without_scrolling() {
    let frame = inline_frame("meter", "status");
    assert!(frame.starts_with("\x1b7") && frame.ends_with("\x1b8"));
    assert!(!frame.contains('\n'));
}

#[test]
fn the_builtin_config_has_a_transcription_model() {
    let mut config = crate::builtin_agent_config();
    crate::apply_builtin_model_packs(&mut config);
    let route = transcription_route(&config).expect("built-in route");
    assert_eq!(route.provider, "pollinations");
    assert_eq!(route.model, "whisper");
}
