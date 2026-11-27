//! EYE GAZE (XR_EXT_eye_gaze_interaction): the eyes' direction in VIEW space, for the scanner -- the look-at ray that
//! picks the scanned / quickhacked target turned onto what the eyes look at (cvr-rig story_attention.rs), and the
//! scanner zoom's machine (cvr-gaze zoom.rs). Off unless vrport.ini has xr_eye_gaze=1; with it off, or the runtime
//! without the extension, or the tracker silent, nothing changes anywhere: every reader gets "no gaze" and leaves the
//! game on the head's ray.
//!
//! The same extension, interaction profile and pose path as PR #288's src/Runtimes/EyeGaze.cpp (eye-tracked foveated
//! DLSS, written against the 0.2.45 C++ tree), and the same exported test override, so its probes drive this too and
//! the two can share one action when that work reaches the Rust tree:
//!     CyberpunkVR_TestEyeGazeEnable   0 the runtime's gaze, 1 the injected ray (TanX, TanY, -1), 2 a dropout
//!     CyberpunkVR_TestEyeGazeTanX / TanY
//! Unlike that module (per-eye screen offsets for foveation) this publishes a DIRECTION, calibrated (cvr-gaze calib.rs:
//! the affine fit the Cyberware prototype measured) and held through a blink (cvr-gaze tracker.rs).
//!
//! vrport.ini
//!     xr_eye_gaze=1                 the extension asked for, the gaze read
//!     xr_gaze_scanner_target=1      (default 1) the scanner's target follows the eyes
//!     xr_gaze_select_follow=1       (default 0) the target on the gaze every tick instead of the last fixation
//!     xr_gaze_calibration=1         (default 1) 1 the prototype's measured fit, 0 none
//!     xr_gaze_cal_yaw_a/_b/_c, xr_gaze_cal_pitch_a/_b/_c   a fit of your own: corrected = a*yaw + b*pitch + c (degrees)
//!     xr_gaze_log=1                 a line a second in the port's log
#![allow(clippy::missing_safety_doc, unsafe_op_in_unsafe_fn)]
use cvr_gaze::calib::Calibration;
use cvr_gaze::tracker::{Gaze, Source, Tracker};
use cvr_host::log;
use openxr_sys as xr;
use std::ffi::{c_char, CStr};
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use xr::Handle;

const EXTENSION: &CStr = c"XR_EXT_eye_gaze_interaction";
const PROFILE: &CStr = c"/interaction_profiles/ext/eye_gaze_interaction";
const BINDING: &CStr = c"/user/eyes_ext/input/gaze_ext/pose";
static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// xr_eye_gaze=1 and the scanner's target wanted: with false, the look-at hook does nothing it did not do before.
#[no_mangle]
pub extern "C" fn cvr_eye_gaze_scanner_enabled() -> bool {
    ENABLED.load(Relaxed)
}
static SELECT_FOLLOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// xr_gaze_select_follow: the scanner's target on the gaze every tick (cvr-gaze select.rs Mode::Follow).
#[no_mangle]
pub extern "C" fn cvr_eye_gaze_select_follow() -> bool {
    SELECT_FOLLOW.load(Relaxed)
}
/// A published gaze older than this is no gaze (the XR thread stopped, the session went).
const STALE_MS: u64 = 250;

/// PR #288's test override, under its names.
#[no_mangle]
pub static CyberpunkVR_TestEyeGazeEnable: AtomicI32 = AtomicI32::new(0);
/// f32 bits.
#[no_mangle]
pub static CyberpunkVR_TestEyeGazeTanX: AtomicU32 = AtomicU32::new(0);
#[no_mangle]
pub static CyberpunkVR_TestEyeGazeTanY: AtomicU32 = AtomicU32::new(0);

