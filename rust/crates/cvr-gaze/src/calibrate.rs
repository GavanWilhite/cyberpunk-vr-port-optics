//! THE CALIBRATION SESSION: the wearer looks at a few targets fixed to the HEAD, one after another, and the tracker's
//! raw reading on each gives the affine fit of calib.rs. A target fixed to the head has a direction that is known
//! without the world (it is where it was drawn), so nothing here needs the game.
//!
//! The run: the FIT targets (the centre and four corners), the fit, then the CHECK targets (the four edge midpoints,
//! none of them used for the fit) on which the new fit and the one in force before are both measured. The new fit is
//! kept when it beats the old one there or is good outright -- so a bad run (a blink through a target, a slipped
//! headset) cannot replace a working calibration with a worse one.
//!
//! On each target: the eye has to ARRIVE and REST (the reading steady for a moment, wherever it is -- the offset is
//! what is being measured, so "near the target" cannot be asked for), then it is sampled and the median taken. A blink
//! pauses the target; it does not fail it. Signalled to the wearer by colour only (the prototype's rule: nothing
//! shrinks or travels).
use crate::calib::Calibration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    /// The targets the fit is made from, (yaw, pitch) degrees in the head's frame.
    pub fit_targets: &'static [[f32; 2]],
    /// The targets the fit is judged on.
    pub check_targets: &'static [[f32; 2]],
    /// Before the first target: time to put the eyes where the lights will be (nothing shows, nothing is read).
    pub ready_s: f32,
    /// No reading is taken for this long after a target appears (the eye's travel and the reaction).
    pub settle_s: f32,
    /// The reading has stayed within `steady_deg` of its own mean for this long: the eye rests.
    pub steady_s: f32,
    pub steady_deg: f32,
    /// How long the resting eye is sampled.
    pub sample_s: f32,
    /// A target not taken in this long fails the run (the eye never rested).
    pub target_timeout_s: f32,
    /// No reading at all for this long fails the run (no eye tracking is arriving).
    pub no_gaze_timeout_s: f32,
    /// A fit this good on the check targets is kept whatever the old one did there.
    pub good_deg: f32,
}
/// The centre and the corners; then the edge midpoints, inside the corners' hull. An order without long jumps.
pub const FIT_TARGETS: [[f32; 2]; 5] = [[0.0, 0.0], [-12.0, 8.0], [12.0, 8.0], [12.0, -8.0], [-12.0, -8.0]];
pub const CHECK_TARGETS: [[f32; 2]; 4] = [[-12.0, 0.0], [0.0, 8.0], [12.0, 0.0], [0.0, -8.0]];
impl Default for Config {
    fn default() -> Config {
        Config {
            fit_targets: &FIT_TARGETS,
            check_targets: &CHECK_TARGETS,
            ready_s: 1.5,
            settle_s: 0.45,
            steady_s: 0.25,
            steady_deg: 1.0,
            sample_s: 0.6,
            target_timeout_s: 8.0,
            no_gaze_timeout_s: 4.0,
            good_deg: 1.5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No reading arrived: the tracker is silent (not shared by the streaming runtime, covered, off).
    NoGaze,
    /// The eye never rested on a target.
    Unsteady,
    /// The readings do not make a usable fit, or the fit is worse than the one in force.
    BadFit,
    Cancelled,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    /// The run has begun and no target shows yet.
    Ready,
    /// A target shows; the eye is travelling or not yet at rest.
    Settling,
    /// The eye rests on the target and is being read.
    Sampling,
    Done,
    Failed(Failure),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    None,
    /// Target `index` of `count` shows.
    TargetShown { index: usize },
    Finished(Outcome),
    Failed(Failure),
}
/// What a finished run found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outcome {
    pub calibration: Calibration,
    /// The fit's mean error on its own targets.
    pub fit_residual_deg: f32,
    /// The new fit's and the old calibration's mean error on the check targets.
    pub check_residual_deg: f32,
    pub previous_check_residual_deg: f32,
}
/// A target's reading: the raw median and how far its samples spread around it (degrees).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Taken {
    pub index: usize,
    pub raw: [f32; 2],
    pub spread_deg: f32,
    pub samples: u32,
}
/// One tick's view for whoever draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub phase: Phase,
    /// The target to draw, (yaw, pitch) degrees in the head's frame.
    pub target: Option<[f32; 2]>,
    /// 0-based index of the target among all of the run's, and how many there are.
    pub index: usize,
    pub count: usize,
    /// 0 .. 1 through the whole run.
    pub progress: f32,
    pub event: Event,
    /// The target read on this tick (whatever `event` says: the last target's reading ends the run).
    pub taken: Option<Taken>,
}

