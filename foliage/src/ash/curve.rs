//! Turning a curve into the form the GPU draws it from, and holding every curve's pieces.
//!
//! # Why the pieces are on a texture
//!
//! A curve is drawn as a quad round each of its pieces, and each pixel of each is measured against
//! every one of its pieces, so the vertex stage has to be able to read where each piece is and the
//! fragment stage all of them -- and a course has as many as it has. An instance
//! cannot carry that many: under the limits web and Android are held to an instance is at most 255
//! bytes, and 15 values reach the fragment stage, which is room for four pieces or so. A storage
//! buffer would be the plain answer, and those limits have none. A uniform buffer would do, but it
//! is 16 KiB to a binding, so a frame with more pieces than that would have to be cut into draws.
//! A texture of floats has room for thousands of curves, is read by every target foliage draws on,
//! and binds once.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use core::f32::consts::PI;
use tracing::error;
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingResource, BindingType, Extent3d, Origin3d, ShaderStages,
    TexelCopyBufferLayout, TexelCopyTextureInfo, Texture, TextureAspect, TextureDescriptor,
    TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureViewDescriptor,
    TextureViewDimension,
};

use crate::ash::line::feather;
use crate::color::Color;
use crate::curve::{Course, CurveInstance, Laid, Piece};
use crate::elm::Key;
use crate::ginkgo::Ginkgo;
use crate::line::Cap;

/// How many texels one piece takes. `curve.wgsl` says the same.
const TEXELS: u32 = 3;
/// How many texels each curve has room for: a block, whatever it uses of it, so a curve whose
/// course changes is written where it already is.
const BLOCK: u32 = Course::MOST as u32 * TEXELS;
/// How many texels a row of the texture holds. `curve.wgsl` says the same.
const ROW: u32 = 4 * BLOCK;
/// How many curves' blocks a row holds. A block never runs from one row onto the next.
const PER_ROW: u32 = ROW / BLOCK;
/// How many rows the texture starts with, doubled whenever it fills.
const ROWS: u32 = 16;

/// One curve, in the form the GPU takes it: where its pieces are, and how thick it is and how its
/// ends are finished.
///
/// Drawn as a quad round each of its pieces rather than one round all of it: the rectangle a long
/// curve spans is mostly not the curve -- a wire across a sheet on the diagonal is a thin stroke
/// through a large square -- and every pixel drawn is measured against every piece. The quads
/// overlap where pieces meet, and each draws the whole curve wherever it reaches, so a pixel two of
/// them cover is drawn by the first only (see [`Recipe::quads`](crate::ash::quad::Recipe)).
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct CurveQuad {
    pub(crate) color: Color,
    /// Where the box's top-left corner is on the surface, then half the weight, then half the
    /// coverage ramp.
    pub(crate) frame: [f32; 4],
    /// Where the course starts and the way out of it from there, and where it ends and the way on:
    /// what a butt end is cut square across.
    pub(crate) head: [f32; 4],
    pub(crate) tail: [f32; 4],
    /// The first of its texels, how many pieces it has, and whether its ends are cut square.
    pub(crate) pieces: [u32; 3],
    /// How it and everything it is drawn inside of are turned and scaled where it is drawn.
    pub(crate) pose: crate::pose::Affine,
}

impl CurveQuad {
    /// What `instance` draws as, on a display of this density, with its pieces held from `first`
    /// -- or nothing, where there was no room to hold them.
    pub(crate) fn new(instance: CurveInstance, first: Option<u32>, scale: f32) -> Self {
        let laid = &instance.laid;
        let half = instance.weight / 2.0;
        // A point is a dot with round ends, and nothing with butt ones: what a line of no length
        // draws.
        let count = match first {
            Some(_) if !(laid.dot && instance.cap == Cap::Butt) => laid.count as u32,
            _ => 0,
        };
        let [head, tail] = laid.ends.unwrap_or_default();
        let butt = instance.cap == Cap::Butt && laid.ends.is_some();
        Self {
            color: instance.color,
            frame: [
                instance.origin.x,
                instance.origin.y,
                half,
                // One device pixel as drawn, as a line's is and for the same reasons: a curve runs
                // at every angle, and a ramp taken from `fwidth` would be wider on its diagonals
                // than on its sides.
                feather(half, scale * instance.pose.magnification()),
            ],
            head,
            tail,
            pieces: [first.unwrap_or(0), count, butt as u32],
            pose: instance.pose,
        }
    }
}

