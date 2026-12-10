//! The greenhouse, from outside the crate: an app grown, pressed, timed and pictured with nothing
//! but the public surface -- which is the whole of what an app's own tests can reach.

use foliage::{
    Area, Boxed, Cap, Color, Course, Curve, Greenhouse, Grove, Grow, Leaf, Location, Motion,
    Palette, Panel, Place, Pollen, Position, Root, Source, Stem, Timing, Tween, left, top,
};

/// A square that counts its clicks, and a fade an app can start.
struct Square {
    square: Leaf,
    clicks: u32,
    hovered: bool,
    fade: Option<Tween>,
    faded: bool,
}

const RED: Color = Color::rgb(1.0, 0.0, 0.0);
const BLUE: Color = Color::rgb(0.0, 0.0, 1.0);

impl Root for Square {
    fn take_root(grove: &mut Grove) -> Self {
        let square =
            grove.plant(Panel::new().color(RED).interactive().at(
                Location::new().xs(left(20.px()).width(40.px()), top(20.px()).height(40.px())),
            ));
        Square {
            square,
            clicks: 0,
            hovered: false,
            fade: None,
            faded: false,
        }
    }

    fn frame(&mut self, _grove: &mut Grove, pollen: Pollen) {
        if pollen.clicked(self.square) {
            self.clicks += 1;
        }
        if pollen.hovered(self.square) {
            self.hovered = true;
        }
        if pollen.unhovered(self.square) {
            self.hovered = false;
        }
        if self.fade.is_some_and(|fade| pollen.finished(fade)) {
            self.faded = true;
        }
    }
}

fn house() -> Greenhouse<Square> {
    let mut house = Greenhouse::<Square>::new(Area::new(100.0, 80.0));
    house.frame();
    house
}

#[test]
fn a_tap_reaches_the_app() {
    let mut house = house();
    house.tap(Position::new(40.0, 40.0));
    house.frame();
    house.frame();
    assert_eq!(house.root().clicks, 1);
    // Off the square, nothing.
    house.tap(Position::new(90.0, 70.0));
    house.settle();
    assert_eq!(house.root().clicks, 1);
}

#[test]
fn where_the_pointer_rests_is_hovered() {
    let mut house = house();
    house.point(Position::new(30.0, 30.0));
    house.settle();
    assert!(house.root().hovered);
    assert_eq!(house.grove().hovered(), Some(house.root().square));
    house.leave();
    house.settle();
    assert!(!house.root().hovered);
}

#[test]
fn settling_runs_a_motion_to_its_end() {
    let mut house = house();
    let square = house.root().square;
    let fade = house
        .grove_mut()
        .animate(square, Motion::Opacity(0.0), Timing::ms(300));
    house.root_mut().fade = Some(fade);
    let frames = house.settle();
    // Sixteen milliseconds apart, so about twenty of them -- and the report a frame later.
    assert!((18..=24).contains(&frames), "{frames} frames");
    assert!(house.root().faded);
}

/// A picture is the frame as drawn. A machine with no adapter at all has nothing to draw with, and
/// says so rather than failing.
#[test]
fn a_picture_is_what_was_drawn() {
    let mut house = house();
    let Some(picture) = house.render() else {
        eprintln!("no adapter: nothing to draw with");
        return;
    };
    assert_eq!((picture.width(), picture.height()), (100, 80));
    let close = |a: Color, b: Color| {
        (a.red - b.red).abs() < 0.02
            && (a.green - b.green).abs() < 0.02
            && (a.blue - b.blue).abs() < 0.02
    };
    let inside = picture
        .at(Position::new(40.0, 40.0))
        .expect("on the picture");
    assert!(close(inside, RED), "{inside:?}");
    let ground = house.grove().scheme().color(Palette::Surface);
    let outside = picture
        .at(Position::new(90.0, 70.0))
        .expect("on the picture");
    assert!(close(outside, ground), "{outside:?} against {ground:?}");
    assert!(picture.at(Position::new(100.0, 10.0)).is_none());

    // Every frame after the first picture reaches the device as it runs.
    let square = house.root().square;
    house.grove_mut().color(square, BLUE);
    house.frame();
    let picture = house.render().expect("the same device again");
    let inside = picture
        .at(Position::new(40.0, 40.0))
        .expect("on the picture");
    assert!(close(inside, BLUE), "{inside:?}");

    // A resize is followed by the picture.
    house.resize(Area::new(64.0, 48.0));
    house.frame();
    let picture = house.render().expect("the same device again");
    assert_eq!((picture.width(), picture.height()), (64, 48));
    assert_eq!(&picture.png()[1..4], b"PNG");
}

/// Two squares overlapping, the blue one in front, in a card at half opacity -- drawn together
/// where `TOGETHER`, each on its own where not.
struct Card<const TOGETHER: bool> {
    card: Leaf,
}

