//! Aspen -- animation.
//!
//! # A tween resolves both of its endpoints every frame
//!
//! Animating a placement is the hard case, and it is the one the rest of the engine was shaped
//! around. A [`Location`] is not a value: it is a function from context to a box, and the context
//! -- the breakpoint, the trunk's geometry, an anchor's box, a measured extent -- can change while
//! a motion is running. So "animate to this placement" cannot be answered once at the start.
//!
//! ```text
//! box(t) = blend( resolve(from, context now), resolve(to, context now), ease(t) )
//! ```
//!
//! Both endpoints re-resolve every frame, which is why the resolver is a pure function
//! ([`placement::resolve`](crate::placement::resolve)) callable more than once per element per
//! frame. Nothing is cached, so nothing can go stale: a resize, a crossed breakpoint, a moved
//! anchor or a repaint all reach both ends of the motion at once, and it lands exactly on target
//! rather than near it.
//!
//! # Where the target lives
//!
//! Starting a motion writes the target to the element **immediately**, and the motion carries what
//! the element left. Two properties fall out of that and neither has any code:
//!
//! - **Ending changes nothing.** The blend at `t = 1` already equals the plain resolution, so there
//!   is no settling step that could land a pixel off.
//! - **Cancelling is a removal.** A direct write replaces the declaration and drops the motion
//!   (F8); the element is at what was written, and there is no stale state to reconcile.
//! - **Ending early is the same ending.** [`stop`](crate::Grow::stop) and
//!   [`finish`](crate::Grow::finish) give up the duration and not the destination, so an interrupted
//!   motion leaves the element exactly where running it out would have. Nothing writes back a blend
//!   from part way along: an intermediate is a synthesized value the app never declared, and a
//!   declaration made of one would be deaf to everything both endpoints re-resolve against. An
//!   element that is to stop somewhere else stops there by being written there, which is the case
//!   above.
//!
//! # Progress and application are separate
//!
//! This phase advances every live tween against the one clock (F6) and computes its eased progress.
//! Applying that progress belongs to whichever phase owns the property, and which phase that is
//! follows from one line:
//!
//! > **A blend of the same type as the declaration is written back over it here. A blend of a
//! > different type is left to the phase that reads the declaration.**
//!
//! | Property | Blends to | Applied in |
//! |---|---|---|
//! | [`Motion::Opacity`] | a number, like its declaration | `animate` -- written back |
//! | [`Motion::Location`] | a box, where the declaration is a placement | `resolve` |
//! | [`Motion::Trace`] | two ends, where the declaration is a trace | `resolve` |
//! | [`Motion::Color`], [`Motion::Palette`] | a color, where the declaration is a [`Fill`] | `extract` |
//! | [`Motion::Polygon`] | a shape, like its declaration | `animate` -- written back |
//! | [`Motion::Curve`] | a course, like its declaration | `animate` -- written back |
//! | [`Motion::Scroll`] | an offset, where the target is a [`ScrollTo`] | `resolve`, at R4 |
//! | [`Motion::Shift`] | a shift, like its declaration | `animate` -- written back |
//! | [`Motion::Slide`], [`Motion::Turn`], [`Motion::Scale`] | a pose, like its declaration | `animate` -- written back |
//!
//! The fill case is the one that needs saying. A [`Fill`] is a role *or* a color, and a blend of two
//! of them is always a color -- so even two literals cannot be written back, and the blend belongs
//! where a fill becomes a color. That is extraction, for the same reason it is already where an
//! element's opacity is taken into its fill: nothing then holds a second color for a repaint to
//! have to find.
//!
//! # One writer per property
//!
//! There is at most one motion per property per element, so two motions are never blending the same
//! declaration. A second one on a property already moving **replaces** it when it starts, from a
//! snapshot of where the element is rather than from where the first motion began -- otherwise the
//! element would jump back to the old start. A motion with a delay has not started: it waits beside
//! the running ones touching nothing, and takes over when its delay has passed, so delays on one
//! property are a chain. The drain runs before this phase and cancels the motion on any
//! property it writes, so nothing reaches its applying phase with both a pending write and a
//! running tween.

pub(crate) mod ease;

use core::hash::{Hash, Hasher};
use std::collections::HashMap;

use core::time::Duration;
use tracing::{debug, trace_span};

use crate::color::Color;
use crate::coordinate::{Position, Section};
use crate::curve::Course;
use crate::grove::Grove;
use crate::leaf::{Leaf, Named};
use crate::line::Stretched;
use crate::palette::{Fill, Palette, Scheme};
use crate::placement::location::Location;
use crate::placement::trace::Trace;
use crate::pollen::Drift;
use crate::polygon::Shape;
use crate::tree::Tree;
use crate::view::ScrollTo;

pub use ease::{Ease, Timing};

/// One running tween, as the app names it: a motion, a scalar channel, or a timer.
///
/// Handed out by [`animate`](crate::Grow::animate), [`tween`](crate::Grow::tween) and
/// [`timer`](crate::Grow::timer), and what [`Pollen`](crate::Pollen) is asked about. Opaque: there is
/// nothing to be done with one but read how far it has come, hear that it ended, and stop it.
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Tween(pub(crate) u64);

/// A group of running tweens, reported when the last of them ends.
///
/// Handed out by [`sequence`](crate::Grow::sequence) and joined with
/// [`Timing::within`] -- from anywhere, at any frame, by anything that runs on the clock. A group is
/// a *name*, not a call: the whole point of one is timing things together that have no reason to be
/// written together, so nothing about it requires the members to be stated in one place.
///
/// It is over when nothing is running under it any more, however each member ended -- landed,
/// stopped, cancelled by a direct write, or taken down with its element. There is no second report
/// for the ways a group can stop being busy, because a group being over is one fact.
///
/// A name and a count, with no reach over what joined it: stopping one member is nothing to the
/// others, and there is no list of them for it to be anything to. Members join from any callsite at
/// any frame, so a group never owned them -- it only ever knew how many were running.
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Sequence(pub(crate) u64);

