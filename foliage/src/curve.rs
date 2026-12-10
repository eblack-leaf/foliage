//! Curve -- a stroke along a course of arcs and straight pieces.

use core::f32::consts::{FRAC_PI_2, TAU};
use std::sync::{Arc, OnceLock};

use tracing::warn;

use crate::aspen::blend;
use crate::color::Color;
use crate::coordinate::Position;
use crate::elm::{Chlorophyll, Pigment};
use crate::line::{Cap, HAIRLINE};
use crate::op::Bud;
use crate::palette::{Fill, Palette};
use crate::place::{Boxed, Caller, Placement, Places};
use crate::seed::Buds;

/// A stroke along a [`Course`]: the arc across an angle, a circle, the way something flows from one
/// place to another.
///
/// The curved stroke beside [`Line`](crate::Line)'s straight one, and drawn the way it is: a field
/// measured from the course itself, every pixel from the nearest of its pieces, so it is as smooth
/// at any size and any angle as a line is, and where two pieces meet there is no join to see. A
/// curve laid as a run of separate short lines is what this is instead of -- where each one meets
/// the next their edges overlap, and the stroke goes lumpy.
///
/// ```no_run
/// # use core::f32::consts::FRAC_PI_2;
/// # use foliage::{Cap, Course, Curve, Palette, Position};
/// Curve::new()
///     .course(Course::arc(Position::new(24.0, 24.0), 20.0, 0.0, FRAC_PI_2))
///     .weight(2.0)
///     .cap(Cap::Round)
///     .color(Palette::Accent);
/// ```
///
/// A course is measured in logical pixels from its box's top-left corner, and the box is its
/// trunk's unless it says [`at`](crate::Boxed::at) -- so a curve grown on a stage is laid out in the
/// stage's own pixels. The box is where it is placed from; the stroke is drawn where its course
/// runs.
#[derive(Clone, Debug)]
pub struct Curve {
    pub(crate) placement: Placement,
    pub(crate) pigment: CurvePigment,
}

impl Curve {
    /// A muted hairline with butt ends, on a course that goes nowhere.
    ///
    /// [`course`](Curve::course) is what gives it somewhere to go, as
    /// [`between`](crate::Line::between) is what gives a line one: a curve that says nothing is a
    /// stroke of no length, as a line that says nothing is, and with butt ends draws nothing.
    ///
    /// A mark, so a gesture over it passes through to what it is drawn on unless it says
    /// [`interactive`](crate::Place::interactive) or [`tangible`](crate::Place::tangible).
    pub fn new() -> Self {
        Self {
            placement: Placement::mark(),
            pigment: CurvePigment {
                fill: Fill::Role(Palette::Muted),
                course: Course::default(),
                weight: HAIRLINE,
                cap: Cap::default(),
            },
        }
    }

    /// Where the stroke runs, in logical pixels from its box's top-left corner.
    pub fn course(mut self, course: Course) -> Self {
        course.warn_if_long();
        self.pigment.course = course;
        self
    }

    /// How thick the stroke is, in logical pixels. Clamped to [`HAIRLINE`], as a line's is.
    ///
    /// Drawing rather than placement, where a line's is placement: a line's box is grown around its
    /// ends by half its weight, and a curve's box is the one it was given.
    pub fn weight(mut self, weight: f32) -> Self {
        self.pigment.weight = weight.max(HAIRLINE);
        self
    }

    /// How the stroke's two ends are finished. Undeclared, they are [`Cap::Butt`], as a line's
    /// are. A course that closes on itself has no ends, and draws the same either way.
    ///
    /// Where two pieces of the course meet at an angle, the corner is round whatever this says.
    pub fn cap(mut self, cap: Cap) -> Self {
        self.pigment.cap = cap;
        self
    }

    /// What the stroke is filled with: a [`Palette`] role, or a [`Color`] stated outright.
    /// Undeclared, it is [`Palette::Muted`], as a line is.
    pub fn color(mut self, fill: impl Into<Fill>) -> Self {
        self.pigment.fill = fill.into();
        self
    }
}

impl Default for Curve {
    fn default() -> Self {
        Self::new()
    }
}

impl Places for Curve {
    fn placement(&mut self) -> &mut Placement {
        &mut self.placement
    }
}

impl Boxed for Curve {}

impl Buds for Curve {
    fn bud(self, at: Caller) -> Bud {
        Bud {
            chlorophyll: Chlorophyll::Curve,
            pigment: Some(Pigment::Curve(self.pigment)),
            placement: self.placement,
            at,
            ..Bud::bare()
        }
    }
}

/// Where a curve runs: arcs and straight pieces, joined end to end.
///
/// Arcs rather than any other kind of curve, because a circle is the one curve whose distance from
/// a point and whose length are both exact: so a course is drawn exactly at any size, and how much
/// of it is drawn is exact too. And every smooth curve can be made of them --
/// [`through`](Course::through) runs smoothly through a row of points on arcs that meet without a
/// kink, and [`cubic_to`](Course::cubic_to) follows the curve a drawing program draws between two
/// handles.
///
/// ```no_run
/// # use core::f32::consts::FRAC_PI_2;
/// # use foliage::{Course, Position};
/// // A quarter of the circle of radius 20 round (40, 40), from three o'clock to six.
/// Course::arc(Position::new(40.0, 40.0), 20.0, 0.0, FRAC_PI_2);
/// // Smoothly through four points.
/// Course::through([
///     Position::new(0.0, 40.0),
///     Position::new(60.0, 10.0),
///     Position::new(120.0, 50.0),
///     Position::new(180.0, 20.0),
/// ]);
/// // Piece by piece: across, round a corner, and down.
/// Course::new(Position::new(0.0, 0.0))
///     .line_to(Position::new(60.0, 0.0))
///     .arc_to(Position::new(80.0, 20.0), FRAC_PI_2)
///     .line_to(Position::new(80.0, 80.0));
/// ```
///
/// Angles are in radians from three o'clock, and run clockwise: the way `y` runs down the screen,
/// so an angle is what `atan2` gives back for a direction measured on it, and a positive turn
/// bends to the right of the way the course is going.
///
/// How much of it is drawn is part of it, [`drawn`](Course::drawn), so one
/// [`Motion::Curve`](crate::Motion::Curve) both moves a course and draws it in. That motion blends
/// a course into another built the same way -- the same steps, in the same order -- step by step,
/// and lays the pieces again every frame, so they stay joined while they move. Two courses built
/// differently have nothing to blend between: a curve moving to one that is not like its own takes
/// it at once.
///
/// At most [`MOST`](Course::MOST) pieces are drawn: an arc, a straight piece and a turn round a
/// centre are one each, a run through points is up to four between each point and the next, and a
/// cubic is as many as keep to it -- a handful for a gentle one, a few dozen for one bent hard.
#[derive(Clone, Debug, PartialEq)]
pub struct Course {
    start: Position,
    steps: Vec<Step>,
    /// How much of it is drawn, from where to where along it: fractions of its length.
    drawn: [f32; 2],
    fit: Fit,
}

