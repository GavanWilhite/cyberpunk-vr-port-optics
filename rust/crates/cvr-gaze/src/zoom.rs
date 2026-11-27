//! The scanner zoom's machine, as the Cyberware prototype settled it in the headset (godot/scripts/gaze_zoom.gd, the
//! 2026-10-10 rounds): while the zoom is armed and the gaze RESTS, a short dwell counted in ticks opens a window
//! anchored on the WORLD point looked at; the head may move, the eyes may wander inside the window; a look outside the
//! keep-alive zone warns (the ring changes colour or fades -- nothing shrinks or travels) and after a short grace
//! closes it, and the dwell starts over while the zoom stays armed; the anchor leaving the field of view closes it too.
//! A blink is not a look away.
//!
//! This is the decision only: what is open, where, how magnified. What draws it is the caller's (see
//! gaze-optics/gaze-optics.md: the port's own camera-scope path is the intended picture).
use crate::{angle_deg, normalize, V3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Closed,
    /// The gaze rests; `ticks` of `tick_count` have sounded.
    Dwelling,
    Open,
    /// Open, the gaze outside the keep-alive zone: the warning shows.
    Grace,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    None,
    DwellStart,
    /// The n-th tick (1-based).
    Tick(u32),
    Open,
    Warn,
    Recovered,
    ClosedLookedAway,
    ClosedReleased,
    ClosedOutOfView,
}

/// The prototype's tunables at the values kept after its headset rounds.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub dwell_time_s: f32,
    pub tick_count: u32,
    /// The gaze slower than this rests.
    pub dwell_motion_deg_s: f32,
    /// Low-pass on the direction for the rest test (the eye's own jitter).
    pub rest_smoothing_s: f32,
    /// The window's radius as a visual angle.
    pub angular_radius_deg: f32,
    /// Keep-alive zone = radius * (1 + margin): the ring sits INSIDE it, so a glance at the ring keeps the window.
    pub keep_alive_margin: f32,
    pub grace_time_s: f32,
    pub magnification: f32,
    /// The optics tier's cap.
    pub max_magnification: f32,
    pub zoom_in_time_s: f32,
    pub zoom_out_time_s: f32,
    /// The anchor's depth when nothing is hit.
    pub default_depth_m: f32,
    pub min_depth_m: f32,
    pub max_depth_m: f32,
}
impl Default for Config {
    fn default() -> Config {
        Config {
            dwell_time_s: 0.2,
            tick_count: 3,
            dwell_motion_deg_s: 15.0,
            rest_smoothing_s: 0.04,
            angular_radius_deg: 12.0,
            keep_alive_margin: 0.35,
            grace_time_s: 0.12,
            magnification: 4.0,
            max_magnification: 10.0,
            zoom_in_time_s: 0.45,
            zoom_out_time_s: 0.15,
            default_depth_m: 10.0,
            min_depth_m: 0.5,
            max_depth_m: 150.0,
        }
    }
}

/// One step's input, all in one world frame (any: the game's or the tracking space's).
#[derive(Clone, Copy, Debug)]
pub struct Input {
    pub dt_s: f32,
    /// Scanner mode on and the zoom wanted.
    pub armed: bool,
    /// The eyes' position.
    pub eye: V3,
    /// The gaze's unit direction; None through a dropout the tracker no longer holds.
    pub gaze: Option<V3>,
    /// The distance to what the gaze hits, when known.
    pub hit_depth_m: Option<f32>,
    /// The head's forward unit direction and the half field of view the anchor must stay inside.
    pub view_forward: V3,
    pub view_half_fov_deg: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Output {
    pub state: State,
    pub event: Event,
    /// The world point the window is anchored on (while dwelling: where it would open).
    pub anchor: V3,
    pub ticks: u32,
    /// The picture's magnification now (1 while closed, easing to the target while open).
    pub magnification: f32,
    /// 0 .. 1: the frame's presence (steps up per tick while dwelling, 1 open).
    pub frame_alpha: f32,
    pub warning: bool,
}

pub struct Zoom {
    pub config: Config,
    state: State,
    timer: f32,
    ticks: u32,
    anchor: V3,
    smoothed: Option<V3>,
    rest_dir: V3,
    target_mag: f32,
    mag: f32,
}
impl Zoom {
    pub fn new(config: Config) -> Zoom {
        Zoom {
            config,
            state: State::Closed,
            timer: 0.0,
            ticks: 0,
            anchor: [0.0; 3],
            smoothed: None,
            rest_dir: [0.0, 0.0, -1.0],
            target_mag: config.magnification.clamp(1.0, config.max_magnification),
            mag: 1.0,
        }
    }
    pub fn state(&self) -> State {
        self.state
    }
    /// The stick's step: the target magnification times `factor`, inside 1 .. the tier's cap.
    pub fn scale_magnification(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.target_mag = (self.target_mag * factor).clamp(1.0, self.config.max_magnification);
        }
    }
    pub fn target_magnification(&self) -> f32 {
        self.target_mag
    }

