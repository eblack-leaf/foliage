//! A connector between two points: its route, how it is stroked, an arrowhead, and a bead sent along
//! it.
//!
//! The geometry is pure and stands on its own -- [`route`] and [`dashes`] -- so it is tested
//! without a surface, and a [`Wire`] is only that course written into a fixed pool of curves.

use std::f32::consts::FRAC_PI_2;

use foliage::{
    Boxed, Cap, Course, Curve, Ease, Elevation, Fill, Grove, Grow, Leaf, Location, Motion, Place,
    Polygon, Pollen, Position, Shape, Source, Timing, Tween, left, top,
};

/// A point on the surface a wire is grown into, in pixels.
pub type Spot = (f32, f32);

/// How a wire gets from one end to the other.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// The shortest way.
    Straight,
    /// Across, down, and across again, its corners chamfered: what a drawing's leader does.
    Elbow,
    /// A cubic easing out of one end and into the other, both ways horizontal.
    Curve,
}

/// How a wire is stroked.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Stroke {
    Solid,
    Dashed,
    Dotted,
}

/// How far in from a corner an elbow's chamfer starts, at most.
const CHAMFER: f32 = 10.0;
/// How many dashes or dots a broken stroke is drawn in, whatever its length.
const DASHED: usize = 9;
const DOTTED: usize = 14;
/// How much of each step a dash takes, and a dot.
const DUTY: f32 = 0.58;
const DOT: f32 = 0.02;

/// The course a wire of `route` runs from `from` to `to`, in the pixels the two are in.
pub fn route(route: Route, from: Spot, to: Spot) -> Course {
    match route {
        Route::Straight => Course::new(spot(from)).line_to(spot(to)),
        Route::Elbow => elbow(from, to)
            .into_iter()
            .skip(1)
            .fold(Course::new(spot(from)), |course, corner| {
                course.line_to(spot(corner))
            }),
        Route::Curve => {
            let reach = ((to.0 - from.0).abs() * 0.5).max(36.0);
            let lean = if to.0 >= from.0 { 1.0 } else { -1.0 };
            Course::new(spot(from)).cubic_to(
                Position::new(from.0 + lean * reach, from.1),
                Position::new(to.0 - lean * reach, to.1),
                spot(to),
            )
        }
    }
}

fn spot((x, y): Spot) -> Position {
    Position::new(x, y)
}

fn elbow(from: Spot, to: Spot) -> Vec<Spot> {
    let mid = (from.0 + to.0) / 2.0;
    let rise = to.1 - from.1;
    let reach = (mid - from.0).abs();
    let c = CHAMFER.min(reach).min(rise.abs() / 2.0);
    if c < 0.5 {
        // Level, or as good as: across and no corners.
        return vec![from, (mid, from.1), (mid, to.1), to];
    }
    let across = (mid - from.0).signum();
    let down = rise.signum();
    vec![
        from,
        (mid - across * c, from.1),
        (mid, from.1 + down * c),
        (mid, to.1 - down * c),
        (mid + across * c, to.1),
        to,
    ]
}

/// `count` dashes spread evenly along the first `upto` of a course, each `duty` of its step, as
/// how much of the course each is: from where to where along it, in fractions of its length.
pub fn dashes(count: usize, duty: f32, upto: f32) -> Vec<(f32, f32)> {
    let step = upto / count.max(1) as f32;
    (0..count)
        .map(|n| {
            let start = n as f32 * step;
            (start, start + step * duty)
        })
        .collect()
}

/// What a wire is drawn with.
#[derive(Copy, Clone, Debug)]
pub struct Look {
    pub route: Route,
    pub stroke: Stroke,
    pub weight: f32,
    pub fill: Fill,
    pub arrow: bool,
}

/// A wire, grown: a fixed pool of curves re-aimed whenever its ends move, an arrowhead, and a
/// bead.
///
/// A solid wire is one curve, and a broken one a curve per dash or dot, each the whole course
/// drawn only where its dash is -- so a dash runs round a bend rather than across it. The pool is
/// sized by the stroke, so aiming is only rewriting the course each curve runs -- a wire dragged
/// about at a frame's pace never grows or prunes anything. Every part of it is intangible: a
/// curve's box is what it was grown under, and a wire across a sheet would otherwise take every
/// press on the paper.
pub struct Wire {
    look: Look,
    strokes: Vec<Leaf>,
    head: Option<Leaf>,
    bead: Leaf,
    pulse: Option<Tween>,
    course: Option<Course>,
    radius: f32,
}

