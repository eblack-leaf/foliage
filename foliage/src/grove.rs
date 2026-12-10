use core::time::Duration;

use crate::aspen::{Aspen, Sequence, Tween};
use crate::asset::{Bytes, Destination, Origin, Supply, retrieve};
use crate::clipboard::Clipboard;
use crate::clock::Clock;
use crate::coordinate::{Area, Axis, Position};
use crate::elm::Elm;
use crate::icon::{Field, Fields, Marks};
use crate::image::{Plate, Plates};
use crate::interaction::focus::Focus;
use crate::interaction::input::{Incoming, Pointer};
use crate::interaction::stack::Stack;
use crate::interaction::{Claim, Hold, Taps};
use crate::keyboard::Keyboard;
use crate::layout::{Layout, Short};
use crate::leaf::{Growth, Leaf, Presence};
use crate::link::Links;
use crate::naming::Naming;
use crate::op::{Bud, Op};
use crate::palette::Scheme;
use crate::pollen::Drift;
use crate::queue::{Queue, Wake};
use crate::rowan::Elements;
use crate::sprig::{Sprig, Watches};
use crate::text::Font;
use crate::text::font::Fonts;
use crate::text::shape::Shaping;
use crate::tree::Tree;
use crate::vein::{Sap, Vein};
use crate::verbs::Queues;
use crate::view::{Coasting, Momentum, ScrollTo, progress};

/// The surface a frame plants into and reads from.
pub struct Grove {
    pub(crate) tree: Tree,
    pub(crate) elm: Elm,
    pub(crate) queue: Queue,
    /// How the platform's loop is roused when work outside a frame queues an op. Installed by
    /// `photosynthesize`; absent under the headless suite, which runs its own frames.
    pub(crate) wake: Wake,
    /// The one source of names, drawn from here and from every [`Sprig`].
    pub(crate) naming: Naming,
    /// The handle the frame is reached by from off it, and what it publishes for one.
    pub(crate) sprig: Sprig,
    /// Every standing read a [`Sprig`] asked for.
    pub(crate) watched: Watches,
    pub(crate) clock: Clock,
    /// Every tween that is running, and the names the channels are drawn from.
    pub(crate) aspen: Aspen,
    /// Every registered font. Read by R1 alone, which is the only pass that asks a font anything.
    pub(crate) fonts: Fonts,
    /// Every registered mark's distance field. Read by the backend, which packs them onto its sheet.
    pub(crate) fields: Fields,
    /// Every registered picture's pixels, and the names elements draw them by.
    pub(crate) plates: Plates,
    /// The one thing kept between frames: every run that has been shaped.
    pub(crate) shaping: Shaping,
    /// Resolution's read of the tree, kept between frames and repaired where the tree was written.
    pub(crate) elements: Elements,
    pub(crate) drift: Drift,
    pub(crate) viewport: Area,
    pub(crate) pending_resize: Option<Area>,
    pub(crate) layout: Layout,
    pub(crate) short: Short,
    pub(crate) scheme: Scheme,
    /// What arrived from the platform, and the gesture it is making.
    pub(crate) incoming: Incoming,
    /// The pointer events this frame was run for, as they arrived. See [`Grove::pointer`].
    pub(crate) pointer: Vec<Pointer>,
    /// Where a hovering pointer is, pressed or not. See [`Grove::cursor`].
    pub(crate) cursor: Option<Position>,
    /// Whether the app has asked to be woken by the cursor moving. See [`Grove::rouse_on_cursor`].
    pub(crate) rouses: bool,
    /// The cursor moved since the last frame, and the app asked to hear of it.
    pub(crate) roused: bool,
    /// What the cursor rests on that would take a press there. See [`Grove::hovered`].
    pub(crate) hovered: Option<Leaf>,
    /// The system clipboard, and what this program last put on it.
    pub(crate) clipboard: Clipboard,
    /// The soft keyboard, and which one is up.
    pub(crate) keyboard: Keyboard,
    /// Whether a URL reaches the host.
    pub(crate) links: Links,
    /// What the last frame drew, which is what a gesture is resolved against.
    pub(crate) stack: Stack,
    pub(crate) focus: Focus,
    /// Every region still moving from a release, held beside the tree like the running tweens.
    pub(crate) coasting: Coasting,
    /// The destinations written this frame, waiting on the extent R3 measures. Drained at R4.
    pub(crate) sought: Vec<(Leaf, ScrollTo)>,
    /// How far a gesture travels before it is claimed as a drag. Tuned at boot.
    pub(crate) claim: Claim,
    /// How long a press is down before it is a hold. Tuned at boot.
    pub(crate) hold: Hold,
    /// How close together two taps are for the second to follow the first. Tuned at boot.
    pub(crate) taps: Taps,
    /// How a released drag coasts. Tuned at boot.
    pub(crate) momentum: Momentum,
    pub(crate) again: bool,
    /// How long until the frame this one asked for with [`again_in`](Grove::again_in) is owed.
    pub(crate) again_in: Option<Duration>,
    pub(crate) frames: u64,
}

