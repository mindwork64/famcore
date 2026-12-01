//! egui/eframe presentation for the Milestone 1 vertical slice.
//!
//! Presentation is paced by the host monotonic clock only. The emulated machine always advances
//! one complete NTSC frame per deadline; a late repaint drops presentation deadlines, never
//! emulated cycles. Input is forwarded to the FamCore-owned button API, audio goes through the
//! bounded queue in `famcore-audio`, and the framebuffer is uploaded to one persistent texture.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;
use famcore_audio::AudioOutput;
use famcore_core::{Button, FRAME_HEIGHT, FRAME_WIDTH};

use crate::session::{RomSource, Session};

/// One NTSC NES frame: 1 / 60.0988 Hz, rounded to integer nanoseconds.
///
/// This is host presentation pacing only. The emulated console clock remains the engine's.
const NTSC_FRAME: Duration = Duration::from_nanos(16_639_267);

/// Set when a `--smoke-frames` run could not load or run its ROM. `main` turns this into a
/// non-zero process status; a window that closes is not by itself a passing smoke run.
pub static SMOKE_FAILED: AtomicBool = AtomicBool::new(false);

/// Set when a `--smoke-frames` run actually reached its frame target.
pub static SMOKE_COMPLETED: AtomicBool = AtomicBool::new(false);

enum State {
    Running(Box<Session>),
    Failed { rom: String, message: String },
}

/// The application window.
pub struct FamCoreApp {
    state: State,
    texture: Option<egui::TextureHandle>,
    audio: Option<AudioOutput>,
    audio_status: String,
    renderer: String,
    gl_version: String,
    next_deadline: Instant,
    last_frame: Duration,
    smoke_frames: Option<u64>,
    smoke_finished: bool,
}

impl FamCoreApp {
    /// Builds the app, loads the ROM and tries to open audio output.
    ///
    /// Audio failure is not fatal: the session runs silently and the status line says why.
    #[must_use]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        source: RomSource,
        smoke_frames: Option<u64>,
    ) -> Self {
        let (renderer, gl_version) = gl_info(cc);
        let mut audio = None;
        let audio_status;
        let state = match Session::load(&source) {
            Ok(mut session) => {
                audio_status = match AudioOutput::new() {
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
                        audio = Some(output);
                        status
                    }
                    Err(err) => format!("Audio unavailable: {err}"),
                };
                State::Running(Box::new(session))
            }
            Err(err) => {
                audio_status = "Audio: not started".to_owned();
                State::Failed {
                    rom: source.label(),
                    message: err.to_string(),
                }
            }
        };

        Self {
            state,
            texture: None,
            audio,
            audio_status,
            renderer,
            gl_version,
            next_deadline: Instant::now(),
            last_frame: Duration::ZERO,
            smoke_frames,
            smoke_finished: false,
        }
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.focused);
        let events = ctx.input(|i| i.events.clone());
        let State::Running(session) = &mut self.state else {
            return;
        };
        if !focused {
            session.release_all();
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
                    session.set_button(button, pressed);
                }
            }
        }
        // egui 0.33 exposes a combined shift modifier, not separate left/right keys. Both shifts
        // therefore act as Select in this milestone; see docs/PROJECT_STATE.md.
        session.set_button(Button::Select, ctx.input(|i| i.modifiers.shift));
    }

    fn toggle_pause(&mut self) {
        if let State::Running(session) = &mut self.state {
            if session.is_paused() {
                session.resume();
                self.next_deadline = Instant::now();
            } else {
                session.pause();
            }
            let paused = session.is_paused();
            if let Some(audio) = &self.audio {
                audio.set_paused(paused);
            }
        }
    }

    fn advance(&mut self, ctx: &egui::Context) {
        let paused = matches!(&self.state, State::Running(session) if session.is_paused());
        if let Some(audio) = &self.audio {
            audio.set_paused(paused);
        }
        if paused {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }

        let now = Instant::now();
        if now < self.next_deadline {
            ctx.request_repaint_after(
                self.next_deadline
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(1)),
            );
            return;
        }

        // A long stall (debugger, window drag, suspend) must not create a catch-up burst.
        // Deadlines are dropped; emulated frames are not skipped or repeated.
        if now.duration_since(self.next_deadline) > NTSC_FRAME * 2 {
            self.next_deadline = now;
        }

        let started = Instant::now();
        {
            let Self {
                state,
                audio,
                texture,
                ..
            } = self;
            if let State::Running(session) = state
                && session.run_frame()
            {
                if let Some(audio) = audio {
                    audio.push_samples(session.audio_samples());
                }
                Self::upload_frame(ctx, texture, session);
            }
        }
        self.last_frame = started.elapsed();
        self.next_deadline += NTSC_FRAME;
        ctx.request_repaint_after(
            self.next_deadline
                .saturating_duration_since(Instant::now())
                .max(Duration::from_millis(1)),
        );
    }

    fn upload_frame(
        ctx: &egui::Context,
        texture: &mut Option<egui::TextureHandle>,
        session: &mut Session,
    ) {
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [FRAME_WIDTH, FRAME_HEIGHT],
            session.frame_rgba(),
        );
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
                let paused = matches!(&self.state, State::Running(session) if session.is_paused());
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
                    State::Running(session) => session.rom_name(),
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
            State::Running(session) => {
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
                        ui.label(if session.is_paused() {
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
                    State::Running(session) => {
                        ui.label(format!("Frame {}", session.frames()));
                        ui.label("NTSC 60.0988 Hz");
                        ui.label(format!(
                            "Frame time {:.2} ms",
                            self.last_frame.as_secs_f64() * 1000.0
                        ));
                        if let Some(error) = session.error() {
                            ui.colored_label(egui::Color32::LIGHT_RED, error);
                        }
                    }
                    State::Failed { .. } => {
                        ui.label("Emulation not running");
                    }
                }
                if let Some(audio) = &self.audio {
                    let stats = audio.stats();
                    ui.label(format!(
                        "Audio {} Hz, {} ch, queue {} | underruns {} | overruns {}",
                        audio.sample_rate(),
                        audio.channels(),
                        audio.capacity(),
                        stats.underruns,
                        stats.overruns
                    ));
                } else {
                    ui.label("Audio: silent");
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
            State::Running(session) if session.error().is_some() => {
                self.smoke_finished = true;
                SMOKE_FAILED.store(true, Ordering::Relaxed);
                println!(
                    "FAMCORE_SMOKE failed error={:?} rss_kb={}",
                    session.error().unwrap_or("unknown"),
                    rss_kb()
                );
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            State::Running(session) if session.frames() >= target => {
                self.smoke_finished = true;
                SMOKE_COMPLETED.store(true, Ordering::Relaxed);
                let stats = self
                    .audio
                    .as_ref()
                    .map(AudioOutput::stats)
                    .unwrap_or_default();
                let rate = self.audio.as_ref().map_or(0, AudioOutput::sample_rate);
                println!(
                    "FAMCORE_SMOKE renderer={:?} gl={:?} frames={} rom={:?} paused={} audio={:?} rate={} underruns={} overruns={} rss_kb={}",
                    self.renderer,
                    self.gl_version,
                    session.frames(),
                    session.rom_name(),
                    session.is_paused(),
                    self.audio_status,
                    rate,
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
