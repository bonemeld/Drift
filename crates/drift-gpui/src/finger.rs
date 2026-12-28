//! What a finger does on a phone's page: the way it goes, how fast it was let go, and how what it threw coasts, all as
//! Chromium does it on Android.

use std::collections::VecDeque;

use crate::design::motion;

/// How far a finger goes before it is no tap, and before its way is settled though it goes at a slant.
const SLOP: f32 = 9.;
const SETTLED: f32 = 16.;
/// How far across a finger is that turned to the drawer.
const TURNED: f32 = 24.;
/// How much further one way than the other is no slant.
const CLEAR: f32 = 1.7;
/// Milliseconds: how far back a finger's speed is measured, and how long one rests that has stopped.
const LATELY: f64 = 100.;
const RESTED: f64 = 40.;
const PLACES: usize = 20;
/// Points a second: what is slower stops where it is let go, and nothing is thrown faster.
const SLOWEST: f32 = 50.;
const FASTEST: f32 = 8000.;
/// Android's `OverScroller`: its friction times its pull at 160 points an inch, and its rate of slowing down.
const DRAG: f32 = 0.015 * 9.80665 * 39.37 * 160. * 0.84;
const BEND: f32 = 0.35;
const RATE: f32 = 2.358_201_7;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Sideways,
    UpDown,
}

/// Whether a finger this far from where it came down is no tap any more.
pub fn moved(x: f32, y: f32) -> bool {
    x.abs().max(y.abs()) >= SLOP
}

/// The way a finger this far from where it came down goes; none while it could still be either. A slant scrolls, unless
/// it leans the way of `drawer`, the sign of the sideways way that moves the drawer.
pub fn way(x: f32, y: f32, drawer: f32) -> Option<Way> {
    let (across, along) = (x.abs(), y.abs());
    if !moved(x, y) {
        return None;
    }
    if across > CLEAR * along {
        return Some(Way::Sideways);
    }
    if along > CLEAR * across {
        return Some(Way::UpDown);
    }
    let leans = across > along && x * drawer > 0.;
    (across.max(along) >= SETTLED).then_some(if leans { Way::Sideways } else { Way::UpDown })
}

/// Whether a finger that scrolls has turned to the drawer: it is now further `across`, the drawer's way, than it ever was
/// up or down, which was `furthest`. A thumb's swipe is an arc and often starts out upward.
pub fn turned(across: f32, furthest: f32, drawer: f32) -> bool {
    across * drawer >= TURNED && across.abs() > furthest
}

/// Two fingers, or one that counts as both.
pub type Pair = ((f32, f32), (f32, f32));

/// What two fingers that went from `then` to `now` did: where their middle is, and how much further apart they are.
pub fn pinched(then: Pair, now: Pair) -> ((f32, f32), f32) {
    let apart = |(one, two): Pair| (one.0 - two.0).hypot(one.1 - two.1);
    let middle = (f32::midpoint(now.0.0, now.1.0), f32::midpoint(now.0.1, now.1.1));
    let by = match apart(then) {
        before if before >= 1. => apart(now) / before,
        _ => 1.,
    };
    (middle, by)
}

/// Where a finger was lately, each place with its time in milliseconds.
#[derive(Default)]
pub struct Track(VecDeque<(f64, f32, f32)>);

impl Track {
    pub fn add(&mut self, at: f64, x: f32, y: f32) {
        self.0.push_back((at, x, y));
        if self.0.len() > PLACES {
            self.0.pop_front();
        }
    }

    /// Points a second it is thrown with when let go at `at`; nothing for a finger that stopped or turned back.
    pub fn thrown(&self, way: Way, at: f64) -> f32 {
        let Some(&(newest, x, y)) = self.0.back().filter(|last| at - last.0 <= RESTED) else {
            return 0.;
        };
        let mut before = newest;
        let mut places: Vec<(f32, f32)> = Vec::new();
        for (time, was_x, was_y) in self.0.iter().rev() {
            if newest - time > LATELY || before - time > RESTED {
                break;
            }
            before = *time;
            let off = match way {
                Way::Sideways => was_x - x,
                Way::UpDown => was_y - y,
            };
            places.push((((time - newest) / 1000.) as f32, off));
        }
        let Some(&(since, off)) = places.last().filter(|oldest| oldest.0 < 0.) else {
            return 0.;
        };
        let average = off / since;
        let speed = fitted(&places).unwrap_or(average);
        // Few and uneven places can bend the fit past anything the finger did.
        let speed = match speed * average > 0. {
            true => average.signum() * speed.abs().min(2. * average.abs()).min(FASTEST),
            false => 0.,
        };
        if speed.abs() < SLOWEST { 0. } else { speed }
    }
}

