//! The look-at turn: where the game's own look-at ray should point for an eye direction. The targeting system's ray
//! (TargetingUser_UpdateLookAtRay) is a position and a quaternion whose +Y is the look; the eye direction is in VIEW
//! space. The ray's own frame is taken as the head's: the port renders MAIN at the head centre under engine stereo, and
//! the ray is the one head aiming uses. So the point is the ray's origin plus the eye direction carried into that
//! frame -- and the hook's existing `turn_toward` (the reach's) does the turning, with the shortest arc, as it does for
//! a reaching hand.
use crate::{rotate, V3};

/// How far along the gaze the point is put: inside turn_toward's 0.05 .. 50 m window, far enough that the ray's
/// origin (between the eyes or at the camera) does not matter.
pub const AIM_DISTANCE_M: f32 = 30.0;

/// A view-space direction (OpenXR: +X right, +Y up, -Z ahead) in the game's local axes (+X right, +Y ahead, +Z up).
pub fn view_to_game_local(d: &V3) -> V3 {
    [d[0], -d[2], d[1]]
}
/// The world point the look-at ray is turned onto: `origin` and `orientation` are the ray's (the game's world).
pub fn aim_point(origin: &V3, orientation: &[f32; 4], gaze_view: &V3) -> Option<V3> {
    let n = orientation.iter().map(|v| v * v).sum::<f32>();
    if !n.is_finite() || (n - 1.0).abs() > 0.05 || origin.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let world = rotate(orientation, &view_to_game_local(gaze_view));
    let p = [origin[0] + world[0] * AIM_DISTANCE_M, origin[1] + world[1] * AIM_DISTANCE_M, origin[2] + world[2] * AIM_DISTANCE_M];
    p.iter().all(|v| v.is_finite()).then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::from_yaw_pitch_deg;
    #[test]
    fn straight_ahead_is_the_rays_own_line() {
        let p = aim_point(&[1.0, 2.0, 3.0], &[0.0, 0.0, 0.0, 1.0], &[0.0, 0.0, -1.0]).unwrap();
        assert!((p[0] - 1.0).abs() < 1e-4 && (p[1] - 32.0).abs() < 1e-4 && (p[2] - 3.0).abs() < 1e-4, "{p:?}");
    }
    #[test]
    fn right_and_up_keep_their_sides() {
        let right = aim_point(&[0.0; 3], &[0.0, 0.0, 0.0, 1.0], &from_yaw_pitch_deg([20.0, 0.0])).unwrap();
        assert!(right[0] > 0.0 && right[1] > 0.0 && right[2].abs() < 1e-3, "{right:?}");
        let up = aim_point(&[0.0; 3], &[0.0, 0.0, 0.0, 1.0], &from_yaw_pitch_deg([0.0, 20.0])).unwrap();
        assert!(up[2] > 0.0 && up[0].abs() < 1e-3, "{up:?}");
    }
    #[test]
    fn follows_the_head() {
        // the head turned 90 degrees to its left (about the game's +Z): ahead is -X, and a look to the right of it is +Y
        let s = core::f32::consts::FRAC_1_SQRT_2;
        let q = [0.0, 0.0, s, s];
        let ahead = aim_point(&[0.0; 3], &q, &[0.0, 0.0, -1.0]).unwrap();
        assert!(ahead[0] < -29.9 && ahead[1].abs() < 1e-3, "{ahead:?}");
        let right = aim_point(&[0.0; 3], &q, &from_yaw_pitch_deg([30.0, 0.0])).unwrap();
        assert!(right[1] > 0.0, "{right:?}");
    }
    #[test]
    fn refuses_a_bad_ray() {
        assert!(aim_point(&[0.0; 3], &[0.0, 0.0, 0.0, 0.0], &[0.0, 0.0, -1.0]).is_none());
        assert!(aim_point(&[f32::NAN, 0.0, 0.0], &[0.0, 0.0, 0.0, 1.0], &[0.0, 0.0, -1.0]).is_none());
    }
}
