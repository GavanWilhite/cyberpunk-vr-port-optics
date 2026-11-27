//! The eye tracking's settings and their file's text (gaze.ini in the port's config folder): `key=value` lines, read
//! whole and written whole. A file of their own, because vrport.ini is rewritten from the keys the live controls know
//! on every save -- a key they do not know is a key deleted.
//!
//! Only the text is here (so it is tested on any host); cvr-xr's eye_gaze.rs reads and writes the file.
use crate::calib::Calibration;

/// Which calibration corrects the tracker's reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalibrationChoice {
    /// The raw reading.
    None,
    /// The fit measured in the prototype (calib.rs FRAME_PROTOTYPE_20261010).
    Measured,
    /// The wearer's own, from the calibration run (or typed into the file).
    Own,
}
/// How much is written about the gaze.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    /// Start-up, failures and one-time lines.
    Quiet = 0,
    /// A line a second and every change of state, in the port's log.
    Summary = 1,
    /// Also every sample and every decision, as JSON lines in log\gaze_trace.jsonl.
    Trace = 2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The extension asked of the runtime at the next start (when the runtime offers it), the gaze read.
    pub enabled: bool,
    /// The scanner's target follows the eyes.
    pub scanner_target: bool,
    /// The target on the gaze every tick, instead of on the last place the eyes rested.
    pub select_follow: bool,
    /// How long the eyes rest on a spot before the target moves there.
    pub select_dwell_ms: u32,
    /// How long the last reading is held through a blink.
    pub blink_hold_ms: u32,
    pub calibration: CalibrationChoice,
    /// The wearer's own fit (used with CalibrationChoice::Own).
    pub own: Calibration,
    /// The own fit's mean error on the run's check targets, degrees (0 when not measured).
    pub own_check_deg: f32,
    pub log: LogLevel,
    /// A ring drawn where the port thinks the eyes look (and a dot on the raw reading).
    pub marker: bool,
}
impl Settings {
    pub const DEFAULT: Settings = Settings {
        enabled: true,
        scanner_target: true,
        select_follow: false,
        select_dwell_ms: 120,
        blink_hold_ms: 400,
        calibration: CalibrationChoice::Measured,
        own: Calibration::IDENTITY,
        own_check_deg: 0.0,
        log: LogLevel::Quiet,
        marker: false,
    };
    pub const DWELL_MS: (u32, u32) = (40, 600);
    pub const HOLD_MS: (u32, u32) = (0, 1500);

    /// The calibration in force.
    pub fn active_calibration(&self) -> Calibration {
        match self.calibration {
            CalibrationChoice::None => Calibration::IDENTITY,
            CalibrationChoice::Measured => Calibration::FRAME_PROTOTYPE_20261010,
            CalibrationChoice::Own if self.own.plausible() => self.own,
            CalibrationChoice::Own => Calibration::FRAME_PROTOTYPE_20261010,
        }
    }
    /// The file's text read: a key the text lacks, or whose value does not read or is out of range, keeps the default.
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::DEFAULT;
        let flag = |key: &str, into: &mut bool| {
            if let Some(v) = value(text, key) {
                *into = v != 0.0;
            }
        };
        flag("eye_tracking", &mut s.enabled);
        flag("scanner_target", &mut s.scanner_target);
        flag("select_follow", &mut s.select_follow);
        flag("marker", &mut s.marker);
        if let Some(v) = value(text, "select_dwell_ms") {
            s.select_dwell_ms = (v as u32).clamp(Self::DWELL_MS.0, Self::DWELL_MS.1);
        }
        if let Some(v) = value(text, "blink_hold_ms") {
            s.blink_hold_ms = (v.max(0.0) as u32).clamp(Self::HOLD_MS.0, Self::HOLD_MS.1);
        }
        s.log = match value(text, "log") {
            Some(v) if v >= 2.0 => LogLevel::Trace,
            Some(v) if v >= 1.0 => LogLevel::Summary,
            _ => LogLevel::Quiet,
        };
        let row = |axis: &str| Some([value(text, &format!("cal_{axis}_a"))?, value(text, &format!("cal_{axis}_b"))?, value(text, &format!("cal_{axis}_c"))?]);
        if let (Some(yaw), Some(pitch)) = (row("yaw"), row("pitch")) {
            let own = Calibration { yaw, pitch };
            if own.plausible() {
                s.own = own;
                s.own_check_deg = value(text, "cal_check_deg").filter(|v| (0.0..90.0).contains(v)).unwrap_or(0.0);
            }
        }
        s.calibration = match value(text, "calibration") {
            Some(v) if v == 0.0 => CalibrationChoice::None,
            Some(v) if v == 2.0 && s.own != Calibration::IDENTITY => CalibrationChoice::Own,
            _ => CalibrationChoice::Measured,
        };
        s
    }
    /// The file's text.
    pub fn to_text(&self) -> String {
        let b = |v: bool| i32::from(v);
        let c = match self.calibration {
            CalibrationChoice::None => 0,
            CalibrationChoice::Measured => 1,
            CalibrationChoice::Own => 2,
        };
        format!(
            "; Eye tracking (rust/crates/cvr-xr/src/eye_gaze.rs). Written by the port; edit with the game closed.\n\
             ; eye_tracking: 1 asks the runtime for eye gaze at the next start, when it offers it. 0 never.\n\
             eye_tracking={}\n\
             ; scanner_target: 1 the scanner's target follows the eyes.\n\
             scanner_target={}\n\
             ; select_follow: 0 the target moves when the eyes REST on a new spot, 1 with every glance.\n\
             select_follow={}\n\
             select_dwell_ms={}\n\
             blink_hold_ms={}\n\
             ; calibration: 0 none, 1 the measured default (Steam Frame, 2026-10-10), 2 your own (below).\n\
             calibration={c}\n\
             ; corrected = a*yaw + b*pitch + c, degrees; cal_check_deg is its error on the run's check targets.\n\
             cal_yaw_a={:.5}\ncal_yaw_b={:.5}\ncal_yaw_c={:.5}\n\
             cal_pitch_a={:.5}\ncal_pitch_b={:.5}\ncal_pitch_c={:.5}\n\
             cal_check_deg={:.3}\n\
             ; log: 0 quiet, 1 a line a second in cyberpunkvrport.log, 2 also every sample in log\\gaze_trace.jsonl.\n\
             log={}\n\
             ; marker: 1 draws a ring where the port thinks you look.\n\
             marker={}\n",
            b(self.enabled),
            b(self.scanner_target),
            b(self.select_follow),
            self.select_dwell_ms,
            self.blink_hold_ms,
            self.own.yaw[0],
            self.own.yaw[1],
            self.own.yaw[2],
            self.own.pitch[0],
            self.own.pitch[1],
            self.own.pitch[2],
            self.own_check_deg,
            self.log as i32,
            b(self.marker),
        )
    }
    /// What differs from `other`, as "key a -> b" pieces for the log.
    pub fn changes_from(&self, other: &Settings) -> Vec<String> {
        let mut out = Vec::new();
        let mut note = |key: &str, a: String, b: String| {
            if a != b {
                out.push(format!("{key} {a} -> {b}"));
            }
        };
        note("eye_tracking", other.enabled.to_string(), self.enabled.to_string());
        note("scanner_target", other.scanner_target.to_string(), self.scanner_target.to_string());
        note("select_follow", other.select_follow.to_string(), self.select_follow.to_string());
        note("select_dwell_ms", other.select_dwell_ms.to_string(), self.select_dwell_ms.to_string());
        note("blink_hold_ms", other.blink_hold_ms.to_string(), self.blink_hold_ms.to_string());
        note("calibration", format!("{:?}", other.calibration), format!("{:?}", self.calibration));
        note("own fit", format!("{:?}", other.own), format!("{:?}", self.own));
        note("log", format!("{:?}", other.log), format!("{:?}", self.log));
        note("marker", other.marker.to_string(), self.marker.to_string());
        out
    }
}

