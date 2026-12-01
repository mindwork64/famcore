//! Dedicated emulation and audio producer thread.
//!
//! Presentation is deliberately not the clock. This thread advances one NTSC frame per monotonic
//! deadline, pushes that frame's APU samples into the bounded audio queue, and publishes the
//! latest RGBA frame for the UI to display. A slow display update can skip presentation frames;
//! it cannot slow the emulated console or starve audio.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use famcore_audio::{AudioOutput, AudioStats, AudioStatsSnapshot};
use famcore_core::Button;

use crate::session::{RomSource, Session, SessionError};

/// One NTSC NES frame: 1 / 60.0988 Hz, rounded to integer nanoseconds.
pub const NTSC_FRAME: Duration = Duration::from_nanos(16_639_267);

enum Command {
    Button(Button, bool),
    ReleaseAll,
    Pause,
    Resume,
    Stop,
}

/// A running emulation/audio thread.
pub struct Worker {
    tx: Sender<Command>,
    join: Option<JoinHandle<()>>,
    frames: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    sequence: Arc<AtomicU64>,
    frame: Arc<Mutex<Vec<u8>>>,
    stats: Option<Arc<AudioStats>>,
    frame_time_us: Arc<AtomicU64>,
    sample_rate: u32,
    channels: u16,
    queue_capacity: usize,
    audio_status: String,
    rom_name: String,
}

impl Worker {
    /// Loads the ROM and starts the emulation thread. Audio failure is reported, not fatal.
    ///
    /// # Errors
    ///
    /// Propagates [`SessionError`] when the ROM cannot be read or validated.
    pub fn spawn(source: &RomSource) -> Result<Self, SessionError> {
        let mut session = Session::load(source)?;

        let rom_name = source.label();
        let (audio, audio_status, sample_rate, channels, queue_capacity) = match AudioOutput::new()
        {
            Ok(output) => {
                let rate = output.sample_rate();
                let status = match session.set_audio_sample_rate(rate as f32) {
                    Ok(()) => format!(
                        "Audio: {rate} Hz, {} ch, {:?}",
                        output.channels(),
                        output.sample_format()
                    ),
                    Err(err) => format!("Audio: {rate} Hz (APU rate rejected: {err})"),
                };
                let channels = output.channels();
                let capacity = output.capacity();
                (Some(output), status, rate, channels, capacity)
            }
            Err(err) => (None, format!("Audio unavailable: {err}"), 0, 0, 0),
        };

        let stats = audio.as_ref().map(AudioOutput::stats_handle);
        let frames = Arc::new(AtomicU64::new(0));
        let paused = Arc::new(AtomicBool::new(false));
        let error = Arc::new(Mutex::new(None));
        let sequence = Arc::new(AtomicU64::new(0));
        let frame = Arc::new(Mutex::new(vec![0u8; famcore_core::FRAME_RGBA_BYTES]));
        let frame_time_us = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();

        let thread_frames = Arc::clone(&frames);
        let thread_paused = Arc::clone(&paused);
        let thread_error = Arc::clone(&error);
        let thread_sequence = Arc::clone(&sequence);
        let thread_frame = Arc::clone(&frame);
        let thread_time = Arc::clone(&frame_time_us);
        let join = thread::Builder::new()
            .name("famcore-emulation".to_owned())
            .spawn(move || {
                run(
                    session,
                    audio,
                    thread_frames,
                    thread_paused,
                    thread_error,
                    thread_sequence,
                    thread_frame,
                    thread_time,
                    rx,
                );
            })
            .map_err(|err| SessionError::Thread(err.to_string()))?;

        Ok(Self {
            tx,
            join: Some(join),
            frames,
            paused,
            error,
            sequence,
            frame,
            stats,
            frame_time_us,
            sample_rate,
            channels,
            queue_capacity,
            audio_status,
            rom_name,
        })
    }

    /// Presses or releases a Player 1 button.
    pub fn set_button(&self, button: Button, pressed: bool) {
        let _ = self.tx.send(Command::Button(button, pressed));
    }

    /// Releases every Player 1 button.
    pub fn release_all(&self) {
        let _ = self.tx.send(Command::ReleaseAll);
    }

    /// Pauses or resumes frame production and audio.
    pub fn set_paused(&self, paused: bool) {
        let _ = self.tx.send(if paused {
            Command::Pause
        } else {
            Command::Resume
        });
    }

