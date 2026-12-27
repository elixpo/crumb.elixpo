//! Recording through the audio API of macOS and Windows.

use std::sync::Mutex;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};

use super::resampler::Resampler;
use super::{Shared, SourceState, lock};

/// How often a silent device is checked for the end of the recording.
const STOP_CHECK: Duration = Duration::from_millis(50);

/// Mono sound at the device's rate, or `None` when the device failed.
type Sound = Option<Vec<f32>>;

/// Records from the default input device until the microphone closes or the
/// device fails. Returns whether any sound arrived.
pub(super) fn record(shared: &Mutex<Shared>) -> bool {
    let (sender, sound) = mpsc::channel();
    // The stream records until it is dropped, on the thread that opened it.
    let Some((_stream, rate)) = open(sender) else {
        return false;
    };
    let mut resampler = Resampler::new(rate);
    let mut heard = false;
    loop {
        let samples = match sound.recv_timeout(STOP_CHECK) {
            Ok(Some(sound)) => resampler.push(&sound),
            Err(RecvTimeoutError::Timeout) => Vec::new(),
            Ok(None) | Err(RecvTimeoutError::Disconnected) => return heard,
        };
        let mut shared = lock(shared);
        if shared.stopped {
            return heard;
        }
        if !samples.is_empty() {
            shared.samples.extend(samples);
            shared.state = SourceState::Listening;
            heard = true;
        }
    }
}

/// Starts the default input device in its own format, which is the only one
/// every device accepts. Returns the stream and its sample rate.
fn open(sender: Sender<Sound>) -> Option<(Stream, u32)> {
    let device = cpal::default_host().default_input_device()?;
    let format = device.default_input_config().ok()?;
    let config = format.config();
    let stream = match format.sample_format() {
        SampleFormat::F32 => stream::<f32>(&device, &config, sender),
        SampleFormat::I16 => stream::<i16>(&device, &config, sender),
        SampleFormat::I32 => stream::<i32>(&device, &config, sender),
        _ => None,
    }?;
    stream.play().ok()?;
    Some((stream, config.sample_rate.0))
}

fn stream<T>(device: &Device, config: &StreamConfig, sender: Sender<Sound>) -> Option<Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels.max(1));
    let failed = sender.clone();
    device
        .build_input_stream(
            config,
            move |sound: &[T], _| {
                let _ = sender.send(Some(mono(sound, channels)));
            },
            move |_| {
                let _ = failed.send(None);
            },
            None,
        )
        .ok()
}

/// The average of all channels.
fn mono<T>(sound: &[T], channels: usize) -> Vec<f32>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let share = 1.0 / f32::from(u16::try_from(channels).unwrap_or(u16::MAX));
    sound
        .chunks_exact(channels)
        .map(|frame| {
            let sum: f32 = frame.iter().map(|sample| sample.to_sample::<f32>()).sum();
            sum * share
        })
        .collect()
}
