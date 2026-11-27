//! EYE GAZE (XR_EXT_eye_gaze_interaction): the eyes' direction in VIEW space, for the scanner -- the look-at ray that
//! picks the scanned / quickhacked target turned onto what the eyes look at (cvr-rig story_attention.rs), and the
//! scanner zoom's machine (cvr-gaze zoom.rs). Where the runtime does not offer the extension, or the tracker is
//! silent, nothing changes anywhere: every reader gets "no gaze" and leaves the game on the head's ray.
//!
//! The same extension, interaction profile and pose path as PR #288's src/Runtimes/EyeGaze.cpp (eye-tracked foveated
//! DLSS, written against the 0.2.45 C++ tree), and the same exported test override, so its probes drive this too and
//! the two can share one action when that work reaches the Rust tree:
//!     CyberpunkVR_TestEyeGazeEnable   0 the runtime's gaze, 1 the injected ray (TanX, TanY, -1), 2 a dropout
//!     CyberpunkVR_TestEyeGazeTanX / TanY
//! Unlike that module (per-eye screen offsets for foveation) this publishes a DIRECTION, calibrated (cvr-gaze calib.rs)
//! and held through a blink (cvr-gaze tracker.rs).
//!
//! SETTINGS: config\gaze.ini, a file of this module's own (cvr-gaze settings.rs has its keys and why it is not
//! vrport.ini). Edited from the port's settings (CONTROLS > EYE TRACKING, overlay_panels.rs) and written whole on
//! every change.
//!
//! THE CALIBRATION RUN (cvr-gaze calibrate.rs) is driven here, on the XR thread, from the RAW reading; the overlay
//! draws its head-fixed target (cvr-render overlay_gaze.rs) and the lobby's setup and the settings start it.
//!
//! WHAT IS WRITTEN (the `log` setting; cyberpunkvrport.log unless said otherwise)
//!   always   the settings read, the runtime's eye extensions, what the system says it supports, the action, the
//!            binding suggestion and the space with their results, the first sample, a hint after 5 s of silence,
//!            every calibration run with each target's reading and the fits' errors, every settings change
//!   1        every change of the action's active state, of the location flags and of the bound profile; a line a
//!            second with the rates, the last raw and corrected angles and the last results
//!   2        log\gaze_trace.jsonl: one JSON object a line, `ev` its kind (schema: TRACE EVENTS below), every sample
//!            and every decision of the scanner's target (cvr-rig writes those through `cvr_eye_gaze_trace`)
//!
//! TRACE EVENTS (`t` milliseconds of the system's tick count on every line)
//!   start     the settings and the session's facts
//!   sample    src (none|eye|hold), active, flags (bits), res (xrLocateSpace), raw [yaw, pitch], cal [yaw, pitch]
//!   state     what (active|flags|profile|source) from -> to
//!   cal       step (start|shown|taken|done|failed) and its numbers
//!   select    cvr-rig's: step (selected|moved|lost|freeze|scanner) and its numbers
//!   turn      cvr-rig's: one a second, the look-at hook's counts
//!   settings  the changes
//!   cap       the file reached its size limit and stops
#![allow(clippy::missing_safety_doc, unsafe_op_in_unsafe_fn)]
use cvr_gaze::calib::Calibration;
use cvr_gaze::calibrate::{self, Failure, Phase};
use cvr_gaze::settings::{CalibrationChoice, LogLevel, Settings};
use cvr_gaze::tracker::{Gaze, Source, Tracker};
use cvr_host::log;
use openxr_sys as xr;
use std::ffi::{c_char, CStr};
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use xr::Handle;

const EXTENSION: &CStr = c"XR_EXT_eye_gaze_interaction";
const PROFILE: &CStr = c"/interaction_profiles/ext/eye_gaze_interaction";
const BINDING: &CStr = c"/user/eyes_ext/input/gaze_ext/pose";
const TOP_LEVEL: &CStr = c"/user/eyes_ext";
const FILE: &str = "gaze.ini";
const TRACE_FILE: &str = "gaze_trace.jsonl";
const TRACE_LIMIT_BYTES: u64 = 48 * 1024 * 1024;
/// A published gaze older than this is no gaze (the XR thread stopped, the session went).
const STALE_MS: u64 = 250;
/// The extension is on, the action bound, the cycles running this long, and still nothing: say what to check, once.
const SILENCE_HINT_MS: u64 = 8000;
/// Without a live sample this long, the quiet log says the eyes are gone.
const GONE_MS: u64 = 3000;

// ---- what the hot readers take without a lock
static SCANNER_ON: AtomicBool = AtomicBool::new(false);
static SELECT_FOLLOW: AtomicBool = AtomicBool::new(false);
static SELECT_DWELL_MS: AtomicU32 = AtomicU32::new(120);
static LOG_LEVEL: AtomicI32 = AtomicI32::new(0);
static MARKER: AtomicBool = AtomicBool::new(false);
static STATUS: AtomicI32 = AtomicI32::new(0);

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
    fn xrPathToString(instance: xr::Instance, path: xr::Path, capacity: u32, count: *mut u32, buffer: *mut c_char) -> xr::Result;
    fn xrCreateAction(set: xr::ActionSet, info: *const xr::ActionCreateInfo, action: *mut xr::Action) -> xr::Result;
    fn xrSuggestInteractionProfileBindings(instance: xr::Instance, info: *const xr::InteractionProfileSuggestedBinding) -> xr::Result;
    fn xrCreateActionSpace(session: xr::Session, info: *const xr::ActionSpaceCreateInfo, space: *mut xr::Space) -> xr::Result;
    fn xrDestroySpace(space: xr::Space) -> xr::Result;
    fn xrGetActionStatePose(session: xr::Session, info: *const xr::ActionStateGetInfo, state: *mut xr::ActionStatePose) -> xr::Result;
    fn xrLocateSpace(space: xr::Space, base: xr::Space, time: xr::Time, location: *mut xr::SpaceLocation) -> xr::Result;
    fn xrGetSystemProperties(instance: xr::Instance, system: xr::SystemId, properties: *mut xr::SystemProperties) -> xr::Result;
    fn xrGetCurrentInteractionProfile(session: xr::Session, top: xr::Path, profile: *mut xr::InteractionProfileState) -> xr::Result;
}

