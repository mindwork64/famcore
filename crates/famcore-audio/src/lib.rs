//! FamCore host audio output.
//!
//! The emulation/UI thread is the only producer: it pushes mono `f32` samples into a bounded
//! single-producer/single-consumer ring buffer. The CPAL callback is the only consumer. It
//! allocates nothing, takes no locks, performs no I/O, does not log, and never touches the
//! emulator or its `Machine`.
//!
//! Overrun policy: when the queue is full, incoming samples are dropped (newest-first loss) and
//! counted. Underrun policy: the callback writes silence for the missing frame and counts it.
//! Pausing writes silence without counting underruns and leaves queued samples untouched.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};

/// Target queue depth in milliseconds. The CPAL callback needs enough headroom for scheduler
/// jitter on a loaded machine, but not so much that pause/stop feels delayed.
pub const QUEUE_MILLIS: u32 = 250;

/// Minimum queue capacity in samples, for very low sample rates.
pub const MIN_QUEUE_SAMPLES: usize = 1024;

/// Errors from opening or starting host audio output.
#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    /// No default output device exists (headless host, no ALSA/PipeWire server, ...).
    #[error("no audio output device is available")]
    NoDevice,
    /// The device exists but would not report a default output configuration.
    #[error("the audio device has no usable output configuration: {0}")]
    NoConfig(String),
    /// The device's default sample format is one FamCore does not convert.
    #[error("audio sample format {0} is not supported")]
    UnsupportedFormat(String),
    /// CPAL refused to build the stream.
    #[error("failed to build the audio stream: {0}")]
    BuildStream(String),
    /// CPAL refused to start the stream.
    #[error("failed to start the audio stream: {0}")]
    Play(String),
}

/// Counters safe to read from the UI thread.
#[derive(Debug, Default)]
pub struct AudioStats {
    underruns: AtomicU64,
    overruns: AtomicU64,
    paused_frames: AtomicU64,
    device_errors: AtomicU64,
}

/// A point-in-time copy of [`AudioStats`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AudioStatsSnapshot {
    /// Frames the callback had to fill with silence because the queue was empty.
    pub underruns: u64,
    /// Samples discarded because the producer outran the queue.
    pub overruns: u64,
    /// Frames silenced because the machine is paused.
    pub paused_frames: u64,
    /// Errors reported by the audio backend callback.
    pub device_errors: u64,
}

impl AudioStats {
    /// Copies the counters without blocking the audio callback.
    #[must_use]
    pub fn snapshot(&self) -> AudioStatsSnapshot {
        AudioStatsSnapshot {
            underruns: self.underruns.load(Ordering::Relaxed),
            overruns: self.overruns.load(Ordering::Relaxed),
            paused_frames: self.paused_frames.load(Ordering::Relaxed),
            device_errors: self.device_errors.load(Ordering::Relaxed),
        }
    }
}

/// A running host audio output.
///
/// Dropping this stops and closes the stream. The stream is deliberately not `Clone` and the
/// queue has exactly one producer (this value) and one consumer (the callback).
pub struct AudioOutput {
    _stream: cpal::Stream,
    producer: Producer<f32>,
    stats: Arc<AudioStats>,
    paused: Arc<AtomicBool>,
    flush: Arc<AtomicBool>,
    sample_rate: u32,
    channels: u16,
    sample_format: SampleFormat,
    capacity: usize,
}

impl AudioOutput {
    /// Opens the default output device and starts a stream.
    ///
    /// # Errors
    ///
    /// Returns an [`AudioError`] when there is no device, no usable configuration, an
    /// unsupported sample format, or the stream cannot be built or started. The caller is
    /// expected to continue silently with a visible status.
    pub fn new() -> Result<Self, AudioError> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or(AudioError::NoDevice)?;
        let supported = device
            .default_output_config()
            .map_err(|err| AudioError::NoConfig(err.to_string()))?;

        let sample_format = supported.sample_format();
        let config = supported.config();
        let sample_rate = config.sample_rate;
        let channels = config.channels;
        let capacity = capacity_for(sample_rate);

        let (producer, consumer) = RingBuffer::new(capacity);
        let stats = Arc::new(AudioStats::default());
        let paused = Arc::new(AtomicBool::new(false));
        let flush = Arc::new(AtomicBool::new(false));

        let stream = build_stream(
            &device,
            &config,
            sample_format,
            consumer,
            Arc::clone(&stats),
            Arc::clone(&paused),
            Arc::clone(&flush),
        )?;
        stream
            .play()
            .map_err(|err| AudioError::Play(err.to_string()))?;