impl Grove {
    pub(crate) fn new(viewport: Area) -> Self {
        let naming = Naming::new();
        let tree = Tree::new(naming.clone());
        let queue = Queue::default();
        let wake = Wake::default();
        Self {
            sprig: Sprig::new(queue.clone(), wake.clone(), naming.clone()),
            watched: Watches::default(),
            tree,
            elm: Elm::default(),
            queue,
            wake,
            naming,
            clock: Clock::new(),
            aspen: Aspen::default(),
            fonts: Fonts::new(),
            fields: Fields::default(),
            plates: Plates::default(),
            shaping: Shaping::default(),
            elements: Elements::default(),
            drift: Drift::default(),
            viewport,
            pending_resize: None,
            layout: Layout::of(viewport),
            short: Short::No.next(viewport),
            scheme: Scheme::default(),
            incoming: Incoming::default(),
            pointer: Vec::new(),
            cursor: None,
            rouses: false,
            hovered: None,
            roused: false,
            clipboard: Clipboard::default(),
            keyboard: Keyboard::default(),
            links: Links::default(),
            stack: Stack::default(),
            focus: Focus::default(),
            coasting: Coasting::default(),
            sought: Vec::new(),
            claim: Claim::default(),
            hold: Hold::default(),
            taps: Taps::default(),
            momentum: Momentum::default(),
            again: false,
            again_in: None,
            frames: 0,
        }
    }

    /// What `leaf` names right now.
    pub fn presence(&self, leaf: Leaf) -> Presence {
        self.tree.presence(leaf)
    }