/// Where the eye tracking stands, for the settings' status line and the setup's page.
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Switched off in the settings (or not yet started).
    Off = 0,
    /// The runtime does not offer the extension: no eye tracking on this headset or this connection.
    NotOffered = 1,
    /// The extension is there but the system says the headset has no eye tracking.
    Unsupported = 2,
    /// The action, its binding or its space was refused: see the log.
    Refused = 3,
    /// Everything is set up and no sample has arrived yet (sharing switched off, the dashboard open, no focus).
    Waiting = 4,
    /// Samples arrive.
    Tracking = 5,
    /// Samples arrived and have stopped.
    Lost = 6,
}
impl Status {
    fn from_raw(v: i32) -> Status {
        match v {
            1 => Status::NotOffered,
            2 => Status::Unsupported,
            3 => Status::Refused,
            4 => Status::Waiting,
            5 => Status::Tracking,
            6 => Status::Lost,
            _ => Status::Off,
        }
    }
}
fn set_status(s: Status) {
    STATUS.store(s as i32, Relaxed);
}
/// The eye tracking's standing.
pub fn status() -> Status {
    Status::from_raw(STATUS.load(Relaxed))
}
#[no_mangle]
pub extern "C" fn cvr_eye_gaze_status() -> i32 {
    STATUS.load(Relaxed)
}

/// One sample's facts, for the log.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Probe {
    /// xrGetActionStatePose's and xrLocateSpace's results (0 when not called).
    state_result: i32,
    locate_result: i32,
    active: bool,
    flags: u64,
}

struct State {
    settings: Settings,
    /// Read from the file (the first use reads it).
    loaded: bool,
    /// What `enabled` was when the extension was chosen: a change since needs a restart.
    enabled_at_start: Option<bool>,
    available: bool,
    instance: xr::Instance,
    session: xr::Session,
    action: xr::Action,
    space: xr::Space,
    eyes_path: xr::Path,
    tracker: Tracker,
    run: calibrate::Session,
    /// Since when the run has waited for its lights to be drawn (0: they are).
    hidden_since_ms: u64,
    last_time_ns: i64,
    // ---- the log's memory
    probe: Probe,
    profile: xr::Path,
    profile_checked_ms: u64,
    session_ms: u64,
    /// The first located cycle of the session (0: none yet): what the silence is timed from.
    first_cycle_ms: u64,
    first_sample: bool,
    hinted: bool,
    gone_logged: bool,
    last_report_ms: u64,
    last_live_ms: u64,
    cycles: u32,
    live: u32,
    held: u32,
    last_raw: [f32; 2],
    last_source: Source,
}
static STATE: Mutex<State> = Mutex::new(State {
    settings: Settings::DEFAULT,
    loaded: false,
    enabled_at_start: None,
    available: false,
    instance: xr::Instance::NULL,
    session: xr::Session::NULL,
    action: xr::Action::NULL,
    space: xr::Space::NULL,
    eyes_path: xr::Path::NULL,
    tracker: Tracker::new(Calibration::FRAME_PROTOTYPE_20261010),
    run: calibrate::Session::new(calibrate::Config {
        fit_targets: &calibrate::FIT_TARGETS,
        check_targets: &calibrate::CHECK_TARGETS,
        ready_s: 1.5,
        settle_s: 0.45,
        steady_s: 0.25,
        steady_deg: 1.0,
        sample_s: 0.6,
        target_timeout_s: 8.0,
        no_gaze_timeout_s: 4.0,
        good_deg: 1.5,
    }),
    hidden_since_ms: 0,
    last_time_ns: 0,
    probe: Probe { state_result: 0, locate_result: 0, active: false, flags: 0 },
    profile: xr::Path::NULL,
    profile_checked_ms: 0,
    session_ms: 0,
    first_cycle_ms: 0,
    first_sample: false,
    hinted: false,
    gone_logged: false,
    last_report_ms: 0,
    last_live_ms: 0,
    cycles: 0,
    live: 0,
    held: 0,
    last_raw: [0.0; 2],
    last_source: Source::None,
});
fn state() -> std::sync::MutexGuard<'static, State> {
    let mut s = STATE.lock().unwrap_or_else(|p| p.into_inner());
    if !s.loaded {
        s.loaded = true;
        load(&mut s);
    }
    s
}

/// What the readers get: the gaze, the raw reading under it, and when it was made.
struct Published {
    gaze: Gaze,
    raw: Option<[f32; 3]>,
    at_ms: u64,
}
static PUBLISHED: Mutex<Published> = Mutex::new(Published { gaze: Gaze::NONE, raw: None, at_ms: 0 });
fn published() -> std::sync::MutexGuard<'static, Published> {
    PUBLISHED.lock().unwrap_or_else(|p| p.into_inner())
}

/// The calibration run as the overlay and the menus see it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CalibrationView {
    /// 0 idle, 1 running and the eye not at rest on a target (or none shows yet), 2 the eye rests and is read, 3 done,
    /// 4 failed.
    pub phase: i32,
    /// With phase 4: 1 no gaze arrived, 2 the eyes never rested, 3 no usable fit (the old one is kept), 4 cancelled,
    /// 5 the lights could not be shown (FAILURE_NOT_SHOWN).
    pub failure: i32,
    /// Running, and waiting for the lights to be drawn (a window covers them, or nothing draws here).
    pub hidden: bool,
    pub has_target: bool,
    /// The target, (yaw, pitch) degrees in the head's frame (right and up positive).
    pub target: [f32; 2],
    pub index: i32,
    pub count: i32,
    pub progress: f32,
    /// A finished run's numbers (degrees): the fit on its own targets, the new and the old fit on the check targets.
    pub fit_deg: f32,
    pub check_deg: f32,
    pub previous_check_deg: f32,
}
impl CalibrationView {
    pub const IDLE: CalibrationView =
        CalibrationView { phase: 0, failure: 0, hidden: false, has_target: false, target: [0.0; 2], index: 0, count: 0, progress: 0.0, fit_deg: 0.0, check_deg: 0.0, previous_check_deg: 0.0 };
}
/// The lights could not be shown for HIDDEN_LIMIT_MS: the run ends, the calibration in force kept.
pub const FAILURE_NOT_SHOWN: i32 = 5;
const HIDDEN_LIMIT_MS: u64 = 20_000;
/// A run steps only while its lights were drawn within this (the overlay's frames).
const DRAWN_FRESH_MS: u64 = 250;
/// When the overlay last drew the run (the tick count).
static DRAWN_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// The overlay drew the run's frame (cvr-render overlay_gaze.rs): the run may go on.
pub fn calibration_drawn() {
    DRAWN_MS.store(now_ms(), Relaxed);
}
static CAL_VIEW: Mutex<CalibrationView> = Mutex::new(CalibrationView::IDLE);
fn cal_view() -> std::sync::MutexGuard<'static, CalibrationView> {
    CAL_VIEW.lock().unwrap_or_else(|p| p.into_inner())
}
fn view_of(v: &calibrate::View, run: &calibrate::Session) -> CalibrationView {
    let (phase, failure) = match v.phase {
        Phase::Idle => (0, 0),
        Phase::Ready | Phase::Settling => (1, 0),
        Phase::Sampling => (2, 0),
        Phase::Done => (3, 0),
        Phase::Failed(f) => (
            4,
            match f {
                Failure::NoGaze => 1,
                Failure::Unsteady => 2,
                Failure::BadFit => 3,
                Failure::Cancelled => 4,
            },
        ),
    };
    let o = run.outcome();
    CalibrationView {
        phase,
        failure,
        hidden: false,
        has_target: v.target.is_some(),
        target: v.target.unwrap_or([0.0; 2]),
        index: v.index as i32,
        count: v.count as i32,
        progress: v.progress,
        fit_deg: o.map_or(0.0, |o| o.fit_residual_deg),
        check_deg: o.map_or(0.0, |o| o.check_residual_deg),
        previous_check_deg: o.map_or(0.0, |o| o.previous_check_residual_deg),
    }
}