        Ok(Self {
            _stream: stream,
            producer,
            stats,
            paused,
            flush,
            sample_rate,
            channels,
            sample_format,
            capacity,
        })
    }

    /// Negotiated device sample rate in Hz.
    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Negotiated device channel count (1 or 2 on normal hardware).
    #[must_use]
    pub const fn channels(&self) -> u16 {
        self.channels
    }

    /// Device sample format, for diagnostics.
    #[must_use]
    pub const fn sample_format(&self) -> SampleFormat {
        self.sample_format
    }

    /// Queue capacity in mono samples.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// A snapshot of the real-time counters.
    #[must_use]
    pub fn stats(&self) -> AudioStatsSnapshot {
        self.stats.snapshot()
    }

    /// A handle for reading the counters from another thread.
    #[must_use]
    pub fn stats_handle(&self) -> Arc<AudioStats> {
        Arc::clone(&self.stats)
    }

    /// Pauses or resumes output. While paused the callback writes silence and does not count
    /// underruns. Pausing also requests a queue flush so resuming does not replay samples that
    /// were produced before the pause.
    pub fn set_paused(&self, paused: bool) {
        if paused {
            self.flush.store(true, Ordering::Relaxed);
        }
        self.paused.store(paused, Ordering::Relaxed);
    }

    /// Requests a one-shot drain of queued samples (for state loads and hard resets).
    pub fn flush(&self) {
        self.flush.store(true, Ordering::Relaxed);
    }

    /// Queues mono samples without blocking.
    ///
    /// Returns the number of samples dropped because the queue was full.
    pub fn push_samples(&mut self, samples: &[f32]) -> usize {
        push_all(&mut self.producer, samples, &self.stats)
    }
}

/// Capacity in samples for a target latency, clamped to [`MIN_QUEUE_SAMPLES`].
#[must_use]
pub fn capacity_for(sample_rate: u32) -> usize {
    ((u64::from(sample_rate) * u64::from(QUEUE_MILLIS)) / 1000).max(MIN_QUEUE_SAMPLES as u64)
        as usize
}

fn push_all(producer: &mut Producer<f32>, samples: &[f32], stats: &AudioStats) -> usize {
    let mut dropped = 0usize;
    for &sample in samples {
        if producer.push(sample).is_err() {
            dropped += 1;
        }
    }
    if dropped > 0 {
        stats.overruns.fetch_add(dropped as u64, Ordering::Relaxed);
    }
    dropped
}

fn build_stream(
    device: &cpal::Device,
    config: &StreamConfig,
    format: SampleFormat,
    consumer: Consumer<f32>,
    stats: Arc<AudioStats>,
    paused: Arc<AtomicBool>,
    flush: Arc<AtomicBool>,
) -> Result<cpal::Stream, AudioError> {
    match format {
        SampleFormat::F32 => build::<f32>(device, config, consumer, stats, paused, flush),
        SampleFormat::F64 => build::<f64>(device, config, consumer, stats, paused, flush),
        SampleFormat::I8 => build::<i8>(device, config, consumer, stats, paused, flush),
        SampleFormat::I16 => build::<i16>(device, config, consumer, stats, paused, flush),
        SampleFormat::I32 => build::<i32>(device, config, consumer, stats, paused, flush),
        SampleFormat::U8 => build::<u8>(device, config, consumer, stats, paused, flush),
        SampleFormat::U16 => build::<u16>(device, config, consumer, stats, paused, flush),
        other => Err(AudioError::UnsupportedFormat(format!("{other:?}"))),
    }
}

fn build<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    consumer: Consumer<f32>,
    stats: Arc<AudioStats>,
    paused: Arc<AtomicBool>,
    flush: Arc<AtomicBool>,
) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels);
    let callback_stats = Arc::clone(&stats);
    let error_stats = Arc::clone(&stats);
    let mut consumer = consumer;

    device
        .build_output_stream::<T, _, _>(
            *config,
            move |data: &mut [T], _info| {
                render(
                    data,
                    channels,
                    &mut consumer,
                    &paused,
                    &flush,
                    &callback_stats,
                );
            },
            move |_error| {
                error_stats.device_errors.fetch_add(1, Ordering::Relaxed);
            },
            None,
        )
        .map_err(|err| AudioError::BuildStream(err.to_string()))
}

