//! Cross-platform UI.
//!
//! Everything crossing the seam between an app and the engine is plain data: ops in, emissions
//! out, and read-only taps taken at the app's own callsite. No engine type is handed out and
//! nothing an app holds borrows from the engine.
//!
//! - [`Foliage`] is the engine. [`Grove`] is the surface it hands a frame, and [`Root`] is the app
//!   it hands it to.
//! - [`Leaf`] names an element and [`Seed`] describes one before it exists. [`Grow`] carries every
//!   write, [`Pollen`] is what comes back out.
//! - [`Vein`] asks a read for one property; [`Sap`] is what the tap draws out.
//! - [`Sprig`] is the engine reached from off the frame -- every write, every registration, and the
//!   reads a thread that cannot sample needs: [`Conditions`] and a [`watch`](Sprig::watch).
//! - [`Place`] states where an element sits and how it behaves, and [`Location`] carries the
//!   grammar the first of those is said in. [`Trace`] is the same grammar read as two [`Point`]s,
//!   for a [`Line`] that has ends rather than a box.
//! - [`Panel`] is a filled rectangle; [`Fill`] is what fills it -- a [`Palette`] role or a [`Color`]
//!   stated outright -- [`Corners`] is how it is rounded, and an [`outline`](Panel::outline) is a
//!   line drawn around the inside of it.
//! - A gesture goes to the top of the box stack: [`interactive`](Place::interactive) says who
//!   receives one, [`intangible`](Place::intangible) says who it passes through, and
//!   [`Drag`] is what one reports while it is held. A wheel notch scrolls what is under it unless
//!   that [`wheels`](Place::wheels), which is then sent the [`Wheel`] instead. A press that stayed still for [`Hold`]'s
//!   duration is [`held`](Pollen::held) rather than a tap that might still be coming, and a tap
//!   close enough behind another, by [`Taps`], is counted with it in [`taps`](Pollen::taps).
//! - [`Font`], [`Field`] and [`Plate`] are registered from bytes an app holds or from an [`Origin`]
//!   to read them at, and [`loaded`](Pollen::loaded) says when one arrived. [`Marks`] is every
//!   field an app draws, registered at once and named by the app.
//! - A [`Keystroke`] goes to whatever holds focus, which is only ever something that declared
//!   [`interactive`](Place::interactive): [`keys`](Pollen::keys) is what an element was sent, and
//!   [`root_keys`](Pollen::root_keys) is what arrived with focus nowhere.
//! - [`Text`] is a run of monospaced glyphs, [`Font`] names one an app registered and [`FontSize`]
//!   says how large it is; [`content()`] is a box measured rather than declared.
//! - [`TextInput`] is an editable one: one [`Leaf`] to hold, [`select`](Grow::select) to move its
//!   caret, and [`edited`](Pollen::edited) and [`submitted`](Pollen::submitted) to hear what was
//!   typed into it. It answers `Ctrl+C`, `Ctrl+X` and `Ctrl+V` itself, and raises the [`Keypad`] it
//!   named on a platform that has a keyboard to raise. [`TextArea`] is the same with as many lines
//!   as its value wraps to, and [`character`](Anchor::character) is what places a mark against a
//!   run that wraps.
//! - The host's own: [`copy`](Grow::copy) and [`paste`](Grow::paste) reach the clipboard, with
//!   [`pasted`](Pollen::pasted) carrying what came back, and [`navigate`](Grow::navigate) and
//!   [`download`](Grow::download) hand it a URL.
//! - [`Motion`] is what can be animated and [`Timing`] how long it takes; [`Ease`] is the shape it
//!   moves in, [`Tween`] names a value the engine only reports, and [`Sequence`] names a group of
//!   them arriving.
//! - An element scrolls because it said so: [`scrolls`](Place::scrolls) declares which axes and
//!   whether each [`Scroll`]s outward or contains, [`pinned`](Place::pinned) keeps a child out of
//!   the movement, [`ScrollTo`] is how a region is moved by name, and [`Momentum`] is how a release
//!   coasts.
//!
//! # Features
//!
//! One, off by default: **`origin-url`** fetches an [`Origin::url`] off the web, which is the only
//! thing in the crate that needs an http client and a TLS stack. On the web a URL is fetched by the
//! browser and the feature selects nothing; off it, without the feature, a URL is accepted and
//! reported [`missing`](Pollen::missing) -- so an app that bundles its assets or reads them from an
//! [`Origin::path`] compiles neither dependency.