fn now_ms() -> u64 {
    // SAFETY: the system clock.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}
fn failed(r: xr::Result) -> bool {
    r.into_raw() < 0
}
fn source_name(s: Source) -> &'static str {
    match s {
        Source::None => "none",
        Source::Eye => "eye",
        Source::Hold => "hold",
    }
}
/// The location flags, spelled.
fn flags_text(bits: u64) -> String {
    let f = xr::SpaceLocationFlags::from_raw(bits);
    let mut out = String::new();
    for (flag, name) in [
        (xr::SpaceLocationFlags::ORIENTATION_VALID, "orientation-valid"),
        (xr::SpaceLocationFlags::ORIENTATION_TRACKED, "orientation-tracked"),
        (xr::SpaceLocationFlags::POSITION_VALID, "position-valid"),
        (xr::SpaceLocationFlags::POSITION_TRACKED, "position-tracked"),
    ] {
        if f.contains(flag) {
            if !out.is_empty() {
                out.push('+');
            }
            out.push_str(name);
        }
    }
    if out.is_empty() {
        out.push_str("none");
    }
    out
}

// ---- the trace (log level 2): JSON lines in log\gaze_trace.jsonl

struct Trace {
    file: Option<std::io::BufWriter<std::fs::File>>,
    bytes: u64,
    /// No more is written this run: the size limit was reached, or the file could not be made.
    capped: bool,
    flushed_ms: u64,
}
static TRACE: Mutex<Trace> = Mutex::new(Trace { file: None, bytes: 0, capped: false, flushed_ms: 0 });
fn tracing() -> bool {
    LOG_LEVEL.load(Relaxed) >= LogLevel::Trace as i32
}
fn summary() -> bool {
    LOG_LEVEL.load(Relaxed) >= LogLevel::Summary as i32
}
/// One trace line: `"ev":"...",...` (the fields, without the braces) under the tick count.
fn trace(fields: &str) {
    if !tracing() {
        return;
    }
    let now = now_ms();
    let mut t = TRACE.lock().unwrap_or_else(|p| p.into_inner());
    if t.capped {
        return;
    }
    if t.file.is_none() {
        let path = cvr_host::paths::file(cvr_host::paths::Folder::Log, TRACE_FILE);
        match std::fs::File::create(&path) {
            Ok(f) => {
                log!("[eye-gaze] trace: {} (JSON lines, at most {} MB)\n", path.display(), TRACE_LIMIT_BYTES / (1024 * 1024));
                t.file = Some(std::io::BufWriter::with_capacity(64 * 1024, f));
                t.bytes = 0;
            }
            Err(e) => {
                log!("[eye-gaze] trace: {} could not be made ({e}); no trace this run\n", path.display());
                t.capped = true;
                return;
            }
        }
    }
    let line = format!("{{\"t\":{now},{fields}}}\n");
    t.bytes += line.len() as u64;
    let over = t.bytes >= TRACE_LIMIT_BYTES;
    let flush = over || now.wrapping_sub(t.flushed_ms) >= 1000;
    if let Some(f) = t.file.as_mut() {
        let _ = f.write_all(line.as_bytes());
        if over {
            let _ = f.write_all(format!("{{\"t\":{now},\"ev\":\"cap\",\"bytes\":{}}}\n", TRACE_LIMIT_BYTES).as_bytes());
        }
        if flush {
            let _ = f.flush();
        }
    }
    if flush {
        t.flushed_ms = now;
    }
    if over {
        t.capped = true;
        t.file = None;
        log!("[eye-gaze] trace: the file reached {} MB and stops\n", TRACE_LIMIT_BYTES / (1024 * 1024));
    }
}
/// What is buffered goes to the file. The file stays open for the whole run of the game (made once, so a session
/// that restarts or a level switched off and on again adds to the trace instead of starting it over).
fn trace_flush() {
    let mut t = TRACE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(f) = t.file.as_mut() {
        let _ = f.flush();
    }
}
/// A text as a JSON string's inside.
fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out
}
/// The other crates' trace lines (cvr-rig's look-at hook): `fields` is `"ev":"...",...`, UTF-8, without braces.
#[no_mangle]
pub unsafe extern "C" fn cvr_eye_gaze_trace(fields: *const c_char) {
    if fields.is_null() || !tracing() {
        return;
    }
    if let Ok(text) = CStr::from_ptr(fields).to_str() {
        trace(text);
    }
}
/// 0 quiet, 1 the summary, 2 the trace.
#[no_mangle]
pub extern "C" fn cvr_eye_gaze_log_level() -> i32 {
    LOG_LEVEL.load(Relaxed)
}

// ---- the settings

