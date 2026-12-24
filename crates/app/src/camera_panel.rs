//! The left and right camera images, with the lines and markers found in them
//! drawn on top (story U-02).

use eframe::egui::{
    self, Color32, ColorImage, FontId, Pos2, Rect, Shape, Stroke, TextureHandle, TextureOptions,
    Ui, Vec2,
};
use scanning::{CameraImage, CameraImages, Dot, Picture};

const LINE: Color32 = Color32::from_rgb(0, 190, 255);
const MARKER: Color32 = Color32::from_rgb(60, 225, 75);
/// Marker outlines are drawn this much larger, so that the marker stays visible.
const OUTLINE_SIZE: f64 = 1.5;
const OUTLINE_CORNERS: usize = 24;
const GAP: f32 = 8.0;

/// The newest images. It has nothing to show until a scan starts.
#[derive(Default)]
pub struct CameraPanel {
    cameras: Option<[ShownCamera; 2]>,
    /// The photo and the depth of a shot in HD.
    pictures: Option<[ShownPicture; 2]>,
}

struct ShownPicture {
    name: &'static str,
    texture: TextureHandle,
    size: [usize; 2],
}

struct ShownCamera {
    name: &'static str,
    texture: TextureHandle,
    image: CameraImage,
}

impl CameraPanel {
    pub fn is_empty(&self) -> bool {
        self.cameras.is_none()
    }

    /// A laser scan has no photo and no depth.
    pub fn forget_shot(&mut self) {
        self.pictures = None;
    }

    pub fn clear(&mut self) {
        self.cameras = None;
        self.pictures = None;
    }

    pub fn show_images(&mut self, context: &egui::Context, images: CameraImages) {
        let CameraImages { left, right } = images;
        if let Some([shown_left, shown_right]) = &mut self.cameras {
            shown_left.replace(left);
            shown_right.replace(right);
        } else {
            let camera = |name, image| ShownCamera::new(context, name, image);
            self.cameras = Some([camera("Left camera", left), camera("Right camera", right)]);
        }
    }

    /// Together with [`Self::show_images`].
    pub fn show_shot(&mut self, context: &egui::Context, photo: &Picture, depth: &Picture) {
        let show = |name, picture: &Picture| ShownPicture {
            name,
            texture: context.load_texture(name, colored(picture), TextureOptions::LINEAR),
            size: picture.size,
        };
        self.pictures = Some([
            show("Color camera", photo),
            show("Depth: red is near, blue is far", depth),
        ]);
    }

    /// `is_live` is whether new images are still arriving.
    pub fn ui(&self, ui: &mut Ui, is_live: bool) {
        let Some(cameras) = &self.cameras else {
            return;
        };
        ui.horizontal(|ui| {
            ui.label(if is_live { "Cameras" } else { "Last images" });
            // A turn in HD has none.
            if self.pictures.is_none() {
                ui.colored_label(LINE, "Laser line found");
            }
            ui.colored_label(MARKER, "Marker found");
        });
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, egui::Sense::hover());
        let pictures = self.pictures.iter().flatten();
        let mut sizes: Vec<_> = cameras.iter().map(|c| c.image.full_size).collect();
        sizes.extend(pictures.clone().map(|p| p.size));
        let places = side_by_side(area, &sizes);
        for (camera, &area) in cameras.iter().zip(&places) {
            camera.draw(ui, area);
        }
        for (picture, &area) in pictures.zip(&places[cameras.len()..]) {
            draw_picture(ui, area, &picture.texture, picture.name);
        }
    }
}

impl ShownCamera {
    fn new(context: &egui::Context, name: &'static str, image: CameraImage) -> Self {
        let texture = context.load_texture(name, picture(&image), TextureOptions::LINEAR);
        Self {
            name,
            texture,
            image,
        }
    }

    fn replace(&mut self, image: CameraImage) {
        self.texture.set(picture(&image), TextureOptions::LINEAR);
        self.image = image;
    }

    fn draw(&self, ui: &Ui, area: Rect) {
        draw_picture(ui, area, &self.texture, self.name);
        let painter = ui.painter_at(area);
        let size = self.image.full_size;
        for line in &self.image.lines {
            let points = line.iter().map(|p| place(area, size, p.x, p.row as f64));
            painter.line(points.collect(), Stroke::new(1.0, LINE));
        }
        for marker in &self.image.markers {
            let outline = outline(area, size, marker);
            painter.add(Shape::closed_line(outline, Stroke::new(1.5, MARKER)));
        }
    }
}