/// The pieces a course's steps are laid as, worked out the first time they are asked for and
/// shared by every copy of it from then on -- a wire's dashes are one course each drawn in part,
/// and are copies of it, so laying it once lays it for all of them. A step taken afterwards starts
/// a fit of its own; saying how much is drawn does not, since that cuts the pieces and does not
/// change them.
#[derive(Clone, Default)]
struct Fit(Arc<OnceLock<Vec<Piece>>>);

impl PartialEq for Fit {
    /// Always: a fit is what its course's steps say, so two courses alike in those are alike in it.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl core::fmt::Debug for Fit {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self.0.get() {
            Some(_) => "Fit(laid)",
            None => "Fit(not yet)",
        })
    }
}

/// One step of a course, from wherever the step before it ended.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Step {
    /// Straight on to a point.
    Line(Position),
    /// Round to a point, turning by an angle on the way.
    Arc(Position, f32),
    /// Round a centre by an angle.
    Around(Position, f32),
    /// Smoothly through a point: one of a run, laid together.
    Through(Position),
    /// To the last point, along the cubic pulled toward the first and then the second.
    Cubic(Position, Position, Position),
}

impl Step {
    /// This step a fraction `at` of the way to `other`, which is the same kind of step.
    fn blend(self, other: Self, at: f32) -> Self {
        match (self, other) {
            (Step::Line(from), Step::Line(to)) => Step::Line(mix(from, to, at)),
            (Step::Arc(from, a), Step::Arc(to, b)) => Step::Arc(mix(from, to, at), blend(a, b, at)),
            (Step::Around(from, a), Step::Around(to, b)) => {
                Step::Around(mix(from, to, at), blend(a, b, at))
            }
            (Step::Through(from), Step::Through(to)) => Step::Through(mix(from, to, at)),
            (Step::Cubic(a, b, c), Step::Cubic(x, y, z)) => {
                Step::Cubic(mix(a, x, at), mix(b, y, at), mix(c, z, at))
            }
            _ => other,
        }
    }
}

impl Default for Course {
    /// A course that starts at the corner of its box and goes nowhere.
    fn default() -> Self {
        Self::new(Position::default())
    }
}

impl Course {
    /// The most pieces a course is drawn in. Any past these are left off, and a warning says so.
    pub const MOST: usize = 64;

    /// A course starting at `start` and going nowhere yet.
    pub fn new(start: Position) -> Self {
        Self {
            start,
            steps: Vec::new(),
            drawn: [0.0, 1.0],
            fit: Fit::default(),
        }
    }

    /// Part of the circle of `radius` round `centre`: clockwise from `from` to `to`, in radians.
    ///
    /// Two angles rather than a start and a length, because that is how an angle is found: as the
    /// directions of the two things it is between. A `to` before `from` runs the other way round,
    /// and two a whole turn or more apart are the whole circle. The one-piece course, and
    /// [`new`](Course::new) with [`around`](Course::around).
    pub fn arc(centre: Position, radius: f32, from: f32, to: f32) -> Self {
        let start = Position::new(
            centre.x + radius * from.cos(),
            centre.y + radius * from.sin(),
        );
        Self::new(start).around(centre, to - from)
    }

    /// Smoothly through every one of `points`, in order, on arcs that meet without a kink.
    ///
    /// At each point between the first and the last, the course runs the way from the point before
    /// it to the point after it, and each stretch between two points is an arc, or two arcs meeting
    /// smoothly where one will not do. Two points are a straight piece.
    pub fn through(points: impl IntoIterator<Item = Position>) -> Self {
        let mut points = points.into_iter();
        let mut course = Self::new(points.next().unwrap_or_default());
        course.steps.extend(points.map(Step::Through));
        course
    }

    /// This course, then `step`: a course of its own, laid afresh.
    fn then(mut self, step: Step) -> Self {
        self.steps.push(step);
        self.fit = Fit::default();
        self
    }

    /// Straight on to `to`.
    pub fn line_to(self, to: Position) -> Self {
        self.then(Step::Line(to))
    }

    /// Round to `to`, turning by `turn` radians on the way: positive bends to the right of the way
    /// it is going, negative to the left, and a half turn is a half circle.
    ///
    /// How much it turns rather than how far it bows, because that is the angle between the way it
    /// leaves and the way it arrives -- and it is what stays the same when the two ends move.
    pub fn arc_to(self, to: Position, turn: f32) -> Self {
        self.then(Step::Arc(to, turn))
    }

    /// Round `centre`, by `angle` radians: clockwise where it is positive, and at most a whole turn.
    pub fn around(self, centre: Position, angle: f32) -> Self {
        self.then(Step::Around(centre, angle))
    }

    /// On to `to` along the cubic pulled first toward `toward` and then toward `then`: the curve a
    /// drawing program draws between two points with a handle on each, leaving the way `toward` is
    /// and arriving the way it would from `then`.
    ///
    /// Followed on arcs, in parts that each meet the cubic where they start and end and go its way
    /// there, halved wherever they would stray from it by more than a twentieth of a pixel -- and
    /// its [`length`](Course::length), and how much of it is drawn, are measured on those arcs.
    pub fn cubic_to(self, toward: Position, then: Position, to: Position) -> Self {
        self.then(Step::Cubic(toward, then, to))
    }

    /// How long it is, end to end, in logical pixels: all of it, however much is
    /// [`drawn`](Course::drawn).
    pub fn length(&self) -> f32 {
        self.pieces().iter().map(Piece::length).sum()
    }

    /// Where it is a fraction `fraction` of its length along, and which way it is going there, as
    /// an angle like those it is built with: what to put at its end pointing on, or to send along
    /// it. All of it, however much is [`drawn`](Course::drawn).
    ///
    /// Clamped to `0.0` to `1.0`. At a corner, the way it was going into it. A course that goes
    /// nowhere is at its start, going towards three o'clock.
    pub fn along(&self, fraction: f32) -> (Position, f32) {
        let pieces = self.pieces();
        let total: f32 = pieces.iter().map(Piece::length).sum();
        let mut left = fraction.clamp(0.0, 1.0) * total;
        let last = pieces.len().saturating_sub(1);
        for (index, piece) in pieces.iter().enumerate() {
            let length = piece.length();
            if left <= length || index == last {
                let [x, y] = piece.at(left);
                let [across, down] = piece.heading(left);
                return (Position::new(x, y), down.atan2(across));
            }
            left -= length;
        }
        (self.start, 0.0)
    }