fn path() -> std::path::PathBuf {
    cvr_host::paths::file(cvr_host::paths::Folder::Config, FILE)
}
/// The settings into the atomics and the tracker.
fn apply(s: &mut State) {
    let v = s.settings;
    // `enabled` is the next start's; whether there is a gaze now is the session's (no space, no gaze).
    SCANNER_ON.store(v.scanner_target, Relaxed);
    SELECT_FOLLOW.store(v.select_follow, Relaxed);
    SELECT_DWELL_MS.store(v.select_dwell_ms, Relaxed);
    MARKER.store(v.marker, Relaxed);
    let was = LOG_LEVEL.swap(v.log as i32, Relaxed);
    if was >= LogLevel::Trace as i32 && v.log < LogLevel::Trace {
        trace_flush();
    }
    s.tracker.calibration = v.active_calibration();
    s.tracker.hold_ms = u64::from(v.blink_hold_ms);
}
fn describe(v: &Settings) -> String {
    let c = v.active_calibration();
    format!(
        "eye tracking {}, scanner target {}, {} (dwell {} ms), blink hold {} ms, calibration {:?} (yaw {:.4} {:.4} {:.4}, pitch {:.4} {:.4} {:.4}{}), log {:?}, marker {}",
        if v.enabled { "on" } else { "off" },
        if v.scanner_target { "follows the eyes" } else { "stays on the head" },
        if v.select_follow { "on every glance" } else { "where the eyes rest" },
        v.select_dwell_ms,
        v.blink_hold_ms,
        v.calibration,
        c.yaw[0],
        c.yaw[1],
        c.yaw[2],
        c.pitch[0],
        c.pitch[1],
        c.pitch[2],
        if v.calibration == CalibrationChoice::Own && v.own_check_deg > 0.0 { format!(", checked to {:.2} deg", v.own_check_deg) } else { String::new() },
        v.log,
        if v.marker { "on" } else { "off" },
    )
}
fn load(s: &mut State) {
    let file = path();
    match std::fs::read(&file) {
        Ok(bytes) => {
            s.settings = Settings::parse(&String::from_utf8_lossy(&bytes));
            log!("[eye-gaze] {}: {}\n", file.display(), describe(&s.settings));
        }
        Err(_) => {
            s.settings = Settings::DEFAULT;
            log!("[eye-gaze] no {} yet, the defaults: {}\n", file.display(), describe(&s.settings));
        }
    }
    apply(s);
}
fn save(v: &Settings) {
    let file = path();
    if let Err(e) = std::fs::write(&file, v.to_text()) {
        log!("[eye-gaze] {} could not be written: {e}\n", file.display());
    }
}
/// The settings as they are.
pub fn settings() -> Settings {
    state().settings
}
/// The settings changed: put in force, written, the change logged. (`enabled` takes effect at the next start.)
pub fn set_settings(new: Settings) {
    let changes = {
        let mut s = state();
        let changes = new.changes_from(&s.settings);
        if changes.is_empty() {
            return;
        }
        s.settings = new;
        apply(&mut s);
        changes
    };
    // The file and the log outside the lock: the XR thread takes it every cycle.
    save(&new);
    let text = changes.join("; ");
    log!("[eye-gaze] settings: {text}\n");
    trace(&format!("\"ev\":\"settings\",\"changes\":\"{}\"", json_escape(&text)));
}
/// The settings' window's edit: what differs between `before` (what it read this frame) and `after` (what it holds
/// now) put onto the settings as they are -- so a calibration that finished in between keeps its fit.
pub fn edit_settings(before: &Settings, after: &Settings) {
    let mut v = settings();
    macro_rules! take {
        ($($field:ident),*) => {$(
            if after.$field != before.$field {
                v.$field = after.$field;
            }
        )*};
    }
    take!(enabled, scanner_target, select_follow, select_dwell_ms, blink_hold_ms, calibration, own, own_check_deg, log, marker);
    set_settings(v);
}
/// The eye tracking was switched since the extension was chosen: it takes effect at the next start.
pub fn restart_needed() -> bool {
    let s = state();
    s.enabled_at_start.is_some_and(|at| at != s.settings.enabled)
}
/// The runtime offers the extension (known once the instance's extensions were chosen).
pub fn offered() -> bool {
    state().available
}

/// The scanner's target follows the eyes (the setting; with false, the look-at hook does nothing it did not do before).
#[no_mangle]
pub extern "C" fn cvr_eye_gaze_scanner_enabled() -> bool {
    SCANNER_ON.load(Relaxed)
}
/// The scanner's target on the gaze every tick (cvr-gaze select.rs Mode::Follow).
#[no_mangle]
pub extern "C" fn cvr_eye_gaze_select_follow() -> bool {
    SELECT_FOLLOW.load(Relaxed)
}
/// How long the eyes rest before the scanner's target moves, milliseconds.
#[no_mangle]
pub extern "C" fn cvr_eye_gaze_select_dwell_ms() -> u32 {
    SELECT_DWELL_MS.load(Relaxed)
}
/// The gaze marker is wanted (cvr-render overlay_gaze.rs).
pub fn marker() -> bool {
    MARKER.load(Relaxed)
}

// ---- the runtime

/// The runtime's extensions that have to do with the eyes, for the log: what a headset offers when the one this
/// module wants is missing.
fn eye_extensions(list: &[xr::ExtensionProperties]) -> String {
    let mut names = Vec::new();
    for p in list {
        // SAFETY: the runtime's NUL-terminated name.
        let name = unsafe { CStr::from_ptr(p.extension_name.as_ptr()) }.to_string_lossy().into_owned();
        let lower = name.to_ascii_lowercase();
        if ["eye", "gaze", "foveat", "face", "social"].iter().any(|k| lower.contains(k)) {
            names.push(name);
        }
    }
    if names.is_empty() {
        "none".into()
    } else {
        names.join(" ")
    }
}

