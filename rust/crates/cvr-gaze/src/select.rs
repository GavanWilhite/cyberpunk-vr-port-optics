//! GLANCE TO SELECT: which world point the scanner's look-at ray holds, from where the eyes go.
//!
//! The eyes do not stay on a target: they jump to the quickhack list to read it, to the details panel, back. A ray
//! that simply followed them would drop the target the moment its own panel is read. So the ray holds the last
//! FIXATION: it moves only when the gaze has rested on a new spot for `dwell_ms`, and not at all while `freeze` is set
//! (the hack list being worked with the stick). That is the prototype's rule for tagging -- rest to act, an exact zone
//! -- applied to the game's own target pick.
//!
//! KNOWN LIMIT, the first thing to judge in the headset: a rest on the PANEL is a rest too. The ray then leaves the
//! target unless the list is being worked (freeze) or the panel sits within `switch_deg` of the target. The intended
//! fix is a lock on the game's OBJECT (the ray held on the entity the scanner has, released by a rest on another
//! entity), which needs the game's answer and so cannot be made or checked outside it. `Mode::Follow` is the raw
//! alternative for comparison.
use crate::{angle_deg, normalize, V3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The ray on the gaze every tick.
    Follow,
    /// The ray on the last fixation.
    Fixation,
}
#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub mode: Mode,
    /// A gaze staying within this of where it settled is resting.
    pub rest_deg: f32,
    /// Rested this long, the spot is a fixation.
    pub dwell_ms: u64,
    /// A fixation nearer than this to the held point does not move it (the eye's drift on one target).
    pub switch_deg: f32,
    /// Without any gaze for this long the point is let go (the head's ray again).
    pub lost_ms: u64,
    /// The point's distance along the gaze.
    pub distance_m: f32,
}
impl Default for Config {
    fn default() -> Config {
        Config { mode: Mode::Fixation, rest_deg: 1.5, dwell_ms: 120, switch_deg: 1.0, lost_ms: 1500, distance_m: crate::aim::AIM_DISTANCE_M }
    }
}

/// What a step did to the held point, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    None,
    /// A first fixation: the ray leaves the head's line.
    Selected,
    /// A fixation on a new spot.
    Moved,
    /// The gaze was gone too long: the head's ray again.
    Lost,
}