/// What can be animated.
///
/// A property belongs here if animating it is a normal thing to want, or if it **cannot be animated
/// from outside** because it needs context only the engine has. [`Location`](Motion::Location),
/// [`Trace`](Motion::Trace), [`Palette`](Motion::Palette) and [`Scroll`](Motion::Scroll) are the
/// second kind: nothing outside can resolve a placement or a pair of ends against a breakpoint and
/// an anchor, a role against the scheme in force, or a destination against an extent the frame has
/// yet to measure.
///
/// The list is closed because the engine's obligations should be, not because an app's are.
/// Everything else -- a font size, a count of sides, a value foliage has no concept of -- is a
/// [`tween`](crate::Grow::tween), which hands out the clock and the easing and writes nothing.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Motion {
    /// How opaque the element is, multiplied through everything grown under it. Fully transparent
    /// is not there: an element that arrives at zero leaves the box stack.
    Opacity(f32),
    /// The color the element is filled with, stated outright. The ordinary case, and the one that
    /// needs no scheme to mean anything.
    ///
    /// Dropped, like any op naming something it does not apply to, if the element draws nothing.
    Color(Color),
    /// The [`Palette`] role the element is filled with, for a fill that is part of the scheme.
    ///
    /// What a role resolves to is the [`Scheme`](crate::Scheme)'s answer, taken every frame for
    /// whichever ends are roles -- so a repaint mid-motion moves the motion. The two share one
    /// property: a fill can only be going to one place, and a write to it cancels either.
    Palette(Palette),
    /// Where the element sits. Both endpoints re-resolve every frame in the same context, so the
    /// motion stays correct through anything that moves either of them.
    ///
    /// Dropped, like any op naming something it does not apply to, if the element is placed by its
    /// ends rather than by a box -- which is [`Trace`](Motion::Trace).
    Location(Location),
    /// Where a stroke's two ends are. The point-mode [`Location`](Motion::Location), on the same
    /// terms: both traces re-resolve every frame, and each end blends toward where its target end
    /// is now. The box follows the blended ends rather than blending on its own, so it always
    /// encloses the stroke that is drawn -- whichever diagonal that turns out to run along.
    ///
    /// The same property as a placement, so a write to either cancels either.
    ///
    /// Dropped, like any op naming something it does not apply to, if the element is placed by a
    /// box.
    Trace(Trace),
    /// Where a scrolling region is moved to.
    ///
    /// The other kind that cannot be animated from outside: nothing outside can answer
    /// [`ScrollTo::end`] against an extent the frame has yet to measure. The destination
    /// re-resolves every frame like a placement does, so a motion toward the end of a list that
    /// grows under it still lands on the end.
    ///
    /// A drag is a write, so a reader taking hold of the region cancels it (F8). The person wins.
    ///
    /// Dropped, like any op naming something it does not apply to, if the element does not scroll
    /// or the destination leaves no axis to move.
    Scroll(ScrollTo),
    /// What a regular polygon looks like: how many sides, how round its corners, how far it is
    /// turned. Three numbers, so it interpolates plainly and needs none of the machinery a
    /// placement's endpoints do -- a fractional side count is a shape between two whole ones, which
    /// is what makes a hexagon become a triangle by passing through the shapes between them.
    ///
    /// Dropped, like any op naming something it does not apply to, if the element is not a
    /// [`Polygon`](crate::Polygon).
    Polygon(Shape),
    /// Where a curve runs, and how much of it is drawn. Blended step by step into a course built
    /// the same way, and laid again every frame, so its pieces stay joined while they move -- and
    /// a curve drawn none of the way going to the same course drawn whole is drawn in, the way a
    /// pen would draw it. A course built differently has nothing to blend with, and is taken at
    /// once.
    ///
    /// Dropped, like any op naming something it does not apply to, if the element is not a
    /// [`Curve`](crate::Curve).
    Curve(Course),
    /// How far the element is drawn from where the layout put it, as
    /// [`shift`](crate::Grow::shift) writes it: a pair of numbers, so it blends plainly and is
    /// written back over the declaration, as an opacity is. What eases a thing drawn aside back
    /// where it belongs.
    Shift(Position),
    /// How far the element is turned where it is drawn, clockwise in radians, as
    /// [`turn`](crate::Grow::turn) writes it. Blended plainly and written back, as a shift is.
    Turn(f32),
    /// How many times its size the element is drawn, as [`scale`](crate::Grow::scale) writes it.
    Scale(f32),
    /// How far the element is drawn from where the layout put it in its own size, as
    /// [`slide`](crate::Grow::slide) writes it.
    Slide(Position),
}

impl Motion {
    /// Which property it moves.
    fn property(&self) -> Property {
        match self {
            Motion::Location(_) | Motion::Trace(_) => Property::Location,
            Motion::Opacity(_) => Property::Opacity,
            Motion::Color(_) | Motion::Palette(_) => Property::Fill,
            Motion::Scroll(_) => Property::Scroll,
            Motion::Polygon(_) => Property::Shape,
            Motion::Curve(_) => Property::Course,
            Motion::Shift(_) => Property::Shift,
            Motion::Turn(_) => Property::Turn,
            Motion::Scale(_) => Property::Scale,
            Motion::Slide(_) => Property::Slide,
        }
    }
}

impl From<Fill> for Motion {
    /// A fill as the motion that arrives at it: a tone as [`Palette`](Motion::Palette), a literal
    /// as [`Color`](Motion::Color). So whatever an element can be filled with, it can be animated to.
    fn from(fill: Fill) -> Self {
        match fill {
            Fill::Role(tone) => Motion::Palette(tone),
            Fill::Literal(color) => Motion::Color(color),
        }
    }
}