/// ChooseExtensions: with the eye tracking on, the extension's name when the runtime has it (null otherwise).
#[no_mangle]
pub unsafe extern "C" fn cvr_eye_gaze_choose_extension(available: *const xr::ExtensionProperties, count: u32) -> *const c_char {
    let mut s = state();
    s.enabled_at_start = Some(s.settings.enabled);
    // A new instance: the last one's handles are gone with it.
    (s.action, s.space, s.session, s.instance, s.eyes_path) = (xr::Action::NULL, xr::Space::NULL, xr::Session::NULL, xr::Instance::NULL, xr::Path::NULL);
    let list = if available.is_null() { &[][..] } else { core::slice::from_raw_parts(available, count as usize) };
    s.available = list.iter().any(|p| CStr::from_ptr(p.extension_name.as_ptr()) == EXTENSION);
    log!(
        "[eye-gaze] {} {}; the runtime's eye extensions: {}\n",
        EXTENSION.to_string_lossy(),
        if s.available { "available" } else { "NOT available on this runtime (the scanner stays on the head)" },
        eye_extensions(list)
    );
    if !s.settings.enabled {
        log!("[eye-gaze] switched off (eye_tracking=0 in gaze.ini): the extension is not asked for\n");
        set_status(Status::Off);
        return core::ptr::null();
    }
    if s.available {
        set_status(Status::Waiting);
        EXTENSION.as_ptr()
    } else {
        set_status(Status::NotOffered);
        core::ptr::null()
    }
}

/// CreateActions: the gaze pose action in the port's action set, suggested for the eye-gaze profile. Before the
/// session's action sets are attached, as the trackers' is.
#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn cvr_eye_gaze_create_actions(instance: u64, action_set: u64) {
    let mut s = state();
    if s.enabled_at_start != Some(true) || !s.available {
        return;
    }
    if action_set == 0 {
        log!("[eye-gaze] no action set to put the gaze action in (the port's input actions are off): no eye tracking this run\n");
        set_status(Status::Refused);
        return;
    }
    let instance = xr::Instance::from_raw(instance);
    s.instance = instance;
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
        log!("[eye-gaze] pose action not created: {r:?} ({})\n", r.into_raw());
        s.action = xr::Action::NULL;
        set_status(Status::Refused);
        return;
    }
    let (mut profile, mut binding) = (xr::Path::NULL, xr::Path::NULL);
    let (rp, rb) = (xrStringToPath(instance, PROFILE.as_ptr(), &mut profile), xrStringToPath(instance, BINDING.as_ptr(), &mut binding));
    if failed(rp) || failed(rb) {
        log!("[eye-gaze] the profile's paths were refused: profile {rp:?}, binding {rb:?}\n");
        set_status(Status::Refused);
        return;
    }
    let _ = xrStringToPath(instance, TOP_LEVEL.as_ptr(), &mut s.eyes_path);
    let bindings = [xr::ActionSuggestedBinding { action: s.action, binding }];
    let sb = xr::InteractionProfileSuggestedBinding {
        ty: xr::StructureType::INTERACTION_PROFILE_SUGGESTED_BINDING,
        next: core::ptr::null(),
        interaction_profile: profile,
        count_suggested_bindings: 1,
        suggested_bindings: bindings.as_ptr(),
    };
    let result = xrSuggestInteractionProfileBindings(instance, &sb);
    log!("[eye-gaze] pose action created; suggest bindings {} {} -> {result:?} ({})\n", PROFILE.to_string_lossy(), BINDING.to_string_lossy(), result.into_raw());
    if failed(result) {
        set_status(Status::Refused);
    }
}

/// What the system says of its eye tracking, for the log (and the status when it says no).
#[cfg(not(test))]
unsafe fn log_system_support(instance: xr::Instance, system: u64) {
    if instance == xr::Instance::NULL || system == 0 {
        return;
    }
    let mut eye = xr::SystemEyeGazeInteractionPropertiesEXT {
        ty: xr::StructureType::SYSTEM_EYE_GAZE_INTERACTION_PROPERTIES_EXT,
        next: core::ptr::null_mut(),
        supports_eye_gaze_interaction: false.into(),
    };
    let mut sys: xr::SystemProperties = core::mem::zeroed();
    sys.ty = xr::StructureType::SYSTEM_PROPERTIES;
    sys.next = (&raw mut eye).cast();
    let r = xrGetSystemProperties(instance, xr::SystemId::from_raw(system), &mut sys);
    if failed(r) {
        log!("[eye-gaze] the system's properties could not be read: {r:?}\n");
        return;
    }
    let supports = bool::from(eye.supports_eye_gaze_interaction);
    let name = CStr::from_ptr(sys.system_name.as_ptr()).to_string_lossy().into_owned();
    log!("[eye-gaze] system \"{name}\": supportsEyeGazeInteraction = {supports}\n");
    if !supports {
        log!("[eye-gaze] the runtime lists the extension but the headset reports no eye tracking: nothing will arrive\n");
        set_status(Status::Unsupported);
    }
}

/// OnSessionCreated: what the system supports, and the gaze action's space.
#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn cvr_eye_gaze_on_session_created(instance: u64, system: u64, session: u64) {
    let mut s = state();
    if s.action == xr::Action::NULL {
        if s.enabled_at_start == Some(true) && s.available {
            log!("[eye-gaze] session created without a gaze action (see above): no eye tracking this run\n");
            set_status(Status::Refused);
        }
        return;
    }
    let instance = xr::Instance::from_raw(instance);
    if s.instance == xr::Instance::NULL {
        s.instance = instance;
    }
    log_system_support(instance, system);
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
        log!("[eye-gaze] gaze space not created: {r:?} ({})\n", r.into_raw());
        s.space = xr::Space::NULL;
        set_status(Status::Refused);
    } else {
        log!("[eye-gaze] gaze space created; waiting for the first sample\n");
    }
    s.tracker.reset();
    s.session_ms = now_ms();
    s.first_cycle_ms = 0;
    (s.first_sample, s.hinted, s.gone_logged, s.profile, s.probe) = (false, false, false, xr::Path::NULL, Probe::default());
    let v = s.settings;
    trace(&format!(
        "\"ev\":\"start\",\"space\":{},\"scanner_target\":{},\"follow\":{},\"dwell_ms\":{},\"hold_ms\":{},\"calibration\":\"{:?}\"",
        s.space != xr::Space::NULL,
        v.scanner_target,
        v.select_follow,
        v.select_dwell_ms,
        v.blink_hold_ms,
        v.calibration
    ));
}

/// OnSessionDestroying: the space destroyed, the gaze cleared, a run in progress ended.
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
    s.run.reset();
    *cal_view() = CalibrationView::IDLE;
    *published() = Published { gaze: Gaze::NONE, raw: None, at_ms: 0 };
    if matches!(status(), Status::Tracking | Status::Lost) {
        set_status(Status::Waiting);
    }
    trace_flush();
}