impl Wire {
    /// A wire under `under` looking like `look`, `lift` in front, aimed nowhere yet. Points it is
    /// aimed at are in `under`'s own pixels.
    pub fn grow(grove: &mut Grove, under: Leaf, look: Look, lift: Elevation) -> Self {
        let pool = match look.stroke {
            Stroke::Solid => 1,
            Stroke::Dashed => DASHED,
            Stroke::Dotted => DOTTED,
        };
        let strokes = (0..pool)
            .map(|_| {
                grove.branch(
                    under,
                    Curve::new()
                        .weight(look.weight)
                        .color(look.fill)
                        .cap(Cap::Round)
                        .intangible()
                        .elevate(lift)
                        .visible(false),
                )
            })
            .collect();
        let radius = (look.weight * 2.6).max(4.0);
        let head = look.arrow.then(|| {
            grove.branch(
                under,
                Polygon::new()
                    .sides(3.0)
                    .rounding(0.15)
                    .color(look.fill)
                    .intangible()
                    .elevate(lift)
                    .visible(false)
                    .at(dot(0.0, 0.0, radius)),
            )
        });
        let bead = grove.branch(
            under,
            Polygon::circle()
                .color(look.fill)
                .intangible()
                .elevate(lift)
                .opacity(0.0)
                .at(dot(0.0, 0.0, radius * 0.9)),
        );
        Self {
            look,
            strokes,
            head,
            bead,
            pulse: None,
            course: None,
            radius,
        }
    }

    /// Where the wire runs now: nowhere, until it is first aimed.
    pub fn course(&self) -> Option<&Course> {
        self.course.as_ref()
    }

    /// Aims the wire from `from` to `to`. Nothing, if it runs there already.
    pub fn aim(&mut self, grove: &mut Grove, from: Spot, to: Spot) {
        let course = route(self.look.route, from, to);
        if self.course.as_ref() == Some(&course) {
            return;
        }
        // The stroke stops short of an arrowhead, so the point of the head is the end.
        let length = course.length();
        let back = self.radius * 1.2;
        let upto = match self.head.is_some() && length > back * 2.0 {
            true => 1.0 - back / length,
            false => 1.0,
        };
        let runs = match self.look.stroke {
            Stroke::Solid => vec![(0.0, upto)],
            Stroke::Dashed => dashes(DASHED, DUTY, upto),
            Stroke::Dotted => dashes(DOTTED, DOT, upto),
        };
        let first = self.course.is_none();
        for (&stroke, &(from, to)) in self.strokes.iter().zip(&runs) {
            grove.course(stroke, course.clone().drawn(from, to));
            if first {
                grove.visible(stroke, true);
            }
        }
        if let Some(head) = self.head {
            let (end, heading) = course.along(1.0);
            let r = self.radius;
            let (down, across) = heading.sin_cos();
            grove.at(head, dot(end.x - across * r, end.y - down * r, r));
            grove.reshape(
                head,
                Shape {
                    sides: 3.0,
                    rounding: 0.15,
                    rotation: heading - FRAC_PI_2,
                },
            );
            grove.visible(head, true);
        }
        self.course = Some(course);
    }

    /// Recolours the whole wire over `ms`.
    pub fn tint(&mut self, grove: &mut Grove, fill: impl Into<Fill>, ms: u64) {
        let fill = fill.into();
        self.look.fill = fill;
        let timing = Timing::ms(ms).ease(Ease::Decelerate);
        for &stroke in &self.strokes {
            grove.animate(stroke, Motion::from(fill), timing);
        }
        if let Some(head) = self.head {
            grove.animate(head, Motion::from(fill), timing);
        }
        grove.animate(self.bead, Motion::from(fill), timing);
    }

    /// Fades the whole wire to `opacity` over `ms`: lit, dimmed, or gone.
    pub fn fade(&mut self, grove: &mut Grove, opacity: f32, ms: u64) {
        let timing = Timing::ms(ms).ease(Ease::Decelerate);
        for &stroke in &self.strokes {
            grove.animate(stroke, Motion::Opacity(opacity), timing);
        }
        if let Some(head) = self.head {
            grove.animate(head, Motion::Opacity(opacity), timing);
        }
    }

    /// Shows the wire or hides it outright.
    pub fn show(&mut self, grove: &mut Grove, shown: bool) {
        let aimed = self.course.is_some();
        for &stroke in &self.strokes {
            grove.visible(stroke, shown && aimed);
        }
        if let Some(head) = self.head {
            grove.visible(head, shown && aimed);
        }
        if !shown {
            self.halt(grove);
        }
    }

    /// Sends a bead from one end to the other over `ms`.
    pub fn pulse(&mut self, grove: &mut Grove, ms: u64, after: u64) {
        let Some(start) = self.course.as_ref().map(|course| course.along(0.0).0) else {
            return;
        };
        self.halt(grove);
        grove.at(self.bead, dot(start.x, start.y, self.radius * 0.9));
        grove.animate(self.bead, Motion::Opacity(1.0), Timing::ms(120).after(after));
        self.pulse = Some(grove.tween(0.0, 1.0, Timing::ms(ms).after(after).ease(Ease::Emphasis)));
    }

