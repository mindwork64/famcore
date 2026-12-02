//! FamCore desktop application entry point.

mod app;
mod demo;
mod session;
mod worker;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::Ordering;

use famcore_core::Region;
use famcore_persistence::default_data_dir;

use session::RomSource;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Options {
    source: RomSource,
    region: Region,
    auto_resume: bool,
    data_root: Option<PathBuf>,
    smoke_frames: Option<u64>,
    help: bool,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut source = RomSource::Demo;
    let mut explicit_demo = false;
    let mut path: Option<PathBuf> = None;
    let mut smoke_frames = None;
    let mut region = Region::Auto;
    let mut auto_resume = false;
    let mut data_root = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => explicit_demo = true,
            "--help" | "-h" => {
                return Ok(Options {
                    source,
                    region,
                    auto_resume,
                    data_root,
                    smoke_frames,
                    help: true,
                });
            }
            "--auto-resume" => auto_resume = true,
            "--region" => {
                let value = args
                    .next()
                    .ok_or_else(|| "`--region` needs auto, ntsc or pal".to_owned())?;
                region = Region::parse(&value)
                    .ok_or_else(|| format!("invalid region `{value}`; use auto, ntsc or pal"))?;
            }
            "--data-dir" => {
                let value = args
                    .next()
                    .ok_or_else(|| "`--data-dir` needs a path".to_owned())?;
                data_root = Some(PathBuf::from(value));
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
        region,
        auto_resume,
        data_root,
        smoke_frames,
        help: false,
    })
}

fn print_help() {
    println!(
        "FamCore - Milestone 2 desktop slice\n\
         \n\
         Usage:\n\
         \x20 famcore [--demo] [--region auto|ntsc|pal] [--auto-resume] [--data-dir PATH]\n\
         \x20 famcore <path/to/rom.nes> [same options]\n\
         \n\
         Region defaults to auto (resolved from ROM metadata). Dendy is not supported.\n\
         Auto-resume is opt-in and uses a file separate from numbered slots.\n\
         \n\
         Controls (Player 1): arrows D-pad, Z B, X A, Enter Start, Shift Select.\n\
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
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([800.0, 480.0])
            .with_title("FamCore"),
        renderer: eframe::Renderer::Glow,
        // The worker owns NTSC/PAL pacing; VSync must not cap it.
        vsync: false,
        ..Default::default()
    };

    let data_root = match options.data_root {
        Some(path) => path,
        None => match default_data_dir() {
            Ok(path) => path,
            Err(error) => {
                eprintln!("famcore: {error}");
                return ExitCode::from(2);
            }
        },
    };
    let source = options.source;
    let region = options.region;
    let auto_resume = options.auto_resume;
    let smoke_frames = options.smoke_frames;
    let smoke_requested = smoke_frames.is_some();
    let result = eframe::run_native(
        "FamCore",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(app::FamCoreApp::new(
                cc,
                source,
                region,
                auto_resume,
                data_root,
                smoke_frames,
            )))
        }),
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
    fn default_source_is_the_demo_and_region_is_auto() {
        let options = parse(&[]).expect("valid");
        assert_eq!(options.source, RomSource::Demo);
        assert_eq!(options.region, Region::Auto);
        assert!(!options.auto_resume);
        assert!(options.data_root.is_none());
    }

    #[test]
    fn region_auto_resume_and_data_dir_are_parsed() {
        let options = parse(&[
            "--region",
            "pal",
            "--auto-resume",
            "--data-dir",
            "/tmp/famcore-data",
            "game.nes",
        ])
        .expect("valid");
        assert_eq!(options.region, Region::Pal);
        assert!(options.auto_resume);
        assert_eq!(options.data_root, Some(PathBuf::from("/tmp/famcore-data")));
        assert_eq!(options.source, RomSource::File(PathBuf::from("game.nes")));
    }

    #[test]
    fn invalid_arguments_are_rejected() {
        assert!(parse(&["--bogus"]).is_err());
        assert!(parse(&["a.nes", "b.nes"]).is_err());
        assert!(parse(&["--demo", "a.nes"]).is_err());
        assert!(parse(&["--region", "dendy"]).is_err());
        assert!(parse(&["--smoke-frames", "0"]).is_err());
        assert!(parse(&["--smoke-frames"]).is_err());
    }
}
