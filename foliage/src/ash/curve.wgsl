@group(0) @binding(0)
var<uniform> viewport: mat4x4<f32>;

// Every curve's pieces, two texels each, a block of them to a curve. A straight piece is its two
// ends, then nothing. An arc is its centre and which way its middle points, then where its end is
// once that middle points along x, its radius, and a one saying it is an arc.
@group(1) @binding(0)
var courses: texture_2d<f32>;

// How many texels a row of the texture holds. The backend says the same.
const ROW: u32 = 256u;

struct Vertex {
    // The unit quad, one corner per vertex.
    @location(0) corner: vec2<f32>,
    // Per instance: left, top, right and bottom of what is drawn, in the box's own pixels.
    @location(1) extent: vec4<f32>,
    @location(2) color: vec4<f32>,
    // Where the box's top-left corner is, then half the weight, then half the coverage ramp.
    @location(3) frame: vec4<f32>,
    // Where the course starts and the way out of it, then where it ends and the way on.
    @location(4) head: vec4<f32>,
    @location(5) tail: vec4<f32>,
    // The first of its texels, how many pieces it has, and whether its ends are cut square.
    @location(6) pieces: vec3<u32>,
    // Per instance, and the backend's own: where the element's rank placed it in the stack.
    @location(7) depth: f32,
    // Per instance: how it and everything it is drawn inside of are turned and scaled.
    @location(8) pose: vec4<f32>,
    @location(9) pose_offset: vec2<f32>,
};

struct Fragment {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    // Where this fragment falls, in logical pixels from the box's top-left corner -- the course's
    // own terms. Carried rather than recovered from `position`, which is in device pixels.
    @location(1) local: vec2<f32>,
    // Half the weight, then half the coverage ramp.
    @location(2) @interpolate(flat) stroke: vec2<f32>,
    @location(3) @interpolate(flat) head: vec4<f32>,
    @location(4) @interpolate(flat) tail: vec4<f32>,
    @location(5) @interpolate(flat) pieces: vec3<u32>,
};

@vertex
fn vertex_entry(vertex: Vertex) -> Fragment {
    let local = mix(vertex.extent.xy, vertex.extent.zw, vertex.corner);
    return Fragment(
        viewport * vec4<f32>(posed(vertex.frame.xy + local, vertex.pose, vertex.pose_offset), vertex.depth, 1.0),
        vertex.color,
        local,
        vertex.frame.zw,
        vertex.head,
        vertex.tail,
        vertex.pieces,
    );
}

fn texel(index: u32) -> vec4<f32> {
    return textureLoad(courses, vec2<i32>(i32(index % ROW), i32(index / ROW)), 0);
}

// How far `p` is from a straight piece's centreline, ends and all.
fn from_line(p: vec2<f32>, start: vec2<f32>, end: vec2<f32>) -> f32 {
    let run = end - start;
    let squared = dot(run, run);
    let along = select(0.0, clamp(dot(p - start, run) / squared, 0.0, 1.0), squared > 0.0);
    return length(p - start - run * along);
}

// How far `p` is from an arc's centreline, ends and all. Turned so the arc's middle points along x,
// then folded across that axis: what is drawn is symmetric about its middle, so the half of it on
// this side answers for both, and the end on this side is the only one there is to measure to.
fn from_arc(p: vec2<f32>, centre: vec2<f32>, middle: vec2<f32>, end: vec2<f32>, radius: f32) -> f32 {
    let offset = p - centre;
    let folded = vec2<f32>(
        dot(offset, middle),
        abs(offset.y * middle.x - offset.x * middle.y),
    );
    // Whether the fragment is turned less far from the middle than the end is. Both are on the
    // same side of the fold, so this is the sign of their cross product -- and a whole circle's
    // end, half a turn round, has everything within it.
    let within = folded.x * end.y - folded.y * end.x >= 0.0;
    return select(length(folded - end * radius), abs(length(folded) - radius), within);
}

// How far past a butt end `p` is, along the way on from it: what cuts the stroke square there.
// Only near the end, within `reach` of it, so a course that comes back past one of its own ends is
// not cut where it does.
fn cut(p: vec2<f32>, end: vec4<f32>, reach: f32) -> f32 {
    let offset = p - end.xy;
    return select(-1.0e6, dot(offset, end.zw), dot(offset, offset) < reach * reach);
}

@fragment
fn fragment_entry(frag: Fragment) -> @location(0) vec4<f32> {
    // The nearest of every piece. One field for the whole course, so where two pieces meet there is
    // nothing to see: a run of strokes drawn one over another doubles its coverage where they
    // overlap, and this has one distance to every pixel.
    var nearest = 1.0e6;
    for (var piece = 0u; piece < frag.pieces.y; piece = piece + 1u) {
        let at = frag.pieces.x + 2u * piece;
        let one = texel(at);
        let two = texel(at + 1u);
        if (two.w > 0.5) {
            nearest = min(nearest, from_arc(frag.local, one.xy, one.zw, two.xy, two.z));
        } else {
            nearest = min(nearest, from_line(frag.local, one.xy, one.zw));
        }
    }
    let half = frag.stroke.x;
    let feather = frag.stroke.y;
    // Every piece is measured with round ends, which is what a course turning a corner wants, and
    // what its two ends are unless they are cut square here.
    var d = nearest - half;
    if (frag.pieces.z != 0u) {
        // Far enough to take off the round end of a piece shorter than half the weight before the
        // last, which reaches past the last piece's end.
        let reach = 2.0 * (half + feather);
        d = max(d, cut(frag.local, frag.head, reach));
        d = max(d, cut(frag.local, frag.tail, reach));
    }
    // Half the coverage ramp, stated by the backend, and linear rather than smoothstep -- a line's
    // ramp, for a line's reasons: a thin stroke's apparent weight is the sum of the pixels it lands
    // across, and a curve lands across them at every angle there is.
    let coverage = clamp(-d / (2.0 * feather) + 0.5, 0.0, 1.0);
    return vec4<f32>(frag.color.rgb, frag.color.a * coverage);
}