    pub fn step(&mut self, i: &Input) -> Output {
        let c = self.config;
        let dt = if i.dt_s.is_finite() { i.dt_s.clamp(0.0, 0.25) } else { 0.0 };
        let gaze = i.gaze.and_then(normalize);
        // The rest test's low-pass and the gaze's speed through it.
        let mut speed = f32::INFINITY;
        match (gaze, self.smoothed) {
            (Some(g), Some(s)) => {
                let k = if c.rest_smoothing_s > 1e-4 { (dt / c.rest_smoothing_s).min(1.0) } else { 1.0 };
                let next = normalize([s[0] + (g[0] - s[0]) * k, s[1] + (g[1] - s[1]) * k, s[2] + (g[2] - s[2]) * k]).unwrap_or(g);
                if dt > 1e-5 {
                    speed = angle_deg(&s, &next) / dt;
                }
                self.smoothed = Some(next);
            }
            (Some(g), None) => self.smoothed = Some(g),
            (None, _) => {}
        }
        let mut event = Event::None;
        match self.state {
            State::Closed => {
                if let (true, Some(g)) = (i.armed, gaze) {
                    if speed < c.dwell_motion_deg_s {
                        self.state = State::Dwelling;
                        self.timer = 0.0;
                        self.ticks = 0;
                        self.rest_dir = g;
                        self.anchor = anchor(&i.eye, &g, i.hit_depth_m, &c);
                        event = Event::DwellStart;
                    }
                }
            }
            State::Dwelling => {
                let moved = gaze.is_some_and(|g| speed >= c.dwell_motion_deg_s || angle_deg(&g, &self.rest_dir) > c.angular_radius_deg * 0.5);
                if !i.armed || moved {
                    self.state = State::Closed;
                    self.ticks = 0;
                } else if gaze.is_some() {
                    // a blink pauses the count; it does not restart it
                    self.timer += dt;
                    let g = gaze.unwrap_or(self.rest_dir);
                    self.anchor = anchor(&i.eye, &g, i.hit_depth_m, &c);
                    let due = if c.dwell_time_s > 1e-4 { ((self.timer / c.dwell_time_s) * c.tick_count as f32) as u32 } else { c.tick_count };
                    let due = due.min(c.tick_count);
                    if self.timer >= c.dwell_time_s {
                        self.state = State::Open;
                        self.ticks = c.tick_count;
                        self.timer = 0.0;
                        event = Event::Open;
                    } else if due > self.ticks {
                        self.ticks = due;
                        event = Event::Tick(due);
                    }
                }
            }
            State::Open | State::Grace => {
                let to_anchor = normalize([self.anchor[0] - i.eye[0], self.anchor[1] - i.eye[1], self.anchor[2] - i.eye[2]]);
                let in_view = to_anchor.is_some_and(|a| angle_deg(&a, &i.view_forward) <= i.view_half_fov_deg);
                let outside = match (gaze, to_anchor) {
                    (Some(g), Some(a)) => angle_deg(&g, &a) > c.angular_radius_deg * (1.0 + c.keep_alive_margin),
                    _ => false, // a blink is not a look away
                };
                if !i.armed {
                    self.close();
                    event = Event::ClosedReleased;
                } else if !in_view {
                    self.close();
                    event = Event::ClosedOutOfView;
                } else if self.state == State::Open {
                    if outside {
                        self.state = State::Grace;
                        self.timer = 0.0;
                        event = Event::Warn;
                    }
                } else if !outside {
                    self.state = State::Open;
                    event = Event::Recovered;
                } else {
                    self.timer += dt;
                    if self.timer >= c.grace_time_s {
                        self.close();
                        event = Event::ClosedLookedAway;
                    }
                }
            }
        }
        // The magnification's travel: log-interpolated, toward the target while open, back to 1 otherwise.
        let open = matches!(self.state, State::Open | State::Grace);
        let (goal, time) = if open { (self.target_mag, c.zoom_in_time_s) } else { (1.0, c.zoom_out_time_s) };
        let rate = if time > 1e-4 { (dt / time * 3.0).min(1.0) } else { 1.0 };
        self.mag = (self.mag.max(1.0).ln() + (goal.ln() - self.mag.max(1.0).ln()) * rate).exp();
        if (self.mag - goal).abs() < 0.002 {
            self.mag = goal;
        }
        let frame_alpha = match self.state {
            State::Closed => 0.0,
            State::Dwelling => 0.35 + 0.65 * (self.ticks as f32 / c.tick_count.max(1) as f32) * 0.5,
            State::Open | State::Grace => 1.0,
        };
        Output {
            state: self.state,
            event,
            anchor: self.anchor,
            ticks: self.ticks,
            magnification: self.mag,
            frame_alpha,
            warning: self.state == State::Grace,
        }
    }
    fn close(&mut self) {
        self.state = State::Closed;
        self.ticks = 0;
        self.timer = 0.0;
        self.smoothed = None; // the next dwell needs a fresh rest
    }
}

