//! egui/eframe presentation for the Milestone 2 vertical slice.
//!
//! Presentation is not the clock. The worker owns region pacing, audio, battery flushing and
//! save-state disk access; this layer draws the newest frame, forwards input/commands and exposes
//! the region/slot/status controls.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eframe::egui;
use famcore_core::{Button, FRAME_HEIGHT, FRAME_WIDTH, Region};
use famcore_persistence::{Preview, SlotStatus};

use crate::session::RomSource;
use crate::worker::{Worker, WorkerConfig};

/// Set when a `--smoke-frames` run could not load or run its ROM.
pub static SMOKE_FAILED: AtomicBool = AtomicBool::new(false);
/// Set when a `--smoke-frames` run actually reached its frame target.
pub static SMOKE_COMPLETED: AtomicBool = AtomicBool::new(false);

enum State {
    Running(Box<Worker>),
    Failed { rom: String, message: String },
}

/// The application window.
pub struct FamCoreApp {
    state: State,
    texture: Option<egui::TextureHandle>,
    preview_texture: Option<egui::TextureHandle>,
    preview_revision: u64,
    preview_slot: u8,
    active_slot: u8,
    slot_status: Option<SlotStatus>,
    status_revision: u64,
    audio_status: String,
    renderer: String,
    gl_version: String,
    last_sequence: u64,
    updates: u64,
    smoke_frames: Option<u64>,
    smoke_start_frames: u64,
    smoke_finished: bool,
}

