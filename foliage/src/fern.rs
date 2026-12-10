//! Fern -- the frame.
//!
//! The one sequence every other subsystem is ordered by. There is a single [`run`], called by the
//! platform's loop and by the headless suite, so both answer with the same code.

use tracing::{debug, trace_span, warn};

use crate::aspen::{self, Motion, Property};
use crate::asset::{Arrival, Destination};
use crate::elm;
use crate::frond::{self, Sprouts};
use crate::grove::Grove;
use crate::interaction;
use crate::interaction::focus::{self, Intent};
use crate::layout::Layout;
use crate::leaf::Leaf;
use crate::line::Stroke;
use crate::op::{Bud, Op};
use crate::place::Caller;
use crate::pollen::Pollen;
use crate::queue::Queued;
use crate::root::Rooted;
use crate::rowan;
use crate::sprig;
use crate::text_input;
use crate::view::ScrollTo;

/// One frame, steps 1 through 8. Drawing belongs to the caller.
///
/// ```text
/// 1  intake    window and input events -> input state. The clock is sampled once, here
/// 2  dispatch  hit-test against what was drawn last frame -> Pollen
/// 3  root      the app reads settled state and Pollen, and queues ops
/// 4  drain     the single apply -- every queued op, FIFO by arrival, whatever its origin
/// 5  animate   tweens advance
/// 6  resolve   grid -> location -> section -> extent -> scroll -> clip -> rank
/// 7  settle    the inherited products, the box stack, focus
/// 8  extract   changed state -> render instances
/// 9  draw
/// ```
pub(crate) fn run(grove: &mut Grove, app: Option<&mut (dyn Rooted + '_)>) {
    grove.frames += 1;
    let _frame = trace_span!("frame", n = grove.frames).entered();
    grove.again = false;
    grove.again_in = None;
    grove.roused = false;
    intake(grove);
    interaction::dispatch(grove);
    // What this frame's gestures meant to the leaves that are divided. After dispatch, because that
    // is where they are reported; before the app, because what it queues is written afterwards and
    // has the last word.
    frond::gestured(grove);
    root(grove, app);
    drain(grove);
    aspen::run(grove);
    rowan::run(grove);
    // The stack this frame settled, under a cursor that may not have moved.
    interaction::hover(grove);
    // What settled, for the side of the boundary that cannot ask. After resolution and before
    // extraction: what is published is what the frame ended at.
    sprig::publish(grove);
    elm::run(grove);
}

/// Step 1. Window and input events become input state, and the clock is fixed for the frame.
fn intake(grove: &mut Grove) {
    let _step = trace_span!("intake").entered();
    grove.clock.sample();
    // This frame answers every rouse made before it. Before anything a rouse could have announced
    // is taken, so what arrived is found by this frame and what arrives after is owed the next.
    grove.wake.answer();
    // What the hand did since the last frame, handed over whole. Last frame's are dropped here
    // whether or not anything arrived, so an app never reads the same event twice.
    grove.pointer = core::mem::take(&mut grove.incoming.raw);
    // Keys the soft keyboard took while it held the page's own focus. They enter the stream exactly
    // where a translated window event enters it, because that is what they are -- the platform's,
    // reaching the engine by the one road it has for keys.
    for captured in grove.keyboard.captured() {
        grove.incoming.take(captured);
    }
    if let Some(viewport) = grove.pending_resize.take() {
        grove.viewport = viewport;
        grove.drift.resized = Some(viewport);
        debug!(width = viewport.width, height = viewport.height, "resized");
        breakpoints(grove);
    }
}

/// The responsive state the whole tree is read against, re-derived from the viewport.
fn breakpoints(grove: &mut Grove) {
    let layout = Layout::of(grove.viewport);
    let short = grove.short.next(grove.viewport);
    // The viewport, the breakpoint and the short-side reading are read by every placement in the
    // tree, so a change to any of them is every element written. A breakpoint or a short-side
    // reading that moved is also what chooses each placement and each size, so it is every measure
    // taken again too; the viewport alone is not.
    match layout != grove.layout || short != grove.short {
        true => grove.tree.invalidate(),
        false => grove.tree.relay(),
    }
    if layout != grove.layout {
        debug!(from = ?grove.layout, to = ?layout, "breakpoint");
        grove.layout = layout;
    }
    if short != grove.short {
        debug!(from = ?grove.short, to = ?short, "short");
        grove.short = short;
    }
}

/// Step 3. The app reads settled state and this frame's [`Pollen`], and queues ops.
///
/// A [`Sprig`](crate::Sprig) listening is handed the same value at the same point, so what a worker
/// hears and what the app hears are one report rather than two that could differ.
fn root(grove: &mut Grove, app: Option<&mut (dyn Rooted + '_)>) {
    let _step = trace_span!("root").entered();
    let reported = grove.drift.pending();
    let pollen = Pollen::seal(core::mem::take(&mut grove.drift));
    if reported {
        grove.sprig.deliver(&pollen);
    }
    if let Some(app) = app {
        app.frame(grove, pollen);
    }
}

/// Step 4. The single apply: every queued op, in arrival order, whatever its origin.
///
/// An op naming something that has withered is dropped silently, and reported to the trace.
fn drain(grove: &mut Grove) {
    let Queued { ops, buds } = grove.queue.take();
    let _step = trace_span!("drain", ops = ops.len()).entered();
    // In the order the ops that grow them were queued, so each such op takes the next.
    let mut buds = buds.into_iter();
    let mut ops = ops.into_iter().peekable();
    // Where focus is asked to go, answered once everything else this frame wrote has been.
    let mut focusing = Vec::new();
    while let Some(op) = ops.next() {
        match op {
            Op::Plant { leaf, growth } => {
                let Some(mut bud) = buds.next() else {
                    dropped("plant", leaf, "nothing queued to grow");
                    continue;
                };
                refuse_sown_cycle(grove, leaf, &bud);
                // Taken before the bud is spent, because a frond's leaflets are grown under the leaf
                // this is about to grow and so cannot be grown until it exists.
                let sprout = bud.sprout.take();
                if grove.tree.grow(leaf, growth, None, bud) {
                    sprouted(grove, leaf, sprout);
                    debug!(leaf = leaf.id(), "planted");
                } else {
                    dropped("plant", leaf, "name is already grown");
                }
            }
            Op::Branch {
                leaf,
                growth,
                under,
            } => {
                let Some(mut bud) = buds.next() else {
                    dropped("branch", leaf, "nothing queued to grow");
                    continue;
                };
                refuse_sown_cycle(grove, leaf, &bud);
                let sprout = bud.sprout.take();
                if !grove.tree.is_live(under) {
                    dropped("branch", leaf, "trunk is not live");
                } else if grove.tree.grow(leaf, growth, Some(under), bud) {
                    sprouted(grove, leaf, sprout);
                    debug!(leaf = leaf.id(), under = under.id(), "branched");
                } else {
                    dropped("branch", leaf, "name is already grown");
                }
            }
            Op::Prune(leaf) => {
                // Every prune queued after this one with nothing between them goes with it, so what
                // they hang off is written once for all of them rather than once for each.
                let mut leaves = vec![leaf];
                while let Some(Op::Prune(next)) = ops.peek() {
                    leaves.push(*next);
                    ops.next();
                }
                leaves.retain(|leaf| {
                    let live = grove.tree.is_live(*leaf);
                    if !live {
                        dropped("prune", *leaf, "not live");
                    }
                    live
                });
                if leaves.is_empty() {
                    continue;
                }
                let gone = grove.tree.wither(&leaves);
                debug!(leaves = leaves.len(), withered = gone.len(), "pruned");
                grove.aspen.wither(&gone);
                grove.coasting.wither(&gone);
                grove.drift.withered.extend(gone);
            }
            Op::Place { leaf, location } => {
                if !grove.tree.is_live(leaf) {
                    dropped("at", leaf, "not live");
                    continue;
                }
                cancel(grove, "at", leaf, Property::Location);
                if grove.tree.set_location(leaf, location) {
                    debug!(leaf = leaf.id(), "placed");
                } else {
                    dropped("at", leaf, "is placed by its ends; use `between`");
                }
            }
            Op::Between { leaf, ends } => {
                if !grove.tree.is_live(leaf) {
                    dropped("between", leaf, "not live");
                    continue;
                }
                // What `trace` cancels, for the same reason: this is a trace written.
                cancel(grove, "between", leaf, Property::Location);
                if grove.tree.set_ends(leaf, ends) {
                    debug!(leaf = leaf.id(), "traced");
                } else {
                    dropped("between", leaf, "is placed by a box; use `at`");
                }
            }
            Op::Weight { leaf, weight } => {
                if !grove.tree.is_live(leaf) {
                    dropped("weight", leaf, "not live");
                    continue;
                }
                // A line's weight is placement and a curve's is drawing, so one of the two writes it
                // and the other has nothing to say.
                let stroke = Stroke::new(weight);
                let weighted = grove.tree.set_stroke(leaf, stroke)
                    || grove.tree.set_curve_weight(leaf, stroke);
                if weighted {
                    debug!(leaf = leaf.id(), weight, "weighted");
                } else {
                    dropped("weight", leaf, "is not a stroke");
                }
            }
            Op::Trace { leaf, trace } => {
                if !grove.tree.is_live(leaf) {
                    dropped("trace", leaf, "not live");
                    continue;
                }
                // The same property `at` writes: a stroke's ends and a box are two ways of saying
                // where an element is, so a motion moving one is cancelled by a write to the other.
                cancel(grove, "trace", leaf, Property::Location);
                if grove.tree.set_trace(leaf, trace) {
                    debug!(leaf = leaf.id(), "traced");
                } else {
                    dropped("trace", leaf, "is placed by a box; use `at`");
                }
            }
            Op::Divide { leaf, grid } => {
                if !grove.tree.is_live(leaf) {
                    dropped("grid", leaf, "not live");
                    continue;
                }
                grove.tree.set_grid(leaf, grid);
                debug!(leaf = leaf.id(), "divided");
            }
            Op::Anchor { leaf, to, at } => {
                if !grove.tree.is_live(leaf) {
                    dropped("anchor", leaf, "not live");
                    continue;
                }
                if !grove.tree.is_live(to) {
                    dropped("anchor", leaf, "target is not live");
                    continue;
                }
                refuse_cycle(grove, leaf, to, at, None);
                grove.tree.set_anchor(leaf, to, at);
                debug!(leaf = leaf.id(), to = to.id(), "anchored");
            }
            Op::Elevate { leaf, elevation } => {
                if !grove.tree.is_live(leaf) {
                    dropped("elevate", leaf, "not live");
                    continue;
                }
                grove.tree.set_elevation(leaf, elevation);
                debug!(leaf = leaf.id(), "elevated");
            }
            Op::Recolor { leaf, fill } => {
                if !grove.tree.is_live(leaf) {
                    dropped("color", leaf, "not live");
                    continue;
                }
                // A field is addressed as one element and draws nothing itself, so a fill
                // written to it is its value's: it goes to the run that holds the value, as
                // `text` does. Anything else is filled in its own right.
                let leaf = valued(grove, leaf);
                cancel(grove, "color", leaf, Property::Fill);
                if grove.tree.set_fill(leaf, fill) {
                    debug!(leaf = leaf.id(), "recolored");
                } else {
                    dropped("color", leaf, "draws nothing to fill");
                }
            }
            Op::Letter { leaf, value } => {
                if !grove.tree.is_live(leaf) {
                    dropped("text", leaf, "not live");
                    continue;
                }
                // A field is addressed as one element and made of six, so a write reaching one
                // goes to the run that holds its value and takes the caret to the end of what it
                // wrote. Anything else is the run itself.
                match grove.tree.parts(leaf) {
                    Some(parts) => {
                        text_input::lettered(grove, leaf, parts, value);
                        debug!(leaf = leaf.id(), "lettered");
                    }
                    None if grove.tree.set_lettering(leaf, value) => {
                        debug!(leaf = leaf.id(), "lettered");
                    }
                    None => dropped("text", leaf, "says nothing to rewrite"),
                }
            }
            Op::Retype { leaf, font, size } => {
                if !grove.tree.is_live(leaf) {
                    dropped("retype", leaf, "not live");
                    continue;
                }
                // A field is one element made of several, each set in its face and size: all of
                // them follow, so its caret stays a character wide in the value it moves through.
                let parts = grove.tree.parts(leaf).map(|parts| {
                    [
                        parts.run,
                        parts.hint,
                        parts.caret,
                        parts.head,
                        parts.body,
                        parts.tail,
                    ]
                });
                for leaf in core::iter::once(leaf).chain(parts.into_iter().flatten()) {
                    let mut typeface = grove.tree.typeface(leaf).unwrap_or_default();
                    if let Some(font) = font {
                        typeface.font = font;
                    }
                    if let Some(size) = size {
                        typeface.size = size;
                    }
                    grove.tree.set_typeface(leaf, typeface);
                }
                debug!(leaf = leaf.id(), "retyped");
            }
            Op::Arrived { destination, bytes } => {
                // What an element draws is what the asset now is, and nothing was written to the
                // element to say so. Every one of them is stated again on this frame -- and a face
                // is what runs are measured in, so one arriving is every run placed again, in the
                // face that landed rather than the one it was shaped in while it had not.
                match destination {
                    Destination::Face(font) => {
                        grove.shaping.forget(font);
                        grove.tree.invalidate();
                    }
                    Destination::Mark(..) | Destination::Picture(_) => grove.tree.repaint(),
                }
                let arrival = Arrival::from(destination);
                // One shape for three destinations: what was read is put where the name that was
                // handed out points, and whether it could be is the whole of what is reported.
                let filled = bytes.and_then(|bytes| match destination {
                    Destination::Face(font) => grove.fonts.fill(font, &bytes),
                    Destination::Mark(field, side, range) => {
                        grove.fields.fill(field, &bytes, side, range)
                    }
                    Destination::Picture(plate) => grove.plates.decoded(plate, &bytes),
                });
                match filled {
                    Ok(()) => {
                        grove.drift.loaded.insert(arrival);
                        debug!(arrival = ?arrival, "loaded");
                    }
                    Err(reason) => {
                        grove.drift.missing.insert(arrival);
                        warn!(arrival = ?arrival, reason, "asset missing");
                    }
                }
            }
            Op::Keyed { target, stroke } => {
                let Some(leaf) = target else {
                    grove.drift.root_keys.push(stroke);
                    debug!(key = ?stroke.key, "keyed with no focus");
                    continue;
                };
                if !grove.tree.is_live(leaf) {
                    dropped("key", leaf, "not live");
                    continue;
                }
                // Reported to whoever holds focus whatever that element is, and then given to the
                // element for whatever it makes of it. An app hears the key it was sent either way:
                // what a seed does with one is not a claim on it.
                grove.drift.keys.entry(leaf).or_default().push(stroke);
                debug!(leaf = leaf.id(), key = ?stroke.key, "keyed");
                text_input::typed(grove, leaf, stroke);
            }
            Op::Select { leaf, range } => {
                if !grove.tree.is_live(leaf) {
                    dropped("select", leaf, "not live");
                    continue;
                }
                text_input::select(grove, leaf, range);
            }
            Op::ReadOnly { leaf, read_only } => {
                if !grove.tree.is_live(leaf) {
                    dropped("read_only", leaf, "not live");
                    continue;
                }
                text_input::read_only(grove, leaf, read_only);
            }
            Op::Masked { leaf, masked } => {
                if !grove.tree.is_live(leaf) {
                    dropped("masked", leaf, "not live");
                    continue;
                }
                text_input::masked(grove, leaf, masked);
            }
            Op::Hint { leaf, value } => {
                if !grove.tree.is_live(leaf) {
                    dropped("hint", leaf, "not live");
                    continue;
                }
                text_input::hint(grove, leaf, value);
            }
            Op::Tint { leaf, tints } => {
                if !grove.tree.is_live(leaf) {
                    dropped("tint", leaf, "not live");
                    continue;
                }
                if grove.tree.set_tints(leaf, tints) {
                    debug!(leaf = leaf.id(), "tinted");
                } else {
                    dropped("tint", leaf, "says nothing to tint");
                }
            }
            Op::Reshape { leaf, shape } => {
                if !grove.tree.is_live(leaf) {
                    dropped("reshape", leaf, "not live");
                    continue;
                }
                cancel(grove, "reshape", leaf, Property::Shape);
                if grove.tree.set_shape(leaf, shape) {
                    debug!(leaf = leaf.id(), "reshaped");
                } else {
                    dropped("reshape", leaf, "has no shape to reshape");
                }
            }
            Op::Course { leaf, course } => {
                if !grove.tree.is_live(leaf) {
                    dropped("course", leaf, "not live");
                    continue;
                }
                cancel(grove, "course", leaf, Property::Course);
                course.warn_if_long();
                if grove.tree.set_course(leaf, course) {
                    debug!(leaf = leaf.id(), "coursed");
                } else {
                    dropped("course", leaf, "is not a curve");
                }
            }
            Op::Mark { leaf, field } => {
                if !grove.tree.is_live(leaf) {
                    dropped("mark", leaf, "not live");
                    continue;
                }
                if grove.tree.set_mark(leaf, field) {
                    debug!(leaf = leaf.id(), mark = field.0, "marked");
                } else {
                    dropped("mark", leaf, "is not an icon");
                }
            }
            Op::Depict { leaf, plate } => {
                if !grove.tree.is_live(leaf) {
                    dropped("depict", leaf, "not live");
                    continue;
                }
                if grove.tree.set_plate(leaf, plate) {
                    debug!(leaf = leaf.id(), plate = plate.0, "depicted");
                } else {
                    dropped("depict", leaf, "is not an image");
                }
            }
            Op::Fit { leaf, fit } => {
                if !grove.tree.is_live(leaf) {
                    dropped("fit", leaf, "not live");
                    continue;
                }
                if grove.tree.set_fit(leaf, fit) {
                    debug!(leaf = leaf.id(), ?fit, "fitted");
                } else {
                    dropped("fit", leaf, "is not an image");
                }
            }
            // Names no element, like a repaint: a picture belongs to the program rather than to any
            // of the elements drawing it, and every one of them follows when it arrives.
            Op::Load {
                plate,
                pixels,
                size,
            } => {
                grove.plates.load(plate, pixels, size);
                // Names no element, so nothing was written to any of the ones drawing it.
                grove.tree.repaint();
                debug!(plate = plate.0, "loaded");
            }
            Op::Round { leaf, rounding } => {
                if !grove.tree.is_live(leaf) {
                    dropped("round", leaf, "not live");
                    continue;
                }
                if grove.tree.set_rounding(leaf, rounding) {
                    debug!(leaf = leaf.id(), "rounded");
                } else {
                    dropped("round", leaf, "draws nothing to round");
                }
            }
            Op::Outline { leaf, outline } => {
                if !grove.tree.is_live(leaf) {
                    dropped("outline", leaf, "not live");
                    continue;
                }
                if grove.tree.set_outline(leaf, outline) {
                    debug!(leaf = leaf.id(), "outlined");
                } else {
                    dropped("outline", leaf, "is not a panel");
                }
            }
            Op::Scroll { leaf, to } => {
                if !grove.tree.is_live(leaf) {
                    dropped("scroll", leaf, "not live");
                    continue;
                }
                if !reaches(grove, "scroll", leaf, &to) {
                    continue;
                }
                // A direct write to where the region sits: it cancels a motion moving the same
                // region, and ends the coast the reader's last release left running.
                cancel(grove, "scroll", leaf, Property::Scroll);
                grove.coasting.stop(leaf);
                // Answered in R4, against the extent this frame's R3 measures rather than the one
                // the last frame left.
                grove.sought.push((leaf, to));
                debug!(leaf = leaf.id(), "scrolling");
            }
            Op::Scrolls { leaf, scroll } => {
                if !grove.tree.is_live(leaf) {
                    dropped("scrolls", leaf, "not live");
                    continue;
                }
                // Nothing is left to move, so nothing moving it goes on.
                if scroll.is_none() {
                    cancel(grove, "scrolls", leaf, Property::Scroll);
                    grove.coasting.stop(leaf);
                }
                if grove.tree.set_scrolls(leaf, scroll) {
                    debug!(leaf = leaf.id(), scrolls = scroll.is_some(), "scrolls");
                }
            }
            Op::Pin { leaf, pinned } => {
                if !grove.tree.is_live(leaf) {
                    dropped("pinned", leaf, "not live");
                    continue;
                }
                if grove.tree.set_pinned(leaf, pinned) {
                    debug!(leaf = leaf.id(), pinned, "pinned");
                }
            }
            Op::Float { leaf, escape } => {
                if !grove.tree.is_live(leaf) {
                    dropped("floats", leaf, "not live");
                    continue;
                }
                if grove.tree.set_floats(leaf, escape) {
                    debug!(leaf = leaf.id(), ?escape, "floated");
                }
            }
            Op::Disable { leaf, disabled } => {
                if !grove.tree.is_live(leaf) {
                    dropped(
                        if disabled { "disable" } else { "enable" },
                        leaf,
                        "not live",
                    );
                    continue;
                }
                grove.tree.set_disabled(leaf, disabled);
                debug!(leaf = leaf.id(), disabled, "disabled");
            }
            Op::Reveal { leaf, visible } => {
                if !grove.tree.is_live(leaf) {
                    dropped("visible", leaf, "not live");
                    continue;
                }
                grove.tree.set_visible(leaf, visible);
                debug!(leaf = leaf.id(), visible, "revealed");
            }
            Op::Together { leaf, together } => {
                if !grove.tree.is_live(leaf) {
                    dropped("together", leaf, "not live");
                    continue;
                }
                grove.tree.set_together(leaf, together);
                debug!(leaf = leaf.id(), together, "together");
            }
            Op::Fade { leaf, opacity } => {
                if !grove.tree.is_live(leaf) {
                    dropped("opacity", leaf, "not live");
                    continue;
                }
                cancel(grove, "opacity", leaf, Property::Opacity);
                grove.tree.set_opacity(leaf, opacity);
                debug!(leaf = leaf.id(), opacity, "faded");
            }
            Op::Turn { leaf, radians } => {
                if !grove.tree.is_live(leaf) {
                    dropped("turn", leaf, "not live");
                    continue;
                }
                cancel(grove, "turn", leaf, Property::Turn);
                grove.tree.set_pose(leaf, |pose| pose.turn = radians);
                debug!(leaf = leaf.id(), radians, "turned");
            }
            Op::Scale { leaf, scale } => {
                if !grove.tree.is_live(leaf) {
                    dropped("scale", leaf, "not live");
                    continue;
                }
                cancel(grove, "scale", leaf, Property::Scale);
                grove.tree.set_pose(leaf, |pose| pose.scale = scale);
                debug!(leaf = leaf.id(), scale, "scaled");
            }
            Op::Slide { leaf, by } => {
                if !grove.tree.is_live(leaf) {
                    dropped("slide", leaf, "not live");
                    continue;
                }
                cancel(grove, "slide", leaf, Property::Slide);
                grove.tree.set_pose(leaf, |pose| pose.slide = by);
                debug!(leaf = leaf.id(), x = by.x, y = by.y, "slid");
            }
            Op::Shift { leaf, by } => {
                if !grove.tree.is_live(leaf) {
                    dropped("shift", leaf, "not live");
                    continue;
                }
                cancel(grove, "shift", leaf, Property::Shift);
                grove.tree.set_shift(leaf, by);
                debug!(leaf = leaf.id(), x = by.x, y = by.y, "shifted");
            }
            Op::Animate {
                leaf,
                motion,
                timing,
                tween,
            } => {
                if !grove.tree.is_live(leaf) {
                    dropped("animate", leaf, "not live");
                    continue;
                }
                // The one motion whose target is a statement about the element it names rather than
                // a value, so it is checked the same way the verb writing it directly is.
                if let Motion::Scroll(to) = &motion {
                    if !reaches(grove, "animate", leaf, to) {
                        continue;
                    }
                }
                // A fill moved on a field is its value's, on the terms `color` writes one.
                let leaf = match motion {
                    Motion::Color(_) | Motion::Palette(_) => valued(grove, leaf),
                    _ => leaf,
                };
                if aspen::animate(grove, leaf, motion, timing, tween) {
                    debug!(leaf = leaf.id(), tween = tween.0, "animating");
                } else {
                    dropped("animate", leaf, "has no such property to move");
                }
            }
            Op::Channel {
                tween,
                from,
                to,
                timing,
            } => {
                grove.aspen.channel(tween, from, to, timing);
                debug!("tweening");
            }
            Op::Stop { tween, reported } => {
                if !aspen::stop(grove, tween, reported) {
                    debug!(
                        verb = if reported { "finish" } else { "stop" },
                        tween = tween.0,
                        reason = "nothing running",
                        "op dropped"
                    );
                }
            }
            // Answered after every other write, in the order they were asked among themselves.
            // Whether a target can take focus is a walk of what has been declared, so asking
            // before the write that shows it would otherwise be asking a question about a state
            // the same frame is about to change -- and an app that shows a drawer and focuses into
            // it in one frame should not have to know which it wrote first.
            Op::Focus(intent) => focusing.push(intent),
            Op::Escape => {
                focusing.push(Intent::Away);
                grove.drift.escaped = true;
            }
            Op::Repaint(scheme) => {
                let moved = grove.scheme.moved(&scheme);
                grove.scheme = *scheme;
                grove.drift.repainted = true;
                // Every role is resolved against the scheme at extraction, so a scheme that moved is
                // every element's fill written -- and nothing else.
                grove.tree.repaint();
                debug!(tones = moved, "repainted");
            }
            Op::Copy(text) => grove.clipboard.write(text),
            Op::Paste { into } => {
                let (queue, wake) = (grove.queue.clone(), grove.wake.clone());
                grove.clipboard.read(&queue, &wake, into);
            }
            // Whoever asked is whoever is told. A field is written into and reported as `edited`,
            // because a paste is what the person at the keyboard did to the value; anything else
            // was the app asking for itself.
            Op::Pasted { into, text } => {
                debug!(characters = text.chars().count(), "pasted");
                let Some(leaf) = into else {
                    grove.drift.pasted = Some(text);
                    continue;
                };
                if !grove.tree.is_live(leaf) {
                    dropped("paste", leaf, "not live");
                    continue;
                }
                text_input::pasted(grove, leaf, &text);
            }
            Op::Navigate(url) => grove.links.navigate(&url),
            Op::Download(url) => grove.links.download(&url),
            // A standing read, answered at the end of this frame and of every frame after it.
            Op::Watch { leaf, vein } => {
                if !grove.tree.is_live(leaf) {
                    dropped("watch", leaf, "not live");
                    continue;
                }
                if grove.watched.watch(leaf, vein) {
                    debug!(leaf = leaf.id(), vein = ?vein, "watched");
                }
            }
            Op::Unwatch { leaf, vein } => {
                if grove.watched.unwatch(leaf, vein) {
                    // The reading goes with the watch, so what is read is never a value nothing is
                    // keeping current.
                    grove.sprig.forget(leaf, vein);
                    debug!(leaf = leaf.id(), vein = ?vein, "unwatched");
                }
            }
        }
    }
    // Every write is applied, so whether a target can take focus is asked of the frame as it will
    // stand -- and focus is final before anything downstream of it resolves.
    for intent in focusing {
        focus::moved(grove, intent);
    }
    // Anything the drain hid, disabled or pruned may have been holding focus, and none of those
    // writes is obliged to think about it.
    focus::sweep(grove);
    // Focus and every queued write are final, so a divided leaf puts its leaflets in step with
    // state that cannot change again this frame -- as ordinary writes, resolved by ordinary passes.
    frond::settled(grove);
}

/// Grows a [`Frond`](crate::frond)'s leaflets, for a leaf that is divided.
///
/// Here rather than in [`Tree::grow`](crate::tree::Tree::grow) because the leaflets are elements in
/// their own right: they are grown by the same call, in the same drain, with names from the same
/// allocator, and nothing downstream can tell them from anything else grown this frame.
///
/// What they are is [`Sprouts`]'s, not this pass's.
fn sprouted(grove: &mut Grove, leaf: Leaf, sprout: Option<Box<dyn Sprouts>>) {
    if let Some(sprout) = sprout {
        sprout.sprout(grove, leaf);
    }
}

/// The spawn-time half of the same refusal, for an element described with
/// [`anchored`](crate::Place::anchored).
fn refuse_sown_cycle(grove: &Grove, leaf: Leaf, bud: &Bud) {
    if let Some(anchored) = &bud.placement.anchor {
        refuse_cycle(grove, leaf, anchored.to, anchored.at, Some(bud.at));
    }
}

/// Refuses an anchor that would close a cycle, naming both ends and the write that made it.
///
/// A ↔ B is a contradiction rather than a scheduling problem, so running more passes would defer it
/// rather than resolve it. Refusing it here leaves the tree acyclic at all times, which is what
/// lets resolution order by dependency without any cycle handling of its own. Hiding the element
/// instead would be absence with extra steps: a placement that cannot resolve has no box, so there
/// is no state to fall back to, and it would swallow a mistake that has no correct recovery.
///
/// `planted` names where the element being anchored was written, for the case where it does not
/// exist yet to be asked.
fn refuse_cycle(grove: &Grove, leaf: Leaf, to: Leaf, at: Caller, planted: Option<Caller>) {
    if !grove.tree.reaches(to, leaf) {
        return;
    }
    let written = |leaf: Leaf, known: Option<Caller>| match known.or(grove.tree.spawned_at(leaf)) {
        Some(caller) => caller.to_string(),
        None => "an unknown callsite".to_string(),
    };
    panic!(
        "anchor cycle: leaf {leaf} cannot anchor to leaf {to}, which already reaches back to it\n  \
         leaf {leaf} was planted at {}\n  \
         leaf {to} was planted at {}\n  \
         the anchor was written at {at}",
        written(leaf, planted),
        written(to, None),
        leaf = leaf.id(),
        to = to.id(),
    );
}

/// Whether a destination has anywhere to move `leaf`, naming the reason where it has not.
///
/// One check for both ways a destination is written -- the verb and the motion -- because both are
/// the same statement about the same region, and a refusal belongs where the write was made rather
/// than three passes later where the answer would simply be missing.
fn reaches(grove: &Grove, verb: &'static str, leaf: Leaf, to: &ScrollTo) -> bool {
    let Some(scroll) = grove.tree.scrolls(leaf) else {
        dropped(verb, leaf, "does not scroll");
        return false;
    };
    if to.over(scroll).is_none() {
        dropped(verb, leaf, "no axis to move; name one with `on`");
        return false;
    }
    match to.names() {
        Some(shown) if !grove.tree.grown_under(shown, leaf) => {
            dropped(verb, leaf, "shows an element not grown under it");
            false
        }
        _ => true,
    }
}

/// The element a fill addressed to `leaf` is written to: the run holding its value, for a field,
/// and `leaf` itself for anything else.
fn valued(grove: &Grove, leaf: Leaf) -> Leaf {
    grove.tree.parts(leaf).map_or(leaf, |parts| parts.run)
}

/// F8. A direct write cancels any motion on the property it writes.
///
/// The drain runs before `animate`, so by the time a tween would be advanced no property has both a
/// pending write and a running one. That is what makes the old advisory rule -- "if a property is
/// animated anywhere, animate it everywhere" -- structural, and gone.
fn cancel(grove: &mut Grove, verb: &'static str, leaf: Leaf, property: Property) {
    if grove.aspen.cancel(leaf, property) {
        debug!(verb, leaf = leaf.id(), "tween cancelled");
    }
}

fn dropped(verb: &'static str, leaf: Leaf, reason: &'static str) {
    debug!(verb, leaf = leaf.id(), reason, "op dropped");
}