impl From<Palette> for Motion {
    fn from(tone: Palette) -> Self {
        Motion::Palette(tone)
    }
}

impl From<Color> for Motion {
    fn from(color: Color) -> Self {
        Motion::Color(color)
    }
}

/// Which declared property a motion is moving.
///
/// The key one is stored under, so starting a second motion on a property replaces the first and a
/// write to that property cancels it -- both by naming the same slot. It is the *property* and not
/// the kind of value stated about it: two ways to say where a fill is going are two `Motion`
/// variants sharing this one slot, and a write to the fill cancels either.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Property {
    Location,
    Opacity,
    Fill,
    Scroll,
    Shape,
    Course,
    Shift,
    Turn,
    Scale,
    Slide,
}

impl Property {
    /// Every property a motion can be running on, which is what an element being taken down has to
    /// be cleared from.
    const ALL: [Property; 10] = [
        Property::Location,
        Property::Opacity,
        Property::Fill,
        Property::Scroll,
        Property::Shape,
        Property::Course,
        Property::Shift,
        Property::Turn,
        Property::Scale,
        Property::Slide,
    ];
}

/// Where a motion started from.
///
/// A **declared** endpoint is a value the app wrote, so it re-resolves every frame in the current
/// context and the motion stays correct through anything that changes what it means.
///
/// A **snapshot** is what a retarget takes, and that is right rather than a compromise: a mid-motion
/// blend is a synthesized intermediate that never corresponded to any declared state, so there is
/// nothing for it to be stale relative to. It is a starting pixel, and a starting pixel is all it
/// needs to be. The target stays fully responsive, so the landing is exact regardless.
#[derive(Clone, Debug)]
pub(crate) enum Departed<D, S> {
    Declared(D),
    Snapshot(S),
}

/// The endpoints a motion carries, which are the ones the element is not already holding.
#[derive(Clone, Debug)]
enum Moving {
    /// The placement the element left. Its target is the element's own [`Location`], written when
    /// the motion started.
    Location(Departed<Location, Section>),
    /// The trace the element left, on the same terms. A snapshot is the two ends rather than the
    /// box around them, because the box cannot say which diagonal the stroke ran along.
    Trace(Departed<Trace, Stretched>),
    /// The fill the element left, role or literal alike. Its target is the element's own fill,
    /// written when the motion started.
    Fill(Departed<Fill, Color>),
    /// Both ends, because neither is left on the element: the blend is written back over the
    /// declaration every frame, so the element holds where the motion has reached and not where it
    /// began or where it is going.
    Opacity { from: f32, to: f32 },
    /// Both ends again, and for the opposite reason: an offset is a *resolved* value rather than a
    /// declaration, so there is nothing on the element for a target to be written to and nothing
    /// for a departure to be re-resolved from. What it left is a number of pixels and is carried as
    /// one; where it is going is a statement about the region and re-resolves every frame.
    Scroll { from: Position, to: ScrollTo },
    /// Both ends, for the reason opacity carries both: a shape blends to a shape, so the blend is
    /// written back over the declaration every frame and the element holds where the motion has
    /// reached rather than where it began or where it is going.
    Shape { from: Shape, to: Shape },
    /// Both ends, as a shape: a course blends to a course.
    Course { from: Course, to: Course },
    /// Both ends, for the reason opacity carries both: the blend is written back over the
    /// declaration every frame.
    Shift { from: Position, to: Position },
    /// Both ends, as a shift.
    Turn { from: f32, to: f32 },
    /// Both ends, as a shift.
    Scale { from: f32, to: f32 },
    /// Both ends, as a shift.
    Slide { from: Position, to: Position },
}

/// How far a tween has come, against the one clock.
#[derive(Copy, Clone, Debug)]
struct Progress {
    elapsed: Duration,
    timing: Timing,
    /// The eased progress, taken once when the frame's delta is charged.
    ///
    /// Held rather than recomputed on each read, because the phases that apply a blend read it
    /// again after this one has run -- `resolve` twice, once per axis -- and a shaped ease is a
    /// curve parameter solved for rather than a multiply. One solve per tween per frame.
    at: f32,
    /// Whether a frame's delta has been charged to it yet.
    ///
    /// A tween created at the drain begins at this frame's instant, and the delta is how long the
    /// interval *ending* at that instant took -- time that elapsed before the tween existed.
    /// Charging it would move the element on the frame it was told to start, away from where it
    /// currently is.
    charged: bool,
}

impl Progress {
    fn new(timing: Timing) -> Self {
        Self {
            elapsed: Duration::ZERO,
            timing,
            at: timing.at(Duration::ZERO),
            charged: false,
        }
    }

    /// Takes this frame's delta, and reports the progress it leaves.
    fn advance(&mut self, delta: Duration) -> f32 {
        match self.charged {
            true => self.elapsed += delta,
            false => self.charged = true,
        }
        self.at = self.timing.at(self.elapsed);
        self.at
    }

    /// Progress as this frame left it.
    fn at(&self) -> f32 {
        self.at
    }

    fn done(&self) -> bool {
        self.timing.done(self.elapsed)
    }

    /// Whether its delay is still running.
    fn waiting(&self) -> bool {
        self.elapsed < self.timing.delay()
    }
}

/// One running motion.
#[derive(Clone, Debug)]
struct Motioning {
    moving: Moving,
    progress: Progress,
    /// What it is reported under, and what stops it. Its own rather than the property's: a name is
    /// never handed out twice, so a motion replaced on a property it shares reports nothing further
    /// and the name in the app's hand cannot come to mean the motion that replaced it.
    tween: Tween,
    /// The group its ending is counted into, if it was counted into one.
    within: Option<Sequence>,
}

