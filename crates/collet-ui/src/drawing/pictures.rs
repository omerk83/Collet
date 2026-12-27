//! The pictures of a sheet format on screen, and adding one from a file.

use std::path::Path;

use collet_app_core::{SheetPicture, picture, raster};
use eframe::egui::{self, Color32, Rect, Stroke, pos2};

use super::canvas::{INK, Map};
use crate::Model;
use crate::actions::Notice;

/// The width a picture is first put down with, millimetres.
const WIDTH: f64 = 40.0;
/// The longest side a texture is given; every graphics card takes this.
const TEXTURE_SIDE: u32 = 2048;

/// The textures of the pictures drawn, so that each is read once.
#[derive(Default)]
pub(crate) struct Textures(Vec<(String, Option<egui::TextureHandle>)>);

impl Textures {
    fn get(&mut self, ctx: &egui::Context, data: &str) -> Option<&egui::TextureHandle> {
        let at = match self.0.iter().position(|(d, _)| d == data) {
            Some(at) => at,
            None => {
                if self.0.len() >= 32 {
                    self.0.clear();
                }
                let texture = load(data).map(|image| {
                    ctx.load_texture("sheet picture", image, egui::TextureOptions::LINEAR)
                });
                self.0.push((data.to_owned(), texture));
                self.0.len() - 1
            }
        };
        self.0[at].1.as_ref()
    }
}

fn load(data: &str) -> Option<egui::ColorImage> {
    let mut pixels = raster(data).ok()?;
    let longest = pixels.width.max(pixels.height);
    if longest > TEXTURE_SIDE {
        // Every n-th pixel is enough on a screen.
        let step = longest.div_ceil(TEXTURE_SIDE) as usize;
        let (wide, tall) = (pixels.width as usize, pixels.height as usize);
        let rgba = (0..tall)
            .step_by(step)
            .flat_map(|y| (0..wide).step_by(step).map(move |x| 4 * (y * wide + x)))
            .flat_map(|at| pixels.rgba[at..at + 4].to_vec())
            .collect();
        pixels.width = wide.div_ceil(step) as u32;
        pixels.height = tall.div_ceil(step) as u32;
        pixels.rgba = rgba;
    }
    let size = [pixels.width as usize, pixels.height as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, &pixels.rgba))
}

/// Where `p` is on screen.
pub(super) fn rect(map: &Map, p: &SheetPicture) -> Rect {
    Rect::from_two_pos(
        map.to_screen(p.at),
        map.to_screen([p.at[0] + p.width, p.at[1] + p.height]),
    )
}

/// Draws `p`; a box with a cross if it cannot be read.
pub(super) fn paint(
    ctx: &egui::Context,
    painter: &egui::Painter,
    map: &Map,
    p: &SheetPicture,
    textures: &mut Textures,
) {
    let at = rect(map, p);
    match textures.get(ctx, &p.data) {
        Some(texture) => {
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(texture.id(), at, whole, Color32::WHITE);
        }
        None => {
            let stroke = Stroke::new(1.0, INK);
            painter.rect_stroke(at, 0.0, stroke, egui::StrokeKind::Inside);
            painter.line_segment([at.left_top(), at.right_bottom()], stroke);
            painter.line_segment([at.left_bottom(), at.right_top()], stroke);
        }
    }
}

/// The picture in `file`, put in the middle of a `paper` of this size.
fn read(file: &Path, paper: [f64; 2]) -> Result<SheetPicture, String> {
    let large = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    if large > picture::MAX_BYTES as u64 {
        return Err(format!(
            "the file is {} KB; a picture holds at most {} KB, so make it smaller",
            large / 1024,
            picture::MAX_BYTES / 1024
        ));
    }
    let data = picture::encode(&std::fs::read(file).map_err(|e| e.to_string())?);
    let (_, wide, tall) = picture::read(&data)?;
    // All of it decoded now, so that a broken file is refused here and not left out later.
    raster(&data)?;
    let height = WIDTH * f64::from(tall) / f64::from(wide);
    Ok(SheetPicture {
        at: [
            ((paper[0] - WIDTH) / 2.0).round(),
            ((paper[1] - height) / 2.0).round(),
        ],
        width: WIDTH,
        height,
        data,
        extra: Default::default(),
    })
}

impl Model {
    /// Puts the picture in `file` on the sheet format being edited.
    pub(crate) fn add_picture(&mut self, file: &Path) {
        let Some(sheet) = self.drawing_sheet() else {
            return;
        };
        match read(file, [sheet.width, sheet.height]) {
            Ok(p) => {
                let mut next = sheet.sheet_format.clone();
                next.pictures.push(p);
                self.picked_new_picture(next.pictures.len() - 1);
                self.set_format(&next);
            }
            Err(why) => {
                self.notice = Some(Notice {
                    text: format!("{}: {why}", file.display()),
                    error: true,
                });
            }
        }
    }
}