impl<const TOGETHER: bool> Root for Card<TOGETHER> {
    fn take_root(grove: &mut Grove) -> Self {
        let mut card = Stem::new()
            .opacity(0.5)
            .at(Location::new().xs(left(0.px()).width(100.px()), top(0.px()).height(80.px())));
        if TOGETHER {
            card = card.together();
        }
        let card = grove.plant(card);
        grove.branch(
            card,
            Panel::new()
                .color(RED)
                .at(Location::new().xs(left(10.px()).width(40.px()), top(10.px()).height(40.px()))),
        );
        grove.branch(
            card,
            Panel::new()
                .color(BLUE)
                .at(Location::new().xs(left(30.px()).width(40.px()), top(30.px()).height(40.px()))),
        );
        Card { card }
    }

    fn frame(&mut self, _grove: &mut Grove, _pollen: Pollen) {}
}

fn near(a: Color, b: Color) -> bool {
    (a.red - b.red).abs() < 0.02
        && (a.green - b.green).abs() < 0.02
        && (a.blue - b.blue).abs() < 0.02
}

/// What fades together is faded whole: where its parts overlap, the one behind does not show
/// through the one in front.
#[test]
fn what_is_drawn_together_fades_whole() {
    let mut house = Greenhouse::<Card<true>>::new(Area::new(100.0, 80.0));
    house.frame();
    let Some(picture) = house.render() else {
        eprintln!("no adapter: nothing to draw with");
        return;
    };
    let ground = house.grove().scheme().color(Palette::Surface);
    let half = |over: Color| {
        Color::rgb(
            (over.red + ground.red) / 2.0,
            (over.green + ground.green) / 2.0,
            (over.blue + ground.blue) / 2.0,
        )
    };
    // Each alone, half over the ground.
    let red = picture.at(Position::new(15.0, 15.0)).unwrap();
    assert!(near(red, half(RED)), "{red:?}");
    let blue = picture.at(Position::new(65.0, 65.0)).unwrap();
    assert!(near(blue, half(BLUE)), "{blue:?}");
    // Where they overlap, the blue in front and nothing of the red behind it.
    let both = picture.at(Position::new(40.0, 40.0)).unwrap();
    assert!(near(both, half(BLUE)), "{both:?} against {:?}", half(BLUE));
    // And off them, the ground untouched.
    let off = picture.at(Position::new(90.0, 5.0)).unwrap();
    assert!(near(off, ground), "{off:?}");

    // Brought up to full, nothing is drawn apart, and the front square covers the one behind.
    let card = house.root().card;
    house.grove_mut().opacity(card, 1.0);
    house.frame();
    let picture = house.render().expect("the same device again");
    let both = picture.at(Position::new(40.0, 40.0)).unwrap();
    assert!(near(both, BLUE), "{both:?}");

    // And faded again, the picture comes back.
    house.grove_mut().opacity(card, 0.25);
    house.frame();
    let picture = house.render().expect("the same device again");
    let both = picture.at(Position::new(40.0, 40.0)).unwrap();
    let quarter = Color::rgb(
        BLUE.red * 0.25 + ground.red * 0.75,
        BLUE.green * 0.25 + ground.green * 0.75,
        BLUE.blue * 0.25 + ground.blue * 0.75,
    );
    assert!(near(both, quarter), "{both:?} against {quarter:?}");

    // Resized while faded, the picture it is drawn into is made again at the new size, and the
    // card is still in the frame rather than dropped for want of one.
    house.resize(Area::new(120.0, 90.0));
    house.frame();
    let picture = house.render().expect("the same device again");
    assert_eq!((picture.width(), picture.height()), (120, 90));
    let both = picture.at(Position::new(40.0, 40.0)).unwrap();
    assert!(near(both, quarter), "{both:?} against {quarter:?}");
}

/// Without it, each element fades on its own and the red shows through where they overlap -- the
/// case `together` is for.
#[test]
fn what_is_faded_apart_shows_through() {
    let mut house = Greenhouse::<Card<false>>::new(Area::new(100.0, 80.0));
    house.frame();
    let Some(picture) = house.render() else {
        return;
    };
    let both = picture.at(Position::new(40.0, 40.0)).unwrap();
    assert!(both.red > 0.15, "{both:?}");
}

/// A square turned an eighth, and a card scaled to half with a square on it.
struct Posed;