impl FamCoreApp {
    /// Builds the app, loads the ROM and starts the emulation worker.
    #[must_use]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        source: RomSource,
        region: Region,
        auto_resume: bool,
        data_root: std::path::PathBuf,
        smoke_frames: Option<u64>,
    ) -> Self {
        let (renderer, gl_version) = gl_info(cc);
        let config = WorkerConfig {
            region,
            auto_resume,
            data_root,
        };
        let (state, audio_status, slot_status) = match Worker::spawn(&source, &config) {
            Ok(worker) => {
                let status = worker.audio_status().to_owned();
                let slot_status = worker.slot_status(0);
                (State::Running(Box::new(worker)), status, Some(slot_status))
            }
            Err(err) => (
                State::Failed {
                    rom: source.label(),
                    message: err.to_string(),
                },
                "Audio: not started".to_owned(),
                None,
            ),
        };

        let smoke_start_frames = match &state {
            State::Running(worker) => worker.frames(),
            State::Failed { .. } => 0,
        };
        let mut app = Self {
            state,
            texture: None,
            preview_texture: None,
            preview_revision: 0,
            preview_slot: 0,
            active_slot: 0,
            slot_status,
            status_revision: 0,
            audio_status,
            renderer,
            gl_version,
            last_sequence: 0,
            updates: 0,
            smoke_frames,
            smoke_start_frames,
            smoke_finished: false,
        };
        app.apply_slot_preview(&cc.egui_ctx);
        app
    }

    fn handle_input(&self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.focused);
        let events = ctx.input(|i| i.events.clone());
        let shift = ctx.input(|i| i.modifiers.shift);
        let State::Running(worker) = &self.state else {
            return;
        };
        if !focused {
            worker.release_all();
            return;
        }
        for event in events {
            if let egui::Event::Key {
                key,
                pressed,
                repeat,
                ..
            } = event
            {
                if repeat {
                    continue;
                }
                if let Some(button) = map_key(key) {
                    worker.set_button(button, pressed);
                }
            }
        }
        worker.set_button(Button::Select, shift);
    }

    fn toggle_pause(&mut self) {
        if let State::Running(worker) = &self.state {
            worker.set_paused(!worker.is_paused());
        }
    }

    fn advance(&mut self, ctx: &egui::Context) {
        let paused = matches!(&self.state, State::Running(worker) if worker.is_paused());
        {
            let Self {
                state,
                texture,
                last_sequence,
                updates,
                ..
            } = self;
            if let State::Running(worker) = state {
                let sequence = worker.sequence();
                if sequence != *last_sequence
                    && let Some(frame) = worker.frame()
                {
                    *last_sequence = sequence;
                    *updates += 1;
                    Self::upload_frame(ctx, texture, &frame);
                }
            }
        }
        let current_slot = self.active_slot;
        if let State::Running(worker) = &self.state {
            let revision = worker.status_revision();
            if revision != self.status_revision {
                self.status_revision = revision;
                self.slot_status = Some(worker.slot_status(current_slot));
            }
            if should_refresh_preview(
                current_slot,
                self.preview_slot,
                revision,
                self.preview_revision,
            ) {
                let preview = preview_for_slot_status(self.slot_status.as_ref()).or_else(|| {
                    if self.slot_status.is_none() {
                        worker.preview()
                    } else {
                        None
                    }
                });
                self.preview_texture = preview
                    .as_ref()
                    .map(|preview| Self::preview_texture(ctx, preview));
                self.preview_slot = current_slot;
                self.preview_revision = revision;
            }
        }
        let wait = if paused {
            Duration::from_millis(100)
        } else {
            match &self.state {
                State::Running(worker) => Duration::from_nanos(worker.frame_nanos()),
                State::Failed { .. } => Duration::from_millis(100),
            }
        };
        ctx.request_repaint_after(wait);
    }

    fn apply_slot_preview(&mut self, ctx: &egui::Context) {
        self.preview_texture = preview_for_slot_status(self.slot_status.as_ref())
            .as_ref()
            .map(|preview| Self::preview_texture(ctx, preview));
    }

    fn upload_frame(ctx: &egui::Context, texture: &mut Option<egui::TextureHandle>, frame: &[u8]) {
        let image = egui::ColorImage::from_rgba_unmultiplied([FRAME_WIDTH, FRAME_HEIGHT], frame);
        match texture {
            Some(texture) => texture.set(image, egui::TextureOptions::NEAREST),
            None => {
                *texture =
                    Some(ctx.load_texture("famcore-frame", image, egui::TextureOptions::NEAREST));
            }
        }
    }

    fn preview_texture(ctx: &egui::Context, preview: &Preview) -> egui::TextureHandle {
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [usize::from(preview.width), usize::from(preview.height)],
            &preview.rgba,
        );
        ctx.load_texture("famcore-preview", image, egui::TextureOptions::NEAREST)
    }

    fn draw(&mut self, ctx: &egui::Context) {
        let mut toggle = false;
        let mut new_region = None;
        let mut save_slot = None;
        let mut load_slot = None;
        let mut slot_changed = false;

        egui::TopBottomPanel::top("controls").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                let paused = matches!(&self.state, State::Running(worker) if worker.is_paused());
                let can_control = matches!(&self.state, State::Running(_));
                if ui
                    .add_enabled(
                        can_control,
                        egui::Button::new(if paused { "Resume" } else { "Pause" }),
                    )
                    .clicked()
                {
                    toggle = true;
                }
                ui.label(if paused { "Paused" } else { "Running" });
                ui.separator();
                ui.label(match &self.state {
                    State::Running(worker) => worker.rom_name(),
                    State::Failed { .. } => "no ROM",
                });
                ui.separator();
                ui.label(&self.audio_status);
                if let State::Running(worker) = &self.state {
                    let current = worker.region();
                    egui::ComboBox::from_id_salt("region")
                        .selected_text(region_name(current))
                        .show_ui(ui, |ui| {
                            for region in [Region::Auto, Region::Ntsc, Region::Pal] {
                                if ui
                                    .selectable_label(current == region, region_name(region))
                                    .clicked()
                                {
                                    new_region = Some(region);
                                }
                            }
                        });
                    ui.label(format!("{} ns/frame", worker.frame_nanos()));
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Renderer: {}", self.renderer));
                ui.label(format!("GL: {}", self.gl_version));
                ui.separator();
                ui.label("Slot:");
                egui::ComboBox::from_id_salt("slot")
                    .selected_text(self.active_slot.to_string())
                    .show_ui(ui, |ui| {
                        for slot in 0..=9u8 {
                            if ui
                                .selectable_label(self.active_slot == slot, slot.to_string())
                                .clicked()
                            {
                                self.active_slot = slot;
                                slot_changed = true;
                            }
                        }
                    });
                if ui.button("Save").clicked() {
                    save_slot = Some(self.active_slot);
                }
                if ui.button("Load").clicked() {
                    load_slot = Some(self.active_slot);
                }
            });
        });
        if toggle {
            self.toggle_pause();
        }
        if let Some(region) = new_region
            && let State::Running(worker) = &self.state
        {
            worker.set_region(region);
        }
        if let Some(slot) = save_slot
            && let State::Running(worker) = &self.state
        {
            worker.save_slot(slot);
        }
        if let Some(slot) = load_slot
            && let State::Running(worker) = &self.state
        {
            worker.load_slot(slot);
        }
        if slot_changed {
            if let State::Running(worker) = &self.state {
                self.slot_status = Some(worker.slot_status(self.active_slot));
                self.preview_revision = worker.status_revision();
            }
            self.apply_slot_preview(ctx);
            self.preview_slot = self.active_slot;
        }

        egui::SidePanel::right("state-panel")
            .resizable(false)
            .default_width(200.0)
            .show(ctx, |ui| {
                ui.heading("Save state");
                if let Some(texture) = &self.preview_texture {
                    ui.add(
                        egui::Image::new(egui::load::SizedTexture::new(
                            texture.id(),
                            egui::vec2(
                                f32::from(famcore_persistence::MAX_PREVIEW_WIDTH) * 2.0,
                                f32::from(famcore_persistence::MAX_PREVIEW_HEIGHT) * 2.0,
                            ),
                        ))
                        .maintain_aspect_ratio(true),
                    );
                }
                if let State::Running(worker) = &self.state {
                    ui.label(format!("Region: {}", region_name(worker.region())));
                    ui.label(format!("Frame {}", worker.frames()));
                    ui.label(format!("Slot {}", self.active_slot));
                    match &self.slot_status {
                        Some(SlotStatus::Empty) => ui.label("Slot empty"),
                        Some(SlotStatus::Ready(summary)) => ui.label(format!(
                            "{} / frame {} / unix {}",
                            summary.region.as_str(),
                            summary.frame,
                            summary.timestamp
                        )),
                        Some(SlotStatus::Corrupt(err)) => {
                            ui.colored_label(egui::Color32::LIGHT_RED, format!("Corrupt: {err}"))
                        }
                        None => ui.label("—"),
                    };
                    if let Some(message) = worker.status() {
                        ui.separator();
                        ui.label(message);
                    }
                    if let Some(error) = worker.battery_error() {
                        ui.colored_label(egui::Color32::LIGHT_RED, error);
                    }
                }
            });

        egui::CentralPanel::default().show(ctx, |ui| match &self.state {
            State::Failed { rom, message } => {
                ui.vertical_centered(|ui| {
                    ui.add_space(48.0);
                    ui.heading("FamCore could not start the ROM");
                    ui.label(rom);
                    ui.colored_label(egui::Color32::LIGHT_RED, message);
                });
            }
            State::Running(worker) => {
                if let Some(texture) = &self.texture {
                    let available = ui.available_size();
                    let scale = (available.x / FRAME_WIDTH as f32)
                        .min(available.y / FRAME_HEIGHT as f32)
                        .floor()
                        .max(1.0);
                    let size = egui::vec2(FRAME_WIDTH as f32 * scale, FRAME_HEIGHT as f32 * scale);
                    ui.centered_and_justified(|ui| {
                        ui.add(egui::Image::new(egui::load::SizedTexture::new(
                            texture.id(),
                            size,
                        )));
                    });
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label(if worker.is_paused() {
                            "Paused before the first frame"
                        } else {
                            "Waiting for the first frame..."
                        });
                    });
                }
            }
        });

        egui::TopBottomPanel::bottom("diagnostics").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| match &self.state {
                State::Running(worker) => {
                    ui.label(format!("Frame {}", worker.frames()));
                    ui.label(format!(
                        "{} / {:.4} Hz",
                        region_name(worker.region()),
                        1_000_000_000.0 / worker.frame_nanos() as f64
                    ));
                    ui.label(format!(
                        "Emulation {:.2} ms",
                        worker.frame_time_us() as f64 / 1000.0
                    ));
                    if let Some(error) = worker.error() {
                        ui.colored_label(egui::Color32::LIGHT_RED, error);
                    }
                    if worker.sample_rate() > 0 {
                        let stats = worker.audio_stats();
                        ui.label(format!(
                            "Audio {} Hz, {} ch, queue {} | underruns {} | overruns {}",
                            worker.sample_rate(),
                            worker.channels(),
                            worker.queue_capacity(),
                            stats.underruns,
                            stats.overruns
                        ));
                    } else {
                        ui.label("Audio: silent");
                    }
                }
                State::Failed { .. } => {
                    ui.label("Emulation not running");
                }
            });
        });
    }

    fn maybe_finish_smoke(&mut self, ctx: &egui::Context) {
        let Some(target) = self.smoke_frames else {
            return;
        };
        if self.smoke_finished {
            return;
        }
        match &self.state {
            State::Running(worker) if worker.error().is_some() => {
                self.smoke_finished = true;
                SMOKE_FAILED.store(true, Ordering::Relaxed);
                println!(
                    "FAMCORE_SMOKE failed error={:?} rss_kb={}",
                    worker.error().unwrap_or_default(),
                    rss_kb()
                );
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            State::Running(worker)
                if frames_since_start(worker.frames(), self.smoke_start_frames) >= target =>
            {
                self.smoke_finished = true;
                SMOKE_COMPLETED.store(true, Ordering::Relaxed);
                let stats = worker.audio_stats();
                println!(
                    "FAMCORE_SMOKE renderer={:?} gl={:?} frames={} updates={} region={} rom={:?} paused={} status={:?} audio={:?} rate={} underruns={} overruns={} rss_kb={}",
                    self.renderer,
                    self.gl_version,
                    worker.frames(),
                    self.updates,
                    region_name(worker.region()),
                    worker.rom_name(),
                    worker.is_paused(),
                    worker.status(),
                    worker.audio_status(),
                    worker.sample_rate(),
                    stats.underruns,
                    stats.overruns,
                    rss_kb()
                );
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            State::Failed { message, .. } => {
                self.smoke_finished = true;
                SMOKE_FAILED.store(true, Ordering::Relaxed);
                println!("FAMCORE_SMOKE failed error={message:?} rss_kb={}", rss_kb());
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _ => {}
        }
    }
}

impl eframe::App for FamCoreApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_input(ctx);
        self.advance(ctx);
        self.draw(ctx);
        self.maybe_finish_smoke(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let State::Running(worker) = &mut self.state {
            worker.shutdown();
        }
    }
}

fn map_key(key: egui::Key) -> Option<Button> {
    Some(match key {
        egui::Key::ArrowUp => Button::Up,
        egui::Key::ArrowDown => Button::Down,
        egui::Key::ArrowLeft => Button::Left,
        egui::Key::ArrowRight => Button::Right,
        egui::Key::Z => Button::B,
        egui::Key::X => Button::A,
        egui::Key::Enter => Button::Start,
        _ => return None,
    })
}

fn preview_for_slot_status(slot_status: Option<&SlotStatus>) -> Option<Preview> {
    match slot_status {
        Some(SlotStatus::Ready(summary)) => summary.preview.clone(),
        Some(SlotStatus::Empty | SlotStatus::Corrupt(_)) | None => None,
    }
}

fn should_refresh_preview(
    selected_slot: u8,
    cached_slot: u8,
    status_revision: u64,
    cached_revision: u64,
) -> bool {
    selected_slot != cached_slot || status_revision != cached_revision
}

fn frames_since_start(frames: u64, start: u64) -> u64 {
    frames.saturating_sub(start)
}

fn region_name(region: Region) -> &'static str {
    match region {
        Region::Auto => "Auto",
        Region::Ntsc => "NTSC",
        Region::Pal => "PAL",
    }
}

