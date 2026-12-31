//! Microphone capture on every system Crumb runs on.
//!
//! macOS and Windows record through their audio API, so nothing has to be
//! installed. Linux and other Unix systems use their own recorder program: the
//! audio API there is a shared library, and Crumb must also start without it.
//! Samples stay in memory and are never written to disk.

use std::io::{self, Read};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod device;
#[cfg(any(target_os = "macos", target_os = "windows", test))]
mod resampler;

/// Never listed in `recorders` on these systems.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod device {
    pub(super) fn record(_: &std::sync::Mutex<super::Shared>) -> bool {
        false
    }
}

/// 16 kHz mono 16-bit PCM
pub(super) const SAMPLE_RATE: u32 = 16_000;

/// Samples the level meter looks at: the last tenth of a second.
const LEVEL_WINDOW: usize = SAMPLE_RATE as usize / 10;

/// Where the recorded speech comes from.
pub(super) trait AudioSource {
    fn state(&self) -> SourceState;
    /// Loudness of the last moment, from 0 to 1.
    fn level(&self) -> f32;
    /// Closes the microphone and returns everything heard.
    fn finish(&mut self) -> Vec<i16>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SourceState {
    /// No sound has arrived yet; Bluetooth microphones take a second or two.
    Starting,
    Listening,
    /// No recorder program is installed.
    NoRecorder,
    /// A recorder ran and stopped without delivering sound, or stopped early.
    NoMicrophone,
}

struct Shared {
    state: SourceState,
    samples: Vec<i16>,
    child: Option<Child>,
    stopped: bool,
}

/// The default microphone, open from `open` until `finish` or drop.
pub(super) struct Microphone {
    shared: Arc<Mutex<Shared>>,
    reader: Option<JoinHandle<()>>,
}

/// One way to record.
enum Recorder {
    /// The default input device, through the system's audio API.
    Device,
    /// A program and its arguments; it writes raw samples to standard output.
    Program(&'static [&'static str]),
}

/// Recorders in the order they are tried.
fn recorders() -> &'static [Recorder] {
    const REC: &[&str] = &[
        "rec",
        "-q",
        "-t",
        "raw",
        "-r",
        "16000",
        "-c",
        "1",
        "-b",
        "16",
        "-e",
        "signed-integer",
        "-L",
        "-",
    ];
    if cfg!(any(target_os = "macos", target_os = "windows")) {
        &[Recorder::Device]
    } else if cfg!(target_os = "linux") {
        &[
            Recorder::Program(&[
                "parecord",
                "--raw",
                "--format=s16le",
                "--rate=16000",
                "--channels=1",
                "--latency-msec=50",
            ]),
            Recorder::Program(&[
                "pw-record",
                "--raw",
                "--format=s16",
                "--rate=16000",
                "--channels=1",
                "--latency=50ms",
                "-",
            ]),
            Recorder::Program(&[
                "arecord", "-q", "-t", "raw", "-f", "S16_LE", "-r", "16000", "-c", "1",
            ]),
            Recorder::Program(REC),
        ]
    } else if cfg!(unix) {
        &[Recorder::Program(REC)]
    } else {
        &[]
    }
}

impl Microphone {
    /// Starts recording in the background; never waits for the device.
    pub(super) fn open() -> io::Result<Self> {
        Self::open_with(recorders())
    }

    fn open_with(recorders: &'static [Recorder]) -> io::Result<Self> {
        let shared = Arc::new(Mutex::new(Shared {
            state: SourceState::Starting,
            samples: Vec::new(),
            child: None,
            stopped: false,
        }));
        let reader = {
            let shared = Arc::clone(&shared);
            thread::Builder::new()
                .name("crumb-microphone".to_owned())
                .spawn(move || capture(&shared, recorders))?
        };
        Ok(Self {
            shared,
            reader: Some(reader),
        })
    }

    fn close(&mut self) {
        let starting = {
            let mut shared = lock(&self.shared);
            shared.stopped = true;
            if let Some(child) = &mut shared.child {
                let _ = child.kill();
            }
            shared.state == SourceState::Starting
        };
        // A device that is still opening cannot be interrupted. Its thread
        // closes it, and there is no sound to wait for.
        if let Some(reader) = self.reader.take().filter(|_| !starting) {
            let _ = reader.join();
        }
    }
}

impl AudioSource for Microphone {
    fn state(&self) -> SourceState {
        lock(&self.shared).state
    }

    fn level(&self) -> f32 {
        let shared = lock(&self.shared);
        let start = shared.samples.len().saturating_sub(LEVEL_WINDOW);
        loudness(&shared.samples[start..])
    }