    /// Reads one property of an element, or `None` if it has withered, has not been grown yet, or
    /// does not carry that property.
    pub fn tap(&self, leaf: Leaf, vein: Vein) -> Option<Sap> {
        if !self.tree.is_live(leaf) {
            return None;
        }
        Some(match vein {
            Vein::Branches => Sap::Leaves(self.tree.branches(leaf)),
            Vein::Trunk => Sap::Leaf(self.tree.trunk(leaf)),
            Vein::Placed => Sap::Section(self.elements.placed(leaf)),
            Vein::Drawn => Sap::Section(self.elements.drawn(leaf)),
            Vein::Anchor => Sap::Leaf(self.tree.anchor(leaf)),
            Vein::Elevation => Sap::Elevation(self.tree.elevation(leaf)),
            // A field is filled as its value is, since a fill written to it goes to the run.
            Vein::Color => Sap::Color(match self.tree.parts(leaf) {
                Some(parts) => self.tree.fill(parts.run)?,
                None => self.tree.fill(leaf)?,
            }),
            Vein::Rounding => Sap::Rounding(self.tree.rounding(leaf)?),
            Vein::Outline => {
                let outline = self.tree.outline(leaf)?;
                Sap::Outline(outline.width, outline.fill)
            }
            Vein::Ends => {
                let stretched = self.elements.stretched(leaf)?;
                Sap::Ends(stretched.from, stretched.to)
            }
            Vein::Weight => Sap::Weight(match self.tree.stroke(leaf) {
                Some(stroke) => stroke.weight,
                None => self.tree.curve_pigment(leaf)?.weight,
            }),
            Vein::Cap => Sap::Cap(match self.tree.line_pigment(leaf) {
                Some(pigment) => pigment.cap,
                None => self.tree.curve_pigment(leaf)?.cap,
            }),
            Vein::Shape => Sap::Shape(self.tree.shape(leaf)?),
            Vein::Course => Sap::Course(self.tree.course(leaf)?.clone()),
            Vein::Mark => Sap::Mark(self.tree.icon_pigment(leaf)?.field),
            Vein::Picture => Sap::Picture(self.tree.image_pigment(leaf)?.plate),
            Vein::Fit => Sap::Fit(self.tree.image_pigment(leaf)?.fit),
            // A field says what its run says. Every verb and every read is addressed to the field,
            // so what it is made of is never a name an app has to hold.
            Vein::Text => Sap::Text(match self.tree.parts(leaf) {
                Some(parts) => self.tree.lettering(parts.run)?.to_string(),
                None => self.tree.lettering(leaf)?.to_string(),
            }),
            Vein::Selection => {
                self.tree.parts(leaf)?;
                Sap::Selection(self.tree.editing(leaf).span())
            }
            Vein::Visible => Sap::Visible(self.tree.visible(leaf).0),
            Vein::Opacity => Sap::Opacity(self.tree.opacity(leaf).0),
            Vein::Disabled => Sap::Disabled(self.tree.disabled(leaf).0),
            Vein::Shift => Sap::Position(self.tree.shift(leaf)),
            // The three a region has and nothing else does. `None` where the element does not
            // scroll, which is the reading that keeps "an axis that was not declared has no extent"
            // true of the whole element as well as of one of its axes.
            Vein::Offset => {
                self.tree.scrolls(leaf)?;
                Sap::Position(self.tree.offset(leaf))
            }
            Vein::Extent => {
                self.tree.scrolls(leaf)?;
                Sap::Area(self.tree.extent(leaf))
            }
            Vein::Progress => {
                self.tree.scrolls(leaf)?;
                let (offset, extent) = (self.tree.offset(leaf), self.tree.extent(leaf));
                let own = self.elements.placed(leaf).area;
                Sap::Progress(Position::new(
                    progress(offset, extent, own, Axis::Horizontal),
                    progress(offset, extent, own, Axis::Vertical),
                ))
            }
        })
    }

    /// Registers a font and hands back the name elements compose in.
    ///
    /// Takes the bytes, or an [`Origin`] to read them from -- and hands back the name either way, at
    /// once. A face that has yet to arrive is composed in the bundled one until it does, so a page
    /// laid out in [`letters`](crate::Source::letters) is laid out sensibly from the first frame and
    /// reflows when the real face lands. [`loaded`](crate::Pollen::loaded) is how an app waits for
    /// that instead.
    ///
    /// ```no_run
    /// # use foliage::{Grove, Origin};
    /// # fn f(grove: &mut Grove, bundled: &[u8]) {
    /// // `bundled` is what `include_bytes!("assets/mono.ttf")` produced.
    /// let here = grove.font(bundled);
    /// # #[cfg(not(target_family = "wasm"))]
    /// let read = grove.font(Origin::path("assets/mono.ttf"));
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If bytes that were given outright are not a monospaced font. Every measurement foliage makes
    /// is a count of character cells -- [`letters`](crate::Source::letters), a letter-pitched track,
    /// max-content width, wrapping -- so a proportional font does not degrade, it silently puts
    /// every column address somewhere it does not belong.
    ///
    /// Bytes that were *read* are refused rather than panicked on, and reported as
    /// [`missing`](crate::Pollen::missing): what a path or a URL turned out to hold is not something
    /// the program stated.
    pub fn font(&mut self, bytes: impl Into<Bytes>) -> Font {
        let font = self.naming.face();
        match bytes.into().0 {
            Supply::Held(bytes) => self.fonts.register(font, &bytes),
            Supply::At(origin) => self.retrieve(Destination::Face(font), origin),
        }
        font
    }