/// A motion asked for with a delay, waiting for it to pass before it takes over its property.
///
/// Nothing about the element is touched while it waits: whatever is moving the property goes on
/// moving it, and whatever was written stays written. It is a motion that has not begun, rather
/// than one that has begun by standing still -- so a motion waiting after another is the next one
/// in a chain, and not the end of the one before.
#[derive(Clone, Debug)]
struct Waiting {
    leaf: Leaf,
    motion: Motion,
    /// Its clock, running from the frame it was asked for, delay and all.
    progress: Progress,
    tween: Tween,
    within: Option<Sequence>,
}

impl Motioning {
    /// The color this motion is currently blended to, given the fill it is moving toward.
    ///
    /// What a retarget snapshots. A blend of two fills is a color and not a fill, so there is
    /// nothing else it could be.
    fn tint(&self, scheme: &Scheme, to: Fill) -> Color {
        let Moving::Fill(departed) = &self.moving else {
            return to.color(scheme);
        };
        let from = match departed {
            Departed::Declared(fill) => fill.color(scheme),
            Departed::Snapshot(color) => *color,
        };
        from.blend(to.color(scheme), self.progress.at())
    }
}

/// One running scalar channel: the engine's clock and easing, made available to a value it has no
/// concept of. It writes nothing.
#[derive(Copy, Clone, Debug)]
struct Channel {
    from: f32,
    to: f32,
    progress: Progress,
    within: Option<Sequence>,
}

/// What a motion is held under: the element it moves, and the property it moves.
///
/// Hashed as one number rather than as a pair, which is what lets it be hashed as a name is. An
/// element's name keeps its index in its low half and its generation in its high one, so the
/// property goes in at the top, out of the index's way.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
struct Moves(Leaf, Property);

impl Hash for Moves {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.0.id() ^ ((self.1 as u64) << 59));
    }
}

/// Every running tween.
///
/// Held beside the tree rather than on the elements, because what is moving is a small set and
/// almost never the tree: this phase walks what is running, and the loop can ask whether anything
/// is (F9) without a pass over anything.
#[derive(Default)]
pub(crate) struct Aspen {
    motions: Named<Moves, Motioning>,
    /// Motions waiting out their delays, in the order they were asked for -- which is the order
    /// two due on the same frame take over in.
    waiting: Vec<Waiting>,
    channels: HashMap<Tween, Channel>,
    /// How many tweens are still running under each named group. An entry exists only while the
    /// group has something in it, so a group that is over holds nothing and a name that is used
    /// again starts a new one.
    sequences: HashMap<Sequence, usize>,
    /// Groups whose last member ended, waiting to be reported. Drained once a frame, so a group
    /// emptied at the drain and one emptied by a tween finishing read the same way.
    finished: Vec<Sequence>,
}

impl Aspen {
    /// Counts one more tween into a group.
    fn enroll(&mut self, within: Option<Sequence>) {
        if let Some(sequence) = within {
            *self.sequences.entry(sequence).or_default() += 1;
        }
    }

    /// Takes one tween out of a group, however it ended, and notes the group if that was the last.
    fn release(&mut self, within: Option<Sequence>) {
        let Some(sequence) = within else {
            return;
        };
        let Some(running) = self.sequences.get_mut(&sequence) else {
            return;
        };
        *running -= 1;
        if *running == 0 {
            self.sequences.remove(&sequence);
            self.finished.push(sequence);
        }
    }

    /// Whether nothing is running, which is half of whether the loop owes a frame.
    pub(crate) fn idle(&self) -> bool {
        self.motions.is_empty() && self.waiting.is_empty() && self.channels.is_empty()
    }

    /// How many tweens are running, or waiting to.
    fn live(&self) -> usize {
        self.motions.len() + self.waiting.len() + self.channels.len()
    }

    /// The motion moving `leaf`'s placement: where it came from, and how far it has come.
    ///
    /// Read by R2, once per axis. The `None` case is the whole tree on almost every frame, so it is
    /// answered without hashing when nothing is moving at all.
    pub(crate) fn location(&self, leaf: Leaf) -> Option<(&Departed<Location, Section>, f32)> {
        let motioning = self.moving(leaf, Property::Location)?;
        match &motioning.moving {
            Moving::Location(departed) => Some((departed, motioning.progress.at())),
            _ => None,
        }
    }

    /// The motion moving `leaf`'s two ends, on the same terms. Read by R2, once per axis.
    pub(crate) fn trace(&self, leaf: Leaf) -> Option<(&Departed<Trace, Stretched>, f32)> {
        let motioning = self.moving(leaf, Property::Location)?;
        match &motioning.moving {
            Moving::Trace(departed) => Some((departed, motioning.progress.at())),
            _ => None,
        }
    }

    /// Every region a motion is moving: what it left, where it is going, and how far it has come.
    ///
    /// Read by R4, which is the one pass holding both this frame's extent and the offset the
    /// destination is answered into. Collected rather than borrowed because applying one writes to
    /// the tree, and the set is at most a handful of regions.
    pub(crate) fn scrolling(&self) -> Vec<(Leaf, Position, ScrollTo, f32)> {
        self.motions
            .iter()
            .filter_map(|(Moves(leaf, _), motioning)| match &motioning.moving {
                Moving::Scroll { from, to } => Some((*leaf, *from, *to, motioning.progress.at())),
                _ => None,
            })
            .collect()
    }

    /// The motion moving `leaf`'s fill, on the same terms. Read by extraction.
    pub(crate) fn fill(&self, leaf: Leaf) -> Option<(&Departed<Fill, Color>, f32)> {
        let motioning = self.moving(leaf, Property::Fill)?;
        match &motioning.moving {
            Moving::Fill(departed) => Some((departed, motioning.progress.at())),
            _ => None,
        }
    }

    fn moving(&self, leaf: Leaf, property: Property) -> Option<&Motioning> {
        if self.motions.is_empty() {
            return None;
        }
        self.motions.get(&Moves(leaf, property))
    }

