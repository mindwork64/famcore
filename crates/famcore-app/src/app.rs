//! egui/eframe presentation for the Milestone 1 vertical slice.
//!
//! Presentation is not the clock. The emulation/audio thread owns the monotonic NTSC schedule
//! and publishes the newest frame; this layer only draws that frame, forwards input and shows
//! diagnostics. A slow display update skips presentation frames, never emulated cycles.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eframe::egui;
use famcore_core::{Button, FRAME_HEIGHT, FRAME_WIDTH};

use crate::session::RomSource;
use crate::worker::{NTSC_FRAME, Worker};

/// Set when a `--smoke-frames` run could not load or run its ROM. `main` turns this into a
/// non-zero process status; a window that closes is not by itself a passing smoke run.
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
    audio_status: String,
    renderer: String,
    gl_version: String,
    last_sequence: u64,
    updates: u64,
    smoke_frames: Option<u64>,
    smoke_finished: bool,
}

impl FamCoreApp {
    /// Builds the app, loads the ROM and starts the emulation/audio thread.
    ///
    /// Audio failure is not fatal: the session runs silently and the status line says why.
    #[must_use]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        source: RomSource,
        smoke_frames: Option<u64>,
    ) -> Self {
        let (renderer, gl_version) = gl_info(cc);
        let (state, audio_status) = match Worker::spawn(&source) {
            Ok(worker) => {
                let status = worker.audio_status().to_owned();
                (State::Running(Box::new(worker)), status)
            }
            Err(err) => (
                State::Failed {
                    rom: source.label(),
                    message: err.to_string(),
                },
                "Audio: not started".to_owned(),
            ),
        };

        Self {
            state,
            texture: None,
            audio_status,
            renderer,
            gl_version,
            last_sequence: 0,
            updates: 0,
            smoke_frames,
            smoke_finished: false,
        }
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
        // egui 0.33 exposes a combined shift modifier, not separate left/right keys. Both shifts
        // therefore act as Select in this milestone; see docs/PROJECT_STATE.md.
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
        // The producer runs at 60.0988 Hz independently. The compositor may drop presentation
        // frames; it never changes emulated cycles or audio production.
        ctx.request_repaint_after(if paused {
            Duration::from_millis(100)
        } else {
            NTSC_FRAME
        });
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

    fn draw(&mut self, ctx: &egui::Context) {
        let mut toggle = false;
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
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Renderer: {}", self.renderer));
                ui.label(format!("GL: {}", self.gl_version));
            });
        });
        if toggle {
            self.toggle_pause();
        }

        egui::CentralPanel::default().show(ctx, |ui| match &self.state {
            State::Failed { rom, message } => {
                ui.vertical_centered(|ui| {
                    ui.add_space(48.0);
                    ui.heading("FamCore could not open the ROM");
                    ui.label(rom);
                    ui.colored_label(egui::Color32::LIGHT_RED, message);
                    ui.add_space(12.0);
                    ui.label("Run `famcore --demo` or pass a raw iNES/NES 2.0 `.nes` file.");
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
            ui.horizontal_wrapped(|ui| {
                match &self.state {
                    State::Running(worker) => {
                        ui.label(format!("Frame {}", worker.frames()));
                        ui.label("NTSC 60.0988 Hz");
                        ui.label(format!(
                            "Emulation {:.2} ms",
                            worker.frame_time_us() as f64 / 1000.0
                        ));
                        if let Some(error) = worker.error() {
                            ui.colored_label(egui::Color32::LIGHT_RED, error);
                        }
                    }
                    State::Failed { .. } => {
                        ui.label("Emulation not running");
                    }
                }
                if let State::Running(worker) = &self.state {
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
            State::Running(worker) if worker.frames() >= target => {
                self.smoke_finished = true;
                SMOKE_COMPLETED.store(true, Ordering::Relaxed);
                let stats = worker.audio_stats();
                println!(
                    "FAMCORE_SMOKE renderer={:?} gl={:?} frames={} updates={} rom={:?} paused={} audio={:?} rate={} underruns={} overruns={} rss_kb={}",
                    self.renderer,
                    self.gl_version,
                    worker.frames(),
                    self.updates,
                    worker.rom_name(),
                    worker.is_paused(),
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
}