    /// Registers a mark and hands back the name elements draw it by.
    ///
    /// The same registration [`Foliage::icon`](crate::Foliage::icon) is at boot, available at any
    /// frame -- which is what lets an app that takes root inside the first frame register its marks
    /// there rather than having to thread handles in from outside.
    ///
    /// `field` is a multi-channel signed distance field: `side` by `side` texels of RGBA, row-major.
    /// `range` is how many texels the baked distance spread covers. Both are stated by the app
    /// because they are facts about how the field was baked, and a fetched one cannot be asked.
    ///
    /// An element drawing a mark that has yet to arrive occupies its box and draws nothing, and
    /// appears in the frame it lands.
    ///
    /// # Panics
    ///
    /// If bytes that were given outright are smaller than `side` by `side` texels of RGBA. Bytes
    /// that were read are refused rather than panicked on, and reported as
    /// [`missing`](crate::Pollen::missing).
    pub fn icon(&mut self, field: impl Into<Bytes>, side: u32, range: f32) -> Field {
        let name = self.naming.mark();
        match field.into().0 {
            Supply::Held(bytes) => self.fields.register(name, &bytes, side, range),
            Supply::At(origin) => self.retrieve(Destination::Mark(name, side, range), origin),
        }
        name
    }

    /// Registers every mark an app draws, and hands back the set it declared them in.
    ///
    /// [`icon`](Grove::icon) for more than one, and the shape
    /// [`root`](crate::Foliage::root) already takes: the type is named here and the engine calls
    /// into [`Marks::register`], so what comes back is the app's own value with a [`Field`] under
    /// each name it gave. A set is registered once and held for as long as the app is.
    ///
    /// ```no_run
    /// # use foliage::{Grove, Marks};
    /// # fn f<Icons: Marks>(grove: &mut Grove) {
    /// let icons = grove.marks::<Icons>();
    /// # }
    /// ```
    pub fn marks<M: Marks>(&mut self) -> M {
        M::register(self)
    }

    /// Registers a picture and hands back the name elements draw it by.
    ///
    /// PNG or JPEG, decoded here. The format is read from the bytes and the size is what the decode
    /// says, so neither is stated: a name and a path can both be wrong about what a file holds, and
    /// the file cannot be.
    ///
    /// Pixels an app made itself are [`pixels`](crate::Grow::pixels), which states a size because
    /// there is nothing to read one from. An element drawing a picture that has yet to arrive
    /// occupies its box and draws nothing, and appears in the frame it lands.
    pub fn image(&mut self, bytes: impl Into<Bytes>) -> Plate {
        let plate = self.naming.plate();
        match bytes.into().0 {
            Supply::Held(bytes) => {
                if let Err(refused) = self.plates.decoded(plate, &bytes) {
                    tracing::warn!(plate = plate.0, reason = refused, "asset missing");
                    self.drift.missing.insert(plate.into());
                }
            }
            Supply::At(origin) => self.retrieve(Destination::Picture(plate), origin),
        }
        plate
    }

    /// Starts a read, against the queue and the wake it will come back through.
    fn retrieve(&mut self, destination: Destination, origin: Origin) {
        retrieve(&self.queue, &self.wake, destination, origin);
    }

    /// Opens the platform edges, once, at boot.
    ///
    /// Called by `photosynthesize` after the [`Wake`] is installed and by nothing else -- so the
    /// headless suite, which runs frames by hand, reaches none of them. That is what keeps a test
    /// off the clipboard, the keyboard and the browser of whoever is running it, and it is the same
    /// seam the wake itself sits on: what is here on both sides of it is engine state, and what is
    /// past it is the host.
    pub(crate) fn attach(&mut self) {
        self.clipboard.attach();
        self.keyboard.attach(&self.wake);
        self.links.attach();
        crate::location::attach(&self.wake);
    }

