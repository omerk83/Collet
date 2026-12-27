//! The renderer on a real graphics device, into a texture that is read back.
//!
//! A machine without any graphics adapter (hardware or software) skips these tests with a
//! note, unless the environment variable `COLLET_REQUIRE_GPU` is set: CI sets it where it
//! provides an adapter.

use collet_kernel_api::{EdgeId, FaceId, Mesh, Polyline};
use collet_viewport::{
    BodyGeometry, Camera, Filter, Kind, Mark, Pick, Renderer, StandardView, Style,
};

/// The tests take turns on the graphics card. Two of them creating a device at the same time in
/// one program made the NVIDIA driver on the Windows PC spin forever in about a third of the runs
/// (one thread at 100 percent, no progress); one at a time never did, in 70 runs.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn gpu() -> Option<(
    wgpu::Device,
    wgpu::Queue,
    std::sync::MutexGuard<'static, ()>,
)> {
    let turn = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle().with_env());
    let adapter = [false, true].into_iter().find_map(|fallback| {
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            force_fallback_adapter: fallback,
            ..wgpu::RequestAdapterOptions::default()
        }))
        .ok()
    });
    let Some(adapter) = adapter else {
        assert!(
            std::env::var_os("COLLET_REQUIRE_GPU").is_none(),
            "COLLET_REQUIRE_GPU is set, but there is no graphics adapter"
        );
        eprintln!("skipped: no graphics adapter on this machine");
        return None;
    };
    println!("adapter: {:?}", adapter.get_info());
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
    Some((device, queue, turn))
}

/// A block from the origin to (40, 20, 10): one face per side, twelve edges.
fn block() -> Mesh {
    let (x, y, z) = (40.0, 20.0, 10.0);
    let positions = vec![
        [0.0, 0.0, 0.0],
        [x, 0.0, 0.0],
        [x, y, 0.0],
        [0.0, y, 0.0],
        [0.0, 0.0, z],
        [x, 0.0, z],
        [x, y, z],
        [0.0, y, z],
    ];
    // Each side as four corners, counter-clockwise seen from outside.
    let sides = [
        [0, 3, 2, 1],
        [4, 5, 6, 7],
        [0, 1, 5, 4],
        [1, 2, 6, 5],
        [2, 3, 7, 6],
        [3, 0, 4, 7],
    ];
    let mut mesh = Mesh {
        positions: positions.clone(),
        ..Mesh::default()
    };
    for (face, [a, b, c, d]) in sides.into_iter().enumerate() {
        mesh.triangles.extend([[a, b, c], [a, c, d]]);
        mesh.triangle_face.extend([FaceId(face as u32); 2]);
    }
    let pairs = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    for (edge, (a, b)) in pairs.into_iter().enumerate() {
        mesh.edges.push(Polyline {
            edge: EdgeId(edge as u32),
            points: vec![positions[a], positions[b]],
        });
    }
    mesh
}

struct Picture {
    pixels: Vec<u8>,
    size: [u32; 2],
}

impl Picture {
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.size[0] + x) * 4) as usize;
        [self.pixels[i], self.pixels[i + 1], self.pixels[i + 2]]
    }

    /// Writes the picture where a person can look at it, if `COLLET_PICTURES` names a folder.
    fn save(&self, name: &str) {
        let Some(folder) = std::env::var_os("COLLET_PICTURES") else {
            return;
        };
        let mut data = format!("P6\n{} {}\n255\n", self.size[0], self.size[1]).into_bytes();
        for pixel in self.pixels.chunks(4) {
            data.extend_from_slice(&pixel[..3]);
        }
        let path = std::path::Path::new(&folder).join(format!("{name}.ppm"));
        std::fs::write(path, data).expect("writes the picture");
    }
}

fn brightness(pixel: [u8; 3]) -> u32 {
    pixel.iter().map(|c| u32::from(*c)).sum()
}

fn far(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).any(|(a, b)| a.abs_diff(b) > 12)
}

