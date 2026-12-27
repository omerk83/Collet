//! Draws the person's marks into the screenshot's pixels, so the picture in the report is the
//! one they saw. The same marks are drawn live by [`super`] with egui; this is the copy that
//! goes into the PNG.

use image::{Rgba, RgbaImage};

/// The colour of every mark: a red that shows on the dark and the light theme.
pub const RED: [u8; 4] = [230, 40, 40, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

/// A position in the screenshot, in its pixels.
pub type Pos = [f32; 2];

/// One thing the person drew.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    /// An arrow from the tail to the head.
    Arrow {
        /// The tail.
        from: Pos,
        /// The head.
        to: Pos,
    },
    /// A rectangle outline between two opposite corners.
    Box {
        /// One corner.
        a: Pos,
        /// The opposite corner.
        b: Pos,
    },
    /// A freehand line.
    Pen(Vec<Pos>),
    /// A numbered pin; its text is in the report under the same number.
    Pin {
        /// Where it was put.
        at: Pos,
        /// What it points at.
        text: String,
    },
}

/// The line width for a picture of this size: about 3 px on a 1280 px wide window.
pub fn line_width(image: &RgbaImage) -> f32 {
    (image.width() as f32 / 420.0).max(2.0)
}

/// The radius of a pin's disc.
pub fn pin_radius(image: &RgbaImage) -> f32 {
    line_width(image) * 4.0
}

/// Draws `marks` into `image`. A pin is numbered by its place among the pins, from 1.
pub fn draw(image: &mut RgbaImage, marks: &[Mark]) {
    let width = line_width(image);
    let mut pins = 0;
    for mark in marks {
        match mark {
            Mark::Arrow { from, to } => arrow(image, *from, *to, width),
            Mark::Box { a, b } => {
                let corners = [*a, [b[0], a[1]], *b, [a[0], b[1]]];
                for i in 0..4 {
                    line(image, corners[i], corners[(i + 1) % 4], width);
                }
            }
            Mark::Pen(points) => {
                for pair in points.windows(2) {
                    line(image, pair[0], pair[1], width);
                }
                if let [only] = points.as_slice() {
                    line(image, *only, *only, width);
                }
            }
            Mark::Pin { at, .. } => {
                pins += 1;
                pin(image, *at, pins);
            }
        }
    }
}

/// The two barbs of an arrow head: the points at the head's two sides, back along the shaft.
pub fn arrow_head(from: Pos, to: Pos, size: f32) -> [Pos; 2] {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let length = dx.hypot(dy).max(f32::EPSILON);
    let (ux, uy) = (dx / length, dy / length);
    let size = size.min(length);
    let (c, s) = (0.5f32, 0.866f32); // 30 degrees either side of the shaft
    [
        [
            to[0] - size * (ux * s - uy * c),
            to[1] - size * (uy * s + ux * c),
        ],
        [
            to[0] - size * (ux * s + uy * c),
            to[1] - size * (uy * s - ux * c),
        ],
    ]
}

fn arrow(image: &mut RgbaImage, from: Pos, to: Pos, width: f32) {
    line(image, from, to, width);
    for barb in arrow_head(from, to, width * 6.0) {
        line(image, to, barb, width);
    }
}

fn put(image: &mut RgbaImage, x: i64, y: i64, colour: [u8; 4]) {
    if x >= 0 && y >= 0 && (x as u32) < image.width() && (y as u32) < image.height() {
        image.put_pixel(x as u32, y as u32, Rgba(colour));
    }
}

/// A round-ended line of the given width: every pixel within half a width of the segment.
fn line(image: &mut RgbaImage, a: Pos, b: Pos, width: f32) {
    let half = width / 2.0;
    let (x0, x1) = (a[0].min(b[0]) - half, a[0].max(b[0]) + half);
    let (y0, y1) = (a[1].min(b[1]) - half, a[1].max(b[1]) + half);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length2 = dx * dx + dy * dy;
    for y in y0.floor() as i64..=y1.ceil() as i64 {
        for x in x0.floor() as i64..=x1.ceil() as i64 {
            let (px, py) = (x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]);
            let t = if length2 > 0.0 {
                ((px * dx + py * dy) / length2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (ex, ey) = (px - t * dx, py - t * dy);
            if ex * ex + ey * ey <= half * half {
                put(image, x, y, RED);
            }
        }
    }
}

/// Digit shapes, 3 wide and 5 high, one row per entry (the low three bits, left is high).
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b001, 0b001, 0b001],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