/// Fills one device buffer from the queue. This is the only code the real-time callback runs.
fn render<T>(
    data: &mut [T],
    channels: usize,
    consumer: &mut Consumer<f32>,
    paused: &AtomicBool,
    flush: &AtomicBool,
    stats: &AudioStats,
) where
    T: SizedSample + FromSample<f32>,
{
    if paused.load(Ordering::Relaxed) {
        data.fill(T::EQUILIBRIUM);
        stats.paused_frames.fetch_add(1, Ordering::Relaxed);
        return;
    }

    if flush.swap(false, Ordering::Relaxed) {
        while consumer.pop().is_ok() {}
    }

    for frame in data.chunks_mut(channels.max(1)) {
        match consumer.pop() {
            Ok(sample) => {
                let value = T::from_sample(sample);
                frame.fill(value);
            }
            Err(_) => {
                frame.fill(T::EQUILIBRIUM);
                stats.underruns.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats() -> AudioStats {
        AudioStats::default()
    }

    #[test]
    fn capacity_is_a_bounded_fraction_of_a_second() {
        assert_eq!(capacity_for(48_000), 12_000);
        assert_eq!(capacity_for(44_100), 11_025);
        assert_eq!(capacity_for(1), MIN_QUEUE_SAMPLES);
    }

    #[test]
    fn queue_preserves_order_and_reports_overruns() {
        let (mut producer, mut consumer) = RingBuffer::new(4);
        let stats = stats();
        assert_eq!(push_all(&mut producer, &[1.0, 2.0, 3.0], &stats), 0);
        assert_eq!(push_all(&mut producer, &[4.0, 5.0, 6.0], &stats), 2);
        assert_eq!(consumer.pop(), Ok(1.0));
        assert_eq!(consumer.pop(), Ok(2.0));
        assert_eq!(consumer.pop(), Ok(3.0));
        assert_eq!(consumer.pop(), Ok(4.0));
        assert!(consumer.pop().is_err());
        assert_eq!(stats.snapshot().overruns, 2);
    }

    #[test]
    fn render_duplicates_mono_into_every_channel() {
        let (mut producer, mut consumer) = RingBuffer::new(8);
        let stats = stats();
        push_all(&mut producer, &[1.0, 0.5, -0.5], &stats);
        let paused = AtomicBool::new(false);
        let flush = AtomicBool::new(false);
        let mut out = [0.0f32; 6];
        render(&mut out, 2, &mut consumer, &paused, &flush, &stats);
        assert_eq!(out, [1.0, 1.0, 0.5, 0.5, -0.5, -0.5]);
        assert_eq!(stats.snapshot().underruns, 0);
    }

    #[test]
    fn underrun_writes_silence_and_counts_frames() {
        let (_producer, mut consumer) = RingBuffer::new(8);
        let stats = stats();
        let paused = AtomicBool::new(false);
        let flush = AtomicBool::new(false);
        let mut out = [1.0f32; 4];
        render(&mut out, 2, &mut consumer, &paused, &flush, &stats);
        assert_eq!(out, [0.0; 4]);
        assert_eq!(stats.snapshot().underruns, 2);
    }

    #[test]
    fn pause_writes_silence_without_counting_underruns() {
        let (mut producer, mut consumer) = RingBuffer::new(8);
        let stats = stats();
        push_all(&mut producer, &[0.7, 0.8], &stats);
        let paused = AtomicBool::new(true);
        let flush = AtomicBool::new(false);
        let mut out = [1.0f32; 2];
        render(&mut out, 1, &mut consumer, &paused, &flush, &stats);
        assert_eq!(out, [0.0, 0.0]);
        let snapshot = stats.snapshot();
        assert_eq!(snapshot.underruns, 0);
        assert_eq!(snapshot.paused_frames, 1);
        assert_eq!(consumer.slots(), 2, "queued audio survives pause");
    }

    #[test]
    fn flush_discards_samples_produced_before_a_pause() {
        let (mut producer, mut consumer) = RingBuffer::new(8);
        let stats = stats();
        push_all(&mut producer, &[0.1, 0.2, 0.3], &stats);
        let paused = AtomicBool::new(false);
        let flush = AtomicBool::new(true);
        let mut out = [1.0f32; 2];
        render(&mut out, 1, &mut consumer, &paused, &flush, &stats);
        assert_eq!(consumer.slots(), 0, "stale samples are drained");
        assert_eq!(out, [0.0, 0.0], "the flush buffer is silent");
        assert!(!flush.load(Ordering::Relaxed), "flush is one-shot");
    }

    #[test]
    fn integer_formats_convert_within_range() {
        let (mut producer, mut consumer) = RingBuffer::new(8);
        let stats = stats();
        push_all(&mut producer, &[0.5, -0.5, 2.0], &stats);
        let paused = AtomicBool::new(false);
        let flush = AtomicBool::new(false);
        let mut out = [0i16; 3];
        render(&mut out, 1, &mut consumer, &paused, &flush, &stats);
        assert!(out[0] > 15_000 && out[0] < 17_000, "{out:?}");
        assert!(out[1] < 0, "{out:?}");
        assert_eq!(out[2], i16::MAX, "peaks are clamped, not wrapped");

        let (mut producer, mut consumer) = RingBuffer::new(8);
        push_all(&mut producer, &[0.0], &stats);
        let mut out = [0u16; 1];
        render(&mut out, 1, &mut consumer, &paused, &flush, &stats);
        assert!((out[0] as i32 - 32_768).abs() < 64, "{out:?}");
    }
}