const MAX_SAMPLES: usize = 256;
/// The readings kept for the rest test: (age at arrival, yaw, pitch).
const WINDOW: usize = 64;

pub struct Session {
    pub config: Config,
    phase: Phase,
    /// The calibration in force when the run began: what the check compares against.
    previous: Calibration,
    index: usize,
    /// Since the target appeared, since the eye came to rest, without any reading.
    on_target_s: f32,
    sampling_s: f32,
    silent_s: f32,
    clock_s: f32,
    /// The current target's TargetShown has gone out.
    shown: bool,
    window: [(f32, [f32; 2]); WINDOW],
    window_len: usize,
    samples: [[f32; 2]; MAX_SAMPLES],
    sample_count: usize,
    taken: [([f32; 2], [f32; 2]); 16],
    taken_count: usize,
    fit: Option<Calibration>,
    fit_residual: f32,
    outcome: Option<Outcome>,
    ready_left_s: f32,
    just_taken: Option<Taken>,
}
impl Session {
    pub const fn new(config: Config) -> Session {
        Session {
            config,
            phase: Phase::Idle,
            previous: Calibration::IDENTITY,
            index: 0,
            on_target_s: 0.0,
            sampling_s: 0.0,
            silent_s: 0.0,
            clock_s: 0.0,
            shown: false,
            window: [(0.0, [0.0; 2]); WINDOW],
            window_len: 0,
            samples: [[0.0; 2]; MAX_SAMPLES],
            sample_count: 0,
            taken: [([0.0; 2], [0.0; 2]); 16],
            taken_count: 0,
            fit: None,
            fit_residual: 0.0,
            outcome: None,
            ready_left_s: 0.0,
            just_taken: None,
        }
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn running(&self) -> bool {
        matches!(self.phase, Phase::Ready | Phase::Settling | Phase::Sampling)
    }
    pub fn outcome(&self) -> Option<Outcome> {
        self.outcome
    }
    fn count(&self) -> usize {
        (self.config.fit_targets.len() + self.config.check_targets.len()).min(self.taken.len())
    }
    fn target(&self, index: usize) -> Option<[f32; 2]> {
        let fit = self.config.fit_targets;
        if index < fit.len() {
            fit.get(index).copied()
        } else {
            self.config.check_targets.get(index - fit.len()).copied()
        }
    }
    /// A run begins; `previous` is the calibration in force (the readings fed in are RAW, before any calibration).
    pub fn start(&mut self, previous: Calibration) {
        let config = self.config;
        *self = Session::new(config);
        self.previous = previous;
        self.ready_left_s = config.ready_s;
        self.phase = if config.ready_s > 0.0 { Phase::Ready } else { Phase::Settling };
    }
    pub fn cancel(&mut self) {
        if self.running() {
            self.phase = Phase::Failed(Failure::Cancelled);
        }
    }
    /// Back to idle, a finished run's outcome forgotten.
    pub fn reset(&mut self) {
        let config = self.config;
        *self = Session::new(config);
    }
    fn begin_target(&mut self) {
        (self.on_target_s, self.sampling_s) = (0.0, 0.0);
        (self.window_len, self.sample_count) = (0, 0);
        self.shown = false;
    }
    fn fail(&mut self, why: Failure) -> Event {
        self.phase = Phase::Failed(why);
        Event::Failed(why)
    }
    /// One tick: the time since the last, and the tracker's RAW reading as (yaw, pitch) degrees (None in a dropout).
    pub fn step(&mut self, dt_s: f32, raw: Option<[f32; 2]>) -> View {
        let c = self.config;
        let dt = if dt_s.is_finite() { dt_s.clamp(0.0, 0.25) } else { 0.0 };
        let raw = raw.filter(|r| r[0].is_finite() && r[1].is_finite());
        let mut event = Event::None;
        self.just_taken = None;
        if self.phase == Phase::Ready {
            // Runs on with or without a reading: silence is judged once a target shows.
            self.ready_left_s -= dt;
            if self.ready_left_s <= 0.0 {
                self.phase = Phase::Settling;
            }
        } else if self.running() {
            self.clock_s += dt;
            match raw {
                None => {
                    // A blink: the target waits. Long enough, and nothing is arriving at all.
                    self.silent_s += dt;
                    if self.silent_s >= c.no_gaze_timeout_s {
                        event = self.fail(Failure::NoGaze);
                    }
                }
                Some(r) => {
                    self.silent_s = 0.0;
                    self.on_target_s += dt;
                    event = self.feed(r, dt);
                }
            }
        }
        let showing = matches!(self.phase, Phase::Settling | Phase::Sampling);
        View { phase: self.phase, target: if showing { self.target(self.index) } else { None }, index: self.index, count: self.count(), progress: self.progress(), event, taken: self.just_taken }
    }
    fn progress(&self) -> f32 {
        match self.phase {
            Phase::Done => 1.0,
            Phase::Idle => 0.0,
            _ => {
                let within = if self.phase == Phase::Sampling && self.config.sample_s > 1e-4 { (self.sampling_s / self.config.sample_s).min(1.0) } else { 0.0 };
                ((self.index as f32 + within) / self.count().max(1) as f32).min(1.0)
            }
        }
    }
    fn feed(&mut self, r: [f32; 2], dt: f32) -> Event {
        let c = self.config;
        let event = if self.shown { Event::None } else { Event::TargetShown { index: self.index } };
        self.shown = true;
        if self.on_target_s >= c.target_timeout_s {
            return self.fail(Failure::Unsteady);
        }
        if self.on_target_s < c.settle_s {
            return event;
        }
        // The rest test: every reading of the last steady_s within steady_deg of their mean.
        if self.window_len == WINDOW {
            self.window.copy_within(1.., 0);
            self.window_len -= 1;
        }
        self.window[self.window_len] = (self.on_target_s, r);
        self.window_len += 1;
        let from = self.on_target_s - c.steady_s;
        let recent = &self.window[..self.window_len];
        let recent = &recent[recent.iter().position(|(t, _)| *t >= from).unwrap_or(0)..];
        let n = recent.len() as f32;
        let mean = [recent.iter().map(|(_, v)| v[0]).sum::<f32>() / n, recent.iter().map(|(_, v)| v[1]).sum::<f32>() / n];
        let spread = recent.iter().map(|(_, v)| (v[0] - mean[0]).hypot(v[1] - mean[1])).fold(0.0f32, f32::max);
        let covered = recent.first().is_some_and(|(t, _)| self.on_target_s - t >= c.steady_s * 0.8) && recent.len() >= 3;
        let steady = covered && spread <= c.steady_deg;
        match self.phase {
            Phase::Settling => {
                if steady {
                    self.phase = Phase::Sampling;
                    (self.sampling_s, self.sample_count) = (0.0, 0);
                }
            }
            Phase::Sampling => {
                if !steady && spread > c.steady_deg * 2.0 {
                    // the eye left: the reading starts over, the target's clock runs on
                    self.phase = Phase::Settling;
                    self.sample_count = 0;
                    return event;
                }
                self.sampling_s += dt;
                if self.sample_count < MAX_SAMPLES {
                    self.samples[self.sample_count] = r;
                    self.sample_count += 1;
                }
                if self.sampling_s >= c.sample_s && self.sample_count >= 3 {
                    return self.take();
                }
            }
            _ => {}
        }
        event
    }
    /// The target's reading: the median of each axis.
    fn take(&mut self) -> Event {
        let s = &mut self.samples[..self.sample_count];
        let median = |axis: usize, s: &mut [[f32; 2]]| {
            let mut v: [f32; MAX_SAMPLES] = [0.0; MAX_SAMPLES];
            for (d, x) in v.iter_mut().zip(s.iter()) {
                *d = x[axis];
            }
            let v = &mut v[..s.len()];
            v.sort_by(|a, b| a.total_cmp(b));
            v[v.len() / 2]
        };
        let raw = [median(0, s), median(1, s)];
        let spread = s.iter().map(|x| (x[0] - raw[0]).hypot(x[1] - raw[1])).fold(0.0f32, f32::max);
        let samples = self.sample_count as u32;
        let index = self.index;
        let truth = self.target(index).unwrap_or([0.0; 2]);
        self.taken[self.taken_count] = (raw, truth);
        self.taken_count += 1;
        self.just_taken = Some(Taken { index, raw, spread_deg: spread, samples });
        self.index += 1;
        let fit_n = self.config.fit_targets.len();
        if self.index == fit_n {
            match Calibration::fit(&self.taken[..fit_n]) {
                Some(fit) => {
                    self.fit_residual = fit.residual_deg(&self.taken[..fit_n]);
                    self.fit = Some(fit);
                }
                None => {
                    self.phase = Phase::Failed(Failure::BadFit);
                    return Event::Failed(Failure::BadFit);
                }
            }
        }
        if self.index >= self.count() {
            return self.finish();
        }
        self.phase = Phase::Settling;
        self.begin_target();
        Event::None
    }
    fn finish(&mut self) -> Event {
        let Some(fit) = self.fit else { return self.fail(Failure::BadFit) };
        let fit_n = self.config.fit_targets.len();
        let check = &self.taken[fit_n..self.taken_count];
        // Without check targets the fit is judged on its own.
        let judged = if check.is_empty() { &self.taken[..fit_n] } else { check };
        let outcome = Outcome {
            calibration: fit,
            fit_residual_deg: self.fit_residual,
            check_residual_deg: fit.residual_deg(judged),
            previous_check_residual_deg: self.previous.residual_deg(judged),
        };
        self.outcome = Some(outcome);
        if outcome.check_residual_deg <= self.config.good_deg || outcome.check_residual_deg < outcome.previous_check_residual_deg {
            self.phase = Phase::Done;
            Event::Finished(outcome)
        } else {
            self.fail(Failure::BadFit)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DT: f32 = 1.0 / 90.0;
    /// What a tracker with the error `truth_to_raw` reads on a target.
    fn raw_of(truth: [f32; 2], error: &Calibration) -> [f32; 2] {
        // `error` maps truth to raw here (any affine will do for a test).
        error.correct_deg(truth)
    }
    /// A wearer who looks at each target as it shows; `jitter` degrees of tracker noise.
    fn run(s: &mut Session, error: &Calibration, jitter: f32, mut each: impl FnMut(&View)) -> View {
        let mut view = s.step(0.0, None);
        let mut n = 0u32;
        for _ in 0..(90 * 60) {
            let reading = view.target.map(|t| {
                let r = raw_of(t, error);
                n = n.wrapping_mul(1664525).wrapping_add(1013904223);
                let j = ((n >> 16) as f32 / 65535.0 - 0.5) * 2.0 * jitter;
                [r[0] + j, r[1] - j]
            });
            view = s.step(DT, reading.or(Some([0.0, 0.0])));
            each(&view);
            if !s.running() {
                break;
            }
        }
        view
    }
    const ERROR: Calibration = Calibration { yaw: [0.96, 0.11, -0.5], pitch: [-0.09, 1.17, 2.9] };

    #[test]
    fn a_clean_run_recovers_the_inverse_of_the_error() {
        let mut s = Session::new(Config::default());
        s.start(Calibration::IDENTITY);
        let mut shown = 0;
        let mut taken = 0;
        let last = run(&mut s, &ERROR, 0.07, |v| {
            if matches!(v.event, Event::TargetShown { .. }) {
                shown += 1;
            }
            if let Some(t) = v.taken {
                assert_eq!(t.index, taken, "every target's reading is reported, in order");
                taken += 1;
            }
        });
        assert_eq!(last.phase, Phase::Done, "{last:?}");
        assert_eq!(last.progress, 1.0);
        assert!(shown == 9 && taken == 9, "shown {shown} taken {taken}");
        let o = s.outcome().unwrap();
        assert!(o.fit_residual_deg < 0.2 && o.check_residual_deg < 0.3, "{o:?}");
        assert!(o.previous_check_residual_deg > 2.0, "uncalibrated, the tracker was off by degrees: {o:?}");
        // the fit undoes the error
        for t in [[5.0, -3.0], [-9.0, 6.0]] {
            let back = o.calibration.correct_deg(raw_of(t, &ERROR));
            assert!((back[0] - t[0]).abs() < 0.3 && (back[1] - t[1]).abs() < 0.3, "{t:?} -> {back:?}");
        }
    }
    #[test]
    fn the_run_takes_about_a_dozen_seconds_not_a_minute() {
        let mut s = Session::new(Config::default());
        s.start(Calibration::IDENTITY);
        let mut ticks = 0;
        run(&mut s, &ERROR, 0.05, |_| ticks += 1);
        let seconds = ticks as f32 * DT;
        assert!((9.0..20.0).contains(&seconds), "{seconds} s");
    }
    #[test]
    fn nothing_is_read_before_the_first_light() {
        // The eyes are somewhere else (on the button that started the run) and perfectly still.
        let mut s = Session::new(Config::default());
        s.start(Calibration::IDENTITY);
        let mut t = 0.0;
        while t < 1.4 {
            let v = s.step(DT, Some([30.0, -20.0]));
            assert_eq!(v.phase, Phase::Ready);
            assert!(v.target.is_none() && v.taken.is_none());
            t += DT;
        }
        // and silence through the lead-in does not fail the run
        let mut s = Session::new(Config::default());
        s.start(Calibration::IDENTITY);
        for _ in 0..(90 * 2) {
            s.step(DT, None);
        }
        assert!(s.running());
    }
    #[test]
    fn silence_is_no_gaze() {
        let mut s = Session::new(Config::default());
        s.start(Calibration::IDENTITY);
        let mut last = s.step(DT, None);
        for _ in 0..(90 * 7) {
            last = s.step(DT, None);
        }
        assert_eq!(last.phase, Phase::Failed(Failure::NoGaze));
        assert_eq!(last.target, None);
    }
    #[test]
    fn a_blink_pauses_a_target() {
        let mut s = Session::new(Config::default());
        s.start(Calibration::IDENTITY);
        let mut blinked = false;
        let mut view = s.step(0.0, None);
        for i in 0..(90 * 60) {
            // a 0.3 s blink in the middle of the second target's sampling
            let blink = view.index == 1 && view.phase == Phase::Sampling && !blinked;
            if blink {
                for _ in 0..27 {
                    view = s.step(DT, None);
                }
                blinked = true;
                assert!(s.running(), "tick {i}");
            }
            view = s.step(DT, view.target.map(|t| raw_of(t, &ERROR)));
            if !s.running() {
                break;
            }
        }
        assert!(blinked);
        assert_eq!(view.phase, Phase::Done);
    }
    #[test]
    fn wandering_eyes_never_take_a_target() {
        let mut s = Session::new(Config::default());
        s.start(Calibration::IDENTITY);
        let mut last = s.step(0.0, None);
        let mut a = 0.0f32;
        for _ in 0..(90 * 14) {
            a += 0.35; // degrees of travel every tick: never at rest
            last = s.step(DT, Some([a.sin() * 10.0, a.cos() * 10.0]));
        }
        assert_eq!(last.phase, Phase::Failed(Failure::Unsteady));
    }
    #[test]
    fn a_worse_fit_does_not_replace_a_good_calibration() {
        // The calibration in force is exact; the wearer looks at the wrong place on the check targets (15 degrees off).
        let exact = Calibration { yaw: [1.0, 0.0, 0.0], pitch: [0.0, 1.0, 0.0] };
        let mut s = Session::new(Config::default());
        s.start(exact);
        let mut view = s.step(0.0, None);
        for _ in 0..(90 * 60) {
            let off = if view.index >= 5 { 15.0 } else { 0.0 };
            view = s.step(DT, view.target.map(|t| [t[0] + off, t[1]]));
            if !s.running() {
                break;
            }
        }
        assert_eq!(view.phase, Phase::Failed(Failure::BadFit), "{:?}", s.outcome());
    }
    #[test]
    fn cancel_and_reset() {
        let mut s = Session::new(Config::default());
        s.start(Calibration::IDENTITY);
        s.step(DT, Some([0.0, 0.0]));
        assert_eq!(s.phase(), Phase::Ready);
        s.cancel();
        assert_eq!(s.phase(), Phase::Failed(Failure::Cancelled));
        s.reset();
        assert_eq!(s.phase(), Phase::Idle);
        assert!(s.step(DT, Some([0.0, 0.0])).target.is_none());
    }
    #[test]
    fn collinear_readings_are_a_bad_fit() {
        // a tracker stuck on one value
        let mut s = Session::new(Config::default());
        s.start(Calibration::IDENTITY);
        let mut last = s.step(0.0, None);
        for _ in 0..(90 * 60) {
            last = s.step(DT, Some([1.0, 1.0]));
            if !s.running() {
                break;
            }
        }
        assert_eq!(last.phase, Phase::Failed(Failure::BadFit));
    }
}
