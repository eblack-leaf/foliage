# foliage

A cross-platform UI library for Rust. One element on screen is one `Leaf`: a name into foliage's
own store, an index and a generation, so a name that withered is never the one that came after
it. No engine type is ever handed out, and nothing an app holds borrows from the engine. Rendering
is [`wgpu`](https://wgpu.rs) and windowing and input are [`winit`](https://docs.rs/winit).

Everything crossing the seam between an app and the engine is plain data: ops in, emissions out,
and read-only taps taken at the app's own callsite. An app declares what an element *is* — where
it sits, what fills it, whether it takes a gesture — and then only writes verbs against the name
it got back. There is no render call to make; the next frame is already different.

[![The foliage site: a leaf of scattered polygons in a gold-to-red gradient, paled where light
passes through it, inside a dashed outline, beside a label linking to three apps grown on foliage,
its source, and its book and API reference](site.png)](https://eblack-leaf.github.io/foliage/)

The [site](https://eblack-leaf.github.io/foliage/) is itself a foliage app, built from
[`application/`](application) against nothing but the public surfaces of foliage and
[`lichen`](lichen). It leads to three apps grown on both -- an exhibition, a store and a planning
sheet, from [`arboretum/`](arboretum) -- and back here.

## Getting started

```toml
# Cargo.toml
[dependencies]
foliage = { git = "https://github.com/eblack-leaf/foliage" }
```

```rust
// src/main.rs
use foliage::{
    Area, Boxed, Foliage, Grove, Grow, Leaf, Location, Palette, Panel, Place, Pollen, Root,
    Rounding, Source, left, top,
};

/// What the app keeps between frames. Nothing here is handed to the engine.
struct Counter {
    button: Leaf,
    pressed: bool,
}

impl Root for Counter {
    /// Runs once, inside the first frame. A `Leaf` it hands back is usable immediately.
    fn take_root(grove: &mut Grove) -> Self {
        let page = grove.plant(Panel::new().color(Palette::Surface));
        let button = grove.branch(
            page,
            Panel::new()
                .color(Palette::Accent)
                .rounding(Rounding::Md)
                // What puts it in the hit test at all.
                .interactive()
                .at(Location::new().xs(
                    left(40.px()).width(120.px()),
                    top(40.px()).height(48.px()),
                )),
        );
        Counter {
            button,
            pressed: false,
        }
    }

    /// Runs once per frame: what happened, and what to do about it.
    fn frame(&mut self, grove: &mut Grove, pollen: Pollen) {
        if pollen.clicked(self.button) {
            self.pressed = !self.pressed;
            let fill = match self.pressed {
                true => Palette::Accent.recede(),
                false => Palette::Accent,
            };
            grove.color(self.button, fill);
        }
    }
}

fn main() {
    let mut foliage = Foliage::new();
    foliage.title("counter");
    foliage.app_id("counter");
    foliage.desktop_size(Area::new(320.0, 240.0));
    foliage.root::<Counter>();
    foliage.photosynthesize();
}
```

The crate root of the [API reference](https://eblack-leaf.github.io/foliage/api/foliage/) is the
map of the whole surface: what every type is for, and which verb writes it.

## Examples

Runnable, each doing one thing, in [`foliage/examples`](foliage/examples). All of them run with
no feature flags:

```sh
cargo run -p foliage --example palette
cargo run -p foliage --example animate
cargo run -p foliage --example polyline
```

## Testing an app

An app's tests grow its `Root` in a `Greenhouse`, with no window. Input is written in, the clock is
moved by hand, and frames run on request. A frame can be drawn offscreen and read back as pixels:

```rust
let mut house = Greenhouse::<Counter>::new(Area::new(320.0, 240.0));
house.frame();
house.tap(Position::new(100.0, 64.0));
house.settle();
assert!(house.root().pressed);
let picture = house.render(); // None where the machine has no GPU adapter
```

See [Testing an app](https://eblack-leaf.github.io/foliage/book/usage/testing.html) in the book.

## Icons

A mark has no size of its own — the same artwork is a 16px affordance and a 96px empty state — so
an icon is not a bitmap but a distance field, reconstructed sharp at whatever box a layout hands
it. [`foliage-icons`](foliage-icons) bakes one from an SVG:

```sh
cargo install --git https://github.com/eblack-leaf/foliage foliage-icons
foliage-icons bake --svg assets/svg --out src/icons --marks Icons
```

That writes one `.icon` per source file and a module beside them that registers the set. Both are
committed. The module is generated, so nothing in it is written by hand:

```rust
pub struct Icons {
    /// The `arrow-up` mark.
    pub arrow_up: Field,
    /// The `check` mark.
    pub check: Field,
}

impl Marks for Icons {
    fn register(grove: &mut Grove) -> Self { /* ... */ }
}
```

An app registers the set by naming it, the same way it names its [`Root`], and then reaches a mark
by the name it was given:

```rust
let icons = grove.marks::<Icons>();
grove.branch(bar, Icon::new(icons.check).color(Palette::Accent).at(/* ... */));
```

Adding or removing a mark and regenerating moves no callsite, because nothing addresses a mark by
its position. `foliage-icons preview` renders a baked field to a PNG, sampling exactly as the
shader does, to judge one without running an application.

## Android

Android is the one platform a Rust program cannot reach on its own: the process belongs to a Java
activity, and `androidx.games:games-activity` — the AAR behind winit's `android-game-activity`
backend — can only be linked by Gradle. [`foliage-android`](foliage-android) generates that project
and then drives it, so the parts that are unavoidable are at least not manual:

```sh
cargo install --git https://github.com/eblack-leaf/foliage foliage-android
foliage-android init --app-id io.github.yourname.yourapp
foliage-android doctor   # what is missing, and the command that installs each piece
foliage-android run      # every configured ABI, assembled, installed and launched
```

`init` writes the Gradle project, the `cdylib` entry crate holding `android_main`, and
`foliage-android.toml` recording every choice — so no later command takes arguments, and rerunning
`init` regenerates against an edited file. `build` resolves the SDK from the environment or from
`.android-sdk/` beside the repo and sets it on the processes it starts, rather than expecting a
shell that was prepared first.

An app's own code is unchanged. Only construction differs per platform:

```rust
#[unsafe(no_mangle)]
fn android_main(activity: foliage::AndroidApp) {
    app::run(foliage::Foliage::android(activity));
}
```

## What draws, and what is assembled

Seven elements own a render pipeline and an instance buffer: `Panel`, `Text`, `Icon`, `Image`,
`Polygon`, `Line` and `Curve`. Everything else is assembly on top of those — `TextInput` and `TextArea` are
a run of glyphs, a caret and a selection made of panels — and draws nothing of its own. Only the state that actually changed is
drained into the backend each frame.

foliage stays unopinionated about widgets. It gives the renderers, the layout, the motion and the
input; a button or a card is yours to assemble.

## Platform support

| Platform | Status |
|---|---|
| Linux, Windows, macOS | Supported. Built and tested on all three in CI. |
| Web (WebAssembly) | Supported. Built for `wasm32-unknown-unknown` in CI. |
| Android | Supported. Runs on device — surface, rendering and touch verified on an emulator. `foliage-android` scaffolds the Gradle project and drives the build. |
| iOS | Untested. The shared source carries iOS arms where a platform decision is forced, and there is no toolchain here to verify against, so it is unverified rather than unsupported. |

## Features

One, off by default:

```toml
foliage = { git = "https://github.com/eblack-leaf/foliage", features = ["origin-url"] }
```

`origin-url` fetches an `Origin::url` off the web, and is the only thing in the crate that needs an
http client and a TLS stack. On the web a URL is fetched by the browser and the feature selects
nothing; off it, without the feature, a URL is accepted and reported `missing` — so an app that
bundles its assets or reads them from an `Origin::path` compiles neither dependency.

## Repo layout

| Path | What it is |
|---|---|
| [`foliage/`](foliage) | The library. |
| [`foliage-icons/`](foliage-icons) | The icon baker: SVG in, the field a mark is drawn from out. |
| [`foliage-android/`](foliage-android) | The Android tool: scaffolds the Gradle project an app needs, then builds and runs it. |
| [`lichen/`](lichen) | Opinionated parts on foliage: the mosaic, chips, fields, and how a press is dressed. |
| [`application/`](application) | A page written against nothing but the public surfaces of foliage and lichen, and what `cargo xtask site` builds. `cargo check -p application` is a gate on both APIs rather than on this crate: an API that cannot build a page is an incomplete API. |
| [`application-android/`](application-android) | `application`'s Android entry point, generated by `foliage-android init`. One `android_main` and nothing else. The Gradle project it is packaged into is generated beside the app, at `application/android/`, and is not committed. |
| [`arboretum/`](arboretum) | A portfolio of three showpieces grown on foliage and lichen -- an exhibition, a store and a planner -- one binary each, with mock backends. Built into `docs/portfolio/` by `cargo xtask portfolio`. |
| [`book/`](book) | The book. |
| [`xtask/`](xtask) | Repo tasks. Not part of the library and never published. |

## Repo tasks

`cargo xtask <command>`, via the alias in `.cargo/config.toml`:

| Command | What it does | Needs |
|---|---|---|
| `site` | Builds the site into `docs/`. | [`trunk`](https://trunkrs.dev) |
| `serve` | Serves the site locally with auto-reload, or one portfolio app when named: `cargo xtask serve conservatory`. | `trunk` |
| `portfolio` | Builds the three [`arboretum`](arboretum) apps into `docs/portfolio/`. | `trunk` |
| `book` | Builds the book into `docs/book`. | [`mdbook`](https://crates.io/crates/mdbook) |
| `api` | Builds the API reference for `foliage`, `foliage-icons` and `foliage-android` into `docs/api`. | — |
| `docs` | The book and the API reference. | `mdbook` |
| `web` | Everything: the site, the portfolio, then the book and the API reference. | `trunk`, `mdbook` |

`docs/` is what GitHub Pages serves, so its contents are committed. `site` clears it — every build
emits differently-named bundles, which would otherwise pile up forever — so `web` is what rebuilds
all three in the order that survives it.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or
  <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <http://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
this work by you shall be dual licensed as above, without any additional terms or conditions.

### Bundled font

foliage embeds **JetBrains Mono** as its default font, so a binary built with it redistributes
that font. Its licence — SIL OFL 1.1, which requires that it accompany the binary — ships beside
the face at
[`foliage/src/text/LICENSE-JETBRAINS-MONO`](foliage/src/text/LICENSE-JETBRAINS-MONO). Registering
your own font with `Foliage::font` does not remove it; the bundled face remains the default.