    /// How much of it is drawn: from `from` to `to` along it, as fractions of its length.
    ///
    /// Undeclared, all of it: `0.0` to `1.0`. A course whose `to` starts at its `from` is drawn in
    /// from that end, the way a pen would draw it, by a [`Motion::Curve`](crate::Motion::Curve) to
    /// the same course drawn whole.
    pub fn drawn(mut self, from: f32, to: f32) -> Self {
        self.drawn = [from.clamp(0.0, 1.0), to.clamp(0.0, 1.0)];
        self
    }

    /// This course a fraction `at` of the way to `other`, step by step -- or `other` itself, if
    /// the two were not built the same way.
    pub(crate) fn blend(&self, other: &Self, at: f32) -> Self {
        let alike = self.steps.len() == other.steps.len()
            && self
                .steps
                .iter()
                .zip(&other.steps)
                .all(|(one, two)| core::mem::discriminant(one) == core::mem::discriminant(two));
        if !alike {
            return other.clone();
        }
        Self {
            start: mix(self.start, other.start, at),
            steps: self
                .steps
                .iter()
                .zip(&other.steps)
                .map(|(one, two)| one.blend(*two, at))
                .collect(),
            drawn: [
                blend(self.drawn[0], other.drawn[0], at),
                blend(self.drawn[1], other.drawn[1], at),
            ],
            fit: Fit::default(),
        }
    }

    /// Says so once, where it is stated, if this course has more pieces than are drawn.
    pub(crate) fn warn_if_long(&self) {
        let pieces = self.pieces().len();
        if pieces > Self::MOST {
            warn!(
                pieces,
                most = Self::MOST,
                "a curve's course has more pieces than are drawn: the rest are left off"
            );
        }
    }

    /// Every piece of it, start to end, whether drawn or not: laid the first time they are asked
    /// for, by this course or any copy of it.
    pub(crate) fn pieces(&self) -> &[Piece] {
        self.fit.0.get_or_init(|| self.lay())
    }

    /// Lays its steps as pieces. A step that goes nowhere -- to the point it starts from, or round a
    /// centre it is sitting on -- lays no piece.
    fn lay(&self) -> Vec<Piece> {
        let mut pieces = Vec::new();
        let mut at = point(self.start);
        // Which way the course is going where it has reached, once it has gone anywhere: what a
        // run through points carries on from.
        let mut heading = None;
        let mut index = 0;
        while index < self.steps.len() {
            let laid = pieces.len();
            match self.steps[index] {
                Step::Line(to) => {
                    let to = point(to);
                    if far(at, to) {
                        pieces.push(Piece::Line { from: at, to });
                    }
                    at = to;
                }
                Step::Arc(to, turn) => {
                    let to = point(to);
                    if far(at, to) {
                        pieces.push(chord(at, to, turn));
                    }
                    at = to;
                }
                Step::Around(centre, angle) => {
                    let centre = point(centre);
                    let radius = length(sub(at, centre));
                    if radius > NEAR && angle != 0.0 {
                        let piece = Piece::Arc {
                            centre,
                            radius,
                            from: (at[1] - centre[1]).atan2(at[0] - centre[0]),
                            turn: angle.clamp(-TAU, TAU),
                        };
                        at = piece.end();
                        pieces.push(piece);
                    }
                }
                Step::Cubic(toward, then, to) => {
                    let to = point(to);
                    cubic(at, point(toward), point(then), to, &mut pieces);
                    at = to;
                }
                Step::Through(_) => {
                    let mut run = vec![at];
                    while let Some(Step::Through(next)) = self.steps.get(index) {
                        run.push(point(*next));
                        index += 1;
                    }
                    smooth(&run, heading, &mut pieces);
                    at = *run.last().expect("a run holds the point it starts from");
                    if let Some(last) = pieces[laid..].last() {
                        heading = Some(last.heading_out());
                    }
                    continue;
                }
            }
            if let Some(last) = pieces[laid..].last() {
                heading = Some(last.heading_out());
            }
            index += 1;
        }
        pieces
    }

    /// What of it is drawn: its pieces cut to [`drawn`](Course::drawn), and its two ends.
    pub(crate) fn laid(&self) -> Laid {
        let pieces = self.pieces();
        let total: f32 = pieces.iter().map(Piece::length).sum();
        let from = self.drawn[0].min(self.drawn[1]) * total;
        let to = self.drawn[0].max(self.drawn[1]) * total;
        let mut laid = Laid {
            pieces: [Piece::NONE; Course::MOST],
            count: 0,
            ends: None,
            dot: false,
        };
        if to - from <= NEAR {
            // Drawn to no length at all: a point where the drawing is, which a round end makes a
            // dot of and a butt end makes nothing of -- what a line of no length draws.
            let mut reached = 0.0;
            let mut spot = point(self.start);
            for piece in pieces {
                let length = piece.length();
                spot = piece.at(from - reached);
                if from <= reached + length {
                    break;
                }
                reached += length;
            }
            laid.pieces[0] = Piece::Line {
                from: spot,
                to: spot,
            };
            laid.count = 1;
            laid.dot = true;
            return laid;
        }
        let mut reached = 0.0;
        for piece in pieces {
            let length = piece.length();
            let start = from.max(reached);
            let end = to.min(reached + length);
            if end - start > 0.0 && laid.count < Course::MOST {
                laid.pieces[laid.count] = piece.cut(start - reached, end - reached);
                laid.count += 1;
            }
            reached += length;
        }
        if laid.count == 0 {
            return laid;
        }
        let first = laid.pieces[0];
        let last = laid.pieces[laid.count - 1];
        let (start, end) = (first.start(), last.end());
        // A course that comes back to where it started has no ends to finish: what would be two
        // ends cut square across each other is one stroke running on.
        if far(start, end) {
            let back = scale(first.heading_in(), -1.0);
            let on = last.heading_out();
            laid.ends = Some([
                [start[0], start[1], back[0], back[1]],
                [end[0], end[1], on[0], on[1]],
            ]);
        }
        laid
    }
}