    /// Whether a bead is on its way.
    pub fn pulsing(&self) -> bool {
        self.pulse.is_some()
    }

    /// Carries a bead along.
    pub fn frame(&mut self, grove: &mut Grove, pollen: &Pollen) {
        let Some(pulse) = self.pulse else {
            return;
        };
        if let Some(t) = pollen.tween(pulse)
            && let Some(course) = &self.course
        {
            let (at, _) = course.along(t);
            grove.at(self.bead, dot(at.x, at.y, self.radius * 0.9));
        }
        if pollen.finished(pulse) {
            self.pulse = None;
            grove.animate(self.bead, Motion::Opacity(0.0), Timing::ms(220));
        }
    }

    /// Takes the wire down.
    pub fn prune(self, grove: &mut Grove) {
        for stroke in self.strokes {
            grove.prune(stroke);
        }
        if let Some(head) = self.head {
            grove.prune(head);
        }
        grove.prune(self.bead);
    }

    fn halt(&mut self, grove: &mut Grove) {
        if let Some(pulse) = self.pulse.take() {
            grove.stop(pulse);
            grove.opacity(self.bead, 0.0);
        }
    }
}

/// A square box `2r` across centred on `(x, y)`, in the trunk's pixels.
fn dot(x: f32, y: f32, r: f32) -> Location {
    Location::new().xs(
        left((x - r).px()).width((2.0 * r).px()),
        top((y - r).px()).height((2.0 * r).px()),
    )
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use foliage::Position;

    use super::{Route, dashes, elbow, route};

    fn near(a: Position, b: (f32, f32)) -> bool {
        (a.x - b.0).abs() < 1e-3 && (a.y - b.1).abs() < 1e-3
    }

    #[test]
    fn every_route_starts_and_ends_where_it_was_aimed() {
        for kind in [Route::Straight, Route::Elbow, Route::Curve] {
            let course = route(kind, (10.0, 20.0), (210.0, 140.0));
            assert!(near(course.along(0.0).0, (10.0, 20.0)), "{kind:?}");
            assert!(near(course.along(1.0).0, (210.0, 140.0)), "{kind:?}");
        }
    }

    #[test]
    fn an_elbow_is_orthogonal_but_for_its_chamfers() {
        let points = elbow((0.0, 0.0), (200.0, 100.0));
        assert_eq!(points.len(), 6);
        // Across, chamfer, down, chamfer, across.
        assert_eq!(points[0].1, points[1].1);
        assert_eq!(points[2].0, points[3].0);
        assert_eq!(points[4].1, points[5].1);
        // A level elbow is a straight run with no corners to cut.
        let level = elbow((0.0, 50.0), (100.0, 50.0));
        assert!(level.iter().all(|p| p.1 == 50.0));
        // And the course runs through every corner, so it is as long as they say.
        let course = route(Route::Elbow, (0.0, 0.0), (200.0, 100.0));
        let corners: f32 = points
            .windows(2)
            .map(|pair| ((pair[1].0 - pair[0].0).powi(2) + (pair[1].1 - pair[0].1).powi(2)).sqrt())
            .sum();
        assert!((course.length() - corners).abs() < 1e-3);
    }

    #[test]
    fn walking_along_a_wire_measures_it() {
        let course = route(Route::Straight, (0.0, 0.0), (30.0, 40.0));
        assert!((course.length() - 50.0).abs() < 1e-4);
        let (middle, heading) = course.along(0.5);
        assert!(near(middle, (15.0, 20.0)));
        assert!((heading - 40.0_f32.atan2(30.0)).abs() < 1e-5);
        let down = route(Route::Elbow, (0.0, 0.0), (0.0, 100.0));
        assert!((down.along(0.5).1 - FRAC_PI_2).abs() < 1e-5);
    }

    #[test]
    fn dashes_are_spread_evenly_and_stop_short() {
        let cut = dashes(9, 0.5, 0.9);
        assert_eq!(cut.len(), 9);
        assert_eq!(cut[0].0, 0.0);
        assert!((cut[0].1 - 0.05).abs() < 1e-6);
        assert!((cut[8].0 - 0.8).abs() < 1e-6);
        assert!(cut[8].1 < 0.9);
    }

    #[test]
    fn a_curve_leaves_and_arrives_level() {
        for (from, to) in [((0.0, 0.0), (300.0, 200.0)), ((300.0, 0.0), (0.0, 200.0))] {
            let course = route(Route::Curve, from, to);
            let (_, out) = course.along(0.0);
            let (_, into) = course.along(1.0);
            assert!(out.sin().abs() < 1e-4, "leaves at {out}");
            assert!(into.sin().abs() < 1e-4, "arrives at {into}");
            assert_eq!(out.cos().signum(), (to.0 - from.0).signum());
        }
    }
}
