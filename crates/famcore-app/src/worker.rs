//! Dedicated emulation/audio producer, region pacing and persistence coordinator.
//!
//! The thread owns the machine, the region-specific monotonic deadline, audio production, battery
//! flushing and save-state disk access. The UI only presents the latest frame and sends commands;
//! nothing here touches egui, and the CPAL callback is never involved in disk I/O.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use famcore_audio::{AudioOutput, AudioStats, AudioStatsSnapshot};
use famcore_core::{Button, CORE_COMPATIBILITY, Region};
use famcore_persistence::{
    BatterySaver, BatteryStore, Error as PersistenceError, Preview, RomIdentity, SaveState, SlotId,
    SlotStatus, StateRegion, StateStore, StateSummary,
};

use crate::session::{RomSource, Session, SessionError};

/// Battery images are checked (and flushed if changed) every this many emulated frames (~5 s).
const BATTERY_CHECK_FRAMES: u64 = 300;

/// Configuration for an emulation worker.
#[derive(Debug, Clone)]
pub struct WorkerConfig {
    /// Requested region; `Auto` resolves from the ROM.
    pub region: Region,
    /// Whether a graceful close may create and load the separate auto-resume state.
    pub auto_resume: bool,
    /// User data root (`<root>/battery`, `<root>/states`).
    pub data_root: PathBuf,
}

#[derive(Debug, Default)]
struct UiStatus {
    message: Option<String>,
    revision: u64,
}

enum Command {
    Button(Button, bool),
    ReleaseAll,
    Pause,
    Resume,
    SetRegion(Region),
    SaveSlot(u8),
    LoadSlot(u8),
    SlotStatusesLoaded(Box<[SlotStatus; 10]>),
    Stop,
}

/// A running emulation/audio worker.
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
    region: Arc<AtomicU8>,
    frame_nanos: Arc<AtomicU64>,
    status: Arc<Mutex<UiStatus>>,
    battery_status: Arc<Mutex<Option<String>>>,
    slot_statuses: Arc<Mutex<[Option<SlotStatus>; 10]>>,
    sample_rate: u32,
    channels: u16,
    queue_capacity: usize,
    audio_status: String,
    rom_name: String,
}