pub struct Selector {
    pub config: Config,
    /// What the last step did.
    pub event: Event,
    /// Whether the last step held the point against a rest elsewhere (the freeze).
    pub frozen: bool,
    point: Option<V3>,
    candidate: Option<(V3, u64)>,
    last_gaze_ms: u64,
}
impl Selector {
    pub const fn new(config: Config) -> Selector {
        Selector { config, event: Event::None, frozen: false, point: None, candidate: None, last_gaze_ms: 0 }
    }
    pub fn reset(&mut self) {
        self.point = None;
        self.candidate = None;
    }
    pub fn point(&self) -> Option<V3> {
        self.point
    }
    /// One tick: the ray's origin, the gaze's world direction (None in a dropout), the clock, the freeze. The world
    /// point the ray is turned onto, or None for the head's own ray.
    pub fn step(&mut self, origin: &V3, gaze: Option<V3>, now_ms: u64, freeze: bool) -> Option<V3> {
        let c = self.config;
        // Frozen is the freeze with a point to hold, with or without a gaze on this tick.
        (self.event, self.frozen) = (Event::None, freeze && self.point.is_some());
        let Some(g) = gaze.and_then(normalize) else {
            self.candidate = None;
            if self.point.is_some() && now_ms.saturating_sub(self.last_gaze_ms) > c.lost_ms {
                self.point = None;
                self.event = Event::Lost;
            }
            return self.point;
        };
        self.last_gaze_ms = now_ms;
        let at = |d: &V3| [origin[0] + d[0] * c.distance_m, origin[1] + d[1] * c.distance_m, origin[2] + d[2] * c.distance_m];
        if self.frozen {
            self.candidate = None;
            return self.point;
        }
        if c.mode == Mode::Follow {
            if self.point.is_none() {
                self.event = Event::Selected;
            }
            self.point = Some(at(&g));
            return self.point;
        }
        // Where the gaze settled, and since when.
        let (settled, since) = match self.candidate {
            Some((d, t)) if angle_deg(&d, &g) <= c.rest_deg => (d, t),
            _ => {
                self.candidate = Some((g, now_ms));
                (g, now_ms)
            }
        };
        if now_ms.saturating_sub(since) >= c.dwell_ms {
            let moved = match self.point {
                None => true,
                Some(p) => normalize([p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]]).is_none_or(|held| angle_deg(&held, &settled) > c.switch_deg),
            };
            if moved {
                self.event = if self.point.is_none() { Event::Selected } else { Event::Moved };
                self.point = Some(at(&settled));
            }
        }
        self.point
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::from_yaw_pitch_deg;
    const O: V3 = [0.0; 3];
    fn dir_of(p: V3) -> V3 {
        normalize(p).unwrap()
    }
    fn look(s: &mut Selector, yaw: f32, from_ms: u64, for_ms: u64, freeze: bool) -> Option<V3> {
        let mut out = None;
        let mut t = from_ms;
        while t <= from_ms + for_ms {
            out = s.step(&O, Some(from_yaw_pitch_deg([yaw, 0.0])), t, freeze);
            t += 11;
        }
        out
    }
    #[test]
    fn a_rest_selects_and_a_passing_glance_does_not() {
        let mut s = Selector::new(Config::default());
        assert!(look(&mut s, 10.0, 0, 60, false).is_none(), "not rested long enough yet");
        let p = look(&mut s, 10.0, 70, 100, false).expect("a rest selects");
        assert!(angle_deg(&dir_of(p), &from_yaw_pitch_deg([10.0, 0.0])) < 0.01);
        // a sweep across 30 degrees in 100 ms never rests
        let mut t = 300;
        for n in 0..10 {
            let got = s.step(&O, Some(from_yaw_pitch_deg([10.0 + n as f32 * 3.0, 0.0])), t, false).unwrap();
            assert_eq!(got, p, "the held point stays through a saccade");
            t += 11;
        }
    }
    #[test]
    fn a_new_rest_moves_it_and_drift_does_not() {
        let mut s = Selector::new(Config::default());
        let p = look(&mut s, 0.0, 0, 200, false).unwrap();
        assert_eq!(look(&mut s, 0.6, 300, 300, false).unwrap(), p, "drift inside switch_deg");
        let q = look(&mut s, 15.0, 700, 200, false).unwrap();
        assert!(angle_deg(&dir_of(q), &from_yaw_pitch_deg([15.0, 0.0])) < 0.01);
    }
    #[test]
    fn freeze_holds_through_a_rest_elsewhere() {
        let mut s = Selector::new(Config::default());
        let p = look(&mut s, 0.0, 0, 200, false).unwrap();
        assert_eq!(look(&mut s, 25.0, 300, 500, true).unwrap(), p, "reading the list with the stick in hand");
        assert_eq!(look(&mut s, 0.0, 900, 200, false).unwrap(), p, "and back on the target");
    }
    #[test]
    fn freeze_without_a_point_still_lets_the_first_one_be_made() {
        let mut s = Selector::new(Config::default());
        assert!(look(&mut s, 5.0, 0, 200, true).is_some());
    }
    #[test]
    fn a_blink_keeps_it_a_long_loss_lets_go() {
        let mut s = Selector::new(Config::default());
        let p = look(&mut s, 0.0, 0, 200, false).unwrap();
        assert_eq!(s.step(&O, None, 600, false), Some(p));
        assert_eq!(s.step(&O, None, 1600, false), Some(p));
        assert_eq!(s.step(&O, None, 1800, false), None);
        assert_eq!(s.event, Event::Lost);
    }
    #[test]
    fn events_name_what_happened() {
        let mut s = Selector::new(Config::default());
        let mut seen = Vec::new();
        for (yaw, from) in [(0.0, 0u64), (0.3, 400), (20.0, 800)] {
            let mut t = from;
            while t <= from + 300 {
                s.step(&O, Some(from_yaw_pitch_deg([yaw, 0.0])), t, false);
                if s.event != Event::None {
                    seen.push(s.event);
                }
                t += 11;
            }
        }
        assert_eq!(seen, [Event::Selected, Event::Moved]);
        s.step(&O, Some(from_yaw_pitch_deg([-20.0, 0.0])), 1200, true);
        assert!(s.frozen);
    }
    #[test]
    fn follow_mode_is_the_gaze() {
        let mut s = Selector::new(Config { mode: Mode::Follow, ..Config::default() });
        let p = s.step(&O, Some(from_yaw_pitch_deg([7.0, 3.0])), 0, false).unwrap();
        assert!(angle_deg(&dir_of(p), &from_yaw_pitch_deg([7.0, 3.0])) < 0.01);
    }
    #[test]
    fn the_point_is_in_the_world_not_on_the_head() {
        // the origin moves (a step sideways): the held point does not
        let mut s = Selector::new(Config::default());
        let p = look(&mut s, 0.0, 0, 200, false).unwrap();
        let moved = [0.5, 0.0, 0.0];
        let toward = normalize([p[0] - moved[0], p[1] - moved[1], p[2] - moved[2]]);
        assert_eq!(s.step(&moved, toward, 300, false), Some(p));
    }
}