/// The runtime's sample: the gaze space against VIEW at `time`, as a view-space direction; and what was seen on the
/// way, for the log.
#[cfg(not(test))]
unsafe fn runtime_sample(s: &State, view: xr::Space, time: xr::Time) -> (Option<[f32; 3]>, Probe) {
    let mut probe = Probe::default();
    if s.space == xr::Space::NULL || s.session == xr::Session::NULL || view == xr::Space::NULL {
        return (None, probe);
    }
    let get = xr::ActionStateGetInfo {
        ty: xr::StructureType::ACTION_STATE_GET_INFO,
        next: core::ptr::null(),
        action: s.action,
        subaction_path: xr::Path::NULL,
    };
    let mut pose_state = xr::ActionStatePose { ty: xr::StructureType::ACTION_STATE_POSE, next: core::ptr::null_mut(), is_active: false.into() };
    let rs = xrGetActionStatePose(s.session, &get, &mut pose_state);
    probe.state_result = rs.into_raw();
    probe.active = !failed(rs) && bool::from(pose_state.is_active);
    if !probe.active {
        return (None, probe);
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
    let rl = xrLocateSpace(s.space, view, time, &mut loc);
    probe.locate_result = rl.into_raw();
    if failed(rl) {
        return (None, probe);
    }
    probe.flags = loc.location_flags.into_raw();
    // Tracked, not merely valid: a "valid" orientation that is not tracked is the runtime's own guess through a blink,
    // and the hold is this module's (cvr-gaze tracker.rs).
    let need = xr::SpaceLocationFlags::ORIENTATION_VALID | xr::SpaceLocationFlags::ORIENTATION_TRACKED;
    if !loc.location_flags.contains(need) {
        return (None, probe);
    }
    let q = loc.pose.orientation;
    (Some(cvr_gaze::rotate(&[q.x, q.y, q.z, q.w], &[0.0, 0.0, -1.0])), probe)
}

/// The interaction profile bound to /user/eyes_ext, when it changed since the last look (at most once a second).
#[cfg(not(test))]
unsafe fn watch_profile(s: &mut State, now: u64) {
    if s.eyes_path == xr::Path::NULL || s.session == xr::Session::NULL || now.wrapping_sub(s.profile_checked_ms) < 1000 {
        return;
    }
    s.profile_checked_ms = now;
    let mut profile: xr::InteractionProfileState = core::mem::zeroed();
    profile.ty = xr::StructureType::INTERACTION_PROFILE_STATE;
    let r = xrGetCurrentInteractionProfile(s.session, s.eyes_path, &mut profile);
    if failed(r) || profile.interaction_profile == s.profile {
        return;
    }
    s.profile = profile.interaction_profile;
    let mut name = String::from("none (the runtime has bound nothing to the eyes yet)");
    if s.profile != xr::Path::NULL {
        let mut buffer = [0 as c_char; 256];
        let mut count = 0u32;
        if !failed(xrPathToString(s.instance, s.profile, buffer.len() as u32, &mut count, buffer.as_mut_ptr())) {
            name = CStr::from_ptr(buffer.as_ptr()).to_string_lossy().into_owned();
        }
    }
    log!("[eye-gaze] {} is bound to: {name}\n", TOP_LEVEL.to_string_lossy());
    trace(&format!("\"ev\":\"state\",\"what\":\"profile\",\"to\":\"{}\"", json_escape(&name)));
}

/// One tick of a calibration run, its events logged; a finished run's fit put in force. The settings to write to the
/// file once the lock is let go, when the run finished.
fn run_step(s: &mut State, now: u64, dt_s: f32, raw: Option<[f32; 3]>) -> Option<Settings> {
    if !s.run.running() {
        return None;
    }
    // The lights are the overlay's: while it does not draw them (a window over them, a place where nothing is
    // drawn) the run waits, and gives up after a while instead of reading eyes that have nothing to look at.
    if now.wrapping_sub(DRAWN_MS.load(Relaxed)) > DRAWN_FRESH_MS {
        if s.hidden_since_ms == 0 {
            s.hidden_since_ms = now.max(1);
            log!("[eye-gaze] calibration waiting: its lights are not being drawn (close the settings window)\n");
        }
        let mut v = cal_view();
        v.hidden = true;
        if now.wrapping_sub(s.hidden_since_ms) >= HIDDEN_LIMIT_MS {
            s.run.cancel();
            (v.phase, v.failure, v.has_target, v.hidden) = (4, FAILURE_NOT_SHOWN, false, false);
            log!("[eye-gaze] calibration FAILED: its lights could not be shown for {} s. The calibration in force is kept.\n", HIDDEN_LIMIT_MS / 1000);
            trace("\"ev\":\"cal\",\"step\":\"failed\",\"why\":\"NotShown\"");
        }
        return None;
    }
    if s.hidden_since_ms != 0 {
        s.hidden_since_ms = 0;
        log!("[eye-gaze] calibration goes on: its lights are drawn\n");
    }
    let reading = raw.map(|r| cvr_gaze::yaw_pitch_deg(&r));
    let view = s.run.step(dt_s, reading);
    let mut to_save = None;
    if let Some(t) = view.taken {
        log!("[eye-gaze] calibration: target {}/{} read raw yaw {:.2} pitch {:.2} ({} samples within {:.2} deg)\n", t.index + 1, view.count, t.raw[0], t.raw[1], t.samples, t.spread_deg);
        trace(&format!("\"ev\":\"cal\",\"step\":\"taken\",\"index\":{},\"raw\":[{:.3},{:.3}],\"spread\":{:.3},\"samples\":{}", t.index, t.raw[0], t.raw[1], t.spread_deg, t.samples));
    }
    match view.event {
        calibrate::Event::None => {}
        calibrate::Event::TargetShown { index } => {
            let t = view.target.unwrap_or([0.0; 2]);
            log!("[eye-gaze] calibration: target {}/{} at yaw {:.1} pitch {:.1}\n", index + 1, view.count, t[0], t[1]);
            trace(&format!("\"ev\":\"cal\",\"step\":\"shown\",\"index\":{index},\"target\":[{:.2},{:.2}]", t[0], t[1]));
        }
        calibrate::Event::Finished(o) => {
            let c = o.calibration;
            log!(
                "[eye-gaze] calibration DONE: yaw {:.5} {:.5} {:.5}, pitch {:.5} {:.5} {:.5}; error {:.2} deg on its own targets, {:.2} deg on the check targets (the calibration before: {:.2} deg). Kept.\n",
                c.yaw[0],
                c.yaw[1],
                c.yaw[2],
                c.pitch[0],
                c.pitch[1],
                c.pitch[2],
                o.fit_residual_deg,
                o.check_residual_deg,
                o.previous_check_residual_deg
            );
            trace(&format!(
                "\"ev\":\"cal\",\"step\":\"done\",\"yaw\":[{:.5},{:.5},{:.5}],\"pitch\":[{:.5},{:.5},{:.5}],\"fit\":{:.3},\"check\":{:.3},\"previous\":{:.3}",
                c.yaw[0], c.yaw[1], c.yaw[2], c.pitch[0], c.pitch[1], c.pitch[2], o.fit_residual_deg, o.check_residual_deg, o.previous_check_residual_deg
            ));
            let mut v = s.settings;
            (v.calibration, v.own, v.own_check_deg) = (CalibrationChoice::Own, c, o.check_residual_deg);
            s.settings = v;
            apply(s);
            to_save = Some(v);
        }
        calibrate::Event::Failed(why) => {
            let detail = s.run.outcome().map_or(String::new(), |o| {
                format!(" (the new fit: {:.2} deg on the check targets, the one in force: {:.2} deg)", o.check_residual_deg, o.previous_check_residual_deg)
            });
            log!(
                "[eye-gaze] calibration FAILED after {} of {} targets: {}{detail}. The calibration in force is kept.\n",
                view.index.min(view.count),
                view.count,
                match why {
                    Failure::NoGaze => "no eye tracking arrived",
                    Failure::Unsteady => "the eyes never rested on the next target",
                    Failure::BadFit => "the readings make no usable fit, or a worse one",
                    Failure::Cancelled => "cancelled",
                }
            );
            trace(&format!("\"ev\":\"cal\",\"step\":\"failed\",\"why\":\"{why:?}\",\"taken\":{}", view.index));
        }
    }
    *cal_view() = view_of(&view, &s.run);
    to_save
}

/// Locate (each XR cycle, the XR thread): the sample taken (or the test override's), calibrated, held, published; a
/// calibration run stepped; the log's lines.
#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn cvr_eye_gaze_locate(view: u64, time: i64) {
    let mut s = state();
    let test = CyberpunkVR_TestEyeGazeEnable.load(Relaxed);
    // The session's gaze, whatever the setting says now (that is the next start's): no space, nothing to read.
    if test == 0 && s.space == xr::Space::NULL {
        return;
    }
    let (raw, probe) = match test {
        1 => (cvr_gaze::from_tangents(f32::from_bits(CyberpunkVR_TestEyeGazeTanX.load(Relaxed)), f32::from_bits(CyberpunkVR_TestEyeGazeTanY.load(Relaxed))), Probe::default()),
        2 => (None, Probe::default()),
        _ => runtime_sample(&s, xr::Space::from_raw(view), xr::Time::from_nanos(time)),
    };
    let now = now_ms();
    if s.first_cycle_ms == 0 {
        s.first_cycle_ms = now.max(1);
    }
    let dt_s = if s.last_time_ns != 0 && time > s.last_time_ns { ((time - s.last_time_ns) as f64 / 1e9) as f32 } else { 0.0 };
    s.last_time_ns = time;
    let gaze = s.tracker.feed(raw, now);
    *published() = Published { gaze, raw, at_ms: now };
    let to_save = run_step(&mut s, now, dt_s, raw);

    // ---- the status and the log
    s.cycles += 1;
    match gaze.source {
        Source::Eye => {
            s.live += 1;
            s.last_live_ms = now;
        }
        Source::Hold => s.held += 1,
        Source::None => {}
    }
    if let Some(r) = raw {
        s.last_raw = cvr_gaze::yaw_pitch_deg(&r);
    }
    let cal = cvr_gaze::yaw_pitch_deg(&gaze.dir);
    if tracing() {
        trace(&format!(
            "\"ev\":\"sample\",\"src\":\"{}\",\"active\":{},\"flags\":{},\"res\":{},\"raw\":{},\"cal\":[{:.3},{:.3}]",
            source_name(gaze.source),
            probe.active,
            probe.flags,
            probe.locate_result,
            raw.map_or("null".to_string(), |r| {
                let yp = cvr_gaze::yaw_pitch_deg(&r);
                format!("[{:.3},{:.3}]", yp[0], yp[1])
            }),
            cal[0],
            cal[1]
        ));
    }
    if raw.is_some() && !s.first_sample {
        s.first_sample = true;
        log!(
            "[eye-gaze] THE EYES ARE TRACKED: first sample {} ms after the first cycle, raw yaw {:.2} pitch {:.2} -> {:.2} {:.2}{}\n",
            now.wrapping_sub(s.first_cycle_ms),
            s.last_raw[0],
            s.last_raw[1],
            cal[0],
            cal[1],
            if test != 0 { " (TEST OVERRIDE)" } else { "" }
        );
    }
    if test == 0 {
        if s.first_sample {
            set_status(if now.wrapping_sub(s.last_live_ms) <= 1000 { Status::Tracking } else { Status::Lost });
        } else if !matches!(status(), Status::Unsupported | Status::Refused) {
            set_status(Status::Waiting);
        }
        if !s.first_sample && !s.hinted && now.wrapping_sub(s.first_cycle_ms) >= SILENCE_HINT_MS {
            s.hinted = true;
            log!(
                "[eye-gaze] NO SAMPLE after {} s (action active: {}, xrGetActionStatePose {}, xrLocateSpace {}, flags {}). To check: \
                 SteamVR > Settings > Steam Link has eye tracking shared with applications; the SteamVR dashboard is closed; \
                 the headset's own eye tracking is on and calibrated; the game has the headset's focus.\n",
                SILENCE_HINT_MS / 1000,
                probe.active,
                probe.state_result,
                probe.locate_result,
                flags_text(probe.flags)
            );
        }
        watch_profile(&mut s, now);
    }
    if summary() {
        if probe.active != s.probe.active {
            log!("[eye-gaze] the gaze action is now {}\n", if probe.active { "ACTIVE" } else { "INACTIVE (the runtime is sending nothing)" });
            trace(&format!("\"ev\":\"state\",\"what\":\"active\",\"to\":{}", probe.active));
        }
        if probe.flags != s.probe.flags {
            log!("[eye-gaze] location flags: {} -> {}\n", flags_text(s.probe.flags), flags_text(probe.flags));
            trace(&format!("\"ev\":\"state\",\"what\":\"flags\",\"from\":{},\"to\":{}", s.probe.flags, probe.flags));
        }
        if probe.locate_result != s.probe.locate_result || probe.state_result != s.probe.state_result {
            log!("[eye-gaze] results: xrGetActionStatePose {} -> {}, xrLocateSpace {} -> {}\n", s.probe.state_result, probe.state_result, s.probe.locate_result, probe.locate_result);
        }
        if gaze.source != s.last_source {
            log!("[eye-gaze] source: {} -> {}\n", source_name(s.last_source), source_name(gaze.source));
            trace(&format!("\"ev\":\"state\",\"what\":\"source\",\"from\":\"{}\",\"to\":\"{}\"", source_name(s.last_source), source_name(gaze.source)));
        }
    } else if s.first_sample {
        // Quiet: only the eyes going for good and coming back (a blink, even a long one, is not worth a line).
        let gone = now.wrapping_sub(s.last_live_ms) >= GONE_MS;
        if gone != s.gone_logged {
            s.gone_logged = gone;
            log!("[eye-gaze] {}\n", if gone { "no eye gaze for a while (the scanner is on the head)" } else { "the eyes are tracked again" });
        }
    }
    s.probe = probe;
    s.last_source = gaze.source;
    if now.wrapping_sub(s.last_report_ms) >= 1000 {
        if summary() {
            log!(
                "[eye-gaze] {} cycles: {} live, {} held, {} none; status {:?}; active {}; flags {}; raw yaw {:.2} pitch {:.2} -> {:.2} {:.2}{}\n",
                s.cycles,
                s.live,
                s.held,
                s.cycles.saturating_sub(s.live + s.held),
                status(),
                probe.active,
                flags_text(probe.flags),
                s.last_raw[0],
                s.last_raw[1],
                cal[0],
                cal[1],
                if test != 0 { " (TEST OVERRIDE)" } else { "" }
            );
        }
        s.last_report_ms = now;
        (s.cycles, s.live, s.held) = (0, 0, 0);
    }
    drop(s);
    // The file outside the lock (the settings' window reads under it every frame).
    if let Some(v) = to_save {
        save(&v);
        log!("[eye-gaze] the calibration is saved to {}\n", path().display());
    }
}