    /// Whether the worker is currently paused.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Frames completed since the ROM was loaded.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }

    /// A fatal emulation error, if one occurred.
    #[must_use]
    pub fn error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|error| error.clone())
    }

    /// Loaded ROM label.
    #[must_use]
    pub fn rom_name(&self) -> &str {
        &self.rom_name
    }

    /// Audio queue capacity in mono samples.
    #[must_use]
    pub const fn queue_capacity(&self) -> usize {
        self.queue_capacity
    }

    /// Audio device status text.
    #[must_use]
    pub fn audio_status(&self) -> &str {
        &self.audio_status
    }

    /// Negotiated sample rate, or 0 when no device opened.
    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Negotiated channel count, or 0 when no device opened.
    #[must_use]
    pub const fn channels(&self) -> u16 {
        self.channels
    }

    /// Audio queue/underrun counters.
    #[must_use]
    pub fn audio_stats(&self) -> AudioStatsSnapshot {
        self.stats
            .as_ref()
            .map_or_else(AudioStatsSnapshot::default, |stats| stats.snapshot())
    }

    /// Last frame's emulation time in microseconds.
    #[must_use]
    pub fn frame_time_us(&self) -> u64 {
        self.frame_time_us.load(Ordering::Relaxed)
    }

    /// Sequence number of the newest published frame; 0 means no frame yet.
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.sequence.load(Ordering::Acquire)
    }

    /// A copy of the newest published frame.
    pub fn frame(&self) -> Option<Vec<u8>> {
        if self.sequence() == 0 {
            return None;
        }
        Some(self.frame.lock().ok()?.clone())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run(
    mut session: Session,
    mut audio: Option<AudioOutput>,
    frames: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    sequence: Arc<AtomicU64>,
    frame: Arc<Mutex<Vec<u8>>>,
    frame_time: Arc<AtomicU64>,
    rx: mpsc::Receiver<Command>,
) {
    let mut next = Instant::now();
    loop {
        let mut stop = false;
        while let Ok(command) = rx.try_recv() {
            match command {
                Command::Button(button, pressed) => session.set_button(button, pressed),
                Command::ReleaseAll => session.release_all(),
                Command::Pause => {
                    session.pause();
                    if let Some(audio) = &audio {
                        audio.set_paused(true);
                    }
                    paused.store(true, Ordering::Relaxed);
                }
                Command::Resume => {
                    session.resume();
                    if let Some(audio) = &audio {
                        audio.set_paused(false);
                    }
                    paused.store(false, Ordering::Relaxed);
                    next = Instant::now();
                }
                Command::Stop => stop = true,
            }
        }
        if stop {
            return;
        }
        if session.is_paused() {
            thread::sleep(Duration::from_millis(10));
            continue;
        }

        let now = Instant::now();
        if now < next {
            thread::sleep(next - now);
            continue;
        }

        let started = Instant::now();
        if !session.run_frame() {
            if let Ok(mut error) = error.lock() {
                *error = session.error().map(str::to_owned);
            }
            if let Some(audio) = &audio {
                audio.set_paused(true);
            }
            paused.store(true, Ordering::Relaxed);
            continue;
        }
        frame_time.store(
            u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
        let completed = session.frames();
        frames.store(completed, Ordering::Relaxed);
        if let Ok(mut buffer) = frame.lock() {
            buffer.clear();
            buffer.extend_from_slice(session.frame_rgba());
        }
        sequence.store(completed, Ordering::Release);
        if let Some(audio) = &mut audio {
            audio.push_samples(session.audio_samples());
        }
        next += NTSC_FRAME;

        // A host stall must not turn into a long burst; presentation deadlines may be dropped,
        // emulated cycles are never skipped.
        if Instant::now().duration_since(next) > NTSC_FRAME * 4 {
            next = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_produces_frames_and_pauses_without_losing_position() {
        let worker = Worker::spawn(&RomSource::Demo).expect("worker starts");
        let deadline = Instant::now() + Duration::from_secs(5);
        while worker.frames() < 5 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(worker.frames() >= 5, "frames={}", worker.frames());

        worker.set_paused(true);
        thread::sleep(Duration::from_millis(50));
        let paused_at = worker.frames();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(paused_at, worker.frames(), "pause must stop production");

        worker.set_paused(false);
        thread::sleep(Duration::from_millis(100));
        assert!(worker.frames() > paused_at, "resume must continue");
    }
}
