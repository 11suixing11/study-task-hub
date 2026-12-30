//! Embedded illustrations and low-resolution gradients, uploaded once per window.
use eframe::egui::{
    self, Color32, ColorImage, Context, Image, Rect, TextureHandle, TextureOptions, Ui, pos2, vec2,
};

pub struct Artwork {
    pub icon: TextureHandle,
    pub kitten: TextureHandle,
    pub delivery: TextureHandle,
    campus: TextureHandle,
    background: TextureHandle,
    sky: TextureHandle,
}

fn png(ctx: &Context, name: &str, bytes: &[u8]) -> TextureHandle {
    let rgba = image::load_from_memory(bytes)
        .expect("embedded artwork")
        .into_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    ctx.load_texture(
        name,
        ColorImage::from_rgba_unmultiplied(size, &rgba),
        TextureOptions::LINEAR,
    )
}

fn gradient(ctx: &Context, name: &str, colors: [[u8; 3]; 4]) -> TextureHandle {
    let pixels = colors.map(|[r, g, b]| Color32::from_rgb(r, g, b));
    ctx.load_texture(
        name,
        ColorImage::new([2, 2], pixels.to_vec()),
        TextureOptions::LINEAR,
    )
}

impl Artwork {
    pub fn new(ctx: &Context) -> Self {
        Self {
            icon: png(ctx, "icon", include_bytes!("../assets/icon.png")),
            kitten: png(ctx, "kitten", include_bytes!("../assets/kitten.png")),
            delivery: png(ctx, "delivery", include_bytes!("../assets/delivery.png")),
            campus: png(ctx, "campus", include_bytes!("../assets/campus.png")),
            background: gradient(
                ctx,
                "background",
                [
                    [222, 225, 253],
                    [211, 239, 238],
                    [245, 241, 251],
                    [229, 238, 253],
                ],
            ),
            sky: gradient(
                ctx,
                "sky",
                [
                    [231, 237, 255],
                    [219, 236, 255],
                    [253, 247, 255],
                    [211, 247, 242],
                ],
            ),
        }
    }

    pub fn background(&self, ui: &Ui) {
        wash(&self.background).paint_at(ui, ui.max_rect());
    }

    pub fn banner(&self, ui: &Ui, rect: Rect, inbox: bool) {
        wash(&self.sky).corner_radius(19).paint_at(ui, rect);
        if inbox {
            let size = self.delivery.resolution_vec2();
            let size = size * ((rect.height() - 8.) / size.y);
            let center = rect.right_center() - vec2(rect.width() * 0.26, 0.);
            Image::from_texture(&self.delivery).paint_at(ui, Rect::from_center_size(center, size));
        } else {
            // Crop the sky and desk equally. Cap the aspect ratio so both faces stay in view.
            let size = self.campus.resolution_vec2();
            let height = rect.height();
            let width = (rect.width() * 0.61).clamp(height * size.x / size.y, height * 2.2);
            let crop = (1. - height * size.x / (width * size.y)) * 0.5;
            let area = Rect::from_min_max(rect.right_top() - vec2(width, 0.), rect.max);
            Image::from_texture(&self.campus)
                .uv(Rect::from_min_max(pos2(0., crop), pos2(1., 1. - crop)))
                .corner_radius(19)
                .paint_at(ui, area);
        }
        ui.painter()
            .rect_stroke(rect, 19, (1.5, Color32::WHITE), egui::StrokeKind::Inside);
    }
}

fn wash(texture: &TextureHandle) -> Image<'_> {
    // Sample between the centers of the four pixels for a smooth bilinear gradient.
    Image::from_texture(texture).uv(Rect::from_min_max(pos2(0.25, 0.25), pos2(0.75, 0.75)))
}