// ---- the calibration run's controls

/// A run begins (false: no eye tracking to calibrate). The readings are the raw ones, so a run measures the tracker
/// whatever calibration is in force.
pub fn calibration_start() -> bool {
    let mut s = state();
    let test = CyberpunkVR_TestEyeGazeEnable.load(Relaxed) != 0;
    if !test && s.space == xr::Space::NULL {
        log!("[eye-gaze] calibration not started: no eye tracking (status {:?})\n", status());
        return false;
    }
    let previous = s.settings.active_calibration();
    s.run.start(previous);
    (s.last_time_ns, s.hidden_since_ms) = (0, 0);
    // A moment for the first frame to be drawn before the run counts as hidden.
    DRAWN_MS.store(now_ms(), Relaxed);
    *cal_view() = CalibrationView { phase: 1, count: (calibrate::FIT_TARGETS.len() + calibrate::CHECK_TARGETS.len()) as i32, ..CalibrationView::IDLE };
    log!(
        "[eye-gaze] calibration START: {} fit targets, {} check targets; status {:?}; the calibration in force: {:?}\n",
        calibrate::FIT_TARGETS.len(),
        calibrate::CHECK_TARGETS.len(),
        status(),
        s.settings.calibration
    );
    trace("\"ev\":\"cal\",\"step\":\"start\"");
    true
}
/// A run in progress ended (the calibration in force kept).
pub fn calibration_cancel() {
    let mut s = state();
    if s.run.running() {
        s.run.cancel();
        let mut v = cal_view();
        (v.phase, v.failure, v.has_target, v.hidden) = (4, 4, false, false);
        log!("[eye-gaze] calibration cancelled\n");
        trace("\"ev\":\"cal\",\"step\":\"failed\",\"why\":\"Cancelled\"");
    }
}
/// A finished or failed run put away (back to idle).
pub fn calibration_dismiss() {
    let mut s = state();
    if !s.run.running() {
        s.run.reset();
        *cal_view() = CalibrationView::IDLE;
    }
}
/// The run as it stands.
pub fn calibration_view() -> CalibrationView {
    *cal_view()
}
/// The measured default put back (the wearer's own fit stays in the file, unused).
pub fn calibration_use(choice: CalibrationChoice) {
    let mut v = settings();
    v.calibration = choice;
    set_settings(v);
}
#[no_mangle]
pub extern "C" fn cvr_eye_gaze_calibrating() -> bool {
    matches!(cal_view().phase, 1 | 2)
}