    /// Drops the motion on one property, and every motion waiting to take it over, reporting
    /// whether there was any.
    ///
    /// F8: this is what a direct write does before it lands, so no property ever reaches its
    /// applying phase with both a pending write and a running tween -- and nothing waiting takes
    /// over from a write later, as though the write had been a step in its chain.
    pub(crate) fn cancel(&mut self, leaf: Leaf, property: Property) -> bool {
        let mut released = Vec::new();
        self.waiting.retain(|waiting| {
            let moves = waiting.leaf == leaf && waiting.motion.property() == property;
            if moves {
                released.push(waiting.within);
            }
            !moves
        });
        if let Some(motioning) = self.motions.remove(&Moves(leaf, property)) {
            released.push(motioning.within);
        }
        let any = !released.is_empty();
        for within in released {
            self.release(within);
        }
        any
    }

    /// Drops every motion waiting to take over `property` that would start no sooner than `delay`
    /// from now: one asked for later, to start at or before it, supersedes it.
    fn supersede(&mut self, leaf: Leaf, property: Property, delay: Duration) {
        if self.waiting.is_empty() {
            return;
        }
        let mut released = Vec::new();
        self.waiting.retain(|waiting| {
            let left = waiting
                .progress
                .timing
                .delay()
                .saturating_sub(waiting.progress.elapsed);
            let superseded =
                waiting.leaf == leaf && waiting.motion.property() == property && left >= delay;
            if superseded {
                released.push(waiting.within);
            }
            !superseded
        });
        for within in released {
            self.release(within);
        }
    }

    /// Drops everything running on elements that have gone, and everything waiting to.
    pub(crate) fn wither(&mut self, gone: &[Leaf]) {
        if !self.waiting.is_empty() {
            let mut released = Vec::new();
            self.waiting.retain(|waiting| {
                let went = gone.contains(&waiting.leaf);
                if went {
                    released.push(waiting.within);
                }
                !went
            });
            for within in released {
                self.release(within);
            }
        }
        if self.motions.is_empty() {
            return;
        }
        for leaf in gone {
            for property in Property::ALL {
                if let Some(motioning) = self.motions.remove(&Moves(*leaf, property)) {
                    self.release(motioning.within);
                }
            }
        }
    }

    pub(crate) fn channel(&mut self, tween: Tween, from: f32, to: f32, timing: Timing) {
        let within = timing.sequence();
        self.enroll(within);
        if let Some(replaced) = self.channels.insert(
            tween,
            Channel {
                from,
                to,
                progress: Progress::new(timing),
                within,
            },
        ) {
            // A name is never reused, so this cannot happen from an app -- but the count is the
            // group's only record and it has to survive anything that takes a member out.
            self.release(replaced.within);
        }
    }
}

/// Asks for a motion, and reports whether it applies to the element at all.
///
/// One with no delay starts here. One with a delay waits, touching nothing, and starts once the
/// delay has passed -- taking over then from whatever is moving the property, or from where it
/// stands -- so a run of delayed motions on one property is a chain, each taking over from the one
/// before, rather than the last of them freezing the others where they were asked.
///
/// What was asked last is where the property ends up. A motion still waiting that would start no
/// sooner than this one is dropped, silently, as a running one replaced is: a fade-in asked to
/// wait, and then a fade-out asked for now, leaves the element faded out rather than coming back
/// once the wait is up. Waiting motions that start sooner are the chain leading up to it, and stay.
pub(crate) fn animate(
    grove: &mut Grove,
    leaf: Leaf,
    motion: Motion,
    timing: Timing,
    tween: Tween,
) -> bool {
    if !applies(&grove.tree, leaf, &motion) {
        return false;
    }
    grove.aspen.supersede(leaf, motion.property(), timing.delay());
    let within = timing.sequence();
    grove.aspen.enroll(within);
    let progress = Progress::new(timing);
    if progress.waiting() {
        grove.aspen.waiting.push(Waiting {
            leaf,
            motion,
            progress,
            tween,
            within,
        });
        return true;
    }
    begin(grove, leaf, motion, progress, tween, within)
}

/// Whether `motion` is something `leaf` has to move, asked when it is asked for so a motion that
/// waits is refused as soon as one that starts at once would be.
fn applies(tree: &Tree, leaf: Leaf, motion: &Motion) -> bool {
    match motion {
        // A stroke has no box to write a placement to, and a box has no ends to write a trace to.
        Motion::Location(_) => tree.trace(leaf).is_none(),
        Motion::Trace(_) => tree.trace(leaf).is_some(),
        Motion::Color(_) | Motion::Palette(_) => tree.fill(leaf).is_some(),
        Motion::Polygon(_) => tree.shape(leaf).is_some(),
        Motion::Curve(_) => tree.course(leaf).is_some(),
        Motion::Opacity(_)
        | Motion::Shift(_)
        | Motion::Scroll(_)
        | Motion::Turn(_)
        | Motion::Scale(_)
        | Motion::Slide(_) => true,
    }
}