impl Root for Posed {
    fn take_root(grove: &mut Grove) -> Self {
        // 40 across, its middle at (50, 40).
        grove.plant(
            Panel::new()
                .color(RED)
                .turn(core::f32::consts::FRAC_PI_4)
                .at(Location::new().xs(left(30.px()).width(40.px()), top(20.px()).height(40.px()))),
        );
        // A card filling the right of the window, scaled to half about its middle (150, 40):
        // the square on it, at its top-left quarter, lands nearer that middle.
        let card =
            grove.plant(Stem::new().scale(0.5).at(
                Location::new().xs(left(100.px()).width(100.px()), top(0.px()).height(80.px())),
            ));
        grove.branch(
            card,
            Panel::new()
                .color(BLUE)
                .at(Location::new().xs(left(0.px()).width(50.px()), top(0.px()).height(40.px()))),
        );
        Posed
    }

    fn frame(&mut self, _grove: &mut Grove, _pollen: Pollen) {}
}

/// What is turned or scaled is drawn turned or scaled, by the renderer itself.
#[test]
fn a_pose_is_drawn() {
    let mut house = Greenhouse::<Posed>::new(Area::new(200.0, 80.0));
    house.frame();
    let Some(picture) = house.render() else {
        return;
    };
    let ground = house.grove().scheme().color(Palette::Surface);
    let at = |x: f32, y: f32| picture.at(Position::new(x, y)).unwrap();
    // Turned, it reaches past its upright edge along its middle, and leaves its corner.
    assert!(near(at(75.0, 40.0), RED), "{:?}", at(75.0, 40.0));
    assert!(near(at(32.0, 22.0), ground), "{:?}", at(32.0, 22.0));
    // Scaled to half about (150, 40): the square's box 100..150 by 0..40 draws at 125..150 by
    // 20..40.
    assert!(near(at(130.0, 30.0), BLUE), "{:?}", at(130.0, 30.0));
    assert!(near(at(110.0, 10.0), ground), "{:?}", at(110.0, 10.0));
}

/// A quarter of a circle, a whole one, and a course through five points drawn half way.
struct Curves;

/// Where the course through points runs, in its own box's pixels. Symmetric about its middle point,
/// so half way along it is exactly there.
const THROUGH: [(f32, f32); 5] = [
    (10.0, 30.0),
    (55.0, 10.0),
    (100.0, 30.0),
    (145.0, 50.0),
    (190.0, 30.0),
];

impl Root for Curves {
    fn take_root(grove: &mut Grove) -> Self {
        // Round (50, 50), the stroke 4 thick on a circle of 28: from 26 out to 30. Clockwise from
        // three o'clock to six, which on a screen whose `y` runs down is the quarter below and to
        // the right. Its box is the window's, so its course is in the window's pixels.
        grove.plant(
            Curve::new()
                .course(Course::arc(
                    Position::new(50.0, 50.0),
                    28.0,
                    0.0,
                    core::f32::consts::FRAC_PI_2,
                ))
                .weight(4.0)
                .color(RED),
        );
        // The whole way round (150, 50), with butt ends.
        grove.plant(
            Curve::new()
                .course(Course::arc(
                    Position::new(150.0, 50.0),
                    28.0,
                    0.0,
                    core::f32::consts::TAU,
                ))
                .weight(4.0)
                .cap(Cap::Butt)
                .color(BLUE),
        );
        // In a box of its own along the bottom, so its course is measured from that box's corner.
        grove.plant(
            Curve::new()
                .course(
                    Course::through(THROUGH.map(|(x, y)| Position::new(x, y))).drawn(0.0, 0.5),
                )
                .weight(4.0)
                .color(RED)
                .at(Location::new().xs(left(0.px()).width(200.px()), top(100.px()).height(60.px()))),
        );
        Curves
    }

    fn frame(&mut self, _grove: &mut Grove, _pollen: Pollen) {}
}