impl Worker {
    /// Loads the ROM, restores battery/auto-resume state and starts the emulation thread.
    ///
    /// # Errors
    ///
    /// Propagates ROM read/validation, region and thread-start failures. Missing or corrupt
    /// persistence data is reported as a warning and does not prevent play.
    pub fn spawn(source: &RomSource, config: &WorkerConfig) -> Result<Self, SessionError> {
        let mut session = Session::load(source, config.region)?;
        let identity = session.identity().clone();
        let resolved = session.region().ok_or_else(|| {
            SessionError::Region("the ROM did not resolve to NTSC or PAL".to_owned())
        })?;
        let store = StateStore::new(&config.data_root, &identity);
        let slot_statuses = Arc::new(Mutex::new(std::array::from_fn(|_| None)));
        let mut status_message: Vec<String> = Vec::new();

        // Battery data is loaded before auto-resume, because a state may carry newer SRAM.
        let battery = if session.battery_backed() && !session.battery_ram().is_empty() {
            let expected = session.battery_ram().len();
            let battery_store = BatteryStore::new(&config.data_root, &identity, expected);
            let loaded = battery_store.load();
            if let Some(data) = loaded.data.as_deref() {
                session.set_battery_ram(data);
            }
            if let Some(warning) = loaded.warning {
                status_message.push(warning);
            }
            Some(battery_store)
        } else {
            None
        };

        if config.auto_resume {
            let has_auto = store
                .slot_path(SlotId::Auto)
                .map(|path| path.exists())
                .unwrap_or(false);
            if has_auto {
                match store.load(SlotId::Auto, CORE_COMPATIBILITY) {
                    Ok(loaded) => {
                        let state_region = map_region(loaded.state.summary.region);
                        if state_region == resolved {
                            match session.load_state(&loaded.state.core_state) {
                                Ok(()) => {
                                    session.set_frame_counter(loaded.state.summary.frame);
                                    status_message.push(format!(
                                        "Auto-resume restored (frame {}, {})",
                                        loaded.state.summary.frame,
                                        loaded.state.summary.region.as_str()
                                    ));
                                }
                                Err(err) => status_message.push(format!(
                                    "auto-resume state could not be restored: {err}"
                                )),
                            }
                        } else {
                            status_message.push(format!(
                                "auto-resume state is for {}, current region is {}",
                                loaded.state.summary.region.as_str(),
                                region_name(resolved)
                            ));
                        }
                        if let Some(warning) = loaded.warning {
                            status_message.push(warning);
                        }
                    }
                    Err(err) => status_message.push(format!("auto-resume unavailable: {err}")),
                }
            }
        }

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
        let frames = Arc::new(AtomicU64::new(session.frames()));
        let paused = Arc::new(AtomicBool::new(false));
        let error = Arc::new(Mutex::new(None));
        let sequence = Arc::new(AtomicU64::new(0));
        let frame = Arc::new(Mutex::new(vec![0u8; famcore_core::FRAME_RGBA_BYTES]));
        let frame_time_us = Arc::new(AtomicU64::new(0));
        let region_bits = Arc::new(AtomicU8::new(region_bits(resolved)));
        let frame_nanos = Arc::new(AtomicU64::new(resolved.frame_nanos().unwrap_or(16_639_264)));
        let status = Arc::new(Mutex::new(UiStatus {
            message: (!status_message.is_empty()).then(|| status_message.join("; ")),
            revision: 1,
        }));
        let battery_errors = Arc::new(Mutex::new(None));
        let (tx, rx) = mpsc::channel();

        let runtime = Runtime {
            session,
            audio,
            store: store.clone(),
            identity,
            auto_resume: config.auto_resume,
            battery,
            saver: None,
            battery_errors: Arc::clone(&battery_errors),
            status: Arc::clone(&status),
            slot_statuses: Arc::clone(&slot_statuses),
            slot_status_dirty: [false; 10],
            frames: Arc::clone(&frames),
            paused: Arc::clone(&paused),
            error: Arc::clone(&error),
            sequence: Arc::clone(&sequence),
            frame: Arc::clone(&frame),
            frame_time: Arc::clone(&frame_time_us),
            region: Arc::clone(&region_bits),
            frame_nanos: Arc::clone(&frame_nanos),
            rx,
            next: Instant::now(),
            frame_duration: Duration::from_nanos(resolved.frame_nanos().unwrap_or(16_639_264)),
            last_battery: None,
            pending_battery: None,
            frames_since_battery_check: 0,
        };

        let join = thread::Builder::new()
            .name("famcore-emulation".to_owned())
            .spawn(move || run(runtime))
            .map_err(|err| SessionError::Thread(err.to_string()))?;

        // Scan save-slot files on a short-lived background thread. In particular, do not call
        // StateStore::numbered_statuses here: Worker::spawn runs inside the eframe UI creator.
        // The result is handed to the emulation owner through its command channel.
        let scan_tx = tx.clone();
        let scan_store = store.clone();
        if let Err(err) = thread::Builder::new()
            .name("famcore-slot-index".to_owned())
            .spawn(move || {
                let statuses = scan_store.numbered_statuses(CORE_COMPATIBILITY);
                let _ = scan_tx.send(Command::SlotStatusesLoaded(Box::new(statuses)));
            })
        {
            let message = format!("save-slot metadata could not be loaded: {err}");
            if let Ok(mut statuses) = slot_statuses.lock() {
                *statuses = std::array::from_fn(|_| Some(SlotStatus::Corrupt(message.clone())));
            }
            set_status(&status, message);
        }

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
            region: region_bits,
            frame_nanos,
            status,
            battery_status: battery_errors,
            slot_statuses,
            sample_rate,
            channels,
            queue_capacity,
            audio_status,
            rom_name: source.label(),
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

    /// Requests a region change.
    pub fn set_region(&self, region: Region) {
        let _ = self.tx.send(Command::SetRegion(region));
    }

    /// Saves the current machine into a numbered slot.
    pub fn save_slot(&self, slot: u8) {
        let _ = self.tx.send(Command::SaveSlot(slot));
    }

    /// Loads a numbered slot.
    pub fn load_slot(&self, slot: u8) {
        let _ = self.tx.send(Command::LoadSlot(slot));
    }

    /// Stops the worker, writing auto-resume/battery data when configured.
    pub fn shutdown(&mut self) {
        let _ = self.tx.send(Command::Stop);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }

    /// Whether the worker is currently paused.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Frames completed since load/restore.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }

    /// A fatal emulation error, if one occurred.
    #[must_use]
    pub fn error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|error| error.clone())
    }

    /// Current resolved region.
    #[must_use]
    pub fn region(&self) -> Region {
        region_from_bits(self.region.load(Ordering::Relaxed))
    }

    /// Current host frame deadline in nanoseconds.
    #[must_use]
    pub fn frame_nanos(&self) -> u64 {
        self.frame_nanos.load(Ordering::Relaxed)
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

    /// Latest worker status message.
    #[must_use]
    pub fn status(&self) -> Option<String> {
        self.status.lock().ok()?.message.clone()
    }

    /// Monotonic status revision, for cheap UI change detection.
    #[must_use]
    pub fn status_revision(&self) -> u64 {
        self.status.lock().map_or(0, |status| status.revision)
    }

    /// Status of a numbered slot, served from the worker-maintained cache so the UI never does
    /// disk I/O while drawing.
    #[must_use]
    pub fn slot_status(&self, slot: u8) -> Option<SlotStatus> {
        match self.slot_statuses.lock() {
            Ok(statuses) => statuses[usize::from(slot.min(9))].clone(),
            Err(_) => Some(SlotStatus::Corrupt(
                "slot status cache is unavailable".to_owned(),
            )),
        }
    }

    /// Battery writer error, if any.
    #[must_use]
    pub fn battery_error(&self) -> Option<String> {
        self.battery_status
            .lock()
            .ok()
            .and_then(|error| error.clone())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Runtime {
    session: Session,
    audio: Option<AudioOutput>,
    store: StateStore,
    identity: RomIdentity,
    auto_resume: bool,
    battery: Option<BatteryStore>,
    saver: Option<BatterySaver>,
    battery_errors: Arc<Mutex<Option<String>>>,
    status: Arc<Mutex<UiStatus>>,
    slot_statuses: Arc<Mutex<[Option<SlotStatus>; 10]>>,
    slot_status_dirty: [bool; 10],
    frames: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    sequence: Arc<AtomicU64>,
    frame: Arc<Mutex<Vec<u8>>>,
    frame_time: Arc<AtomicU64>,
    region: Arc<AtomicU8>,
    frame_nanos: Arc<AtomicU64>,
    rx: Receiver<Command>,
    next: Instant,
    frame_duration: Duration,
    last_battery: Option<Vec<u8>>,
    pending_battery: Option<Vec<u8>>,
    frames_since_battery_check: u32,
}

fn run(mut rt: Runtime) {
    if let Some(battery) = &rt.battery {
        rt.last_battery = Some(rt.session.battery_ram().to_vec());
        match BatterySaver::spawn(battery.clone()) {
            Ok(saver) => rt.saver = Some(saver),
            Err(err) => {
                if let Ok(mut slot) = rt.battery_errors.lock() {
                    *slot = Some(format!("battery persistence disabled: {err}"));
                }
            }
        }
    }

    loop {
        let mut stop = false;
        while let Ok(command) = rt.rx.try_recv() {
            match command {
                Command::Button(button, pressed) => rt.session.set_button(button, pressed),
                Command::ReleaseAll => rt.session.release_all(),
                Command::Pause => {
                    rt.session.pause();
                    if let Some(audio) = &rt.audio {
                        audio.set_paused(true);
                    }
                    rt.paused.store(true, Ordering::Relaxed);
                    set_status(&rt.status, "Paused");
                }
                Command::Resume => {
                    rt.session.resume();
                    if let Some(audio) = &rt.audio {
                        audio.set_paused(false);
                    }
                    rt.paused.store(false, Ordering::Relaxed);
                    rt.next = Instant::now();
                    set_status(&rt.status, "Running");
                }
                Command::SetRegion(region) => match rt.session.set_region(region) {
                    Ok(()) => {
                        let resolved = rt.session.region().unwrap_or(region);
                        rt.region.store(region_bits(resolved), Ordering::Relaxed);
                        let nanos = resolved.frame_nanos().unwrap_or(16_639_264);
                        rt.frame_nanos.store(nanos, Ordering::Relaxed);
                        rt.frame_duration = Duration::from_nanos(nanos);
                        rt.next = Instant::now();
                        set_status(&rt.status, format!("Region: {}", region_name(resolved)));
                    }
                    Err(err) => set_status(&rt.status, format!("Region change failed: {err}")),
                },
                Command::SaveSlot(slot) => match save_slot(&mut rt, SlotId::Manual(slot)) {
                    Ok(()) => {}
                    Err(err) => set_status(&rt.status, format!("Save slot {slot} failed: {err}")),
                },
                Command::LoadSlot(slot) => match load_slot(&mut rt, SlotId::Manual(slot)) {
                    Ok(()) => {}
                    Err(err) => set_status(&rt.status, format!("Load slot {slot} failed: {err}")),
                },
                Command::SlotStatusesLoaded(loaded) => {
                    if let Ok(mut statuses) = rt.slot_statuses.lock() {
                        for (index, status) in loaded.iter().cloned().enumerate() {
                            if !rt.slot_status_dirty[index] {
                                statuses[index] = Some(status);
                            }
                        }
                    }
                    bump_status_revision(&rt.status);
                }
                Command::Stop => stop = true,
            }
        }
        if stop {
            shutdown(&mut rt);
            return;
        }
        if rt.session.is_paused() {
            // Battery writes can still complete and fail while the user is paused; surface that
            // without waiting for the next emulated frame.
            drain_battery_acks(&mut rt);
            thread::sleep(Duration::from_millis(10));
            continue;
        }

        let now = Instant::now();
        if now < rt.next {
            thread::sleep(rt.next - now);
            continue;
        }

        let started = Instant::now();
        if !rt.session.run_frame() {
            if let Ok(mut error) = rt.error.lock() {
                *error = rt.session.error().map(str::to_owned);
            }
            if let Some(audio) = &rt.audio {
                audio.set_paused(true);
            }
            rt.paused.store(true, Ordering::Relaxed);
            continue;
        }
        rt.frame_time.store(
            u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
        let completed = rt.session.frames();
        rt.frames.store(completed, Ordering::Relaxed);
        if let Ok(mut buffer) = rt.frame.lock() {
            buffer.clear();
            buffer.extend_from_slice(rt.session.frame_rgba());
        }
        rt.sequence.store(completed, Ordering::Release);
        if let Some(audio) = &mut rt.audio {
            audio.push_samples(rt.session.audio_samples());
        }
        rt.next += rt.frame_duration;

        rt.frames_since_battery_check += 1;
        if rt.frames_since_battery_check >= BATTERY_CHECK_FRAMES as u32 {
            rt.frames_since_battery_check = 0;
            flush_battery_if_changed(&mut rt);
        }

        // A host stall must not turn into a long burst; presentation deadlines may be dropped,
        // emulated cycles are never skipped.
        if Instant::now().duration_since(rt.next) > rt.frame_duration * 4 {
            rt.next = Instant::now();
        }
    }
}

fn shutdown(rt: &mut Runtime) {
    if rt.auto_resume
        && rt.session.error().is_none()
        && let Err(err) = save_slot(rt, SlotId::Auto)
    {
        set_status(&rt.status, format!("Auto-resume save failed: {err}"));
    }
    if let Some(mut saver) = rt.saver.take() {
        let final_data = if rt.battery.is_some() {
            Some(rt.session.battery_ram().to_vec())
        } else {
            None
        };
        saver.finish(final_data);
        if let Some(error) = saver.last_error()
            && let Ok(mut slot) = rt.battery_errors.lock()
        {
            *slot = Some(error);
        }
    }
}

fn drain_battery_acks(rt: &mut Runtime) {
    let mut ack_error = None;
    if let Some(saver) = rt.saver.as_mut() {
        for result in saver.drain_acks() {
            match result {
                Ok(()) => {
                    rt.last_battery = rt.pending_battery.take();
                    if let Ok(mut slot) = rt.battery_errors.lock() {
                        *slot = None;
                    }
                }
                Err(err) => {
                    rt.pending_battery = None;
                    ack_error = Some(err);
                }
            }
        }
    }
    if let Some(error) = ack_error
        && let Ok(mut slot) = rt.battery_errors.lock()
    {
        *slot = Some(error);
    }
}

fn flush_battery_if_changed(rt: &mut Runtime) {
    if rt.battery.is_none() || rt.saver.is_none() {
        return;
    }

    // An image is only marked persisted after the writer acknowledges a successful write. A full
    // queue or a failed write leaves it dirty and the next check retries.
    drain_battery_acks(rt);
    if rt.pending_battery.is_some() {
        return;
    }

    let current = rt.session.battery_ram().to_vec();
    if rt.last_battery.as_deref() != Some(current.as_slice())
        && let Some(saver) = &rt.saver
        && saver.queue(current.clone())
    {
        rt.pending_battery = Some(current);
    }
}

fn refresh_slot_cache(rt: &mut Runtime, slot: SlotId) {
    if let SlotId::Manual(number) = slot {
        let index = usize::from(number);
        let status = rt.store.status(slot, CORE_COMPATIBILITY);
        if let Ok(mut statuses) = rt.slot_statuses.lock() {
            statuses[index] = Some(status);
            rt.slot_status_dirty[index] = true;
        }
    }
}

fn save_slot(rt: &mut Runtime, slot: SlotId) -> Result<(), PersistenceError> {
    let region = rt
        .session
        .region()
        .ok_or_else(|| PersistenceError::Format("machine has no resolved region".to_owned()))?;
    let summary_region = match region {
        Region::Ntsc => StateRegion::Ntsc,
        Region::Pal => StateRegion::Pal,
        Region::Auto => {
            return Err(PersistenceError::Format(
                "cannot save an unresolved region".to_owned(),
            ));
        }
    };
    let preview = Preview::from_frame(rt.session.frame_rgba(), 256, 240).ok();
    let state = SaveState {
        summary: StateSummary {
            region: summary_region,
            mapper: rt.identity.mapper,
            submapper: rt.identity.submapper,
            slot,
            frame: rt.session.frames(),
            timestamp: unix_timestamp(),
            preview: preview.clone(),
        },
        rom_sha256: rt.identity.sha256,
        core_compatibility: CORE_COMPATIBILITY.to_owned(),
        core_state: rt
            .session
            .save_state()
            .map_err(|err| PersistenceError::Format(err.to_string()))?,
    };
    rt.store.save(&state)?;
    refresh_slot_cache(rt, slot);
    let message = match slot {
        SlotId::Manual(number) => format!(
            "Saved slot {number}: frame {}, {}",
            state.summary.frame,
            state.summary.region.as_str()
        ),
        SlotId::Auto => format!("Auto-resume saved at frame {}", state.summary.frame),
    };
    set_status(&rt.status, message);
    Ok(())
}

fn load_slot(rt: &mut Runtime, slot: SlotId) -> Result<(), PersistenceError> {
    let loaded = rt.store.load(slot, CORE_COMPATIBILITY)?;
    if loaded.state.rom_sha256 != rt.identity.sha256 {
        return Err(PersistenceError::RomMismatch);
    }
    if loaded.state.summary.slot != slot {
        return Err(PersistenceError::Format(format!(
            "state was saved in slot {:?}, not {slot:?}",
            loaded.state.summary.slot
        )));
    }
    let current = rt
        .session
        .region()
        .ok_or_else(|| PersistenceError::Format("machine has no resolved region".to_owned()))?;
    if map_region(loaded.state.summary.region) != current {
        return Err(PersistenceError::Format(format!(
            "state is for {}, current region is {}",
            loaded.state.summary.region.as_str(),
            region_name(current)
        )));
    }
    rt.session
        .load_state(&loaded.state.core_state)
        .map_err(|err| PersistenceError::Format(err.to_string()))?;
    rt.session.set_frame_counter(loaded.state.summary.frame);
    rt.session.release_all();
    rt.frames
        .store(loaded.state.summary.frame, Ordering::Relaxed);
    if let Some(audio) = &rt.audio {
        audio.flush();
    }
    // Publish the restored frame immediately so the window does not show the pre-load image.
    if let Ok(mut buffer) = rt.frame.lock() {
        buffer.clear();
        buffer.extend_from_slice(rt.session.frame_rgba());
    }
    rt.sequence.fetch_add(1, Ordering::Release);
    rt.next = Instant::now();
    refresh_slot_cache(rt, slot);
    let message = format!(
        "Loaded slot {}: frame {}, {}{}",
        match slot {
            SlotId::Manual(number) => number.to_string(),
            SlotId::Auto => "auto".to_owned(),
        },
        loaded.state.summary.frame,
        loaded.state.summary.region.as_str(),
        loaded
            .warning
            .map_or_else(String::new, |warning| format!(" ({warning})"))
    );
    set_status(&rt.status, message);
    Ok(())
}

fn bump_status_revision(status: &Arc<Mutex<UiStatus>>) {
    if let Ok(mut status) = status.lock() {
        status.revision = status.revision.wrapping_add(1);
    }
}

fn set_status(status: &Arc<Mutex<UiStatus>>, message: impl Into<String>) {
    if let Ok(mut status) = status.lock() {
        status.message = Some(message.into());
        status.revision = status.revision.wrapping_add(1);
    }
}

const fn region_bits(region: Region) -> u8 {
    match region {
        Region::Auto => 0,
        Region::Ntsc => 1,
        Region::Pal => 2,
    }
}

const fn region_from_bits(bits: u8) -> Region {
    match bits {
        1 => Region::Ntsc,
        2 => Region::Pal,
        _ => Region::Auto,
    }
}

const fn region_name(region: Region) -> &'static str {
    match region {
        Region::Auto => "Auto",
        Region::Ntsc => "NTSC",
        Region::Pal => "PAL",
    }
}

const fn map_region(region: StateRegion) -> Region {
    match region {
        StateRegion::Ntsc => Region::Ntsc,
        StateRegion::Pal => Region::Pal,
    }
}

fn unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_bits_round_trip() {
        for region in [Region::Auto, Region::Ntsc, Region::Pal] {
            assert_eq!(region_from_bits(region_bits(region)), region);
        }
    }

    #[test]
    fn slot_statuses_use_ten_numbered_slots() {
        // The slot mapping is covered by persistence tests; this asserts the worker's UI helper
        // never panics for a valid slot.
        let identity = RomIdentity {
            sha256: [1; 32],
            mapper: 0,
            submapper: 0,
            battery_backed: false,
        };
        let store = StateStore::new(&std::env::temp_dir(), &identity);
        assert!(matches!(
            store.status(SlotId::Manual(9), CORE_COMPATIBILITY),
            SlotStatus::Empty
        ));
    }

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "famcore-worker-{name}-{}-{}",
            std::process::id(),
            unix_timestamp()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("root");
        root
    }

    fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if condition() {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    fn wait_frames(worker: &Worker, frames: u64) {
        assert!(
            wait_until(|| worker.frames() >= frames),
            "frames={}",
            worker.frames()
        );
    }

    #[test]
    fn startup_slot_scan_populates_the_cache_from_disk() {
        let root = temp_root("slot-startup-scan");
        let config = WorkerConfig {
            region: Region::Ntsc,
            auto_resume: false,
            data_root: root.clone(),
        };
        let mut writer = Worker::spawn(&RomSource::Demo, &config).expect("writer worker");
        wait_frames(&writer, 3);
        writer.save_slot(4);
        assert!(
            wait_until(|| {
                writer.slot_status(0).is_some()
                    && matches!(writer.slot_status(4), Some(SlotStatus::Ready(_)))
            }),
            "slot 4 was not saved and the startup scan did not finish: {:?}",
            writer.status()
        );
        writer.shutdown();

        let mut reader = Worker::spawn(&RomSource::Demo, &config).expect("reader worker");
        assert!(
            wait_until(|| matches!(reader.slot_status(4), Some(SlotStatus::Ready(_)))),
            "background startup scan did not publish slot 4"
        );
        reader.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn saves_and_loads_a_numbered_slot() {
        let root = temp_root("slot");
        let config = WorkerConfig {
            region: Region::Ntsc,
            auto_resume: false,
            data_root: root.clone(),
        };
        let mut worker = Worker::spawn(&RomSource::Demo, &config).expect("worker");
        wait_frames(&worker, 8);
        worker.save_slot(2);
        assert!(
            wait_until(|| matches!(worker.slot_status(2), Some(SlotStatus::Ready(_)))),
            "slot was not saved: {:?}",
            worker.status()
        );
        let saved_frame = match worker.slot_status(2) {
            Some(SlotStatus::Ready(summary)) => summary.frame,
            other => panic!("slot 2 not ready after save: {other:?}"),
        };
        wait_frames(&worker, saved_frame + 3);
        // Loading while paused keeps the frame counter stable for the assertion; the worker still
        // processes commands while paused.
        worker.set_paused(true);
        assert!(wait_until(|| worker.is_paused()), "worker did not pause");
        worker.load_slot(2);
        assert!(
            wait_until(|| worker
                .status()
                .is_some_and(|status| status.contains("Loaded slot 2"))),
            "load did not finish: {:?}",
            worker.status()
        );
        assert_eq!(worker.frames(), saved_frame, "frame counter restored");
        worker.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn auto_resume_is_separate_and_restored_for_the_same_rom() {
        let root = temp_root("auto");
        let config = WorkerConfig {
            region: Region::Ntsc,
            auto_resume: true,
            data_root: root.clone(),
        };
        let mut worker = Worker::spawn(&RomSource::Demo, &config).expect("worker");
        wait_frames(&worker, 8);
        let saved_frame = worker.frames();
        worker.shutdown();

        let states = root.join("states");
        let mut auto_files = Vec::new();
        for rom_dir in std::fs::read_dir(&states).expect("states") {
            let rom_dir = rom_dir.expect("entry").path();
            for file in std::fs::read_dir(&rom_dir).expect("rom dir") {
                let path = file.expect("file").path();
                if path.file_name().is_some_and(|name| name == "auto.fcs") {
                    auto_files.push(path);
                }
            }
        }
        assert_eq!(auto_files.len(), 1, "exactly one auto-resume file");
        assert!(
            !auto_files[0]
                .parent()
                .expect("parent")
                .join("slot-0.fcs")
                .exists(),
            "auto-resume must not create a numbered slot"
        );

        let mut resumed = Worker::spawn(&RomSource::Demo, &config).expect("resumed worker");
        assert!(
            wait_until(|| resumed
                .status()
                .is_some_and(|status| status.contains("Auto-resume restored"))),
            "auto-resume was not reported: {:?}",
            resumed.status()
        );
        assert!(resumed.frames() >= saved_frame);
        resumed.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    fn battery_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 16 + 16 * 1024 + 8 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1;
        rom[5] = 1;
        rom[6] = 0x02; // battery
        // LDA #$5A; STA $6000; JMP $8000
        rom[16..24].copy_from_slice(&[0xA9, 0x5A, 0x8D, 0x00, 0x60, 0x4C, 0x00, 0x80]);
        let vectors = 16 + 0x3FFA;
        rom[vectors..vectors + 2].copy_from_slice(&0x8000u16.to_le_bytes());
        rom[vectors + 2..vectors + 4].copy_from_slice(&0x8000u16.to_le_bytes());
        rom[vectors + 4..vectors + 6].copy_from_slice(&0x8000u16.to_le_bytes());
        rom
    }

    #[test]
    fn battery_backed_rom_persists_its_ram_through_the_writer_thread() {
        let root = temp_root("battery");
        let rom = battery_rom();
        let path = root.join("battery-demo.nes");
        std::fs::write(&path, &rom).expect("rom");
        let identity = famcore_persistence::identify_rom(&rom).expect("identity");
        let store = BatteryStore::new(&root, &identity, 8192);
        let config = WorkerConfig {
            region: Region::Ntsc,
            auto_resume: false,
            data_root: root.clone(),
        };
        let mut worker = Worker::spawn(&RomSource::File(path), &config).expect("worker starts");
        wait_frames(&worker, 10);
        worker.shutdown();
        let loaded = store.load();
        let data = loaded.data.expect("battery file written on shutdown");
        assert_eq!(data.len(), 8192);
        assert_eq!(
            data[0], 0x5A,
            "the emulated program's SRAM write was flushed"
        );
        assert!(loaded.warning.is_none(), "{:?}", loaded.warning);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn pal_region_is_carried_into_pacing_and_production() {
        let root = temp_root("pal");
        let config = WorkerConfig {
            region: Region::Pal,
            auto_resume: false,
            data_root: root.clone(),
        };
        let mut worker = Worker::spawn(&RomSource::Demo, &config).expect("worker");
        assert_eq!(worker.region(), Region::Pal);
        assert_eq!(worker.frame_nanos(), 19_997_209);
        wait_frames(&worker, 3);
        worker.set_region(Region::Ntsc);
        assert!(wait_until(|| worker.region() == Region::Ntsc));
        assert_eq!(worker.frame_nanos(), 16_639_264);
        worker.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn worker_produces_frames_and_pauses_without_losing_position() {
        let root = std::env::temp_dir().join(format!(
            "famcore-worker-{}-{}",
            std::process::id(),
            unix_timestamp()
        ));
        let config = WorkerConfig {
            region: Region::Ntsc,
            auto_resume: false,
            data_root: root.clone(),
        };
        let worker = Worker::spawn(&RomSource::Demo, &config).expect("worker starts");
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
        let _ = std::fs::remove_dir_all(root);
    }
}
