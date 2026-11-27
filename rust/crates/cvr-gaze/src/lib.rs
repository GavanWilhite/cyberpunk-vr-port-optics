//! EYE GAZE, the part that needs no game and no runtime (so it is tested on any host: `cargo test -p cvr-gaze`).
//!
//! Conventions
//!   - A gaze DIRECTION is a unit vector in OpenXR VIEW space: +X right, +Y up, -Z ahead (what xrLocateSpace gives for
//!     the eye-gaze action's space against VIEW).
//!   - Yaw and pitch are degrees, yaw to the right, pitch up: yaw = atan2(x, -z), pitch = asin(y). These are the
//!     Cyberware prototype's (godot/scripts/gaze_provider.gd), so its measured calibration carries over unchanged.
//!   - The game's axes are +X right, +Y ahead, +Z up; a quaternion is [x, y, z, w].
//!
//! Modules: `calib` the affine fit, `calibrate` the session that measures it on head-fixed targets, `tracker` the blink hold, `aim` the look-at turn, `select` which point the
//! scanner's ray holds (glance to select), `zoom` the scanner zoom's dwell / keep-alive machine.
pub mod aim;
pub mod calib;
pub mod calibrate;
pub mod select;
pub mod settings;
pub mod tracker;
pub mod zoom;

pub type V3 = [f32; 3];

pub fn dot(a: &V3, b: &V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn normalize(v: V3) -> Option<V3> {
    let n = dot(&v, &v).sqrt();
    (n.is_finite() && n > 1e-6).then(|| [v[0] / n, v[1] / n, v[2] / n])
}
/// The angle between two unit vectors, degrees.
pub fn angle_deg(a: &V3, b: &V3) -> f32 {
    // From the chord, not the cosine: acos loses a small angle to f32 (a twentieth of a degree near zero), and the
    // rest tests here are about fractions of a degree.
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (2.0 * (dot(&d, &d).sqrt() * 0.5).clamp(0.0, 1.0).asin()).to_degrees()
}
/// A view-space direction as (yaw, pitch) degrees.
pub fn yaw_pitch_deg(d: &V3) -> [f32; 2] {
    [d[0].atan2(-d[2]).to_degrees(), d[1].clamp(-1.0, 1.0).asin().to_degrees()]
}
/// (yaw, pitch) degrees as a view-space direction.
pub fn from_yaw_pitch_deg(yp: [f32; 2]) -> V3 {
    let (y, p) = (yp[0].to_radians(), yp[1].to_radians());
    [y.sin() * p.cos(), p.sin(), -y.cos() * p.cos()]
}
/// A view-space direction from the tangents of its angles (x right, y up), as PR #288's test override gives it:
/// the ray (tan_x, tan_y, -1).
pub fn from_tangents(tan_x: f32, tan_y: f32) -> Option<V3> {
    normalize([tan_x, tan_y, -1.0])
}
/// A unit quaternion's rotation of a vector.
pub fn rotate(q: &[f32; 4], v: &V3) -> V3 {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let t = [2.0 * (y * v[2] - z * v[1]), 2.0 * (z * v[0] - x * v[2]), 2.0 * (x * v[1] - y * v[0])];
    [
        v[0] + w * t[0] + (y * t[2] - z * t[1]),
        v[1] + w * t[1] + (z * t[0] - x * t[2]),
        v[2] + w * t[2] + (x * t[1] - y * t[0]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn yaw_pitch_round_trip() {
        for yp in [[0.0, 0.0], [20.0, -10.0], [-35.0, 25.0], [5.0, 40.0]] {
            let back = yaw_pitch_deg(&from_yaw_pitch_deg(yp));
            assert!((back[0] - yp[0]).abs() < 1e-3 && (back[1] - yp[1]).abs() < 1e-3, "{yp:?} -> {back:?}");
        }
        assert_eq!(yaw_pitch_deg(&[0.0, 0.0, -1.0]), [0.0, 0.0]);
        assert!(yaw_pitch_deg(&from_yaw_pitch_deg([10.0, 0.0]))[0] > 0.0, "yaw is to the right");
        assert!(from_yaw_pitch_deg([10.0, 0.0])[0] > 0.0);
        assert!(from_yaw_pitch_deg([0.0, 10.0])[1] > 0.0, "pitch is up");
    }
    #[test]
    fn tangents() {
        let d = from_tangents(1.0, 0.0).unwrap();
        assert!((yaw_pitch_deg(&d)[0] - 45.0).abs() < 1e-3);
    }
    #[test]
    fn rotation() {
        // 90 degrees about +Z turns +Y (the game's ahead) onto -X.
        let s = core::f32::consts::FRAC_1_SQRT_2;
        let r = rotate(&[0.0, 0.0, s, s], &[0.0, 1.0, 0.0]);
        assert!((r[0] + 1.0).abs() < 1e-5 && r[1].abs() < 1e-5 && r[2].abs() < 1e-5, "{r:?}");
    }
}