// ---- the readers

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
/// The same, for the scanner's target: false too with the scanner's target switched off.
#[no_mangle]
pub unsafe extern "C" fn cvr_eye_gaze_scanner_dir(out: *mut f32) -> bool {
    if !SCANNER_ON.load(Relaxed) {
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
/// The corrected and the raw directions (view space), for the marker: (corrected, its source, raw).
pub fn marker_dirs() -> Option<([f32; 3], Source, Option<[f32; 3]>)> {
    let p = published();
    if !p.gaze.valid() || now_ms().wrapping_sub(p.at_ms) > STALE_MS {
        return None;
    }
    Some((p.gaze.dir, p.gaze.source, p.raw))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flags_are_spelled() {
        assert_eq!(flags_text(0), "none");
        assert_eq!(flags_text(3), "orientation-valid+position-valid");
        assert_eq!(flags_text(1 | 4), "orientation-valid+orientation-tracked");
    }
    #[test]
    fn json_strings() {
        assert_eq!(json_escape("a \"b\" \\ c\n"), "a \\\"b\\\" \\\\ c ");
    }
    #[test]
    fn status_round_trip() {
        for s in [Status::Off, Status::NotOffered, Status::Unsupported, Status::Refused, Status::Waiting, Status::Tracking, Status::Lost] {
            assert_eq!(Status::from_raw(s as i32), s);
        }
    }
}