#[cfg(not(test))]
extern "system" {
    fn xrStringToPath(instance: xr::Instance, string: *const c_char, path: *mut xr::Path) -> xr::Result;
    fn xrCreateAction(set: xr::ActionSet, info: *const xr::ActionCreateInfo, action: *mut xr::Action) -> xr::Result;
    fn xrSuggestInteractionProfileBindings(instance: xr::Instance, info: *const xr::InteractionProfileSuggestedBinding) -> xr::Result;
    fn xrCreateActionSpace(session: xr::Session, info: *const xr::ActionSpaceCreateInfo, space: *mut xr::Space) -> xr::Result;
    fn xrDestroySpace(space: xr::Space) -> xr::Result;
    fn xrGetActionStatePose(session: xr::Session, info: *const xr::ActionStateGetInfo, state: *mut xr::ActionStatePose) -> xr::Result;
    fn xrLocateSpace(space: xr::Space, base: xr::Space, time: xr::Time, location: *mut xr::SpaceLocation) -> xr::Result;
}

struct State {
    enabled: bool,
    available: bool,
    scanner_target: bool,
    select_follow: bool,
    log: bool,
    session: xr::Session,
    action: xr::Action,
    space: xr::Space,
    tracker: Tracker,
    // the once-a-second line
    last_report: u64,
    cycles: u32,
    live: u32,
    held: u32,
    last_raw: [f32; 2],
    last_source: Source,
}
static STATE: Mutex<State> = Mutex::new(State {
    enabled: false,
    available: false,
    scanner_target: true,
    select_follow: false,
    log: false,
    session: xr::Session::NULL,
    action: xr::Action::NULL,
    space: xr::Space::NULL,
    tracker: Tracker::new(Calibration::IDENTITY),
    last_report: 0,
    cycles: 0,
    live: 0,
    held: 0,
    last_raw: [0.0; 2],
    last_source: Source::None,
});
fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|p| p.into_inner())
}

/// What the readers get: the gaze and when it was made.
struct Published {
    gaze: Gaze,
    at_ms: u64,
    scanner_target: bool,
}
static PUBLISHED: Mutex<Published> = Mutex::new(Published { gaze: Gaze::NONE, at_ms: 0, scanner_target: false });
fn published() -> std::sync::MutexGuard<'static, Published> {
    PUBLISHED.lock().unwrap_or_else(|p| p.into_inner())
}