fn draw_picture(ui: &Ui, area: Rect, texture: &TextureHandle, name: &str) {
    let painter = ui.painter_at(area);
    let whole = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
    painter.image(texture.id(), area, whole, Color32::WHITE);
    let corner = area.left_top() + Vec2::splat(6.0);
    let font = FontId::proportional(13.0);
    let text = painter.layout_no_wrap(name.to_owned(), font, Color32::WHITE);
    // Images can be as bright as the text.
    let behind = Rect::from_min_size(corner, text.size()).expand(3.0);
    painter.rect_filled(behind, 3.0, Color32::from_black_alpha(160));
    painter.galley(corner, text, Color32::WHITE);
}

fn colored(picture: &Picture) -> ColorImage {
    let [width, height] = picture.size;
    let pixels = picture.pixels.iter();
    let pixels = pixels.map(|&[red, green, blue]| Color32::from_rgb(red, green, blue));
    ColorImage::new([width, height], pixels.collect())
}

fn picture(image: &CameraImage) -> ColorImage {
    ColorImage::from_gray(image.size, &image.pixels)
}

/// The largest places of one height for images of these sizes that fit beside
/// each other, centred.
fn side_by_side(area: Rect, sizes: &[[usize; 2]]) -> Vec<Rect> {
    let shapes = sizes
        .iter()
        .map(|&[width, height]| width as f32 / height as f32);
    let gaps = GAP * sizes.len().saturating_sub(1) as f32;
    let all: f32 = shapes.clone().sum();
    let height = ((area.width() - gaps) / all).clamp(0.0, area.height());
    let mut left = area.center().x - (height * all + gaps) / 2.0;
    let place = |shape| {
        let corner = egui::pos2(left, area.center().y - height / 2.0);
        let size = egui::vec2(height * shape, height);
        left += size.x + GAP;
        Rect::from_min_size(corner, size)
    };
    shapes.map(place).collect()
}

/// Where a pixel of an image of this size is on screen. Whole numbers are the
/// middle of a pixel.
fn place(area: Rect, [width, height]: [usize; 2], x: f64, y: f64) -> Pos2 {
    let share = egui::vec2(
        ((x + 0.5) / width as f64) as f32,
        ((y + 0.5) / height as f64) as f32,
    );
    area.min + share * area.size()
}

fn outline(area: Rect, size: [usize; 2], marker: &Dot) -> Vec<Pos2> {
    let corner = |i: usize| {
        let angle = i as f64 / OUTLINE_CORNERS as f64 * std::f64::consts::TAU;
        let [long, short] = marker.radii;
        let point = marker.center + (long * angle.cos() + short * angle.sin()) * OUTLINE_SIZE;
        place(area, size, point.x, point.y)
    };
    (0..OUTLINE_CORNERS).map(corner).collect()
}

#[cfg(test)]
mod tests {
    use nalgebra::{Point2, Vector2};

    use super::*;

    const SIZE: [usize; 2] = [1600, 1200];

    #[test]
    fn images_fit_beside_each_other_without_stretching() {
        for size in [(1000.0, 250.0), (300.0, 800.0), (5.0, 5.0)] {
            let area = Rect::from_min_size(egui::pos2(20.0, 30.0), size.into());
            for count in [2, 4] {
                let places = side_by_side(area, &vec![SIZE; count]);
                assert_eq!(places.len(), count);
                for image in &places {
                    assert!(area.expand(0.01).contains_rect(*image) || image.width() == 0.0);
                    assert!((image.width() * 0.75 - image.height()).abs() < 0.01);
                }
                assert!(places.is_sorted_by(|a, b| a.right() < b.left()));
            }
        }
    }

    #[test]
    fn drawings_land_on_the_pixels_they_belong_to() {
        let area = Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(800.0, 600.0));
        assert_eq!(place(area, SIZE, -0.5, -0.5), area.min);
        assert_eq!(place(area, SIZE, 1599.5, 1199.5), area.max);
        let marker = Dot {
            center: Point2::new(799.5, 599.5),
            radii: [Vector2::new(0.0, 20.0), Vector2::new(10.0, 0.0)],
        };
        let outline = Rect::from_points(&outline(area, SIZE, &marker));
        assert!((outline.center() - area.center()).length() < 0.01);
        // Half the image size, and a bit larger than the marker.
        assert!((outline.size() - egui::vec2(15.0, 30.0)).length() < 0.01);
    }
}