#[test]
fn a_block_is_drawn_shaded_with_its_edges() {
    let Some((device, queue, _turn)) = gpu() else {
        return;
    };
    let mut renderer = Renderer::new(&device);
    let style = Style::default();
    let size = [320, 200];
    let aspect = 1.6;

    // Nothing to draw: the background everywhere.
    let mut camera = Camera::default();
    renderer.render(&device, &queue, size, &camera, &style, &[]);
    let (pixels, read) = renderer.read(&device, &queue).expect("reads back");
    assert_eq!(read, size);
    let empty = Picture { pixels, size };
    let background = empty.at(0, 0);
    assert_eq!(empty.at(160, 100), background);
    assert_eq!(empty.at(319, 199), background);
    assert!(
        brightness(background) > 600,
        "a light background: {background:?}"
    );

    renderer.set_bodies(&device, &[BodyGeometry::of(&block())]);
    let bounds = renderer.bounds().expect("a block");

    // From the front the block is a rectangle twice as wide as the margin leaves room for:
    // 40 by 10, centred.
    camera.look(StandardView::Front);
    camera.fit(bounds, aspect);
    renderer.render(&device, &queue, size, &camera, &style, &[]);
    let (pixels, _) = renderer.read(&device, &queue).expect("reads back");
    let front = Picture { pixels, size };
    front.save("block-front");
    let pixel_of = |camera: &Camera, point: [f64; 3]| {
        let p = camera.project(point.into(), aspect);
        (
            ((p.x + 1.0) / 2.0 * f64::from(size[0])).round() as u32,
            ((1.0 - p.y) / 2.0 * f64::from(size[1])).round() as u32,
        )
    };
    let (cx, cy) = pixel_of(&camera, [20.0, 0.0, 5.0]);
    assert_eq!((cx, cy), (160, 100));
    let face = front.at(cx, cy);
    assert!(
        far(face, background),
        "the face is not the background: {face:?}"
    );
    // Just inside the silhouette it is face, just outside it is background.
    let (left, top) = pixel_of(&camera, [0.0, 0.0, 10.0]);
    assert!(!far(front.at(left + 6, top + 6), face));
    assert_eq!(front.at(left - 6, top + 6), background);
    assert_eq!(front.at(left + 6, top - 6), background);
    assert_eq!(front.at(2, 2), background);
    // The outline is an edge: darker than the face, somewhere within a pixel of where the
    // geometry puts it.
    let darkest = |picture: &Picture, x: u32, y: u32| {
        (y - 1..=y + 1)
            .flat_map(|y| (x - 1..=x + 1).map(move |x| (x, y)))
            .map(|(x, y)| brightness(picture.at(x, y)))
            .min()
            .unwrap_or(0)
    };
    assert!(
        darkest(&front, cx, top) + 150 < brightness(face),
        "the top edge"
    );
    assert!(
        darkest(&front, left, cy) + 150 < brightness(face),
        "the left edge"
    );

    // From the isometric corner three faces show, each lit differently, the top brightest.
    camera.look(StandardView::Isometric);
    camera.fit(bounds, aspect);
    renderer.render(&device, &queue, size, &camera, &style, &[]);
    let (pixels, _) = renderer.read(&device, &queue).expect("reads back");
    let iso = Picture { pixels, size };
    iso.save("block-isometric");
    let sample = |point: [f64; 3]| {
        let (x, y) = pixel_of(&camera, point);
        iso.at(x, y)
    };
    let top_face = sample([20.0, 10.0, 10.0]);
    let front_face = sample([20.0, 0.0, 5.0]);
    let right_face = sample([40.0, 10.0, 5.0]);
    for (name, face) in [
        ("top", top_face),
        ("front", front_face),
        ("right", right_face),
    ] {
        assert!(far(face, background), "{name} face: {face:?}");
    }
    assert!(far(top_face, front_face) && far(front_face, right_face) && far(top_face, right_face));
    assert!(brightness(top_face) > brightness(front_face));
    assert!(brightness(top_face) > brightness(right_face));
    // The edge between the top and the front face is drawn although both faces are there.
    let (ex, ey) = pixel_of(&camera, [20.0, 0.0, 10.0]);
    assert!(
        darkest(&iso, ex, ey) + 150 < brightness(front_face),
        "an inner edge"
    );

    // A new size gives a new picture of that size.
    renderer.render(&device, &queue, [64, 48], &camera, &style, &[]);
    let (pixels, read) = renderer.read(&device, &queue).expect("reads back");
    assert_eq!(read, [64, 48]);
    assert_eq!(pixels.len(), 64 * 48 * 4);
}