fn now_ms() -> u64 {
    // SAFETY: the system clock.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}
fn failed(r: xr::Result) -> bool {
    r.into_raw() < 0
}

/// "key=value" numbers of vrport.ini, parsed from its text (the keys this module owns).
fn ini_value(text: &str, key: &str) -> Option<f32> {
    text.lines().find_map(|line| {
        let line = line.split([';', '#']).next().unwrap_or("").trim();
        let (k, v) = line.split_once('=')?;
        (k.trim() == key).then(|| v.trim().parse::<f32>().ok()).flatten()
    })
}
/// The calibration the ini asks for: its own six numbers when all are there and plausible, else the measured fit
/// (xr_gaze_calibration=1, the default) or none.
fn calibration_from(text: &str) -> (Calibration, &'static str) {
    let own = |axis: &str| -> Option<[f32; 3]> {
        Some([
            ini_value(text, &format!("xr_gaze_cal_{axis}_a"))?,
            ini_value(text, &format!("xr_gaze_cal_{axis}_b"))?,
            ini_value(text, &format!("xr_gaze_cal_{axis}_c"))?,
        ])
    };
    if let (Some(yaw), Some(pitch)) = (own("yaw"), own("pitch")) {
        let c = Calibration { yaw, pitch };
        if c.plausible() {
            return (c, "vrport.ini's own fit");
        }
        return (Calibration::FRAME_PROTOTYPE_20261010, "the measured fit (vrport.ini's own was implausible and is ignored)");
    }
    if ini_value(text, "xr_gaze_calibration").unwrap_or(1.0) == 0.0 {
        (Calibration::IDENTITY, "none")
    } else {
        (Calibration::FRAME_PROTOTYPE_20261010, "the measured fit (Steam Frame, 2026-10-10)")
    }
}
fn read_settings(s: &mut State) {
    let path = cvr_host::paths::file(cvr_host::paths::Folder::Config, "vrport.ini");
    let text = std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    s.enabled = ini_value(&text, "xr_eye_gaze") == Some(1.0);
    s.scanner_target = ini_value(&text, "xr_gaze_scanner_target").unwrap_or(1.0) != 0.0;
    ENABLED.store(s.enabled && s.scanner_target, Relaxed);
    s.select_follow = ini_value(&text, "xr_gaze_select_follow") == Some(1.0);
    SELECT_FOLLOW.store(s.select_follow, Relaxed);
    s.log = ini_value(&text, "xr_gaze_log") == Some(1.0);
    let (calibration, name) = calibration_from(&text);
    s.tracker.calibration = calibration;
    if s.enabled {
        log!(
            "[eye-gaze] xr_eye_gaze=1: scanner target {}, calibration {name} (yaw {:.4} {:.4} {:.4}, pitch {:.4} {:.4} {:.4})\n",
            if s.scanner_target { "follows the eyes" } else { "stays on the head" },
            calibration.yaw[0],
            calibration.yaw[1],
            calibration.yaw[2],
            calibration.pitch[0],
            calibration.pitch[1],
            calibration.pitch[2]
        );
    }
}

/// ChooseExtensions: with xr_eye_gaze=1, the extension's name when the runtime has it (null otherwise).
#[no_mangle]
pub unsafe extern "C" fn cvr_eye_gaze_choose_extension(available: *const xr::ExtensionProperties, count: u32) -> *const c_char {
    let mut s = state();
    read_settings(&mut s);
    if !s.enabled {
        return core::ptr::null();
    }
    let list = if available.is_null() { &[][..] } else { core::slice::from_raw_parts(available, count as usize) };
    s.available = list.iter().any(|p| CStr::from_ptr(p.extension_name.as_ptr()) == EXTENSION);
    log!(
        "[eye-gaze] {} {}\n",
        EXTENSION.to_string_lossy(),
        if s.available { "available" } else { "NOT available on this runtime (the scanner stays on the head)" }
    );
    if s.available {
        EXTENSION.as_ptr()
    } else {
        core::ptr::null()
    }
}

/// CreateActions: the gaze pose action in the port's action set, suggested for the eye-gaze profile. Before the
/// session's action sets are attached, as the trackers' is.
#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn cvr_eye_gaze_create_actions(instance: u64, action_set: u64) {
    let mut s = state();
    if !s.enabled || !s.available || action_set == 0 {
        return;
    }
    let instance = xr::Instance::from_raw(instance);
    let mut info: xr::ActionCreateInfo = core::mem::zeroed();
    info.ty = xr::StructureType::ACTION_CREATE_INFO;
    info.action_type = xr::ActionType::POSE_INPUT;
    for (d, b) in info.action_name.iter_mut().zip(b"eye_gaze_pose\0") {
        *d = *b as c_char;
    }
    for (d, b) in info.localized_action_name.iter_mut().zip(b"Eye Gaze\0") {
        *d = *b as c_char;
    }
    let r = xrCreateAction(xr::ActionSet::from_raw(action_set), &info, &mut s.action);
    if failed(r) {
        log!("[eye-gaze] pose action not created ({})\n", r.into_raw());
        s.action = xr::Action::NULL;
        return;
    }
    let (mut profile, mut binding) = (xr::Path::NULL, xr::Path::NULL);
    if failed(xrStringToPath(instance, PROFILE.as_ptr(), &mut profile)) || failed(xrStringToPath(instance, BINDING.as_ptr(), &mut binding)) {
        log!("[eye-gaze] the profile's paths were refused\n");
        return;
    }
    let bindings = [xr::ActionSuggestedBinding { action: s.action, binding }];
    let sb = xr::InteractionProfileSuggestedBinding {
        ty: xr::StructureType::INTERACTION_PROFILE_SUGGESTED_BINDING,
        next: core::ptr::null(),
        interaction_profile: profile,
        count_suggested_bindings: 1,
        suggested_bindings: bindings.as_ptr(),
    };
    let result = xrSuggestInteractionProfileBindings(instance, &sb);
    log!("[eye-gaze] suggest bindings {} -> {}\n", PROFILE.to_string_lossy(), result.into_raw());
}