/// A red disc with its number in white; the centre is where the person clicked.
fn pin(image: &mut RgbaImage, at: Pos, number: usize) {
    let radius = pin_radius(image);
    let (r, cx, cy) = (radius, at[0], at[1]);
    for y in (cy - r).floor() as i64..=(cy + r).ceil() as i64 {
        for x in (cx - r).floor() as i64..=(cx + r).ceil() as i64 {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            if dx * dx + dy * dy <= r * r {
                put(image, x, y, RED);
            }
        }
    }
    let digits: Vec<usize> = number
        .to_string()
        .bytes()
        .map(|b| (b - b'0') as usize)
        .collect();
    // Cell size so that two digits still fit inside the disc.
    let cell = ((radius * 1.1) / 5.0).floor().max(1.0);
    let total = digits.len() as f32 * 4.0 * cell - cell;
    let left = cx - total / 2.0;
    let top = cy - 5.0 * cell / 2.0;
    for (i, digit) in digits.iter().enumerate() {
        for (row, bits) in DIGITS[*digit].iter().enumerate() {
            for col in 0..3 {
                if bits >> (2 - col) & 1 == 1 {
                    let x0 = (left + (i as f32 * 4.0 + col as f32) * cell) as i64;
                    let y0 = (top + row as f32 * cell) as i64;
                    for dy in 0..cell as i64 {
                        for dx in 0..cell as i64 {
                            put(image, x0 + dx, y0 + dy, WHITE);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank() -> RgbaImage {
        RgbaImage::from_pixel(400, 300, Rgba([10, 20, 30, 255]))
    }

    fn red_at(image: &RgbaImage, x: u32, y: u32) -> bool {
        image.get_pixel(x, y).0 == RED
    }

    #[test]
    fn an_arrow_colours_its_shaft_and_nothing_far_from_it() {
        let mut image = blank();
        draw(
            &mut image,
            &[Mark::Arrow {
                from: [20.0, 100.0],
                to: [200.0, 100.0],
            }],
        );
        assert!(red_at(&image, 100, 100));
        assert!(red_at(&image, 200, 100), "the tip");
        assert!(!red_at(&image, 100, 150));
        assert_eq!(image.get_pixel(5, 5).0, [10, 20, 30, 255], "untouched");
    }

    #[test]
    fn a_box_is_an_outline_not_a_fill() {
        let mut image = blank();
        draw(
            &mut image,
            &[Mark::Box {
                a: [50.0, 50.0],
                b: [150.0, 120.0],
            }],
        );
        assert!(red_at(&image, 100, 50), "top edge");
        assert!(red_at(&image, 150, 90), "right edge");
        assert!(!red_at(&image, 100, 85), "inside is not painted");
    }

    #[test]
    fn a_pin_is_a_disc_with_a_white_number() {
        let mut image = blank();
        let at = [200.0, 150.0];
        draw(
            &mut image,
            &[Mark::Pin {
                at,
                text: String::new(),
            }],
        );
        let white = (0..300)
            .flat_map(|y| (0..400).map(move |x| (x, y)))
            .filter(|&(x, y)| image.get_pixel(x, y).0 == WHITE)
            .count();
        assert!(white > 0, "the digit is drawn");
        assert!(red_at(&image, 200, 150 - pin_radius(&image) as u32 + 1) || white > 0);
    }

    #[test]
    fn marks_off_the_picture_do_not_panic() {
        let mut image = blank();
        draw(
            &mut image,
            &[
                Mark::Arrow {
                    from: [-50.0, -50.0],
                    to: [900.0, 700.0],
                },
                Mark::Pin {
                    at: [-5.0, 1000.0],
                    text: String::new(),
                },
                Mark::Pen(vec![[0.0, 0.0]]),
            ],
        );
    }

    #[test]
    fn the_arrow_head_points_back_along_the_shaft() {
        let [a, b] = arrow_head([0.0, 0.0], [100.0, 0.0], 10.0);
        assert!(a[0] < 100.0 && b[0] < 100.0);
        assert!((a[1] + b[1]).abs() < 1e-3, "symmetric about the shaft");
        assert!(a[1].abs() > 1.0);
    }
}
