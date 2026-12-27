// Shaded faces and edge lines of the bodies in view, and the same geometry drawn as numbers
// for picking.
//
// Every vertex carries a tag: the body's index in bits 18 to 29 and the number of its
// face, edge or vertex in the lower 18. A face's tag has bit 31 set if the face is drawn as
// a preview; the bit is taken off before the tag is compared or picked.

struct View {
    // Model space to clip space.
    view_projection: mat4x4<f32>,
    // The direction from the model towards the light, in model space.
    to_light: vec4<f32>,
    // Face colour (sRGB encoded), and in `a` the share of light that is ambient.
    face: vec4<f32>,
    // Edge colour (sRGB encoded).
    edge: vec4<f32>,
    // The tint of a face under the pointer and of a selected face; `a` is its strength.
    hover: vec4<f32>,
    selected: vec4<f32>,
    // The tint of a face drawn as a preview; `a` is its strength.
    preview: vec4<f32>,
    // The section plane: a point p is cut away where dot(p, xyz) > w.
    clip: vec4<f32>,
    // `x`: how many entries of `marked` are in use; `y`: 1 if the section plane is on.
    count: vec4<u32>,
    // Marked faces: `x` the tag, `y` 1 for under the pointer, 2 for selected.
    marked: array<vec4<u32>, 16>,
}

@group(0) @binding(0) var<uniform> view: View;

struct Shaded {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) @interpolate(flat) tag: u32,
    @location(2) @interpolate(flat) body_colour: u32,
    @location(3) world: vec3<f32>,
}

// True where the section plane cuts this point away.
fn cut_away(world: vec3<f32>) -> bool {
    return view.count.y == 1u && dot(world, view.clip.xyz) > view.clip.w;
}

@vertex
fn face_vertex(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tag: u32,
    @location(3) body_colour: u32,
) -> Shaded {
    var out: Shaded;
    out.clip = view.view_projection * vec4<f32>(position, 1.0);
    out.normal = normal;
    out.tag = tag;
    out.body_colour = body_colour;
    out.world = position;
    return out;
}

@fragment
fn face_fragment(in: Shaded, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if cut_away(in.world) {
        discard;
    }
    // Seen from inside through the cut: the cut face, in one flat colour.
    if view.count.y == 1u && !front {
        return vec4<f32>(0.82, 0.38, 0.22, 1.0);
    }
    var colour = view.face.rgb;
    // A body with a colour of its own (its top byte is set) is drawn in it.
    if (in.body_colour >> 24u) != 0u {
        colour = vec3<f32>(
            f32(in.body_colour & 0xffu),
            f32((in.body_colour >> 8u) & 0xffu),
            f32((in.body_colour >> 16u) & 0xffu),
        ) / 255.0;
    }
    let tag = in.tag & 0x7fffffffu;
    if (in.tag >> 31u) == 1u {
        colour = mix(colour, view.preview.rgb, view.preview.a);
    }
    for (var i = 0u; i < view.count.x; i++) {
        if view.marked[i].x == tag {
            if view.marked[i].y == 1u {
                colour = mix(colour, view.hover.rgb, view.hover.a);
            } else {
                colour = mix(colour, view.selected.rgb, view.selected.a);
            }
        }
    }
    let ambient = view.face.a;
    let towards = max(dot(normalize(in.normal), view.to_light.xyz), 0.0);
    // Colours come and go sRGB encoded; the light is applied to linear values.
    let linear = pow(colour, vec3<f32>(2.2)) * (ambient + (1.0 - ambient) * towards);
    return vec4<f32>(pow(linear, vec3<f32>(1.0 / 2.2)), 1.0);
}

// A face of the preview drawn over the model: the preview tint, lit, see-through.
@fragment
fn ghost_fragment(in: Shaded) -> @location(0) vec4<f32> {
    if cut_away(in.world) {
        discard;
    }
    let ambient = view.face.a;
    let towards = max(dot(normalize(in.normal), view.to_light.xyz), 0.0);
    // Material a preview adds or removes brings its own colour (the body's); the faces of
    // a preview over the model use the preview tint.
    var tint = view.preview.rgb;
    if (in.body_colour >> 24u) != 0u {
        tint = vec3<f32>(
            f32(in.body_colour & 0xffu),
            f32((in.body_colour >> 8u) & 0xffu),
            f32((in.body_colour >> 16u) & 0xffu),
        ) / 255.0;
    }
    let linear = pow(tint, vec3<f32>(2.2)) * (ambient + (1.0 - ambient) * towards);
    return vec4<f32>(pow(linear, vec3<f32>(1.0 / 2.2)), 0.45);
}

struct Tagged {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) tag: u32,
    @location(1) world: vec3<f32>,
}

// Edge lines and vertex points.
@vertex
fn tagged_vertex(@location(0) position: vec3<f32>, @location(1) tag: u32) -> Tagged {
    var out: Tagged;
    out.clip = view.view_projection * vec4<f32>(position, 1.0);
    out.tag = tag;
    out.world = position;
    return out;
}

// Vertex points for picking, a hair nearer than the edges that end in them, so that the
// edges do not hide them.
@vertex
fn point_vertex(@location(0) position: vec3<f32>, @location(1) tag: u32) -> Tagged {
    var out: Tagged;
    out.clip = view.view_projection * vec4<f32>(position, 1.0);
    out.clip.z -= 0.0005 * out.clip.w;
    out.tag = tag;
    out.world = position;
    return out;
}

@fragment
fn edge_fragment(in: Tagged) -> @location(0) vec4<f32> {
    if cut_away(in.world) {
        discard;
    }
    return view.edge;
}

// Picking: the tag with the kind of thing in the top two bits (0 face, 1 edge, 2 vertex).
@fragment
fn pick_face(in: Shaded) -> @location(0) u32 {
    if cut_away(in.world) {
        discard;
    }
    return in.tag & 0x7fffffffu;
}

@fragment
fn pick_edge(in: Tagged) -> @location(0) u32 {
    if cut_away(in.world) {
        discard;
    }
    return in.tag | (1u << 30u);
}

@fragment
fn pick_vertex(in: Tagged) -> @location(0) u32 {
    if cut_away(in.world) {
        discard;
    }
    return in.tag | (2u << 30u);
}
