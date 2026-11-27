//! The eye tracking's drawing into both eyes, on the background list as the full-body calibration's helpers are
//! (overlay_fbt_helpers.rs, whose painter this uses):
//!   the calibration run's target (cvr-gaze calibrate.rs, driven by cvr-xr eye_gaze.rs): a light fixed to the HEAD at
//!     the target's angles, two metres out -- yellow while the eye travels to it, green while it is read. Nothing
//!     shrinks or travels (the prototype's rule): the only signal is the colour. Under it the step's line, and after
//!     the run its outcome for a few seconds. The run steps only while this draws it (eye_gaze::calibration_drawn):
//!     the overlay's debug drawing is skipped while the settings window is open, and a run must not read eyes that
//!     have no light to look at;
//!   the gaze marker (the `marker` setting): a ring where the port thinks the eyes look and a small dot on the
//!     tracker's raw reading, ten metres out -- what a wearer needs to judge the calibration, and a reader of a
//!     recording to see what the scanner's target followed.
use crate::overlay_fbt_helpers::{painter, ARROW_COLOR, NEON_CYAN, NEON_GREEN, REFUSAL_COLOR};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use cvr_gaze::tracker::Source;
use cvr_xr::eye_gaze::{self, CalibrationView};
use std::ffi::CString;

const TARGET_DISTANCE_M: f32 = 2.0;
/// 0.7 degrees across at two metres: small enough to fix the eye, large enough to find.
const TARGET_RADIUS_M: f32 = 0.012;
const MARKER_DISTANCE_M: f32 = 10.0;
const MARKER_RADIUS_M: f32 = 0.13;
const RAW_COLOR: u32 = 0xC0_A0_A0_A0;
/// A finished run's outcome stays up this long (the settings and the setup's page keep it after that).
const OUTCOME_MS: u64 = 6000;
/// When a finished run was first drawn (0: none showing).
static OUTCOME_SINCE: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    // SAFETY: the system clock.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}
/// A point fixed to the head at these angles (degrees, right and up positive) and this distance.
fn head_dir(yaw_pitch: [f32; 2], distance: f32) -> [f32; 3] {
    let d = cvr_gaze::from_yaw_pitch_deg(yaw_pitch);
    [d[0] * distance, d[1] * distance, d[2] * distance]
}
/// The run's line under the gaze, and its colour.
fn run_text(v: &CalibrationView) -> Option<(String, u32)> {
    match v.phase {
        1 if !v.has_target => Some(("Eye tracking calibration: keep your head still and look at each light until it turns green".to_string(), ARROW_COLOR)),
        1 | 2 => Some((format!("Eye tracking calibration: look at the light and keep your head still  ({}/{})", (v.index + 1).min(v.count), v.count), ARROW_COLOR)),
        3 => Some((format!("Eye tracking calibrated: {:.1} degrees off on the check targets (before: {:.1})", v.check_deg, v.previous_check_deg), NEON_GREEN)),
        4 => Some((
            match v.failure {
                1 => "No eye tracking arrived. In SteamVR: Settings > Steam Link, share eye tracking with applications; close the dashboard.".to_string(),
                2 => "Calibration stopped: the eyes did not settle on the light. Try again, looking straight at each one.".to_string(),
                3 => format!("Calibration not kept: {:.1} degrees off on the check targets (the one in use: {:.1}).", v.check_deg, v.previous_check_deg),
                eye_gaze::FAILURE_NOT_SHOWN => "Calibration stopped: its lights could not be shown.".to_string(),
                _ => "Eye tracking calibration cancelled.".to_string(),
            },
            REFUSAL_COLOR,
        )),
        _ => None,
    }
}

/// The eye tracking's helpers, drawn each frame with the other world-space debug drawing (imgui_overlay.rs).
pub extern "C" fn cvr_overlay_gaze() {
    let run = eye_gaze::calibration_view();
    // A finished run's outcome shows for a while; the run itself stays as it ended for the settings and the setup.
    let mut outcome = false;
    if matches!(run.phase, 3 | 4) {
        let now = now_ms();
        let since = OUTCOME_SINCE.load(Relaxed);
        // u64::MAX: this outcome has had its time.
        if since == 0 {
            OUTCOME_SINCE.store(now.max(1), Relaxed);
            outcome = true;
        } else if since != u64::MAX {
            outcome = now.wrapping_sub(since) < OUTCOME_MS;
            if !outcome {
                OUTCOME_SINCE.store(u64::MAX, Relaxed);
            }
        }
    } else {
        OUTCOME_SINCE.store(0, Relaxed);
    }
    let running = matches!(run.phase, 1 | 2);
    let marker = if eye_gaze::marker() && !running { eye_gaze::marker_dirs() } else { None };
    if !running && !outcome && marker.is_none() {
        return;
    }
    let Some(p) = painter() else { return };
    if running {
        // The lights are on the frame: the run may step.
        eye_gaze::calibration_drawn();
    }
    let text = if running || outcome { run_text(&run).and_then(|(t, c)| CString::new(t).ok().map(|t| (t, c))) } else { None };
    for eye in 0..p.eyes() {
        p.clip(eye);
        if run.has_target {
            let at = p.head_point(head_dir(run.target, TARGET_DISTANCE_M));
            p.ball(eye, at, if run.phase == 2 { NEON_GREEN } else { ARROW_COLOR }, TARGET_RADIUS_M);
        }
        if let Some((dir, source, raw)) = marker {
            let far = |d: [f32; 3]| p.head_point([d[0] * MARKER_DISTANCE_M, d[1] * MARKER_DISTANCE_M, d[2] * MARKER_DISTANCE_M]);
            if let Some(raw) = raw {
                p.ball(eye, far(raw), RAW_COLOR, MARKER_RADIUS_M * 0.25);
            }
            // Cyan on a live sample, yellow while the last one is held through a blink.
            p.ring(eye, far(dir), MARKER_RADIUS_M, if source == Source::Hold { ARROW_COLOR } else { NEON_CYAN });
        }
        if let Some((text, color)) = &text {
            p.step_text(eye, text, *color, -1.0);
        }
        p.unclip();
    }
}