fn anchor(eye: &V3, gaze: &V3, hit: Option<f32>, c: &Config) -> V3 {
    let depth = hit.filter(|d| d.is_finite() && *d > 0.0).unwrap_or(c.default_depth_m).clamp(c.min_depth_m, c.max_depth_m);
    [eye[0] + gaze[0] * depth, eye[1] + gaze[1] * depth, eye[2] + gaze[2] * depth]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::from_yaw_pitch_deg;

    const DT: f32 = 1.0 / 90.0;
    fn input(armed: bool, yaw: f32) -> Input {
        Input {
            dt_s: DT,
            armed,
            eye: [0.0; 3],
            gaze: Some(from_yaw_pitch_deg([yaw, 0.0])),
            hit_depth_m: Some(20.0),
            view_forward: [0.0, 0.0, -1.0],
            view_half_fov_deg: 50.0,
        }
    }
    fn run(z: &mut Zoom, i: &Input, steps: usize) -> Vec<Event> {
        (0..steps).map(|_| z.step(i).event).filter(|e| *e != Event::None).collect()
    }
    fn opened() -> Zoom {
        let mut z = Zoom::new(Config::default());
        let events = run(&mut z, &input(true, 5.0), 40);
        assert_eq!(events, vec![Event::DwellStart, Event::Tick(1), Event::Tick(2), Event::Open], "{events:?}");
        z
    }

    #[test]
    fn rest_ticks_then_opens_on_the_world_point() {
        let mut z = opened();
        let o = z.step(&input(true, 5.0));
        assert_eq!(o.state, State::Open);
        let want = from_yaw_pitch_deg([5.0, 0.0]);
        for k in 0..3 {
            assert!((o.anchor[k] - want[k] * 20.0).abs() < 1e-2, "{:?}", o.anchor);
        }
    }
    #[test]
    fn not_armed_never_opens() {
        let mut z = Zoom::new(Config::default());
        assert!(run(&mut z, &input(false, 0.0), 90).is_empty());
        assert_eq!(z.state(), State::Closed);
    }
    #[test]
    fn a_moving_gaze_does_not_dwell() {
        let mut z = Zoom::new(Config::default());
        // 90 deg/s sweep
        for n in 0..60 {
            let o = z.step(&input(true, n as f32 * 1.0));
            assert_ne!(o.state, State::Open);
        }
    }
    #[test]
    fn eyes_inside_the_window_keep_it_and_the_ring_is_inside_the_zone() {
        let mut z = opened();
        // the ring is at the radius (12 degrees from the anchor): looking AT it must not warn
        assert!(run(&mut z, &input(true, 5.0 + 12.0), 30).is_empty());
        assert_eq!(z.state(), State::Open);
    }
    #[test]
    fn looking_away_warns_then_closes_and_dwell_restarts() {
        let mut z = opened();
        let events = run(&mut z, &input(true, 40.0), 60);
        assert_eq!(&events[..2], &[Event::Warn, Event::ClosedLookedAway], "{events:?}");
        assert!(events.contains(&Event::Open), "held, the zoom opens again where the gaze now rests: {events:?}");
    }
    #[test]
    fn a_glance_out_and_back_inside_the_grace_recovers() {
        let mut z = opened();
        assert_eq!(run(&mut z, &input(true, 40.0), 5), vec![Event::Warn]);
        assert_eq!(run(&mut z, &input(true, 5.0), 5), vec![Event::Recovered]);
        assert_eq!(z.state(), State::Open);
    }
    #[test]
    fn a_blink_is_not_a_look_away() {
        let mut z = opened();
        let mut blink = input(true, 5.0);
        blink.gaze = None;
        assert!(run(&mut z, &blink, 60).is_empty());
        assert_eq!(z.state(), State::Open);
    }
    #[test]
    fn release_closes() {
        let mut z = opened();
        assert_eq!(run(&mut z, &input(false, 5.0), 3), vec![Event::ClosedReleased]);
    }
    #[test]
    fn the_anchor_leaving_the_view_closes() {
        let mut z = opened();
        let mut turned = input(true, 5.0);
        turned.view_forward = from_yaw_pitch_deg([120.0, 0.0]);
        turned.gaze = Some(from_yaw_pitch_deg([120.0, 0.0]));
        assert_eq!(run(&mut z, &turned, 1), vec![Event::ClosedOutOfView]);
    }
    #[test]
    fn head_movement_keeps_the_world_anchor() {
        let mut z = opened();
        let a = z.step(&input(true, 5.0)).anchor;
        let mut moved = input(true, 5.0);
        moved.eye = [0.3, 0.1, 0.0];
        // the eyes still on the anchor from the new place
        moved.gaze = normalize([a[0] - 0.3, a[1] - 0.1, a[2]]);
        let o = z.step(&moved);
        assert_eq!(o.state, State::Open);
        assert_eq!(o.anchor, a);
    }
    #[test]
    fn magnification_travels_and_is_capped() {
        let mut z = opened();
        let mut last = 1.0;
        for _ in 0..200 {
            let m = z.step(&input(true, 5.0)).magnification;
            assert!(m >= last - 1e-4, "monotonic in");
            last = m;
        }
        assert!((last - 4.0).abs() < 0.01, "{last}");
        z.scale_magnification(100.0);
        assert_eq!(z.target_magnification(), 10.0);
        z.scale_magnification(0.0001);
        assert_eq!(z.target_magnification(), 1.0);
        run(&mut z, &input(false, 5.0), 200);
        assert_eq!(z.step(&input(false, 5.0)).magnification, 1.0);
    }
    #[test]
    fn default_depth_without_a_hit() {
        let mut z = Zoom::new(Config::default());
        let mut i = input(true, 0.0);
        i.hit_depth_m = None;
        run(&mut z, &i, 40);
        let o = z.step(&i);
        assert!((o.anchor[2] + 10.0).abs() < 1e-3, "{:?}", o.anchor);
    }
}