/// Starts a motion, replacing whatever was moving that property, and reports whether it applied.
///
/// The target is written to the element here rather than when the motion ends, so what the element
/// declares is already where it is going. What the motion carries is what the element no longer
/// holds: the placement or the role it left, or -- for a value written back over its own
/// declaration -- both of its ends.
///
/// `within` is already counted into its group, by the ask: a motion that waited was counted while
/// it waited, so the group was not over in the meantime.
fn begin(
    grove: &mut Grove,
    leaf: Leaf,
    motion: Motion,
    progress: Progress,
    tween: Tween,
    within: Option<Sequence>,
) -> bool {
    let scheme = grove.scheme;
    let Grove {
        tree,
        elements,
        aspen,
        coasting,
        ..
    } = grove;
    let (property, moving) = match motion {
        Motion::Location(to) => {
            let departed = match aspen.motions.contains_key(&Moves(leaf, Property::Location)) {
                // Where the element is now, which is a box between two placements rather than a
                // placement of its own.
                true => Departed::Snapshot(elements.placed(leaf)),
                false => Departed::Declared(tree.location(leaf).cloned().unwrap_or_default()),
            };
            // A stroke has no box to write a placement to, and refuses it. Refused here too, rather
            // than registering a motion nothing would read that still reported its arrival.
            if !tree.set_location(leaf, to) {
                aspen.release(within);
                return false;
            }
            (Property::Location, Moving::Location(departed))
        }
        Motion::Trace(to) => {
            let departed = match aspen.motions.contains_key(&Moves(leaf, Property::Location)) {
                // Where the two ends are now, which is a pair between two traces rather than a
                // trace of its own.
                true => Departed::Snapshot(elements.spanned(leaf).unwrap_or_default()),
                false => Departed::Declared(tree.trace(leaf).cloned().unwrap_or_default()),
            };
            // A box has no ends to write a trace to. The same refusal as above, the other way round.
            if !tree.set_trace(leaf, to) {
                aspen.release(within);
                return false;
            }
            (Property::Location, Moving::Trace(departed))
        }
        Motion::Opacity(to) => {
            // The blend is written back over the declaration every frame, so what the element
            // declares *is* where it currently is -- a retarget needs nothing else.
            let from = tree.opacity(leaf).0;
            (
                Property::Opacity,
                Moving::Opacity {
                    from,
                    to: to.clamp(0.0, 1.0),
                },
            )
        }
        // Two ways to say where a fill is going, one property and one applier. The value is
        // normalised the moment it arrives, so nothing past this point knows which was written.
        Motion::Color(to) => match filling(tree, aspen, &scheme, leaf, Fill::Literal(to)) {
            Some(moving) => (Property::Fill, moving),
            None => {
                aspen.release(within);
                return false;
            }
        },
        Motion::Palette(to) => match filling(tree, aspen, &scheme, leaf, Fill::Role(to)) {
            Some(moving) => (Property::Fill, moving),
            None => {
                aspen.release(within);
                return false;
            }
        },
        Motion::Polygon(to) => {
            // The blend is written back over the declaration every frame, so what the element
            // declares *is* the shape it currently is -- a retarget needs nothing else, exactly as
            // an opacity does not.
            let Some(from) = tree.shape(leaf) else {
                aspen.release(within);
                return false;
            };
            (Property::Shape, Moving::Shape { from, to })
        }
        Motion::Curve(to) => {
            // Written back every frame, as a shape is, so what the element declares is the course
            // it currently runs along.
            let Some(from) = tree.course(leaf).cloned() else {
                aspen.release(within);
                return false;
            };
            (Property::Course, Moving::Course { from, to })
        }
        Motion::Shift(to) => {
            // Written back every frame, so what the element declares is where it currently is.
            let from = tree.shift(leaf);
            (Property::Shift, Moving::Shift { from, to })
        }
        // Written back every frame too, so each starts from what the element holds.
        Motion::Turn(to) => {
            let from = tree.pose(leaf).turn;
            (Property::Turn, Moving::Turn { from, to })
        }
        Motion::Scale(to) => {
            let from = tree.pose(leaf).scale;
            (Property::Scale, Moving::Scale { from, to })
        }
        Motion::Slide(to) => {
            let from = tree.pose(leaf).slide;
            (Property::Slide, Moving::Slide { from, to })
        }
        Motion::Scroll(to) => {
            // Where the region is now, which is what the last frame's R4 settled it at. A retarget
            // needs nothing else: an offset is already a number, so there is no departed
            // declaration a snapshot could be a worse answer than.
            let from = tree.offset(leaf);
            // A motion is a write, and the region cannot be moving under two of them.
            coasting.stop(leaf);
            (Property::Scroll, Moving::Scroll { from, to })
        }
    };
    if let Some(replaced) = aspen.motions.insert(
        Moves(leaf, property),
        Motioning {
            moving,
            progress,
            tween,
            within,
        },
    ) {
        // One writer per property: a second motion replaces the first, and the first is out of
        // whatever group it was counted into whether or not the second joined the same one.
        aspen.release(replaced.within);
    }
    true
}

/// Ends whatever `tween` names before it has run out, on the end it was going to, and reports
/// whether anything was running.
///
/// A motion is left on its target: that is what the element was told to be when the motion started,
/// and the duration was only how long it was to take getting there. Ending it anywhere else is a
/// write to that property, which is already how a motion is cancelled (F8) -- nothing here
/// synthesizes a declaration out of a blend part way along, which is the same reason a retarget
/// carries a snapshot rather than writing one back.
///
/// `reported` is the difference between the two verbs. Reported, this is an arrival and reads
/// exactly as the tween's own last frame would have; silent, a chain waiting on the name never runs.
/// Either way the group counting it hears the only thing a group is about -- that one fewer thing is
/// running under it.
pub(crate) fn stop(grove: &mut Grove, tween: Tween, reported: bool) -> bool {
    // One still waiting is started now and then ended on its target like any other, so stopping a
    // motion that had not begun leaves the element where it would have ended -- which is all
    // stopping one ever means.
    if let Some(at) = grove
        .aspen
        .waiting
        .iter()
        .position(|waiting| waiting.tween == tween)
    {
        let waiting = grove.aspen.waiting.remove(at);
        begin(
            grove,
            waiting.leaf,
            waiting.motion,
            waiting.progress,
            waiting.tween,
            waiting.within,
        );
    }
    let Grove {
        aspen,
        tree,
        sought,
        drift,
        ..
    } = grove;
    if let Some(channel) = aspen.channels.remove(&tween) {
        aspen.release(channel.within);
        if reported {
            // Its end value and its finish together, which is what its own last frame would have
            // reported -- so there is no end value to infer from an absence either way it ended.
            drift.tweens.insert(tween, channel.to);
            drift.finished.insert(tween);
        }
        debug!(tween = tween.0, reported, "channel stopped");
        return true;
    }
    // A name is never handed out twice, so at most one motion answers to it. Walked rather than
    // indexed, because what is moving is a handful and a second map would have to be kept in step
    // with this one through every way a motion ends.
    let mut stopped = None;
    aspen.motions.retain(|Moves(leaf, _), motioning| {
        if motioning.tween != tween {
            return true;
        }
        stopped = Some((*leaf, motioning.moving.clone(), motioning.within));
        false
    });
    let Some((leaf, moving, within)) = stopped else {
        return false;
    };
    aspen.release(within);
    land(tree, sought, leaf, &moving);
    if reported {
        drift.tweens.insert(tween, 1.0);
        drift.finished.insert(tween);
        drift.landed.insert(leaf);
    }
    debug!(leaf = leaf.id(), tween = tween.0, reported, "tween stopped");
    true
}

