//! What UIKit tells the host about the system around it: the keyboard,
//! the network path, pinches, the lifecycle, traits and pointer clicks.
use std::ffi::{c_char, c_void};

use phux_rune::mobile::{self, rune};

use super::{attempt, host, text};

/// The system keyboard's overlap of the surface, in points: `target`
/// where it settles, `presented` where it is drawn this frame.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_rune_ios_keyboard(pointer: *mut c_void, target: f64, presented: f64) {
    attempt(|| {
        if !(target.is_finite() && presented.is_finite()) {
            return Err("Non-finite keyboard edge.".into());
        }
        let rt = unsafe { host(pointer)? }.layer.runtime_mut();
        mobile::keyboard(rt, target as f32, presented as f32);
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_rune_ios_foreground(pointer: *mut c_void) {
    attempt(|| {
        mobile::foreground(unsafe { host(pointer)? }.layer.runtime_mut());
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_rune_ios_path_changed(pointer: *mut c_void) {
    attempt(|| {
        mobile::path_changed(unsafe { host(pointer)? }.layer.runtime_mut());
        Ok(())
    });
}

/// The host's pinch, `scale` since it began at (`x`, `y`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_rune_ios_pinch(
    pointer: *mut c_void,
    phase: u32,
    scale: f64,
    x: f64,
    y: f64,
) {
    attempt(|| {
        let phase = match phase {
            0 => rune::TouchPhase::Started,
            1 => rune::TouchPhase::Moved,
            2 => rune::TouchPhase::Ended,
            3 => rune::TouchPhase::Cancelled,
            _ => return Err("Invalid pinch phase.".into()),
        };
        if ![scale, x, y].iter().all(|v| v.is_finite()) || scale <= 0.0 {
            return Err("Non-finite pinch.".into());
        }
        let rt = unsafe { host(pointer)? }.layer.runtime_mut();
        mobile::pinch(rt, phase, scale as f32, x as f32, y as f32);
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_rune_ios_active(pointer: *mut c_void, active: bool) {
    attempt(|| {
        let host = unsafe { host(pointer)? };
        host.input.cancel_preedit(host.layer.runtime_mut());
        host.input.retire();
        mobile::set_active(host.layer.runtime_mut(), active);
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_rune_ios_traits(
    pointer: *mut c_void,
    dark: bool,
    reduced_motion: bool,
    increased_contrast: bool,
    reduce_transparency: bool,
    bold_text: bool,
    content_size: *const c_char,
    assistive: bool,
) {
    attempt(|| {
        // An unreadable category reads as the default size.
        let content_size = unsafe { text(content_size) }.unwrap_or_default();
        let rt = unsafe { host(pointer)? }.layer.runtime_mut();
        rt.set_system_dark(dark);
        rt.set_system_reduced_motion(reduced_motion);
        rt.set_system_increased_contrast(increased_contrast);
        mobile::set_accessibility(rt, reduce_transparency, bold_text, content_size);
        mobile::set_assistive(rt, assistive);
        Ok(())
    });
}

/// A pointer's secondary click at (`x`, `y`): true when Rune offers Paste
/// there, in the next frame's `paste_menu`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_rune_ios_secondary_click(
    pointer: *mut c_void,
    x: f64,
    y: f64,
) -> bool {
    attempt(|| {
        if !(x.is_finite() && y.is_finite()) {
            return Err("Non-finite click.".into());
        }
        let rt = unsafe { host(pointer)? }.layer.runtime_mut();
        Ok(mobile::secondary_click(rt, x as f32, y as f32))
    })
}

/// A trackpad's or wheel's scroll at (`x`, `y`): `dx`, `dy` points since the
/// last, `phase` 0 began, 1 moved, 2 ended.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_rune_ios_scroll(
    pointer: *mut c_void,
    phase: u32,
    dx: f64,
    dy: f64,
    x: f64,
    y: f64,
) {
    attempt(|| {
        if ![dx, dy, x, y].iter().all(|value| value.is_finite()) {
            return Err("Non-finite scroll.".into());
        }
        let phase = match phase {
            0 => rune::GesturePhase::Began,
            1 => rune::GesturePhase::Moved,
            _ => rune::GesturePhase::Ended,
        };
        let rt = unsafe { host(pointer)? }.layer.runtime_mut();
        mobile::scroll(rt, phase, [dx as f32, dy as f32], [x as f32, y as f32]);
        Ok(())
    });
}

/// Whether a hardware keyboard is attached.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_rune_ios_hardware_keyboard(pointer: *mut c_void, attached: bool) {
    attempt(|| {
        mobile::set_hardware_keyboard(unsafe { host(pointer)? }.layer.runtime_mut(), attached);
        Ok(())
    });
}