/// OnSessionCreated: the gaze action's space.
#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn cvr_eye_gaze_on_session_created(session: u64) {
    let mut s = state();
    if s.action == xr::Action::NULL {
        return;
    }
    s.session = xr::Session::from_raw(session);
    let ci = xr::ActionSpaceCreateInfo {
        ty: xr::StructureType::ACTION_SPACE_CREATE_INFO,
        next: core::ptr::null(),
        action: s.action,
        subaction_path: xr::Path::NULL,
        pose_in_action_space: xr::Posef {
            orientation: xr::Quaternionf { x: 0.0, y: 0.0, z: 0.0, w: 1.0 },
            position: xr::Vector3f { x: 0.0, y: 0.0, z: 0.0 },
        },
    };
    let r = xrCreateActionSpace(s.session, &ci, &mut s.space);
    if failed(r) {
        log!("[eye-gaze] gaze space not created ({})\n", r.into_raw());
        s.space = xr::Space::NULL;
    } else {
        log!("[eye-gaze] gaze space created\n");
    }
    s.tracker.reset();
}

/// OnSessionDestroying: the space destroyed, the gaze cleared.
#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn cvr_eye_gaze_on_session_destroying() {
    let mut s = state();
    if s.space != xr::Space::NULL {
        xrDestroySpace(s.space);
        s.space = xr::Space::NULL;
    }
    s.session = xr::Session::NULL;
    s.tracker.reset();
    *published() = Published { gaze: Gaze::NONE, at_ms: 0, scanner_target: false };
}

/// The runtime's sample: the gaze space against VIEW at `time`, as a view-space direction.
#[cfg(not(test))]
unsafe fn runtime_sample(s: &State, view: xr::Space, time: xr::Time) -> Option<[f32; 3]> {
    if s.space == xr::Space::NULL || s.session == xr::Session::NULL || view == xr::Space::NULL {
        return None;
    }
    let get = xr::ActionStateGetInfo {
        ty: xr::StructureType::ACTION_STATE_GET_INFO,
        next: core::ptr::null(),
        action: s.action,
        subaction_path: xr::Path::NULL,
    };
    let mut pose_state = xr::ActionStatePose { ty: xr::StructureType::ACTION_STATE_POSE, next: core::ptr::null_mut(), is_active: false.into() };
    if failed(xrGetActionStatePose(s.session, &get, &mut pose_state)) || !bool::from(pose_state.is_active) {
        return None;
    }
    let mut loc = xr::SpaceLocation {
        ty: xr::StructureType::SPACE_LOCATION,
        next: core::ptr::null_mut(),
        location_flags: xr::SpaceLocationFlags::EMPTY,
        pose: xr::Posef {
            orientation: xr::Quaternionf { x: 0.0, y: 0.0, z: 0.0, w: 1.0 },
            position: xr::Vector3f { x: 0.0, y: 0.0, z: 0.0 },
        },
    };
    if failed(xrLocateSpace(s.space, view, time, &mut loc)) {
        return None;
    }
    // Tracked, not merely valid: a "valid" orientation that is not tracked is the runtime's own guess through a blink,
    // and the hold is this module's (cvr-gaze tracker.rs).
    let need = xr::SpaceLocationFlags::ORIENTATION_VALID | xr::SpaceLocationFlags::ORIENTATION_TRACKED;
    if !loc.location_flags.contains(need) {
        return None;
    }
    let q = loc.pose.orientation;
    Some(cvr_gaze::rotate(&[q.x, q.y, q.z, q.w], &[0.0, 0.0, -1.0]))
}