/// Records that a running motion moved its element this frame, as the kind of write it is.
///
/// A placement is blended where it is resolved, so the element is placed again. A fill is blended
/// where it is drawn, so the element is drawn again and placed where it was. An opacity, a shape
/// and a shift are written back through the tree's own setters, which record themselves; and an
/// offset is answered by R4 every frame whatever was written, and moves whatever it moves from
/// there.
fn stirred(tree: &mut Tree, leaf: Leaf, moving: &Moving) {
    match moving {
        Moving::Location(_) | Moving::Trace(_) => tree.declared(leaf),
        Moving::Fill(_) => tree.restyled(leaf),
        Moving::Opacity { .. }
        | Moving::Shape { .. }
        | Moving::Course { .. }
        | Moving::Shift { .. }
        | Moving::Turn { .. }
        | Moving::Scale { .. }
        | Moving::Slide { .. }
        | Moving::Scroll { .. } => {}
    }
}

/// Puts an element where its motion was taking it, for both ways a motion ends on its target:
/// running out, and being stopped.
///
/// Nothing to write where the element's own declaration is the target -- a placement and a fill are
/// written when the motion starts, so arriving is a removal. It is still recorded, because what the
/// element was last resolved and drawn at is the blend, and the frame the motion goes has to resolve
/// or draw it at its declaration instead. What is blended back over its declaration holds where the
/// motion reached rather than where it was going, and an offset is not a declaration at all, so
/// those are written out here. A region's is written as though it had been written directly, which
/// is what makes the frame after a landing identical to the one it landed in.
fn land(tree: &mut Tree, sought: &mut Vec<(Leaf, ScrollTo)>, leaf: Leaf, moving: &Moving) {
    match moving {
        Moving::Location(_) | Moving::Trace(_) | Moving::Fill(_) => stirred(tree, leaf, moving),
        Moving::Opacity { to, .. } => tree.set_opacity(leaf, *to),
        Moving::Shape { to, .. } => {
            tree.set_shape(leaf, *to);
        }
        Moving::Course { to, .. } => {
            tree.set_course(leaf, to.clone());
        }
        Moving::Shift { to, .. } => tree.set_shift(leaf, *to),
        Moving::Turn { to, .. } => tree.set_pose(leaf, |pose| pose.turn = *to),
        Moving::Scale { to, .. } => tree.set_pose(leaf, |pose| pose.scale = *to),
        Moving::Slide { to, .. } => tree.set_pose(leaf, |pose| pose.slide = *to),
        Moving::Scroll { to, .. } => sought.push((leaf, *to)),
    }
}

/// Writes a fill target to the element and hands back what it left, or `None` if there is no fill
/// on it to move.
///
/// A retarget snapshots the color, because a blend of two fills is a color and not a fill. Otherwise
/// the endpoint is the fill the element declared, which resolves against the scheme every frame
/// exactly as the target does -- so a role at either end follows a repaint and a literal at either
/// end does not, which is the whole of what the two mean.
fn filling(
    tree: &mut Tree,
    aspen: &Aspen,
    scheme: &Scheme,
    leaf: Leaf,
    to: Fill,
) -> Option<Moving> {
    let declared = tree.fill(leaf)?;
    let departed = match aspen.motions.get(&Moves(leaf, Property::Fill)) {
        Some(motioning) => Departed::Snapshot(motioning.tint(scheme, declared)),
        None => Departed::Declared(declared),
    };
    tree.set_fill(leaf, to);
    Some(Moving::Fill(departed))
}

/// Step 5. Every live tween advances against the one clock.
///
/// The clock is the frame's, sampled once at step 1, so two tweens started together stay together
/// and a test that moves it by hand is exact.
pub(crate) fn run(grove: &mut Grove) {
    let _step = trace_span!("animate", tweens = grove.aspen.live()).entered();
    let delta = grove.clock.delta();
    channels(grove, delta);
    motions(grove, delta);
    waited(grove, delta);
    sequences(grove);
}