    fn finish(&mut self) -> Vec<i16> {
        self.close();
        std::mem::take(&mut lock(&self.shared).samples)
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        self.close();
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs the first recorder that delivers sound until the microphone closes.
fn capture(shared: &Mutex<Shared>, recorders: &[Recorder]) {
    let mut failure = SourceState::NoRecorder;
    for recorder in recorders {
        if lock(shared).stopped {
            return;
        }
        let heard = match recorder {
            Recorder::Device => Ok(device::record(shared)),
            Recorder::Program(command) => run_program(shared, command),
        };
        match heard {
            Ok(true) => {
                failure = SourceState::NoMicrophone;
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Ok(false) | Err(_) => failure = SourceState::NoMicrophone,
        }
    }
    let mut shared = lock(shared);
    if !shared.stopped {
        shared.state = failure;
    }
}

/// Records through a program until it ends. Returns whether any sound arrived.
fn run_program(shared: &Mutex<Shared>, command: &[&str]) -> io::Result<bool> {
    let Some((program, arguments)) = command.split_first() else {
        return Err(io::ErrorKind::NotFound.into());
    };
    let output = {
        // Spawned under the lock, so closing always sees the child.
        let mut shared = lock(shared);
        if shared.stopped {
            return Ok(false);
        }
        let mut child = Command::new(program)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let output = child.stdout.take();
        shared.child = Some(child);
        output
    };
    let heard = output.is_some_and(|output| read_samples(shared, output));
    let child = lock(shared).child.take();
    if let Some(mut child) = child {
        let _ = child.kill();
        let _ = child.wait();
    }
    Ok(heard)
}

/// Collects samples until the recorder ends. Returns whether any arrived.
fn read_samples(shared: &Mutex<Shared>, mut output: impl Read) -> bool {
    let mut heard = false;
    let mut chunk = [0_u8; 4096];
    let mut odd_byte = None;
    loop {
        let count = match output.read(&mut chunk) {
            Ok(0) => return heard,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return heard,
        };
        let mut bytes = odd_byte.take().into_iter().chain(chunk[..count].to_vec());
        let mut shared = lock(shared);
        while let Some(low) = bytes.next() {
            let Some(high) = bytes.next() else {
                odd_byte = Some(low);
                break;
            };
            shared.samples.push(i16::from_le_bytes([low, high]));
            heard = true;
        }
        if heard {
            shared.state = SourceState::Listening;
        }
    }
}

/// Loudness on a 60 dB scale, so normal speech fills most of the meter.
#[allow(clippy::cast_precision_loss)]
fn loudness(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let power = samples
        .iter()
        .map(|sample| (f32::from(*sample) / 32_768.0).powi(2))
        .sum::<f32>()
        / samples.len() as f32;
    if power <= 0.0 {
        return 0.0;
    }
    (10.0f32.mul_add(power.log10(), 60.0) / 60.0).clamp(0.0, 1.0)
}

/// Wraps samples in a WAV header.
pub(super) fn wav(samples: &[i16]) -> Vec<u8> {
    let data_bytes = u32::try_from(samples.len() * 2).unwrap_or(u32::MAX - 36);
    let mut wav = Vec::with_capacity(44 + samples.len() * 2);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1_u16.to_le_bytes()); // mono
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for sample in samples {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

#[cfg(test)]
mod tests {
    use super::{loudness, wav};

    #[test]
    fn wav_files_describe_their_samples() {
        let file = wav(&[1, -2]);
        assert_eq!(file.len(), 48);
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(&file[4..8], &40_u32.to_le_bytes());
        assert_eq!(&file[24..28], &16_000_u32.to_le_bytes());
        assert_eq!(&file[40..44], &4_u32.to_le_bytes());
        assert_eq!(&file[44..], &[1, 0, 0xfe, 0xff]);
    }

    #[test]
    fn loudness_runs_from_silence_to_full_scale() {
        assert!(loudness(&[]) <= 0.0);
        assert!(loudness(&[0; 100]) <= 0.0);
        assert!(loudness(&[i16::MAX; 100]) > 0.99);
        let speech = loudness(&[1_000; 100]);
        assert!(speech > 0.4 && speech < 0.6, "{speech}");
    }

    #[cfg(unix)]
    mod processes {
        use std::time::{Duration, Instant};

        use super::super::{AudioSource, Microphone, Recorder, SourceState};

        fn wait_for(microphone: &Microphone, state: SourceState) {
            let deadline = Instant::now() + Duration::from_secs(10);
            while microphone.state() != state {
                assert!(Instant::now() < deadline, "still {:?}", microphone.state());
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        #[test]
        fn a_failing_recorder_hands_over_to_the_next_one() {
            let mut microphone = Microphone::open_with(&[
                Recorder::Program(&["crumb-no-such-recorder"]),
                Recorder::Program(&["sh", "-c", "exit 1"]),
                Recorder::Program(&["sh", "-c", r"printf '\001\000\002\000'; exec sleep 30"]),
            ])
            .expect("recorder thread");
            wait_for(&microphone, SourceState::Listening);
            let started = Instant::now();
            assert_eq!(microphone.finish(), [1, 2]);
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "child is killed"
            );
        }

        #[test]
        fn missing_programs_and_missing_devices_are_told_apart() {
            let missing = Microphone::open_with(&[Recorder::Program(&["crumb-no-such-recorder"])])
                .expect("recorder thread");
            wait_for(&missing, SourceState::NoRecorder);
            let failing = Microphone::open_with(&[Recorder::Program(&["sh", "-c", "exit 1"])])
                .expect("recorder thread");
            wait_for(&failing, SourceState::NoMicrophone);
        }

        #[test]
        fn closing_does_not_wait_for_a_microphone_that_never_started() {
            let mut microphone =
                Microphone::open_with(&[Recorder::Program(&["sh", "-c", "sleep 30 & wait"])])
                    .expect("recorder thread");
            std::thread::sleep(Duration::from_millis(100));
            let started = Instant::now();
            assert_eq!(microphone.finish(), [0_i16; 0]);
            assert!(started.elapsed() < Duration::from_secs(5));
        }
    }
}