/// How fast a parabola through `places` goes at the newest, which is at zero; none for too few of them.
fn fitted(places: &[(f32, f32)]) -> Option<f32> {
    if places.len() < 3 {
        return None;
    }
    let sum =
        |of: &dyn Fn(f64, f64) -> f64| -> f64 { places.iter().map(|(t, p)| of(f64::from(*t), f64::from(*p))).sum() };
    let n = places.len() as f64;
    let (t1, t2) = (sum(&|t, _| t), sum(&|t, _| t * t));
    let (t3, t4) = (sum(&|t, _| t.powi(3)), sum(&|t, _| t.powi(4)));
    let (p0, p1, p2) = (sum(&|_, p| p), sum(&|t, p| t * p), sum(&|t, p| t * t * p));
    let whole = n * (t2 * t4 - t3 * t3) - t1 * (t1 * t4 - t3 * t2) + t2 * (t1 * t3 - t2 * t2);
    let slope = n * (p1 * t4 - t3 * p2) - p0 * (t1 * t4 - t3 * t2) + t2 * (t1 * p2 - p1 * t2);
    let speed = (slope / whole) as f32;
    speed.is_finite().then_some(speed)
}

/// What was thrown, slowing down to a stop.
#[derive(Clone, Copy, Debug)]
pub struct Coast {
    /// How far it goes in all, with its sign, and in how many seconds.
    far: f32,
    lasts: f32,
}

impl Coast {
    pub fn new(speed: f32) -> Self {
        let slowing = (BEND * speed.abs() / DRAG).ln();
        Self {
            far: speed.signum() * DRAG * (RATE / (RATE - 1.) * slowing).exp(),
            lasts: (slowing / (RATE - 1.)).exp(),
        }
    }

    pub fn over(&self, seconds: f32) -> bool {
        seconds >= self.lasts
    }

    pub fn place(&self, seconds: f32) -> f32 {
        if self.over(seconds) {
            return self.far;
        }
        self.far * motion::on_curve((0.175, 0.5), (0.35, 1.), seconds / self.lasts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How fast a finger is let go that was at each of `places`, eight milliseconds apart.
    fn let_go(places: &[f32]) -> f32 {
        let mut track = Track::default();
        for (index, y) in places.iter().enumerate() {
            track.add(index as f64 * 8., 0., *y);
        }
        track.thrown(Way::UpDown, (places.len() - 1) as f64 * 8. + 2.)
    }

    #[test]
    fn a_slant_scrolls_unless_it_leans_the_drawers_way() {
        assert_eq!(way(5., 5., 1.), None);
        assert_eq!(way(20., -4., 1.), Some(Way::Sideways));
        assert_eq!(way(3., -12., 1.), Some(Way::UpDown));
        assert_eq!(way(12., -10., 1.), None);
        assert_eq!(way(18., -14., 1.), Some(Way::Sideways));
        assert_eq!(way(14., -18., 1.), Some(Way::UpDown));
        assert_eq!(way(-18., -14., 1.), Some(Way::UpDown));
        assert_eq!(way(18., -14., 0.), Some(Way::UpDown));
    }

    #[test]
    fn a_thumbs_arc_turns_to_the_drawer() {
        assert!(turned(30., 22., 1.));
        assert!(turned(-30., 22., -1.));
        // Up a long way and back down with some drift is still a scroll.
        assert!(!turned(30., 120., 1.));
        assert!(!turned(-30., 22., 1.));
        assert!(!turned(30., 22., 0.));
        assert!(!turned(20., 10., 1.));
    }

    #[test]
    fn two_fingers_zoom_about_their_middle() {
        assert_eq!(
            pinched(((100., 200.), (200., 200.)), ((50., 200.), (250., 200.))),
            ((150., 200.), 2.)
        );
        // Moved together, or one alone, they only move.
        assert_eq!(pinched(((0., 0.), (10., 0.)), ((5., 5.), (15., 5.))), ((10., 5.), 1.));
        assert_eq!(pinched(((3., 3.), (3., 3.)), ((9., 9.), (9., 9.))), ((9., 9.), 1.));
    }

    #[test]
    fn a_finger_is_thrown_at_the_speed_it_ends_with() {
        let steady: Vec<f32> = (0..10).map(|step| step as f32 * 8.).collect();
        assert!((let_go(&steady) - 1000.).abs() < 5.);
        // It was quick and is nearly still when it lifts.
        let slowing = [0., 20., 38., 53., 65., 74., 80., 83., 84., 84.];
        assert_eq!(let_go(&slowing), 0.);
        // A last wobble back never throws it the other way.
        assert!(let_go(&[0., 10., 20., 30., 40., 50., 58., 56.]) >= 0.);
        assert_eq!(let_go(&[0., 1., 1., 2., 2., 3., 3., 3.]), 0.);
    }

    #[test]
    fn a_finger_that_rested_throws_nothing() {
        let mut track = Track::default();
        for step in 0..10 {
            track.add(f64::from(step) * 8., 0., step as f32 * 8.);
        }
        assert_eq!(track.thrown(Way::UpDown, 72. + 60.), 0.);
    }

    #[test]
    fn a_coast_goes_as_far_as_androids() {
        let coast = Coast::new(-2000.);
        assert!(coast.place(0.).abs() < 0.1);
        assert!((-700. ..-600.).contains(&coast.place(10.)), "{}", coast.place(10.));
        let near = |at: f32, place: f32| (coast.place(at) - place).abs() < 1.;
        assert!(near(coast.lasts, coast.far));
        assert!(coast.place(0.2) > coast.place(0.4));
        assert!(Coast::new(60.).place(10.) < 5.);
    }
}