/// The texels a curve's pieces are written as, three each: what it is, in two, then the rectangle
/// round it -- left, top, right and bottom -- which its quad is drawn over.
///
/// A straight piece is its two ends. An arc is its centre and which way its middle points, then
/// where its end is once that middle points along `x`, and its radius: cosines and sines rather
/// than angles, because the shader folds every fragment across the arc's middle and compares it
/// against the end -- a turn and a cross product given these, and a trigonometric call per fragment
/// given the angles. The last number says which of the two it is.
pub(crate) fn texels(laid: &Laid) -> Vec<[f32; 4]> {
    laid.pieces[..laid.count]
        .iter()
        .flat_map(|piece| match *piece {
            Piece::Line { from, to } => {
                [[from[0], from[1], to[0], to[1]], [0.0; 4], piece.bounds()]
            }
            Piece::Arc {
                centre,
                radius,
                from,
                turn,
            } => {
                let (middle_sin, middle_cos) = (from + turn / 2.0).sin_cos();
                let reach = turn.abs() / 2.0;
                // The whole circle has its end half a turn from its middle, stated outright rather
                // than taken from the sine of half a turn, which in floating point is not quite
                // zero -- and a sine a hair below zero puts a pinhole in it where it is measured
                // from.
                let (end_sin, end_cos) = match reach >= PI {
                    true => (0.0, -1.0),
                    false => reach.sin_cos(),
                };
                [
                    [centre[0], centre[1], middle_cos, middle_sin],
                    [end_cos, end_sin, radius, 1.0],
                    piece.bounds(),
                ]
            }
        })
        .collect()
}

/// Every curve's pieces, on one texture: a block for each curve held.
pub(crate) struct Courses {
    texture: Texture,
    layout: BindGroupLayout,
    binding: BindGroup,
    rows: u32,
    held: HashMap<Key, Held>,
    /// Blocks let go of, for the next curve to take.
    free: Vec<u32>,
    /// How many blocks have ever been handed out, which is where the next new one is.
    next: u32,
    /// Whether the texture has run out, so the report is made once rather than per curve.
    full: bool,
}

/// One curve's block, and what is written in it -- kept for a texture that grows to be written
/// again, and so a curve that moved without changing its course writes nothing.
struct Held {
    block: u32,
    texels: Vec<[f32; 4]>,
}

impl Courses {
    pub(crate) fn new(ginkgo: &Ginkgo) -> Self {
        let layout = ginkgo
            .device()
            .create_bind_group_layout(&BindGroupLayoutDescriptor {
                label: Some("courses"),
                entries: &[BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX_FRAGMENT,
                    // Read texel by texel and never filtered: a blend of two pieces is not a piece.
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: false },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }],
            });
        let (texture, binding) = sheet(ginkgo, &layout, ROWS);
        Self {
            texture,
            layout,
            binding,
            rows: ROWS,
            held: HashMap::new(),
            free: Vec::new(),
            next: 0,
            full: false,
        }
    }

    /// Holds `texels` as `key`'s pieces, writing them only where they changed, and says where the
    /// first of them is. `None` if there is no room for another curve.
    pub(crate) fn hold(&mut self, ginkgo: &Ginkgo, key: Key, texels: Vec<[f32; 4]>) -> Option<u32> {
        if let Some(held) = self.held.get_mut(&key) {
            if held.texels != texels {
                write(ginkgo, &self.texture, held.block, &texels);
                held.texels = texels;
            }
            return Some(first(held.block));
        }
        let block = match self.free.pop() {
            Some(block) => block,
            None => {
                if self.next == self.rows * PER_ROW && !self.grow(ginkgo) {
                    return None;
                }
                self.next += 1;
                self.next - 1
            }
        };
        write(ginkgo, &self.texture, block, &texels);
        self.held.insert(key, Held { block, texels });
        Some(first(block))
    }

    /// Lets go of `key`'s block.
    pub(crate) fn release(&mut self, key: Key) {
        if let Some(held) = self.held.remove(&key) {
            self.free.push(held.block);
        }
    }

    /// Lets go of every block, for the next batch to state every curve again.
    pub(crate) fn forget(&mut self) {
        self.held.clear();
        self.free.clear();
        self.next = 0;
    }

    /// The layout the curve pipeline declares at group 1.
    pub(crate) fn layout(&self) -> &BindGroupLayout {
        &self.layout
    }

    /// The texture, as a pass binds it.
    pub(crate) fn binding(&self) -> &BindGroup {
        &self.binding
    }

    /// Twice the rows, with everything held written again. False if the device will not have a
    /// texture that tall.
    fn grow(&mut self, ginkgo: &Ginkgo) -> bool {
        let rows = self.rows * 2;
        if rows > ginkgo.device().limits().max_texture_dimension_2d {
            if !self.full {
                self.full = true;
                error!(
                    held = self.held.len(),
                    "the curve texture is full: further curves will not draw"
                );
            }
            return false;
        }
        let (texture, binding) = sheet(ginkgo, &self.layout, rows);
        for held in self.held.values() {
            write(ginkgo, &texture, held.block, &held.texels);
        }
        self.texture = texture;
        self.binding = binding;
        self.rows = rows;
        true
    }
}

/// Where block `block`'s first texel is, counted along the rows.
fn first(block: u32) -> u32 {
    (block / PER_ROW) * ROW + (block % PER_ROW) * BLOCK
}

