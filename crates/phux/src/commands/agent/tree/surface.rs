//! `phux agent surface open|publish|snapshot|follow|mirror`: the verbs over
//! a `PixelSurface`, whose documents are PNG or JPEG images and go to
//! files.

use std::path::PathBuf;

use usage::ValueEnum;

/// `phux agent surface open|publish|snapshot|follow`: the same verbs over a
/// `PixelSurface`, whose documents are PNG or JPEG images and go to files.
#[derive(Debug, usage::Subcommands)]
pub(crate) enum SurfaceAction {
    /// Open a surface under the pane its producer runs in
    Open {
        /// The parent pane.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The window or display the surface mirrors.
        #[usage(long, value_name = "WINDOW")]
        window: String,
        /// What input to the surface controls: `page`, `window`, or
        /// `display`. Only a device granted that control class can send it
        /// input; without this flag only the owner socket can.
        #[usage(long, value_enum, value_name = "CLASS")]
        control: Option<Control>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Replace the surface's image from a PNG or JPEG file, or stdin
    Publish {
        /// The surface.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The PNG or JPEG; stdin when absent.
        #[usage(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Write the surface's newest image to a file
    Snapshot {
        /// The surface.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Where the image goes; stdout when absent, unless stdout is a
        /// terminal.
        #[usage(long, value_name = "PATH")]
        out: Option<PathBuf>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Mirror a window or a display into a surface until Ctrl-C
    ///
    /// Works on macOS, and on Linux under a wlroots compositor (Hyprland,
    /// Sway) through `grim`.
    Mirror {
        /// The window as `App` or `App:title` (on Linux, a Hyprland class), or
        /// `display`: the main display on macOS, every output on Linux, where
        /// `display:OUTPUT` names one.
        window: String,
        /// The CoreGraphics window id, instead of a name (macOS).
        #[usage(long, value_name = "ID")]
        window_id: Option<u32>,
        /// The pane the surface binds to; this process's own pane when absent.
        #[usage(long, value_name = "PANE")]
        pane: Option<String>,
        /// How long between captures while no input arrives (default 1s). A
        /// bare number is milliseconds. After input it captures 50ms later,
        /// then every 150ms for 2s.
        #[usage(long, value_name = "DURATION")]
        interval: Option<crate::commands::duration::DurationArg<crate::commands::duration::Millis>>,
        /// Exit once this process is gone, as the app that launched the mirror passes its own.
        #[usage(long, value_name = "PID")]
        parent_pid: Option<u32>,
        #[usage(flatten)]
        frames: FrameOpts,
        /// Log the input events viewers' intents would post (macOS), or the
        /// Wayland requests and commands they would send (Linux), instead;
        /// a refused capture publishes a blank frame.
        #[usage(long)]
        dry_run_input: bool,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Run the configured `[[mirrors]]` entries, restarting any that exit
    ///
    /// Runs each entry as this process's child, into its `mirror-<target>`
    /// session, restarting any that exit. The desktop app runs
    /// this on macOS, where the server's own children cannot hold Screen
    /// Recording access; one runs per server.
    Standing {
        /// Exit once this process is gone, as the app that launched it passes its own.
        #[usage(long, value_name = "PID")]
        parent_pid: Option<u32>,
    },
    /// List the displays and windows `mirror` can name on this host
    Targets {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Write every image as it arrives, each replacing the file
    Follow {
        /// The surface.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Where each image goes; stdout when absent.
        #[usage(long, value_name = "PATH")]
        out: Option<PathBuf>,
        /// Give up after this long. A bare number is seconds.
        #[usage(long, value_name = "DURATION")]
        timeout: Option<crate::commands::duration::DurationArg>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}

/// How a mirror encodes its frames: `--format`, `--quality`, `--max-width`.
#[derive(Debug, usage::Args)]
pub(crate) struct FrameOpts {
    /// Frame encoding: jpeg by default for a page mirror, png for a window
    /// or display mirror. JPEG frames are several times smaller; viewers
    /// older than JPEG support (the desktop app before
    /// 0.1.0-alpha.17) show them as invalid.
    #[usage(long, value_enum, value_name = "FORMAT")]
    format: Option<FrameFormat>,
    /// JPEG quality, 1 to 100 (default 70).
    #[usage(long, value_name = "Q")]
    quality: Option<u8>,
    /// Scale frames down to at most this many pixels wide.
    #[usage(long, value_name = "PX")]
    max_width: Option<u32>,
}

/// A surface frame's encoding.
/// What input to a surface controls (`docs/resource-kinds.md#authority`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Control {
    /// One browser page.
    Page,
    /// One application window.
    Window,
    /// A whole screen: every application on it.
    Display,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum FrameFormat {
    /// Lossless PNG.
    Png,
    /// JPEG at `--quality`.
    Jpeg,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_options_default_per_mirror_and_check_quality_and_width() {
        let opts = |format, quality, max_width| FrameOpts {
            format,
            quality,
            max_width,
        };
        let png = Frames {
            jpeg: None,
            max_width: None,
        };
        let png_default = |o: FrameOpts| o.resolve(true, FrameFormat::Png);
        assert_eq!(png_default(opts(None, None, None)), Ok(png));
        let page = opts(None, None, None).resolve(true, FrameFormat::Jpeg);
        assert_eq!(
            page,
            Ok(Frames {
                jpeg: Some(70),
                max_width: None
            })
        );
        let page_png = opts(Some(FrameFormat::Png), None, None).resolve(true, FrameFormat::Jpeg);
        assert_eq!(page_png, Ok(png));
        let page_q = opts(None, Some(50), None).resolve(true, FrameFormat::Jpeg);
        assert_eq!(
            page_q,
            Ok(Frames {
                jpeg: Some(50),
                max_width: None
            })
        );
        let jpeg = png_default(opts(Some(FrameFormat::Jpeg), None, Some(800)));
        assert_eq!(
            jpeg,
            Ok(Frames {
                jpeg: Some(70),
                max_width: Some(800),
            })
        );
        for bad in [
            opts(Some(FrameFormat::Jpeg), Some(0), None),
            opts(Some(FrameFormat::Jpeg), Some(101), None),
            opts(Some(FrameFormat::Png), Some(70), None),
            opts(None, Some(70), None),
            opts(None, None, Some(0)),
        ] {
            assert!(png_default(bad).is_err());
        }
    }
}