#[test]
fn what_is_under_the_pointer() {
    let Some((device, queue, _turn)) = gpu() else {
        return;
    };
    let mut renderer = Renderer::new(&device);
    let style = Style::default();
    let size = [320, 200];
    let aspect = 1.6;
    let everything = Filter::default();
    let mesh = block();
    let corners = mesh.positions.clone();
    let geometry = BodyGeometry::of(&mesh).with_vertices(corners);

    // Nothing drawn yet, then nothing but background.
    assert_eq!(renderer.pick(&device, &queue, [10, 10], everything), None);
    let mut camera = Camera::default();
    renderer.render(&device, &queue, size, &camera, &style, &[]);
    assert_eq!(renderer.pick(&device, &queue, [160, 100], everything), None);

    // Two bodies: the block, and the same block 30 mm farther back as body 1, exactly
    // behind it from the front, so that body 0 is what is seen.
    let mut behind = block();
    for point in &mut behind.positions {
        point[1] += 30.0;
    }
    for point in behind.edges.iter_mut().flat_map(|e| &mut e.points) {
        point[1] += 30.0;
    }
    let behind = BodyGeometry::of(&behind).with_vertices(behind.positions.clone());
    renderer.set_bodies(&device, &[geometry, behind]);
    camera.look(StandardView::Front);
    camera.fit(renderer.bounds().expect("blocks"), aspect);
    renderer.render(&device, &queue, size, &camera, &style, &[]);
    let pixel_of = |point: [f64; 3]| {
        let p = camera.project(point.into(), aspect);
        [
            ((p.x + 1.0) / 2.0 * f64::from(size[0])).round() as u32,
            ((1.0 - p.y) / 2.0 * f64::from(size[1])).round() as u32,
        ]
    };
    let found = |kind, id| Some(Pick { body: 0, kind, id });
    let [cx, cy] = pixel_of([20.0, 0.0, 5.0]);
    let [left, top] = pixel_of([0.0, 0.0, 10.0]);
    let mut pick = |x: u32, y: u32, filter| renderer.pick(&device, &queue, [x, y], filter);

    // The front face is face 2 of the block; its top edge is edge 4; its top left corner is
    // vertex 4.
    assert_eq!(pick(cx, cy, everything), found(Kind::Face, 2));
    assert_eq!(pick(cx, top, everything), found(Kind::Edge, 4));
    assert_eq!(
        pick(cx, top + 3, everything),
        found(Kind::Edge, 4),
        "near is enough"
    );
    assert_eq!(
        pick(cx, top + 12, everything),
        found(Kind::Face, 2),
        "far is not"
    );
    assert_eq!(pick(left, top, everything), found(Kind::Vertex, 4));
    assert_eq!(pick(left + 2, top + 2, everything), found(Kind::Vertex, 4));
    // Outside the silhouette but within reach of the edge: still the edge. Farther: nothing.
    assert_eq!(pick(cx, top - 3, everything), found(Kind::Edge, 4));
    assert_eq!(pick(cx, top - 12, everything), None);
    assert_eq!(pick(2, 2, everything), None);
    assert_eq!(pick(5000, 2, everything), None, "outside the picture");

    // Filters pass over what they leave out.
    let no_edges = Filter {
        edges: false,
        ..everything
    };
    assert_eq!(pick(cx, top + 3, no_edges), found(Kind::Face, 2));
    let no_vertices = Filter {
        vertices: false,
        ..everything
    };
    assert_eq!(
        pick(left, top + 2, no_vertices).map(|p| p.kind),
        Some(Kind::Edge)
    );
    let only_vertices = Filter {
        faces: false,
        edges: false,
        vertices: true,
        planes: false,
        axes: false,
        sketches: false,
    };
    assert_eq!(pick(cx, cy, only_vertices), None);

    // A marked face is tinted; the others are not.
    let (plain, _) = renderer.read(&device, &queue).expect("reads back");
    let front = Pick {
        body: 0,
        kind: Kind::Face,
        id: 2,
    };
    for mark in [Mark::Hover, Mark::Selected] {
        renderer.render(&device, &queue, size, &camera, &style, &[(front, mark)]);
        let (pixels, _) = renderer.read(&device, &queue).expect("reads back");
        let at = |pixels: &[u8]| {
            let i = ((cy * size[0] + cx) * 4) as usize;
            [pixels[i], pixels[i + 1], pixels[i + 2]]
        };
        assert!(far(at(&pixels), at(&plain)), "{mark:?}");
        assert!(at(&pixels)[0] > at(&pixels)[2], "{mark:?}: a warm tint");
    }
    // Marking a face of the hidden body changes nothing that is seen.
    let hidden = Pick { body: 1, ..front };
    renderer.render(
        &device,
        &queue,
        size,
        &camera,
        &style,
        &[(hidden, Mark::Selected)],
    );
    let (pixels, _) = renderer.read(&device, &queue).expect("reads back");
    assert_eq!(pixels, plain);
}