/// `key=value` (spaces allowed around the `=`; `;` and `#` start a comment): the value as a number.
pub fn value(text: &str, key: &str) -> Option<f32> {
    text.lines().find_map(|line| {
        let line = line.split([';', '#']).next().unwrap_or("").trim();
        let (k, v) = line.split_once('=')?;
        (k.trim() == key).then(|| v.trim().parse::<f32>().ok()).flatten().filter(|v| v.is_finite())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers() {
        let text = "eye_tracking = 1\n; log=1\nscanner_target=0 ; off\nother=2\nbad=nan\n";
        assert_eq!(value(text, "eye_tracking"), Some(1.0));
        assert_eq!(value(text, "log"), None, "a commented line is not a setting");
        assert_eq!(value(text, "scanner_target"), Some(0.0));
        assert_eq!(value(text, "eye"), None, "a key is its whole name");
        assert_eq!(value(text, "bad"), None);
    }
    #[test]
    fn an_empty_file_is_the_defaults() {
        assert_eq!(Settings::parse(""), Settings::DEFAULT);
        assert_eq!(Settings::DEFAULT.active_calibration(), Calibration::FRAME_PROTOTYPE_20261010);
    }
    #[test]
    fn round_trip() {
        let s = Settings {
            enabled: false,
            scanner_target: false,
            select_follow: true,
            select_dwell_ms: 200,
            blink_hold_ms: 250,
            calibration: CalibrationChoice::Own,
            own: Calibration { yaw: [1.1, -0.05, 1.0], pitch: [0.02, 0.9, -2.0] },
            own_check_deg: 0.412,
            log: LogLevel::Trace,
            marker: true,
        };
        let back = Settings::parse(&s.to_text());
        assert_eq!(back, s, "{}", s.to_text());
        assert_eq!(back.active_calibration(), s.own);
        assert_eq!(Settings::parse(&Settings::DEFAULT.to_text()), Settings::DEFAULT);
    }
    #[test]
    fn bad_values_keep_the_defaults() {
        let s = Settings::parse("select_dwell_ms=5\nblink_hold_ms=99999\ncalibration=2\ncal_yaw_a=1\ncal_yaw_b=0\ncal_yaw_c=90\ncal_pitch_a=0\ncal_pitch_b=1\ncal_pitch_c=0\n");
        assert_eq!(s.select_dwell_ms, Settings::DWELL_MS.0);
        assert_eq!(s.blink_hold_ms, Settings::HOLD_MS.1);
        assert_eq!(s.calibration, CalibrationChoice::Measured, "an implausible own fit is not used");
        assert_eq!(Settings::parse("calibration=2").calibration, CalibrationChoice::Measured, "own without its numbers");
        assert_eq!(Settings::parse("calibration=0").active_calibration(), Calibration::IDENTITY);
    }
    #[test]
    fn changes_are_named() {
        let mut s = Settings::DEFAULT;
        s.marker = true;
        s.select_dwell_ms = 300;
        let c = s.changes_from(&Settings::DEFAULT);
        assert_eq!(c, ["select_dwell_ms 120 -> 300", "marker false -> true"]);
    }
}
