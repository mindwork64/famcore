//! FamCore desktop application entry point.

mod app;
mod demo;
mod session;
mod worker;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::Ordering;

use session::RomSource;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Options {
    source: RomSource,
    smoke_frames: Option<u64>,
    help: bool,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut source = RomSource::Demo;
    let mut explicit_demo = false;
    let mut path: Option<PathBuf> = None;
    let mut smoke_frames = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => {
                explicit_demo = true;
            }
            "--help" | "-h" => {
                return Ok(Options {
                    source,
                    smoke_frames,
                    help: true,
                });
            }
            "--smoke-frames" => {
                let value = args
                    .next()
                    .ok_or_else(|| "`--smoke-frames` needs a frame count".to_owned())?;
                let frames: u64 = value
                    .parse()
                    .map_err(|_| format!("invalid frame count `{value}`"))?;
                if frames == 0 {
                    return Err("`--smoke-frames` must be greater than zero".to_owned());
                }
                smoke_frames = Some(frames);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option `{other}`"));
            }
            other => {
                if path.is_some() {
                    return Err("only one ROM path may be given".to_owned());
                }
                path = Some(PathBuf::from(other));
            }
        }
    }

    if explicit_demo && path.is_some() {
        return Err("`--demo` and a ROM path are mutually exclusive".to_owned());
    }
    if let Some(path) = path {
        source = RomSource::File(path);
    }

    Ok(Options {
        source,
        smoke_frames,
        help: false,
    })
}

fn print_help() {
    println!(
        "FamCore - Milestone 1 desktop slice\n\
         \n\
         Usage:\n\
         \x20 famcore [--demo] [--smoke-frames N]\n\
         \x20 famcore <path/to/rom.nes> [--smoke-frames N]\n\
         \n\
         With no path, FamCore runs its built-in synthetic NROM demo.\n\
         \n\
         Controls (Player 1):\n\
         \x20 Arrow keys   D-pad\n\
         \x20 Z            B\n\
         \x20 X            A\n\
         \x20 Enter        Start\n\
         \x20 Shift        Select (egui reports either shift key)\n\
         \n\
         --smoke-frames N  Run N frames, print diagnostics and close (testing aid).\n"
    );
}

fn main() -> ExitCode {
    let options = match parse_args(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("famcore: {error}\n");
            print_help();
            return ExitCode::from(2);
        }
    };
    if options.help {
        print_help();
        return ExitCode::SUCCESS;
    }

    let native_options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([960.0, 720.0])
            .with_min_inner_size([640.0, 480.0])
            .with_title("FamCore"),
        renderer: eframe::Renderer::Glow,
        // NTSC is 60.0988 Hz, not a monitor's 60.000 Hz. Blocking on swap interval would cap
        // updates below the emulated frame rate and slowly drain the audio queue. The loop is
        // paced by the monotonic NTSC deadline instead; the compositor may drop a presentation
        // frame, which never changes emulated cycles.
        vsync: false,
        ..Default::default()
    };

    let source = options.source;
    let smoke_frames = options.smoke_frames;
    let smoke_requested = smoke_frames.is_some();
    let result = eframe::run_native(
        "FamCore",
        native_options,
        Box::new(move |cc| Ok(Box::new(app::FamCoreApp::new(cc, source, smoke_frames)))),
    );
    match result {
        Ok(()) if smoke_requested && !app::SMOKE_COMPLETED.load(Ordering::Relaxed) => {
            eprintln!("FAMCORE_SMOKE failed: frame target not reached");
            ExitCode::FAILURE
        }
        Ok(()) if app::SMOKE_FAILED.load(Ordering::Relaxed) => ExitCode::FAILURE,
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("famcore: failed to start the window: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, String> {
        parse_args(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn default_source_is_the_demo() {
        assert_eq!(parse(&[]).expect("valid").source, RomSource::Demo);
    }

    #[test]
    fn a_positional_argument_is_a_rom_path() {
        assert_eq!(
            parse(&["game.nes"]).expect("valid").source,
            RomSource::File(PathBuf::from("game.nes"))
        );
    }

    #[test]
    fn smoke_frames_are_parsed() {
        assert_eq!(
            parse(&["--smoke-frames", "120"])
                .expect("valid")
                .smoke_frames,
            Some(120)
        );
    }

    #[test]
    fn help_wins_without_a_source() {
        assert!(parse(&["--help"]).expect("valid").help);
    }

    #[test]
    fn invalid_arguments_are_rejected() {
        assert!(parse(&["--bogus"]).is_err());
        assert!(parse(&["a.nes", "b.nes"]).is_err());
        assert!(parse(&["--demo", "a.nes"]).is_err());
        assert!(parse(&["--smoke-frames", "0"]).is_err());
        assert!(parse(&["--smoke-frames", "many"]).is_err());
        assert!(parse(&["--smoke-frames"]).is_err());
    }
}