    /// A handle on the engine that can be carried off the frame.
    ///
    /// Everything an app writes here it can write from a thread, a promise or a callback through
    /// one of these, and it reads identically: a [`Sprig`] carries [`Grow`](crate::Grow) entire and
    /// pushes onto the one queue this does.
    ///
    /// Every call hands back the same handle rather than a new one, so the reports and the watches
    /// are one stream however many workers are holding it.
    pub fn sprig(&self) -> Sprig {
        self.sprig.clone()
    }

    /// What holds focus, if anything does.
    ///
    /// Frame-wide rather than per-element, because focus is: one element holds it, and asking every
    /// element in turn whether it is that one is a worse way to ask the same question. Changes are
    /// reported through [`Pollen`](crate::Pollen) like anything else.
    pub fn focused(&self) -> Option<Leaf> {
        self.focus.held()
    }

    /// What the cursor rests on, if a press there would reach it: the element a press at the
    /// cursor would land on, where that is [`interactive`](crate::Place::interactive) and not
    /// disabled.
    ///
    /// Read from the same stack a press is, so it knows what covers what: an element under a sheet
    /// is not hovered through it, and a label over a button hovers the button. `None` while there
    /// is no cursor -- off the window, or on a touchscreen, where a finger has no position between
    /// touches.
    ///
    /// The engine wakes for a cursor move that would change this, and for no other, so following
    /// it costs a frame only when there is something new to draw. Changes are reported as
    /// [`hovered`](crate::Pollen::hovered) and [`unhovered`](crate::Pollen::unhovered).
    pub fn hovered(&self) -> Option<Leaf> {
        self.hovered
    }

    /// The visible area.
    pub fn viewport(&self) -> Area {
        self.viewport
    }

    /// The width breakpoint in force, which every placement is read against.
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// Whether the viewport is vertically cramped.
    pub fn short(&self) -> Short {
        self.short
    }

    /// The cursor rests somewhere else, or nowhere: owes a frame if the app asked to be woken for
    /// any move, or if what it rests on is not what the last frame hovered -- read off the stack the
    /// last frame drew, which is what the frame it owes will read it from too.
    pub(crate) fn rest(&mut self, cursor: Option<Position>) {
        self.cursor = cursor;
        let rests = cursor.and_then(|at| crate::interaction::reaches(&self.stack, at));
        self.roused |= self.rouses || rests != self.hovered;
    }

    /// Whether a frame is owed on the engine's own account: something is waiting to be drained,
    /// moved, reported, or noticed.
    ///
    /// The loop's question less the clock -- what an app asked for at a time it chose is the
    /// loop's to wait on, because only the loop has a wall to read it against. The greenhouse asks
    /// the same question to know when a frame has settled.
    pub(crate) fn owed(&self) -> bool {
        // The tree has not been grown yet: `take_root` runs inside the first frame.
        self.frames == 0
            || self.again
            || self.pending_resize.is_some()
            // Something arrived from off the frame. Usually an op, which the clause below sees on
            // its own; but a key the hidden input captured is nowhere this can look, and the rouse
            // is the only word that it is there.
            || self.wake.pending()
            || !self.queue.is_empty()
            || !self.incoming.pending.is_empty()
            || !self.aspen.idle()
            // A press that is not moving becomes a hold on its own, with nothing arriving to say
            // so. Idling under a finger is how that duration would pass unremarked, so the frames
            // that would notice it are owed until the gesture is past being able to become one.
            || self.incoming.awaiting_hold()
            // A coasting region is pending work in its own right: it is not a tween, and there is
            // nothing on the app's side asking for the frames it needs. So frames keep running
            // until it settles, and stop afterwards.
            || !self.coasting.idle()
            // Steps 4 through 7 emit into the drift and step 3 of the *next* frame is where an app
            // is handed it, so a report that has been made and not yet delivered owes the frame
            // that delivers it. Without this the loop could idle holding one.
            || self.drift.pending()
            // The cursor moved, and the app asked to be woken for that.
            || self.roused
    }

