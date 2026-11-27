//! The gaze the rest of the port reads: the calibrated eye sample while the tracker has one, the last one held through
//! a blink (head-local, so it turns with the head) for at most `hold_ms`, then nothing -- and with nothing, every
//! consumer leaves the game as it is without eye tracking (the head's own ray). The prototype's GazeProvider rule:
//! a dropout holds the last sample instead of reporting "looked away".
use crate::calib::Calibration;
use crate::V3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// No eye gaze: consumers fall back to the head.
    None,
    /// A live sample.
    Eye,
    /// The last sample, held through a dropout.
    Hold,
}

#[derive(Clone, Copy, Debug)]
pub struct Gaze {
    pub source: Source,
    /// View-space unit direction (calibrated); straight ahead while `source` is None.
    pub dir: V3,
}
impl Gaze {
    pub const NONE: Gaze = Gaze { source: Source::None, dir: [0.0, 0.0, -1.0] };
    pub fn valid(&self) -> bool {
        self.source != Source::None
    }
}

pub struct Tracker {
    pub calibration: Calibration,
    /// The prototype's hold_timeout_s.
    pub hold_ms: u64,
    /// Samples further than this from straight ahead are a tracker fault, not a look (the eye cannot turn that far).
    pub max_angle_deg: f32,
    last: Option<(V3, u64)>,
}
impl Tracker {
    pub const fn new(calibration: Calibration) -> Tracker {
        Tracker { calibration, hold_ms: 400, max_angle_deg: 55.0, last: None }
    }
    /// One XR cycle: the raw view-space direction when the runtime has one, the time in milliseconds.
    pub fn feed(&mut self, raw: Option<V3>, now_ms: u64) -> Gaze {
        let sample = raw
            .and_then(crate::normalize)
            .map(|d| self.calibration.apply(&d))
            .filter(|d| crate::angle_deg(d, &[0.0, 0.0, -1.0]) <= self.max_angle_deg);
        match sample {
            Some(dir) => {
                self.last = Some((dir, now_ms));
                Gaze { source: Source::Eye, dir }
            }
            None => match self.last {
                Some((dir, at)) if now_ms.saturating_sub(at) <= self.hold_ms => Gaze { source: Source::Hold, dir },
                _ => {
                    self.last = None;
                    Gaze::NONE
                }
            },
        }
    }
    pub fn reset(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::from_yaw_pitch_deg;
    #[test]
    fn blink_holds_then_lets_go() {
        let mut t = Tracker::new(Calibration::IDENTITY);
        let look = from_yaw_pitch_deg([10.0, 5.0]);
        assert_eq!(t.feed(Some(look), 1000).source, Source::Eye);
        let held = t.feed(None, 1200);
        assert_eq!(held.source, Source::Hold);
        assert!(crate::angle_deg(&held.dir, &look) < 1e-3);
        assert_eq!(t.feed(None, 1400).source, Source::Hold, "the hold lasts to its limit");
        assert_eq!(t.feed(None, 1401).source, Source::None);
        assert_eq!(t.feed(None, 1402).source, Source::None, "and does not come back by itself");
        assert_eq!(t.feed(Some(look), 1500).source, Source::Eye);
    }
    #[test]
    fn nothing_before_the_first_sample() {
        let mut t = Tracker::new(Calibration::IDENTITY);
        assert!(!t.feed(None, 0).valid());
    }
    #[test]
    fn faults_are_dropouts() {
        let mut t = Tracker::new(Calibration::IDENTITY);
        assert!(!t.feed(Some([f32::NAN, 0.0, -1.0]), 0).valid());
        assert!(!t.feed(Some([0.0, 0.0, 0.0]), 0).valid());
        assert!(!t.feed(Some([0.0, 0.0, 1.0]), 0).valid(), "behind the head");
        assert!(t.feed(Some([0.0, 0.0, -2.0]), 0).valid(), "an unnormalised sample is normalised");
    }
    #[test]
    fn calibration_is_applied() {
        let mut t = Tracker::new(Calibration { yaw: [1.0, 0.0, 3.0], pitch: [0.0, 1.0, 0.0] });
        let g = t.feed(Some([0.0, 0.0, -1.0]), 0);
        assert!((crate::yaw_pitch_deg(&g.dir)[0] - 3.0).abs() < 1e-3);
    }
}