#![deny(missing_docs)]

mod ash;
mod aspen;
mod asset;
mod clipboard;
mod clock;
mod color;
mod coordinate;
mod curve;
mod elevation;
mod elm;
mod fern;
mod foliage;
mod frond;
mod ginkgo;
mod greenhouse;
mod grove;
mod icon;
mod image;
mod interaction;
mod keyboard;
mod layout;
mod leaf;
mod lifecycle;
mod line;
mod link;
mod location;
mod naming;
mod op;
mod palette;
mod panel;
mod photosynthesize;
mod place;
mod placement;
mod pollen;
mod polygon;
mod pose;
mod queue;
mod root;
mod rounding;
mod rowan;
mod seed;
mod sprig;
mod stem;
mod text;
mod text_input;
mod tree;
mod vein;
mod verbs;
mod view;
mod willow;

#[cfg(test)]
mod tests;

pub use aspen::{Ease, Motion, Sequence, Timing, Tween};
pub use asset::{Arrival, Bytes, Origin};
pub use color::Color;
pub use coordinate::{Area, Axes, Position, Section};
pub use curve::{Course, Curve};
pub use elevation::Elevation;
pub use foliage::Foliage;
pub use greenhouse::Greenhouse;
#[cfg(not(target_family = "wasm"))]
pub use greenhouse::Picture;
pub use grove::Grove;
pub use icon::{Field, Icon, Marks};
pub use image::{Fit, Image, Plate};
pub use interaction::input::{Device, Key, Keystroke, Modifiers, Phase, Pointer};
pub use interaction::{Claim, Drag, Hold, Taps, Wheel};
pub use keyboard::Keypad;
pub use layout::{Layout, Short};
pub use leaf::{Leaf, Presence};
pub use line::{Cap, HAIRLINE, Line};
pub use location::{Fix, location};
pub use palette::{Fill, Palette, Scheme, Step};
pub use panel::Panel;
pub use place::{Boxed, Place};
pub use placement::basis::{Anchor, Trunk, anchor, trunk};
pub use placement::grid::{Columns, Divide, Grid, Rows};
pub use placement::location::Location;
pub use placement::point::Point;
pub use placement::role::{
    Bottom, CenterX, CenterY, Horizontal, Left, Right, Top, Vertical, bottom, center_x, center_y,
    left, right, top,
};
pub use placement::source::{
    HorizontalCoordinate, Length, Source, VerticalCoordinate, VerticalLength, aspect, content,
};
pub use placement::trace::Trace;
pub use pollen::Pollen;
pub use polygon::{Polygon, Shape};
pub use root::Root;
pub use rounding::{Corner, Corners, Rounding, Side};
pub use seed::Seed;
pub use sprig::{Conditions, Sprig};
pub use stem::Stem;
pub use text::{Font, FontSize, Text};
pub use text_input::{TextArea, TextInput};
pub use vein::{Sap, Vein};
pub use verbs::Grow;
pub use view::{Escape, Momentum, Scroll, ScrollTo};
/// The activity Android started the process for, handed to [`Foliage::android`].
///
/// Re-exported rather than left to the app to name, because the glue crate this comes from defines
/// the process entry point and winit calls into it: two versions of it in one binary is a link
/// error at launch. Taking it from here is what makes that impossible to have.
#[cfg(target_os = "android")]
pub use winit::platform::android::activity::AndroidApp;