/// A curve is drawn along its course, as much of it as is drawn and nowhere else: not past its
/// ends, not in an arc's hollow, not off the course -- and one that goes the whole way round is
/// drawn the whole way round. A course through points passes through every one of them.
#[test]
fn a_curve_is_drawn_where_its_course_runs() {
    let mut house = Greenhouse::<Curves>::new(Area::new(200.0, 170.0));
    house.frame();
    let Some(picture) = house.render() else {
        return;
    };
    let ground = house.grove().scheme().color(Palette::Surface);
    // A point `radius` from `(x, y)` at `angle`, clockwise from three o'clock.
    let at = |x: f32, y: f32, radius: f32, angle: f32| {
        picture
            .at(Position::new(
                x + radius * angle.cos(),
                y + radius * angle.sin(),
            ))
            .unwrap()
    };
    let eighth = core::f32::consts::FRAC_PI_4;
    // On the stroke, inside the arc.
    assert!(
        near(at(50.0, 50.0, 28.0, eighth), RED),
        "{:?}",
        at(50.0, 50.0, 28.0, eighth)
    );
    assert!(near(at(50.0, 50.0, 28.0, 0.3), RED));
    assert!(near(at(50.0, 50.0, 28.0, 1.3), RED));
    // On its circle, past its ends.
    assert!(
        near(at(50.0, 50.0, 28.0, -eighth), ground),
        "{:?}",
        at(50.0, 50.0, 28.0, -eighth)
    );
    assert!(near(at(50.0, 50.0, 28.0, 3.0 * eighth + 1.0), ground));
    assert!(near(at(50.0, 50.0, 28.0, core::f32::consts::PI), ground));
    // Inside and outside it, within the arc.
    assert!(near(at(50.0, 50.0, 20.0, eighth), ground));
    assert!(near(at(50.0, 50.0, 0.0, 0.0), ground));
    assert!(near(at(50.0, 50.0, 34.0, eighth), ground));
    // The whole one, all the way round its circle, butt ends and all.
    for step in 0..16 {
        let angle = step as f32 * core::f32::consts::TAU / 16.0;
        let on = at(150.0, 50.0, 28.0, angle);
        assert!(near(on, BLUE), "{on:?} at {angle}");
    }
    assert!(near(at(150.0, 50.0, 36.0, 0.0), ground));
    assert!(near(at(150.0, 50.0, 20.0, 0.0), ground));
    // Through its second point, which is in the half drawn, and not its last two. Its first is
    // where its butt end cuts it, half way across that pixel.
    let through = |(x, y): (f32, f32)| picture.at(Position::new(x, 100.0 + y)).unwrap();
    for drawn in &THROUGH[1..2] {
        assert!(
            near(through(*drawn), RED),
            "{:?} at {drawn:?}",
            through(*drawn)
        );
    }
    for undrawn in &THROUGH[3..] {
        assert!(
            near(through(*undrawn), ground),
            "{:?} at {undrawn:?}",
            through(*undrawn)
        );
    }
    // Nowhere near its course.
    assert!(near(through((30.0, 50.0)), ground));
}

/// See-through curves whose pieces meet and cross, and an arc that bulges past its ends.
struct Overlaps;

/// Half see-through red, so a pixel blended twice is plainly redder than one blended once.
const HALF_RED: Color = Color::rgba(1.0, 0.0, 0.0, 0.5);

impl Root for Overlaps {
    fn take_root(grove: &mut Grove) -> Self {
        // A corner at (60, 60), where the quads round its two pieces overlap.
        grove.plant(
            Curve::new()
                .course(
                    Course::new(Position::new(20.0, 20.0))
                        .line_to(Position::new(60.0, 60.0))
                        .line_to(Position::new(100.0, 20.0)),
                )
                .weight(6.0)
                .color(HALF_RED),
        );
        // Its first piece and its third cross at (150, 50).
        grove.plant(
            Curve::new()
                .course(
                    Course::new(Position::new(120.0, 20.0))
                        .line_to(Position::new(180.0, 80.0))
                        .line_to(Position::new(180.0, 20.0))
                        .line_to(Position::new(120.0, 80.0)),
                )
                .weight(6.0)
                .color(HALF_RED),
        );
        // The right half of the circle of 20 round (50, 100): one piece, bulging to (70, 100).
        grove.plant(
            Curve::new()
                .course(Course::arc(
                    Position::new(50.0, 100.0),
                    20.0,
                    -core::f32::consts::FRAC_PI_2,
                    core::f32::consts::FRAC_PI_2,
                ))
                .weight(4.0)
                .color(BLUE),
        );
        Overlaps
    }

    fn frame(&mut self, _grove: &mut Grove, _pollen: Pollen) {}
}

/// A curve is drawn as a quad round each of its pieces, and the quads overlap where pieces meet
/// and where the course crosses itself -- but every pixel is blended once, so a see-through curve
/// is as see-through at a corner and a crossing as along a piece. And a piece's quad reaches as
/// far as the piece does, past its ends where an arc bulges.
#[test]
fn a_curve_is_blended_once_where_its_pieces_overlap() {
    let mut house = Greenhouse::<Overlaps>::new(Area::new(200.0, 130.0));
    house.frame();
    let Some(picture) = house.render() else {
        return;
    };
    let pixel = |x: f32, y: f32| picture.at(Position::new(x, y)).unwrap();
    let along = pixel(40.0, 40.0);
    assert!(along.green < 0.9, "drawn along its first piece: {along:?}");
    // Just inside the corner, where both pieces' quads reach.
    let corner = pixel(60.0, 58.0);
    assert!(
        near(corner, along),
        "{corner:?} at the corner, {along:?} along"
    );
    let crossing = pixel(150.0, 50.0);
    assert!(
        near(crossing, along),
        "{crossing:?} at the crossing, {along:?} along"
    );
    let bulge = pixel(70.0, 100.0);
    assert!(near(bulge, BLUE), "{bulge:?} where the arc bulges");
}