/// What of a course is drawn, as extraction states it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Laid {
    /// The pieces drawn, in order, in the box's own pixels. Past `count` they are all
    /// [`Piece::NONE`], so two that draw the same compare the same.
    pub(crate) pieces: [Piece; Course::MOST],
    pub(crate) count: usize,
    /// Where it starts and the way out of it from there, then where it ends and the way on from
    /// there: what a butt end is cut square across. `None` where it has no ends to cut -- it closes
    /// on itself, or it is drawn to no length at all.
    pub(crate) ends: Option<[[f32; 4]; 2]>,
    /// Whether it is drawn to no length, as one point.
    pub(crate) dot: bool,
}

/// One piece of a course: straight, or part of a circle.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Piece {
    Line {
        from: [f32; 2],
        to: [f32; 2],
    },
    /// Round `centre` from the angle `from`, by `turn`: clockwise where it is positive, and a
    /// whole turn at most.
    Arc {
        centre: [f32; 2],
        radius: f32,
        from: f32,
        turn: f32,
    },
}

impl Piece {
    /// What fills the slots past the last piece drawn.
    pub(crate) const NONE: Piece = Piece::Line {
        from: [0.0; 2],
        to: [0.0; 2],
    };

    /// How long it is, along it.
    pub(crate) fn length(&self) -> f32 {
        match *self {
            Piece::Line { from, to } => length(sub(to, from)),
            Piece::Arc { radius, turn, .. } => radius * turn.abs(),
        }
    }

    /// Where it starts.
    pub(crate) fn start(&self) -> [f32; 2] {
        match *self {
            Piece::Line { from, .. } => from,
            Piece::Arc {
                centre,
                radius,
                from,
                ..
            } => add(centre, scale(direction(from), radius)),
        }
    }

    /// Where it ends.
    pub(crate) fn end(&self) -> [f32; 2] {
        match *self {
            Piece::Line { to, .. } => to,
            Piece::Arc {
                centre,
                radius,
                from,
                turn,
            } => add(centre, scale(direction(from + turn), radius)),
        }
    }

    /// The point `along` its length from its start.
    fn at(&self, along: f32) -> [f32; 2] {
        let length = self.length();
        let part = if length > 0.0 {
            (along / length).clamp(0.0, 1.0)
        } else {
            0.0
        };
        match *self {
            Piece::Line { from, to } => add(from, scale(sub(to, from), part)),
            Piece::Arc {
                centre,
                radius,
                from,
                turn,
            } => add(centre, scale(direction(from + turn * part), radius)),
        }
    }

    /// Which way it is going where it starts.
    pub(crate) fn heading_in(&self) -> [f32; 2] {
        match *self {
            Piece::Line { from, to } => unit(sub(to, from)).unwrap_or([1.0, 0.0]),
            Piece::Arc { from, turn, .. } => tangent(from, turn),
        }
    }

    /// How far `point` is from the nearest point of it.
    fn distance(&self, point: [f32; 2]) -> f32 {
        match *self {
            Piece::Line { from, to } => {
                let span = sub(to, from);
                let part = dot(sub(point, from), span) / dot(span, span).max(1.0e-12);
                length(sub(point, add(from, scale(span, part.clamp(0.0, 1.0)))))
            }
            Piece::Arc {
                centre,
                radius,
                from,
                turn,
            } => {
                let out = sub(point, centre);
                let swept = ((out[1].atan2(out[0]) - from) * turn.signum()).rem_euclid(TAU);
                match swept <= turn.abs() {
                    true => (length(out) - radius).abs(),
                    false => length(sub(point, self.start())).min(length(sub(point, self.end()))),
                }
            }
        }
    }

    /// Which way it is going `along` its length from its start.
    fn heading(&self, along: f32) -> [f32; 2] {
        match *self {
            Piece::Line { .. } => self.heading_in(),
            Piece::Arc { from, turn, .. } => {
                let part = (along / self.length()).clamp(0.0, 1.0);
                tangent(from + turn * part, turn)
            }
        }
    }

    /// Which way it is going where it ends.
    pub(crate) fn heading_out(&self) -> [f32; 2] {
        match *self {
            Piece::Line { .. } => self.heading_in(),
            Piece::Arc { from, turn, .. } => tangent(from + turn, turn),
        }
    }

    /// The part of it from `start` to `end` along its length.
    fn cut(&self, start: f32, end: f32) -> Piece {
        match *self {
            Piece::Line { .. } => Piece::Line {
                from: self.at(start),
                to: self.at(end),
            },
            Piece::Arc {
                centre,
                radius,
                from,
                turn,
            } => {
                let length = self.length();
                Piece::Arc {
                    centre,
                    radius,
                    from: from + turn * (start / length),
                    turn: turn * ((end - start) / length),
                }
            }
        }
    }

    /// The rectangle round its centreline: left, top, right, bottom.
    pub(crate) fn bounds(&self) -> [f32; 4] {
        let (start, end) = (self.start(), self.end());
        let mut bounds = [
            start[0].min(end[0]),
            start[1].min(end[1]),
            start[0].max(end[0]),
            start[1].max(end[1]),
        ];
        if let Piece::Arc {
            centre,
            radius,
            from,
            turn,
        } = *self
        {
            // An arc reaches past its ends wherever it runs through one of the four directions
            // straight out from its centre.
            let (low, high) = (from.min(from + turn), from.max(from + turn));
            for quarter in 0..4 {
                let angle = quarter as f32 * FRAC_PI_2;
                let angle = angle + TAU * ((low - angle) / TAU).ceil();
                if angle <= high {
                    let out = add(centre, scale(direction(angle), radius));
                    bounds = [
                        bounds[0].min(out[0]),
                        bounds[1].min(out[1]),
                        bounds[2].max(out[0]),
                        bounds[3].max(out[1]),
                    ];
                }
            }
        }
        bounds
    }
}

/// How close two points are before they are one, in logical pixels.
const NEAR: f32 = 1.0e-4;

/// How many parts each stretch of a run is followed in, an arc or two to a part.
const PARTS: usize = 2;

/// How far a cubic's arcs may stray from it, in logical pixels.
const STRAY: f32 = 0.05;

/// How many times a part of a cubic is halved at most, finding arcs that keep to it.
const HALVINGS: u32 = 5;