/// A texture of `rows` rows, and its binding.
fn sheet(ginkgo: &Ginkgo, layout: &BindGroupLayout, rows: u32) -> (Texture, BindGroup) {
    let device = ginkgo.device();
    let texture = device.create_texture(&TextureDescriptor {
        label: Some("courses"),
        size: Extent3d {
            width: ROW,
            height: rows,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba32Float,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&TextureViewDescriptor::default());
    let binding = device.create_bind_group(&BindGroupDescriptor {
        label: Some("courses"),
        layout,
        entries: &[BindGroupEntry {
            binding: 0,
            resource: BindingResource::TextureView(&view),
        }],
    });
    (texture, binding)
}

/// Writes `texels` at the start of block `block`.
fn write(ginkgo: &Ginkgo, texture: &Texture, block: u32, texels: &[[f32; 4]]) {
    if texels.is_empty() {
        return;
    }
    ginkgo.queue().write_texture(
        TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: Origin3d {
                x: (block % PER_ROW) * BLOCK,
                y: block / PER_ROW,
                z: 0,
            },
            aspect: TextureAspect::All,
        },
        bytemuck::cast_slice(texels),
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(texels.len() as u32 * size_of::<[f32; 4]>() as u32),
            rows_per_image: Some(1),
        },
        Extent3d {
            width: texels.len() as u32,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
}

#[cfg(test)]
mod tests {
    use core::f32::consts::{FRAC_PI_2, TAU};

    use super::*;
    use crate::coordinate::Position;
    use crate::pose::Affine;

    fn curve(course: Course, cap: Cap) -> CurveInstance {
        CurveInstance {
            origin: Position::new(10.0, 20.0),
            color: Color::rgb(1.0, 1.0, 1.0),
            laid: course.laid(),
            weight: 2.0,
            cap,
            pose: Affine::IDENTITY,
        }
    }

    /// The whole circle's end is exactly half a turn round, and it has no ends to cut, whatever it
    /// was told: either way there is no seam in it.
    #[test]
    fn a_whole_circle_has_no_seam() {
        for (from, to) in [(0.0, TAU), (1.0, 1.0 + TAU), (0.0, 3.0 * TAU)] {
            let instance = curve(
                Course::arc(Position::new(20.0, 20.0), 10.0, from, to),
                Cap::Butt,
            );
            let texels = texels(&instance.laid);
            assert_eq!([texels[1][0], texels[1][1]], [-1.0, 0.0]);
            assert_eq!(CurveQuad::new(instance, Some(0), 1.0).pieces[2], 0);
        }
    }

    /// A point with butt ends draws nothing, and with round ones it is a dot.
    #[test]
    fn a_point_is_a_dot_only_with_round_ends() {
        let none = Course::arc(Position::new(20.0, 20.0), 10.0, 1.0, 1.0);
        assert_eq!(
            CurveQuad::new(curve(none.clone(), Cap::Butt), Some(0), 1.0).pieces[1],
            0
        );
        assert_eq!(
            CurveQuad::new(curve(none, Cap::Round), Some(0), 1.0).pieces[1],
            1
        );
    }

    /// Each piece is written with the rectangle round it, in the box's own pixels, which the
    /// vertex stage widens by half the weight and a pixel for the ramp: a quarter round (20, 20) of
    /// radius 10 from three o'clock to six.
    #[test]
    fn a_curve_is_drawn_only_round_its_pieces() {
        let instance = curve(
            Course::arc(Position::new(20.0, 20.0), 10.0, 0.0, FRAC_PI_2),
            Cap::Butt,
        );
        let bounds = texels(&instance.laid)[2];
        let expected = [20.0, 20.0, 30.0, 30.0];
        for (edge, expected) in bounds.iter().zip(expected) {
            assert!((edge - expected).abs() < 1.0e-4, "{bounds:?}");
        }
        let quad = CurveQuad::new(instance, Some(64), 1.0);
        assert_eq!(quad.pieces, [64, 1, 1]);
        assert_eq!([quad.frame[0], quad.frame[1]], [10.0, 20.0]);
    }

    /// The ramp is one device pixel as drawn, as a line's is.
    #[test]
    fn a_curve_feathers_one_pixel_as_drawn() {
        let at = |scale: f32| {
            CurveQuad::new(
                curve(Course::arc(Position::default(), 5.0, 0.0, 1.0), Cap::Butt),
                Some(0),
                scale,
            )
            .frame[3]
        };
        assert_eq!(at(1.0), 0.5);
        assert_eq!(at(2.0), 0.25);
    }

    /// The shader reads the texture laid out as it is written.
    #[test]
    fn the_shader_reads_the_texture_as_it_is_written() {
        let shader = include_str!("curve.wgsl");
        assert!(shader.contains(&format!("const TEXELS: u32 = {TEXELS}u;")));
        assert!(shader.contains(&format!("const ROW: u32 = {ROW}u;")));
    }

    /// Blocks are handed out along the rows, a whole number to a row.
    #[test]
    fn a_block_starts_where_the_one_before_it_ends() {
        assert_eq!(first(0), 0);
        assert_eq!(first(1), BLOCK);
        assert_eq!(first(PER_ROW), ROW);
    }
}