/// The motions waiting out their delays: advanced, and started once their delays have passed, in
/// the order they were asked for. Reported at no progress while they wait, as a motion that has not
/// begun to move has made none.
///
/// After the running motions have moved, so one taking over starts from where the motion it
/// replaces got to this frame -- and then moves itself, by however far past its delay this frame
/// took it, so a chain keeps time across the hand-over.
fn waited(grove: &mut Grove, delta: Duration) {
    if grove.aspen.waiting.is_empty() {
        return;
    }
    let Grove { aspen, drift, .. } = grove;
    let mut due = Vec::new();
    aspen.waiting.retain_mut(|waiting| {
        waiting.progress.advance(delta);
        if waiting.progress.waiting() {
            drift.tweens.insert(waiting.tween, 0.0);
            return true;
        }
        due.push(waiting.clone());
        false
    });
    for waiting in due {
        let moves = Moves(waiting.leaf, waiting.motion.property());
        if !begin(
            grove,
            waiting.leaf,
            waiting.motion,
            waiting.progress,
            waiting.tween,
            waiting.within,
        ) {
            debug!(
                leaf = waiting.leaf.id(),
                tween = waiting.tween.0,
                "waiting motion dropped"
            );
            continue;
        }
        let Grove {
            aspen,
            tree,
            drift,
            sought,
            ..
        } = grove;
        let Some(motioning) = aspen.motions.get(&moves) else {
            continue;
        };
        let at = motioning.progress.at();
        if !step(tree, drift, sought, waiting.leaf, motioning, at)
            && let Some(landed) = aspen.motions.remove(&moves)
        {
            aspen.release(landed.within);
        }
    }
}

/// Moves one element as its motion has reached `at`, landing it if that is the end. Whether it is
/// still running.
fn step(
    tree: &mut Tree,
    drift: &mut Drift,
    sought: &mut Vec<(Leaf, ScrollTo)>,
    leaf: Leaf,
    motioning: &Motioning,
    at: f32,
) -> bool {
    // A motion is held here rather than written to the tree until it lands, so nothing else would
    // record that the element is resolving to something new this frame. It is: the blend moved,
    // and on the frame it ends the blend gives way to the declaration underneath it.
    stirred(tree, leaf, &motioning.moving);
    // How far it has come, for the app holding its name. The eased progress and not the fraction
    // of the duration, because what a motion is a fraction of the way through is what it looks
    // like, and the two differ under every shape but `Linear`.
    drift.tweens.insert(motioning.tween, at);
    if let Moving::Opacity { from, to } = motioning.moving {
        tree.set_opacity(leaf, blend(from, to, at));
    }
    if let Moving::Shape { from, to } = motioning.moving {
        tree.set_shape(leaf, from.blend(to, at));
    }
    if let Moving::Course { from, to } = &motioning.moving {
        tree.set_course(leaf, from.blend(to, at));
    }
    if let Moving::Shift { from, to } = motioning.moving {
        let by = Position::new(blend(from.x, to.x, at), blend(from.y, to.y, at));
        tree.set_shift(leaf, by);
    }
    match motioning.moving {
        Moving::Turn { from, to } => tree.set_pose(leaf, |pose| pose.turn = blend(from, to, at)),
        Moving::Scale { from, to } => tree.set_pose(leaf, |pose| pose.scale = blend(from, to, at)),
        Moving::Slide { from, to } => {
            let by = Position::new(blend(from.x, to.x, at), blend(from.y, to.y, at));
            tree.set_pose(leaf, |pose| pose.slide = by);
        }
        _ => {}
    }
    if !motioning.progress.done() {
        return true;
    }
    // What the element declares is already the target, so ending is a removal: the blend at the
    // end equals the plain reading of the declaration. What is not declared on the element is
    // written out here, so the frame after a landing is identical to the one it landed in.
    land(tree, sought, leaf, &motioning.moving);
    // Two reports for one arrival, and they answer different questions: the element settled, and
    // this motion is the one that ended.
    drift.landed.insert(leaf);
    drift.finished.insert(motioning.tween);
    debug!(leaf = leaf.id(), tween = motioning.tween.0, "tween landed");
    false
}

/// The channels: a value each, reported outward and written nowhere.
fn channels(grove: &mut Grove, delta: Duration) {
    let Grove { aspen, drift, .. } = grove;
    let mut ended = Vec::new();
    aspen.channels.retain(|tween, channel| {
        let at = channel.progress.advance(delta);
        drift
            .tweens
            .insert(*tween, blend(channel.from, channel.to, at));
        if !channel.progress.done() {
            return true;
        }
        // The frame it ends reports its end value and its finish together, so an app reading one
        // never has to infer the other from an absence.
        drift.finished.insert(*tween);
        debug!(tween = tween.0, "tween finished");
        ended.push(channel.within);
        false
    });
    for within in ended {
        aspen.release(within);
    }
}

/// The motions: advanced here, and applied by whichever phase owns what they are moving.
fn motions(grove: &mut Grove, delta: Duration) {
    let Grove {
        aspen,
        tree,
        drift,
        sought,
        ..
    } = grove;
    let mut ended = Vec::new();
    aspen.motions.retain(|Moves(leaf, _), motioning| {
        let at = motioning.progress.advance(delta);
        if step(tree, drift, sought, *leaf, motioning, at) {
            return true;
        }
        ended.push(motioning.within);
        false
    });
    for within in ended {
        aspen.release(within);
    }
}

/// The groups that emptied, however their last member ended.
///
/// Drained once, here, rather than reported where each member ended: a group is over when nothing
/// is running under it, and that can be settled by a landing, by a direct write cancelling the last
/// one, or by the element carrying it being taken down. One place to report it is what keeps those
/// three the same fact.
fn sequences(grove: &mut Grove) {
    let Grove { aspen, drift, .. } = grove;
    for sequence in aspen.finished.drain(..) {
        drift.sequences.insert(sequence);
        debug!(sequence = sequence.0, "sequence finished");
    }
}

/// One number a fraction of the way to another.
///
/// Exact at both ends rather than merely close. A motion lands *on* its target, and an arithmetic
/// form that arrived a rounding error short of one would put every landing a fraction out and leave
/// every arrival needing a correction after it. The two comparisons are against the values
/// [`Ease`] returns exactly at the ends of a motion, and against nothing else -- a shape that
/// overshoots is left to overshoot.
pub(crate) fn blend(from: f32, to: f32, at: f32) -> f32 {
    if at == 0.0 {
        return from;
    }
    if at == 1.0 {
        return to;
    }
    from + (to - from) * at
}