#[test]
fn a_section_plane_cuts_the_block_open_and_shows_a_flat_cap() {
    let Some((device, queue, _turn)) = gpu() else {
        return;
    };
    let mut renderer = Renderer::new(&device);
    renderer.set_bodies(&device, &[BodyGeometry::of(&block())]);
    let bounds = renderer.bounds().expect("a block");
    let size = [320, 200];
    let aspect = 1.6;
    let mut camera = Camera::default();
    camera.look(StandardView::Isometric);
    camera.fit(bounds, aspect);
    let pixel_of = |point: [f64; 3]| {
        let p = camera.project(point.into(), aspect);
        (
            ((p.x + 1.0) / 2.0 * f64::from(size[0])).round() as u32,
            ((1.0 - p.y) / 2.0 * f64::from(size[1])).round() as u32,
        )
    };
    let mut draw = |section| {
        let style = Style {
            section,
            ..Style::default()
        };
        renderer.render(&device, &queue, size, &camera, &style, &[]);
        let (pixels, _) = renderer.read(&device, &queue).expect("reads back");
        Picture { pixels, size }
    };

    let whole = draw(None);
    let cut = draw(Some(([0.0, 0.0, 1.0], 5.0)));
    cut.save("block-section");
    let (tx, ty) = pixel_of([20.0, 10.0, 10.0]);
    let (fx, fy) = pixel_of([20.0, 0.0, 2.0]);
    let (hx, hy) = pixel_of([20.0, 0.0, 8.0]);
    // Below the plane nothing changes.
    assert!(!far(whole.at(fx, fy), cut.at(fx, fy)), "the lower front");
    // The top is gone: where it was, the inside of the bottom shows in the flat cap colour.
    assert!(far(whole.at(tx, ty), cut.at(tx, ty)), "the top is cut away");
    let cap = cut.at(tx, ty);
    assert!(cap[0] > cap[2] + 60, "an orange cap: {cap:?}");
    // The upper part of the front face is cut away too.
    assert!(far(whole.at(hx, hy), cut.at(hx, hy)), "the upper front");
    // The other side of the plane keeps the top.
    let flipped = draw(Some(([0.0, 0.0, -1.0], -5.0)));
    assert!(
        !far(whole.at(tx, ty), flipped.at(tx, ty)),
        "flipped keeps the top"
    );
    // Turning it off gives the whole block again.
    let again = draw(None);
    assert_eq!(whole.pixels, again.pixels);
}