/// Lays a run through `points` smoothly, carrying on the way `heading` says where the course was
/// already going.
///
/// The way through each point between the first and the last runs from the point before it to the
/// point after it. At the first, where nothing says otherwise, and at the last, it is that of the
/// one arc from the next point in -- so the stretch at each end of the run bows as an arc would,
/// and a run of two points with nothing before it is a straight piece.
///
/// Between two points the run follows a cubic that leaves and arrives those ways, each as hard as
/// the two points are far apart -- which is what bends it as a circle bends, where it can -- laid
/// as arcs in [`PARTS`] parts, each meeting the cubic where it starts and ends and going its way
/// there. Not two arcs straight from one point to the next: those meet the two ways, and nothing
/// else about the stretch, so one of them can be much tighter than the other, and the eye reads
/// the jump from one to the other as a bend.
fn smooth(points: &[[f32; 2]], heading: Option<[f32; 2]>, pieces: &mut Vec<Piece>) {
    let mut run: Vec<[f32; 2]> = Vec::with_capacity(points.len());
    for &next in points {
        if run.last().is_none_or(|&last| far(last, next)) {
            run.push(next);
        }
    }
    let count = run.len();
    if count < 2 {
        return;
    }
    let laid = pieces.len();
    let across = |at: usize| unit(sub(run[at + 1], run[at])).expect("repeats were dropped");
    let mut ways = vec![[0.0; 2]; count];
    for at in 1..count - 1 {
        ways[at] = unit(sub(run[at + 1], run[at - 1])).unwrap_or_else(|| across(at - 1));
    }
    ways[0] = match heading {
        Some(heading) => heading,
        None if count == 2 => across(0),
        None => mirror(ways[1], across(0)),
    };
    ways[count - 1] = mirror(ways[count - 2], across(count - 2));
    for at in 0..count - 1 {
        let (start, end) = (run[at], run[at + 1]);
        let pull = length(sub(end, start));
        let guide = Guide {
            start,
            leave: scale(ways[at], pull),
            end,
            arrive: scale(ways[at + 1], pull),
        };
        guide.follow([ways[at], ways[at + 1]], PARTS, pieces);
    }
    straighten(pieces, laid);
}

/// Lays the cubic from `start`, pulled toward `toward` and then `then`, to `end`. Nothing, if all
/// four are one point.
fn cubic(
    start: [f32; 2],
    toward: [f32; 2],
    then: [f32; 2],
    end: [f32; 2],
    pieces: &mut Vec<Piece>,
) {
    let laid = pieces.len();
    // Where a handle sits on its end, the cubic sets off toward the other handle, and failing
    // that, the other end.
    let leaving = unit(sub(toward, start))
        .or_else(|| unit(sub(then, start)))
        .or_else(|| unit(sub(end, start)));
    let arriving = unit(sub(end, then))
        .or_else(|| unit(sub(end, toward)))
        .or_else(|| unit(sub(end, start)));
    let (Some(leaving), Some(arriving)) = (leaving, arriving) else {
        return;
    };
    let guide = Guide {
        start,
        leave: scale(sub(toward, start), 3.0),
        end,
        arrive: scale(sub(end, then), 3.0),
    };
    let ends = [(start, leaving), (end, arriving)];
    guide.keep_to([0.0, 1.0], ends, HALVINGS, pieces);
    straighten(pieces, laid);
}

/// A cubic from `start` to `end`, leaving along `leave` and arriving along `arrive`, each as hard
/// as it is long: what a stretch of a course is laid on arcs to follow.
struct Guide {
    start: [f32; 2],
    leave: [f32; 2],
    end: [f32; 2],
    arrive: [f32; 2],
}

impl Guide {
    /// Where it is a fraction `s` of the way, and which way it is going there.
    fn at(&self, s: f32) -> ([f32; 2], [f32; 2]) {
        hermite(self.start, self.leave, self.end, self.arrive, s)
    }

    /// Follows it in `parts` even parts, each an arc or two meeting it where the part starts and
    /// ends and going its way there. `ways` are the ways it goes at its two ends.
    fn follow(&self, ways: [[f32; 2]; 2], parts: usize, pieces: &mut Vec<Piece>) {
        let (mut from, mut going) = (self.start, ways[0]);
        for part in 1..=parts {
            let (to, coming) = match part == parts {
                true => (self.end, ways[1]),
                false => {
                    let (at, way) = self.at(part as f32 / parts as f32);
                    (at, unit(way).unwrap_or(going))
                }
            };
            biarc(from, going, to, coming, pieces);
            (from, going) = (to, coming);
        }
    }

    /// Follows the part of it between the fractions `span`, whose `ends` are each a point and the
    /// way it goes there: an arc or two meeting it at both and going its way there -- or, where
    /// those would stray from it by more than [`STRAY`] and there are `halvings` left, each half
    /// of the part the same way.
    fn keep_to(
        &self,
        span: [f32; 2],
        ends: [([f32; 2], [f32; 2]); 2],
        halvings: u32,
        pieces: &mut Vec<Piece>,
    ) {
        let [(from, leaving), (to, arriving)] = ends;
        let mut fitted = Vec::new();
        biarc(from, leaving, to, arriving, &mut fitted);
        let within = |s: f32| {
            let (on, _) = self.at(span[0] + (span[1] - span[0]) * s);
            let off = fitted.iter().map(|piece| piece.distance(on));
            off.fold(f32::MAX, f32::min) <= STRAY
        };
        if halvings == 0 || [0.25, 0.5, 0.75].into_iter().all(within) {
            pieces.extend(fitted);
            return;
        }
        let half = (span[0] + span[1]) / 2.0;
        let (middle, way) = self.at(half);
        let middle = (middle, unit(way).unwrap_or(leaving));
        self.keep_to([span[0], half], [ends[0], middle], halvings - 1, pieces);
        self.keep_to([half, span[1]], [middle, ends[1]], halvings - 1, pieces);
    }
}

/// Where what was laid from `laid` on runs straight in straight parts, one piece does for all of
/// them.
fn straighten(pieces: &mut Vec<Piece>, laid: usize) {
    let mut at = laid + 1;
    while at < pieces.len() {
        match (pieces[at - 1], pieces[at]) {
            (Piece::Line { from, .. }, Piece::Line { to, .. })
                if dot(pieces[at - 1].heading_out(), pieces[at].heading_in()) > 1.0 - 1.0e-6 =>
            {
                pieces[at - 1] = Piece::Line { from, to };
                pieces.remove(at);
            }
            _ => at += 1,
        }
    }
}

