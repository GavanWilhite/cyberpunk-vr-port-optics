//! The calibration: an affine map per axis from the tracker's (yaw, pitch) to the true one -- gain, cross-talk and
//! offset -- as the prototype's four-corner fit found it (godot/scripts/eye_calibration.gd):
//!     yaw'   = yaw_row   . (yaw, pitch, 1)
//!     pitch' = pitch_row . (yaw, pitch, 1)
use crate::{from_yaw_pitch_deg, yaw_pitch_deg, V3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calibration {
    pub yaw: [f32; 3],
    pub pitch: [f32; 3],
}
impl Calibration {
    /// No correction.
    pub const IDENTITY: Calibration = Calibration { yaw: [1.0, 0.0, 0.0], pitch: [0.0, 1.0, 0.0] };
    /// The fit measured in the prototype with a Steam Frame through SteamVR's OpenXR on 2026-10-10 (the prototype's
    /// GazeProvider.DEFAULT_CAL_*): raw error about 2.5 degrees high with a 15 % vertical gain error, residual 0.3
    /// degrees after it. Another wearer, or another fit of the headset, wants its own.
    pub const FRAME_PROTOTYPE_20261010: Calibration =
        Calibration { yaw: [1.04223, -0.11997, 0.49869], pitch: [0.10020, 0.85189, -2.46826] };

    pub fn correct_deg(&self, raw: [f32; 2]) -> [f32; 2] {
        [
            self.yaw[0] * raw[0] + self.yaw[1] * raw[1] + self.yaw[2],
            self.pitch[0] * raw[0] + self.pitch[1] * raw[1] + self.pitch[2],
        ]
    }
    /// A raw view-space direction corrected.
    pub fn apply(&self, raw: &V3) -> V3 {
        from_yaw_pitch_deg(self.correct_deg(yaw_pitch_deg(raw)))
    }
    /// Sane enough to use: finite, gains between a quarter and four, offsets under 20 degrees.
    pub fn plausible(&self) -> bool {
        let all = self.yaw.iter().chain(self.pitch.iter()).all(|v| v.is_finite());
        all && (0.25..=4.0).contains(&self.yaw[0])
            && (0.25..=4.0).contains(&self.pitch[1])
            && self.yaw[1].abs() < 1.0
            && self.pitch[0].abs() < 1.0
            && self.yaw[2].abs() < 20.0
            && self.pitch[2].abs() < 20.0
    }
    /// The least-squares fit over pairs (raw, truth), each (yaw, pitch) degrees; at least three points that are not
    /// on one line. None when the points do not determine it.
    pub fn fit(pairs: &[([f32; 2], [f32; 2])]) -> Option<Calibration> {
        if pairs.len() < 3 {
            return None;
        }
        // Normal equations in f64: (sum v v^T) row = sum v * truth, v = (yaw, pitch, 1).
        let mut m = [[0.0f64; 3]; 3];
        let mut by = [0.0f64; 3];
        let mut bp = [0.0f64; 3];
        for (raw, truth) in pairs {
            let v = [f64::from(raw[0]), f64::from(raw[1]), 1.0];
            for i in 0..3 {
                for j in 0..3 {
                    m[i][j] += v[i] * v[j];
                }
                by[i] += v[i] * f64::from(truth[0]);
                bp[i] += v[i] * f64::from(truth[1]);
            }
        }
        let yaw = solve3(m, by)?;
        let pitch = solve3(m, bp)?;
        let c = Calibration { yaw: yaw.map(|v| v as f32), pitch: pitch.map(|v| v as f32) };
        c.plausible().then_some(c)
    }
    /// The mean error of the fit over the pairs, degrees.
    pub fn residual_deg(&self, pairs: &[([f32; 2], [f32; 2])]) -> f32 {
        if pairs.is_empty() {
            return 0.0;
        }
        let sum: f32 = pairs
            .iter()
            .map(|(raw, truth)| {
                let c = self.correct_deg(*raw);
                ((c[0] - truth[0]).powi(2) + (c[1] - truth[1]).powi(2)).sqrt()
            })
            .sum();
        sum / pairs.len() as f32
    }
}

/// Cramer's rule; None for a matrix too close to singular.
fn solve3(m: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = |a: &[[f64; 3]; 3]| {
        a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
            + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0])
    };
    let d = det(&m);
    if !d.is_finite() || d.abs() < 1e-6 {
        return None;
    }
    let mut out = [0.0; 3];
    for (k, o) in out.iter_mut().enumerate() {
        let mut a = m;
        for i in 0..3 {
            a[i][k] = b[i];
        }
        *o = det(&a) / d;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_changes_nothing() {
        let d = from_yaw_pitch_deg([12.0, -7.0]);
        let c = Calibration::IDENTITY.apply(&d);
        assert!(crate::angle_deg(&d, &c) < 1e-3);
    }
    #[test]
    fn prototype_default_matches_its_numbers() {
        // The tracker read about 2.5 degrees high: looking straight ahead it reports roughly pitch +2.9, which the
        // fit brings to the centre.
        let c = Calibration::FRAME_PROTOTYPE_20261010;
        let straight = c.correct_deg([0.0, 0.0]);
        assert!((straight[0] - 0.49869).abs() < 1e-5 && (straight[1] + 2.46826).abs() < 1e-5);
        assert!(c.plausible());
    }
    #[test]
    fn fit_recovers_a_known_map() {
        let truth = Calibration { yaw: [1.05, -0.1, 0.5], pitch: [0.08, 0.85, -2.4] };
        // four corners and the centre, as the tracker would have read them: invert by fitting the other way round
        let corners = [[-15.0, -10.0], [15.0, -10.0], [15.0, 10.0], [-15.0, 10.0], [0.0, 0.0]];
        let pairs: Vec<_> = corners.iter().map(|raw| (*raw, truth.correct_deg(*raw))).collect();
        let got = Calibration::fit(&pairs).unwrap();
        for i in 0..3 {
            assert!((got.yaw[i] - truth.yaw[i]).abs() < 1e-3 && (got.pitch[i] - truth.pitch[i]).abs() < 1e-3, "{got:?}");
        }
        assert!(got.residual_deg(&pairs) < 1e-3);
    }
    #[test]
    fn fit_refuses_degenerate_points() {
        assert!(Calibration::fit(&[([0.0, 0.0], [0.0, 0.0]), ([1.0, 1.0], [1.0, 1.0])]).is_none());
        let line = [([0.0, 0.0], [0.0, 0.0]), ([1.0, 1.0], [1.0, 1.0]), ([2.0, 2.0], [2.0, 2.0])];
        assert!(Calibration::fit(&line).is_none());
    }
    #[test]
    fn implausible_is_refused() {
        assert!(!Calibration { yaw: [f32::NAN, 0.0, 0.0], pitch: [0.0, 1.0, 0.0] }.plausible());
        assert!(!Calibration { yaw: [1.0, 0.0, 45.0], pitch: [0.0, 1.0, 0.0] }.plausible());
    }
}