/// Locate (each XR cycle, the XR thread): the sample taken (or the test override's), calibrated, held, published.
#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn cvr_eye_gaze_locate(view: u64, time: i64) {
    let mut s = state();
    let test = CyberpunkVR_TestEyeGazeEnable.load(Relaxed);
    if !s.enabled || (test == 0 && s.space == xr::Space::NULL) {
        return;
    }
    let raw = match test {
        1 => cvr_gaze::from_tangents(f32::from_bits(CyberpunkVR_TestEyeGazeTanX.load(Relaxed)), f32::from_bits(CyberpunkVR_TestEyeGazeTanY.load(Relaxed))),
        2 => None,
        _ => runtime_sample(&s, xr::Space::from_raw(view), xr::Time::from_nanos(time)),
    };
    let now = now_ms();
    let gaze = s.tracker.feed(raw, now);
    *published() = Published { gaze, at_ms: now, scanner_target: s.scanner_target };
    s.cycles += 1;
    match gaze.source {
        Source::Eye => s.live += 1,
        Source::Hold => s.held += 1,
        Source::None => {}
    }
    if let Some(r) = raw {
        s.last_raw = cvr_gaze::yaw_pitch_deg(&r);
    }
    // The source's changes always, the rates once a second with xr_gaze_log=1.
    if gaze.source != s.last_source && gaze.source != Source::Hold && s.last_source != Source::Hold {
        log!("[eye-gaze] {}\n", if gaze.valid() { "the eyes are tracked" } else { "no eye gaze (the scanner is on the head)" });
    }
    s.last_source = gaze.source;
    if now.wrapping_sub(s.last_report) >= 1000 {
        if s.log {
            let c = cvr_gaze::yaw_pitch_deg(&gaze.dir);
            log!(
                "[eye-gaze] {} cycles: {} live, {} held; raw yaw {:.2} pitch {:.2} -> {:.2} {:.2}{}\n",
                s.cycles,
                s.live,
                s.held,
                s.last_raw[0],
                s.last_raw[1],
                c[0],
                c[1],
                if test != 0 { " (TEST OVERRIDE)" } else { "" }
            );
        }
        s.last_report = now;
        (s.cycles, s.live, s.held) = (0, 0, 0);
    }
}

/// The eyes' view-space direction (OpenXR: +X right, +Y up, -Z ahead) into `out[3]`; false without a current gaze.
#[no_mangle]
pub unsafe extern "C" fn cvr_eye_gaze_view_dir(out: *mut f32) -> bool {
    let p = published();
    if !p.gaze.valid() || now_ms().wrapping_sub(p.at_ms) > STALE_MS || out.is_null() {
        return false;
    }
    core::ptr::copy_nonoverlapping(p.gaze.dir.as_ptr(), out, 3);
    true
}
/// The same, for the scanner's target: false too when xr_gaze_scanner_target=0.
#[no_mangle]
pub unsafe extern "C" fn cvr_eye_gaze_scanner_dir(out: *mut f32) -> bool {
    if !published().scanner_target {
        return false;
    }
    cvr_eye_gaze_view_dir(out)
}
/// 0 none, 1 the eyes, 2 held through a blink.
#[no_mangle]
pub extern "C" fn cvr_eye_gaze_source() -> i32 {
    let p = published();
    if now_ms().wrapping_sub(p.at_ms) > STALE_MS {
        return 0;
    }
    match p.gaze.source {
        Source::None => 0,
        Source::Eye => 1,
        Source::Hold => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ini_numbers() {
        let text = "xr_eye_gaze = 1\n; xr_gaze_log=1\nxr_gaze_scanner_target=0 ; off\nother=2\n";
        assert_eq!(ini_value(text, "xr_eye_gaze"), Some(1.0));
        assert_eq!(ini_value(text, "xr_gaze_log"), None, "a commented line is not a setting");
        assert_eq!(ini_value(text, "xr_gaze_scanner_target"), Some(0.0));
        assert_eq!(ini_value(text, "xr_eye"), None, "a key is its whole name");
    }
    #[test]
    fn calibration_choice() {
        assert_eq!(calibration_from("").0, Calibration::FRAME_PROTOTYPE_20261010);
        assert_eq!(calibration_from("xr_gaze_calibration=0").0, Calibration::IDENTITY);
        let own = "xr_gaze_cal_yaw_a=1.1\nxr_gaze_cal_yaw_b=0\nxr_gaze_cal_yaw_c=1\nxr_gaze_cal_pitch_a=0\nxr_gaze_cal_pitch_b=0.9\nxr_gaze_cal_pitch_c=-2\n";
        assert_eq!(calibration_from(own).0, Calibration { yaw: [1.1, 0.0, 1.0], pitch: [0.0, 0.9, -2.0] });
        let bad = own.replace("xr_gaze_cal_yaw_c=1", "xr_gaze_cal_yaw_c=90");
        assert_eq!(calibration_from(&bad).0, Calibration::FRAME_PROTOTYPE_20261010, "an implausible fit is not used");
    }
}