/// Where the cubic from `start` leaving it along `leave` to `end` arriving along `arrive` is a
/// fraction `s` of the way, and which way it is going there.
fn hermite(
    start: [f32; 2],
    leave: [f32; 2],
    end: [f32; 2],
    arrive: [f32; 2],
    s: f32,
) -> ([f32; 2], [f32; 2]) {
    let (s2, s3) = (s * s, s * s * s);
    let at = add(
        add(
            scale(start, 2.0 * s3 - 3.0 * s2 + 1.0),
            scale(leave, s3 - 2.0 * s2 + s),
        ),
        add(scale(end, -2.0 * s3 + 3.0 * s2), scale(arrive, s3 - s2)),
    );
    let way = add(
        add(
            scale(start, 6.0 * s2 - 6.0 * s),
            scale(leave, 3.0 * s2 - 4.0 * s + 1.0),
        ),
        add(
            scale(end, -6.0 * s2 + 6.0 * s),
            scale(arrive, 3.0 * s2 - 2.0 * s),
        ),
    );
    (at, way)
}

/// From `from` going `leaving` to `to` going `arriving`: one arc where one does, and otherwise two
/// meeting smoothly.
///
/// The two arcs meet half way between the points the two ends' tangent lines reach when each is
/// drawn out the same distance, chosen so that those two points are twice that distance apart --
/// which makes each arc's two tangents the same length, and so each one an arc.
fn biarc(
    from: [f32; 2],
    leaving: [f32; 2],
    to: [f32; 2],
    arriving: [f32; 2],
    pieces: &mut Vec<Piece>,
) {
    let Some(single) = bend(from, leaving, to) else {
        return;
    };
    if dot(single.heading_out(), arriving) > 1.0 - 1.0e-6 {
        pieces.push(single);
        return;
    }
    let span = sub(to, from);
    let both = add(leaving, arriving);
    let along = dot(span, both);
    let squared = dot(span, span);
    let apart = 2.0 * (1.0 - dot(leaving, arriving));
    let reach = if apart < 1.0e-6 {
        // Leaving and arriving the same way.
        let ahead = dot(span, leaving);
        if ahead.abs() < 1.0e-6 {
            // And straight across from each other: two half circles.
            let middle = add(from, scale(span, 0.5));
            if let Some(first) = bend(from, leaving, middle) {
                pieces.push(first);
                pieces.extend(bend(middle, first.heading_out(), to));
            }
            return;
        }
        squared / (4.0 * ahead)
    } else {
        (-along + (along * along + apart * squared).sqrt()) / apart
    };
    if !(reach.is_finite() && reach > 0.0) {
        pieces.push(single);
        return;
    }
    let out = add(from, scale(leaving, reach));
    let back = sub(to, scale(arriving, reach));
    let middle = scale(add(out, back), 0.5);
    let way = unit(sub(back, out)).unwrap_or(leaving);
    pieces.extend(bend(from, leaving, middle));
    pieces.extend(bend(middle, way, to));
}

/// The one arc from `from`, leaving it going `leaving`, to `to`. `None` if the two are one point.
fn bend(from: [f32; 2], leaving: [f32; 2], to: [f32; 2]) -> Option<Piece> {
    let span = sub(to, from);
    if length(span) <= NEAR {
        return None;
    }
    // An arc turns twice as far as the angle between where it is going and its chord.
    let turn = 2.0 * cross(leaving, span).atan2(dot(leaving, span));
    Some(chord(from, to, turn))
}

/// The arc from `from` to `to` turning by `turn` on the way, or the straight piece between them if
/// it hardly turns.
fn chord(from: [f32; 2], to: [f32; 2], turn: f32) -> Piece {
    let span = sub(to, from);
    let Some(along) = unit(span).filter(|_| turn.abs() > 1.0e-5 && turn.abs() < TAU - 1.0e-4)
    else {
        return Piece::Line { from, to };
    };
    let half = length(span) / 2.0;
    // To the right of the chord, for a turn to the right: the centre is off its middle by the half
    // chord over the tangent of half the turn, which is past the middle the other way for a turn
    // of more than half a circle.
    let right = [-along[1], along[0]];
    let centre = add(
        scale(add(from, to), 0.5),
        scale(right, half / (turn / 2.0).tan()),
    );
    Piece::Arc {
        centre,
        radius: half / (turn / 2.0).sin().abs(),
        from: (from[1] - centre[1]).atan2(from[0] - centre[0]),
        turn,
    }
}

/// Which way an arc turning by `turn` is going where it is at `angle` round its centre.
fn tangent(angle: f32, turn: f32) -> [f32; 2] {
    let (sin, cos) = angle.sin_cos();
    if turn >= 0.0 {
        [-sin, cos]
    } else {
        [sin, -cos]
    }
}

/// `way` reflected across the line along `across`.
fn mirror(way: [f32; 2], across: [f32; 2]) -> [f32; 2] {
    sub(scale(across, 2.0 * dot(way, across)), way)
}

fn point(position: Position) -> [f32; 2] {
    [position.x, position.y]
}

fn mix(from: Position, to: Position, at: f32) -> Position {
    Position::new(blend(from.x, to.x, at), blend(from.y, to.y, at))
}

fn direction(angle: f32) -> [f32; 2] {
    let (sin, cos) = angle.sin_cos();
    [cos, sin]
}

fn far(one: [f32; 2], other: [f32; 2]) -> bool {
    length(sub(one, other)) > NEAR
}

fn add(one: [f32; 2], other: [f32; 2]) -> [f32; 2] {
    [one[0] + other[0], one[1] + other[1]]
}

fn sub(one: [f32; 2], other: [f32; 2]) -> [f32; 2] {
    [one[0] - other[0], one[1] - other[1]]
}

fn scale(one: [f32; 2], by: f32) -> [f32; 2] {
    [one[0] * by, one[1] * by]
}

fn dot(one: [f32; 2], other: [f32; 2]) -> f32 {
    one[0] * other[0] + one[1] * other[1]
}

fn cross(one: [f32; 2], other: [f32; 2]) -> f32 {
    one[0] * other[1] - one[1] * other[0]
}

fn length(one: [f32; 2]) -> f32 {
    dot(one, one).sqrt()
}

fn unit(one: [f32; 2]) -> Option<[f32; 2]> {
    let length = length(one);
    (length > 0.0).then(|| scale(one, 1.0 / length))
}

/// What the curve renderer was told.
///
/// Grown alongside [`Chlorophyll::Curve`] and by nothing else, so an element carries both or neither.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CurvePigment {
    pub(crate) fill: Fill,
    pub(crate) course: Course,
    /// How thick, already clamped to [`HAIRLINE`].
    pub(crate) weight: f32,
    pub(crate) cap: Cap,
}