#[allow(unsafe_code)] // One justified GL query: `glow` exposes parameter strings as unsafe.
fn gl_info(cc: &eframe::CreationContext<'_>) -> (String, String) {
    use eframe::glow::HasContext as _;
    match &cc.gl {
        // SAFETY: eframe calls the app creator with the Glow context current on this thread, and
        // these parameters only read driver-owned strings. No GL object is created or bound.
        Some(gl) => unsafe {
            (
                gl.get_parameter_string(eframe::glow::RENDERER),
                gl.get_parameter_string(eframe::glow::VERSION),
            )
        },
        None => ("unavailable".to_owned(), "unavailable".to_owned()),
    }
}

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status.lines().find_map(|line| {
                line.strip_prefix("VmRSS:")
                    .and_then(|rest| rest.split_whitespace().next())
                    .and_then(|value| value.parse().ok())
            })
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_map_covers_the_documented_bindings() {
        assert_eq!(map_key(egui::Key::ArrowUp), Some(Button::Up));
        assert_eq!(map_key(egui::Key::ArrowDown), Some(Button::Down));
        assert_eq!(map_key(egui::Key::ArrowLeft), Some(Button::Left));
        assert_eq!(map_key(egui::Key::ArrowRight), Some(Button::Right));
        assert_eq!(map_key(egui::Key::Z), Some(Button::B));
        assert_eq!(map_key(egui::Key::X), Some(Button::A));
        assert_eq!(map_key(egui::Key::Enter), Some(Button::Start));
        assert_eq!(map_key(egui::Key::Space), None);
    }

    #[test]
    fn smoke_frames_are_relative_to_the_resumed_state() {
        assert_eq!(frames_since_start(122, 122), 0);
        assert_eq!(frames_since_start(132, 122), 10);
        assert_eq!(frames_since_start(5, 122), 0);
    }

    #[test]
    fn slot_switch_invalidates_preview_even_when_status_revision_is_unchanged() {
        assert!(should_refresh_preview(1, 0, 7, 7));
        assert!(should_refresh_preview(0, 0, 8, 7));
        assert!(!should_refresh_preview(0, 0, 7, 7));
    }

    #[test]
    fn preview_is_taken_from_the_selected_slot_and_cleared_for_empty_or_corrupt_slots() {
        use famcore_persistence::{SlotId, StateRegion, StateSummary};

        let first = Preview::new(1, 1, vec![1, 2, 3, 4]).expect("first preview");
        let second = Preview::new(1, 1, vec![5, 6, 7, 8]).expect("second preview");
        let ready = |preview: Preview, slot| {
            SlotStatus::Ready(StateSummary {
                region: StateRegion::Ntsc,
                mapper: 0,
                submapper: 0,
                slot: SlotId::Manual(slot),
                frame: u64::from(slot),
                timestamp: 0,
                preview: Some(preview),
            })
        };
        let first_slot = ready(first.clone(), 0);
        let second_slot = ready(second.clone(), 1);

        assert_eq!(preview_for_slot_status(Some(&first_slot)), Some(first));
        assert_eq!(preview_for_slot_status(Some(&second_slot)), Some(second));
        assert_eq!(preview_for_slot_status(Some(&SlotStatus::Empty)), None);
        assert_eq!(
            preview_for_slot_status(Some(&SlotStatus::Corrupt("bad checksum".to_owned()))),
            None
        );
    }

    #[test]
    fn region_names_cover_the_supported_modes() {
        assert_eq!(region_name(Region::Auto), "Auto");
        assert_eq!(region_name(Region::Ntsc), "NTSC");
        assert_eq!(region_name(Region::Pal), "PAL");
    }
}