    /// What every [`Palette`](crate::Palette) role currently resolves to.
    ///
    /// Written with [`repaint`](crate::Grow::repaint), which lands at the drain like any other op --
    /// so this is what the frame was drawn in, not what a repaint queued this frame will make it.
    pub fn scheme(&self) -> Scheme {
        self.scheme
    }

    /// How long the last frame took.
    pub fn frame_time(&self) -> Duration {
        self.clock.delta()
    }

    /// Time since the engine was built.
    pub fn elapsed(&self) -> Duration {
        self.clock.elapsed()
    }

    /// Every pointer event that arrived since the last frame, in order and unmerged.
    ///
    /// The hand itself rather than the gesture made of it: each press, move and release with where
    /// it was, which pointer, and when it arrived. Nothing reads the tree to produce it, so an app
    /// finds which of them fell on an element of its own by where that element is.
    ///
    /// Empty in a frame nothing touched the window. Each frame's are gone by the next.
    pub fn pointer(&self) -> &[Pointer] {
        &self.pointer
    }

    /// Where a hovering pointer is -- a mouse or a pen over the window -- whether or not it is
    /// pressed.
    ///
    /// `None` where there is no such pointer: it has left the window, or the last pointer to touch
    /// it was a finger, which has no position between touches. An app that follows the cursor reads
    /// this and does without on a touchscreen, rather than being told about a device.
    ///
    /// Read on any frame; a move alone does not run one unless [`rouse_on_cursor`] asked it to.
    ///
    /// [`rouse_on_cursor`]: Grove::rouse_on_cursor
    pub fn cursor(&self) -> Option<Position> {
        self.cursor
    }

    /// Whether the cursor moving, with nothing pressed, owes a frame. Off until asked.
    ///
    /// An engine with no hover has no reason to wake for a pointer passing over it, so by default
    /// it does not: a move with nothing held says nothing. An app that follows the cursor -- even
    /// while it is otherwise idle -- turns this on, and every move then runs a frame to read it in.
    pub fn rouse_on_cursor(&mut self, rouse: bool) {
        self.rouses = rouse;
    }

    /// Asks for another frame after this one.
    ///
    /// The engine idles when nothing is owed. An app driving its own motion from
    /// [`frame_time`](Grove::frame_time) -- coasting a scroll, running a hand-rolled transition --
    /// has nothing the engine can detect, and calls this for as long as it is doing something.
    pub fn again(&mut self) {
        self.again = true;
    }

    /// Asks for another frame, `millis` from now rather than at once.
    ///
    /// For motion an app drives itself that does not need every frame the display can show: a
    /// light drifting across a picture, a clock's second hand, a meter that settles. Asked each
    /// frame for as long as it is moving, it holds the app to that rate -- and while nothing else is
    /// owed, the engine sleeps in between rather than drawing frames nothing changed in. A frame
    /// owed sooner for any other reason runs sooner, and the next one asked for is counted from
    /// that.
    ///
    /// Asked more than once in a frame, the soonest is the one kept. [`again`](Grove::again) is
    /// this at nothing.
    pub fn again_in(&mut self, millis: u64) {
        let after = Duration::from_millis(millis);
        self.again_in = Some(self.again_in.map_or(after, |asked| asked.min(after)));
    }
}

impl Queues for Grove {
    fn queue(&mut self, op: Op) {
        self.queue.push(op);
    }

    fn sow(&mut self, op: Op, bud: Bud) {
        self.queue.sow(op, bud);
    }

    fn allocate(&self) -> (Leaf, Growth) {
        self.naming.leaf()
    }

    fn name(&self) -> Tween {
        self.naming.tween()
    }

    fn group(&self) -> Sequence {
        self.naming.sequence()
    }

    fn picture(&mut self) -> Plate {
        self.naming.plate()
    }

    #[track_caller]
    fn misfit(&mut self, _plate: Plate, reason: String) {
        panic!("{reason}");
    }
}