/// One curve, as extraction states it: where its box is, what of its course is drawn, a weight, a
/// cap and a colour.
///
/// Not the form the vertex buffer takes, for the reason a line's is not: how wide the edge's
/// coverage ramp is depends on the display's density, which only the backend knows. So this is
/// what [`Elm`](crate::elm) compares, and the drawn form is derived where the density is known.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct CurveInstance {
    /// Where its box's top-left corner is on the surface, which its course is measured from.
    pub(crate) origin: Position,
    pub(crate) color: Color,
    pub(crate) laid: Laid,
    pub(crate) weight: f32,
    pub(crate) cap: Cap,
    /// How it and everything it is drawn inside of are turned and scaled where it is drawn.
    pub(crate) pose: crate::pose::Affine,
}

#[cfg(test)]
mod tests {
    use core::f32::consts::{FRAC_PI_2, PI};

    use super::*;

    fn near(one: [f32; 2], other: [f32; 2]) -> bool {
        length(sub(one, other)) < 1.0e-3
    }

    fn at(x: f32, y: f32) -> Position {
        Position::new(x, y)
    }

    /// The point a fraction `s` of the way along the cubic with these four points.
    fn bezier([a, b, c, d]: [[f32; 2]; 4], s: f32) -> [f32; 2] {
        let r = 1.0 - s;
        add(
            add(scale(a, r * r * r), scale(b, 3.0 * r * r * s)),
            add(scale(c, 3.0 * r * s * s), scale(d, s * s * s)),
        )
    }

    /// The furthest either of a cubic and the pieces laid for it strays from the other.
    fn strays(cubic: [[f32; 2]; 4], pieces: &[Piece]) -> f32 {
        let dense: Vec<[f32; 2]> = (0..=4000)
            .map(|k| bezier(cubic, k as f32 / 4000.0))
            .collect();
        let to_pieces = dense
            .iter()
            .map(|&point| {
                pieces
                    .iter()
                    .map(|piece| piece.distance(point))
                    .fold(f32::MAX, f32::min)
            })
            .fold(0.0, f32::max);
        let to_cubic = pieces
            .iter()
            .flat_map(|piece| (0..=200).map(|k| piece.at(piece.length() * k as f32 / 200.0)))
            .map(|point| {
                dense
                    .windows(2)
                    .map(|pair| {
                        Piece::Line {
                            from: pair[0],
                            to: pair[1],
                        }
                        .distance(point)
                    })
                    .fold(f32::MAX, f32::min)
            })
            .fold(0.0, f32::max);
        to_pieces.max(to_cubic)
    }

    /// A cubic is laid on arcs that lie on it to well under a pixel, from one handle's way to the
    /// other's: across a wire's S, a tight one, one leaning back, one whose handles cross, and one
    /// a whole wide screen across.
    #[test]
    fn a_cubic_is_followed_closely_on_arcs() {
        let cubics = [
            [[0.0, 0.0], [150.0, 0.0], [150.0, 200.0], [300.0, 200.0]],
            [[0.0, 0.0], [36.0, 0.0], [-16.0, 300.0], [20.0, 300.0]],
            [[300.0, 0.0], [150.0, 0.0], [150.0, 200.0], [0.0, 200.0]],
            [[0.0, 0.0], [400.0, 300.0], [-100.0, 300.0], [300.0, 0.0]],
            [[0.0, 0.0], [1200.0, 0.0], [1200.0, 900.0], [2400.0, 900.0]],
        ];
        for cubic in cubics {
            let [a, b, c, d] = cubic.map(|[x, y]| at(x, y));
            let pieces = Course::new(a).cubic_to(b, c, d).pieces().to_vec();
            let strays = strays(cubic, &pieces);
            eprintln!("{cubic:?}: {} pieces, strays {strays}", pieces.len());
            assert!(strays < 2.0 * STRAY, "{cubic:?} strays {strays}");
            assert!(near(pieces[0].start(), cubic[0]));
            assert!(near(pieces[pieces.len() - 1].end(), cubic[3]));
            let leaving = unit(sub(cubic[1], cubic[0])).unwrap();
            let arriving = unit(sub(cubic[3], cubic[2])).unwrap();
            assert!(dot(pieces[0].heading_in(), leaving) > 1.0 - 1.0e-5);
            assert!(dot(pieces[pieces.len() - 1].heading_out(), arriving) > 1.0 - 1.0e-5);
        }
        // Handles in line with its ends: one straight piece.
        let straight = Course::new(at(0.0, 0.0))
            .cubic_to(at(10.0, 0.0), at(20.0, 0.0), at(30.0, 0.0))
            .pieces()
            .to_vec();
        assert!(matches!(straight[..], [Piece::Line { .. }]), "{straight:?}");
    }

    /// A course is laid once for every copy of it, however much of each is drawn -- and a step taken
    /// after it was laid lays it afresh rather than reusing what it was.
    #[test]
    fn a_course_is_laid_once_for_all_its_copies() {
        let course = Course::new(at(0.0, 0.0)).line_to(at(10.0, 0.0));
        let laid = course.pieces().as_ptr();
        assert_eq!(course.clone().drawn(0.2, 0.4).pieces().as_ptr(), laid);
        let on = course.clone().line_to(at(10.0, 10.0));
        assert_eq!(on.pieces().len(), 2);
        assert_eq!(course.pieces().len(), 1);
        assert_eq!(
            course.clone().drawn(0.0, 0.5),
            course.clone().drawn(0.0, 0.5)
        );
    }

    /// How long a course is and where along it a fraction of the way is are measured on all of
    /// it, however much is drawn; at a corner it is going the way it went into it.
    #[test]
    fn a_course_is_measured_along_its_length() {
        let corner = Course::new(at(0.0, 0.0))
            .line_to(at(100.0, 0.0))
            .line_to(at(100.0, 100.0))
            .drawn(0.0, 0.25);
        assert!((corner.length() - 200.0).abs() < 1.0e-3);
        let (middle, heading) = corner.along(0.5);
        assert!(near(point(middle), [100.0, 0.0]) && heading.abs() < 1.0e-5);
        let (three_quarters, heading) = corner.along(0.75);
        assert!(near(point(three_quarters), [100.0, 50.0]));
        assert!((heading - FRAC_PI_2).abs() < 1.0e-5);
        assert!(near(point(corner.along(2.0).0), [100.0, 100.0]));
        assert!(near(point(corner.along(-1.0).0), [0.0, 0.0]));
        let quarter = Course::arc(at(0.0, 0.0), 10.0, 0.0, FRAC_PI_2);
        let (half_way, heading) = quarter.along(0.5);
        assert!(near(
            point(half_way),
            scale(direction(FRAC_PI_2 / 2.0), 10.0)
        ));
        assert!((heading - 3.0 * FRAC_PI_2 / 2.0).abs() < 1.0e-5);
        assert_eq!(Course::new(at(5.0, 5.0)).along(0.5), (at(5.0, 5.0), 0.0));
    }

    /// A half turn between two points is the half circle on the chord between them, bulging to
    /// the right of the way it goes: from (0, 0) to (2, 0) clockwise, over the top.
    #[test]
    fn an_arc_to_a_point_turns_as_it_was_told() {
        let pieces = Course::new(at(0.0, 0.0))
            .arc_to(at(2.0, 0.0), PI)
            .pieces()
            .to_vec();
        assert_eq!(pieces.len(), 1);
        let Piece::Arc { centre, radius, .. } = pieces[0] else {
            panic!("a turn is an arc");
        };
        assert!(near(centre, [1.0, 0.0]), "{centre:?}");
        assert!((radius - 1.0).abs() < 1.0e-5);
        assert!(near(pieces[0].end(), [2.0, 0.0]));
        assert!(near(pieces[0].at(pieces[0].length() / 2.0), [1.0, -1.0]));
    }

    /// A run through points passes through every one of them, and every piece starts where the
    /// last ended going the way it was going: no gap, and no kink.
    #[test]
    fn a_run_through_points_is_smooth_and_misses_none() {
        let points = [
            at(0.0, 40.0),
            at(60.0, 10.0),
            at(120.0, 50.0),
            at(150.0, 45.0),
            at(180.0, 20.0),
        ];
        let pieces = Course::through(points).pieces().to_vec();
        assert!(pieces.len() >= points.len() - 1);
        assert!(near(pieces[0].start(), point(points[0])));
        assert!(near(pieces.last().unwrap().end(), point(points[4])));
        for pair in pieces.windows(2) {
            assert!(near(pair[0].end(), pair[1].start()), "{pair:?}");
            assert!(
                dot(pair[0].heading_out(), pair[1].heading_in()) > 0.9999,
                "{pair:?}"
            );
        }
        for target in &points[1..4] {
            assert!(
                pieces.iter().any(|piece| near(piece.end(), point(*target))),
                "{target:?}"
            );
        }
    }

    /// Two points are a straight piece; a run after a piece carries on the way it was going.
    #[test]
    fn a_run_carries_on_from_what_came_before() {
        let two = Course::through([at(0.0, 0.0), at(10.0, 5.0)])
            .pieces()
            .to_vec();
        assert!(matches!(two[..], [Piece::Line { .. }]));
        let carried = Course {
            steps: vec![
                Step::Line(at(10.0, 0.0)),
                Step::Through(at(20.0, 10.0)),
                Step::Through(at(30.0, 0.0)),
            ],
            ..Course::new(at(0.0, 0.0))
        }
        .pieces()
        .to_vec();
        assert!(matches!(carried[0], Piece::Line { .. }));
        assert!(dot(carried[0].heading_out(), carried[1].heading_in()) > 0.9999);
    }

    /// How much is drawn is measured along the length exactly: half of a half circle is a quarter
    /// of the circle, and its two ends are where they should be.
    #[test]
    fn how_much_is_drawn_is_exact() {
        let centre = at(0.0, 0.0);
        let laid = Course::arc(centre, 10.0, 0.0, PI).drawn(0.0, 0.5).laid();
        assert_eq!(laid.count, 1);
        assert!((laid.pieces[0].length() - 10.0 * FRAC_PI_2).abs() < 1.0e-4);
        assert!(near(laid.pieces[0].end(), [0.0, 10.0]));
        let ends = laid.ends.expect("half an arc has ends");
        // Out of its start backward, and on past its end: at three o'clock going up, at six going
        // left.
        assert!(near([ends[0][2], ends[0][3]], [0.0, -1.0]), "{ends:?}");
        assert!(near([ends[1][2], ends[1][3]], [-1.0, 0.0]), "{ends:?}");
    }

    /// The whole circle comes back to where it started, so it has no ends to cut; drawn to no
    /// length, it is one point.
    #[test]
    fn a_whole_circle_has_no_ends_and_none_of_one_is_a_point() {
        let whole = Course::arc(at(0.0, 0.0), 10.0, 1.0, 1.0 + 3.0 * TAU).laid();
        assert_eq!(whole.count, 1);
        assert!((whole.pieces[0].length() - 10.0 * TAU).abs() < 1.0e-3);
        assert_eq!(whole.ends, None);
        let none = Course::arc(at(0.0, 0.0), 10.0, FRAC_PI_2, FRAC_PI_2).laid();
        assert!(none.dot);
        assert!(near(none.pieces[0].start(), [0.0, 10.0]));
        assert!(Course::default().laid().dot);
    }

    /// Built the same way, a course blends step by step; built otherwise, it is the other at once.
    #[test]
    fn a_course_blends_into_one_built_alike_and_no_other() {
        let centre = at(0.0, 0.0);
        let from = Course::arc(centre, 10.0, 1.0, 1.0);
        let to = Course::arc(centre, 10.0, 1.0, 3.0);
        assert_eq!(from.blend(&to, 0.5), Course::arc(centre, 10.0, 1.0, 2.0));
        let other = Course::through([at(0.0, 0.0), at(5.0, 5.0)]);
        assert_eq!(from.blend(&other, 0.1), other);
        let drawn = to.clone().drawn(0.0, 0.0).blend(&to, 0.25);
        assert_eq!(drawn.drawn, [0.0, 0.25]);
    }

    /// An arc's rectangle reaches as far as the arc does, not only as far as its ends.
    #[test]
    fn an_arc_is_bounded_where_it_bulges() {
        let pieces = Course::arc(at(0.0, 0.0), 10.0, -FRAC_PI_2 / 2.0, FRAC_PI_2 / 2.0)
            .pieces()
            .to_vec();
        let bounds = pieces[0].bounds();
        assert!((bounds[2] - 10.0).abs() < 1.0e-4, "{bounds:?}");
        let whole = Course::arc(at(0.0, 0.0), 10.0, 0.0, TAU).pieces().to_vec()[0].bounds();
        for (edge, expected) in whole.iter().zip([-10.0, -10.0, 10.0, 10.0]) {
            assert!((edge - expected).abs() < 1.0e-4, "{whole:?}");
        }
    }
}
