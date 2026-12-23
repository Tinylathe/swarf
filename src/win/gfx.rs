//! Drawing with Direct2D and DirectWrite, which are part of Windows. All sizes are in 96-dpi units.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{HSTRING, Interface, Result, w};

const STIX: &[u8] = include_bytes!("../../assets/stix-two-text-subset.ttf");

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    pub fn grow(&self, d: f32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

/// The text styles. The serif is Tinylathe's own; the rest is the font Windows itself uses.
#[derive(Clone, Copy)]
pub enum Font {
    Headline,
    Title,
    Brand,
    Body,
    Strong,
    Small,
    SmallStrong,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Right,
    Center,
}

struct Style {
    one_line: IDWriteTextFormat,
    wrapped: IDWriteTextFormat,
}

pub struct Gfx {
    factory: ID2D1Factory,
    write: IDWriteFactory,
    styles: Vec<Style>,
    target: Option<(ID2D1HwndRenderTarget, ID2D1SolidColorBrush)>,
    bitmap: Option<ID2D1Bitmap>,
    // The font is read from memory by this loader for as long as the program runs.
    _loader: Option<IDWriteInMemoryFontFileLoader>,
}

fn color(rgb: u32) -> D2D1_COLOR_F {
    let c = |s: u32| (rgb >> s & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: c(16), g: c(8), b: c(0), a: 1.0 }
}

fn serif(write: &IDWriteFactory) -> Result<(IDWriteInMemoryFontFileLoader, IDWriteFontCollection)> {
    unsafe {
        let write: IDWriteFactory5 = write.cast()?;
        let loader = write.CreateInMemoryFontFileLoader()?;
        write.RegisterFontFileLoader(&loader)?;
        let file = loader.CreateInMemoryFontFileReference(&write, STIX.as_ptr().cast(), STIX.len() as u32, None)?;
        let set = write.CreateFontSetBuilder()?;
        set.AddFontFile(&file)?;
        let fonts = write.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?;
        Ok((loader, fonts.cast()?))
    }
}

impl Gfx {
    pub fn new() -> Result<Gfx> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let (loader, fonts) = serif(&write).ok().unzip();
            let (serif_name, serif_weight) = if fonts.is_some() {
                (w!("Swarf STIX"), DWRITE_FONT_WEIGHT_NORMAL)
            } else {
                (w!("Georgia"), DWRITE_FONT_WEIGHT_SEMI_BOLD)
            };
            let mut styles = Vec::new();
            for (is_serif, weight, size) in [
                (true, serif_weight, 54.0),
                (true, serif_weight, 27.0),
                (true, serif_weight, 20.0),
                (false, DWRITE_FONT_WEIGHT_NORMAL, 14.0),
                (false, DWRITE_FONT_WEIGHT_SEMI_BOLD, 14.0),
                (false, DWRITE_FONT_WEIGHT_NORMAL, 12.0),
                (false, DWRITE_FONT_WEIGHT_SEMI_BOLD, 12.0),
            ] {
                let make = |wrap: bool| -> Result<IDWriteTextFormat> {
                    let (name, collection) = if is_serif { (serif_name, fonts.as_ref()) } else { (w!("Segoe UI"), None) };
                    let f = write.CreateTextFormat(name, collection, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
                    if !wrap {
                        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                        let dots = write.CreateEllipsisTrimmingSign(&f)?;
                        f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots)?;
                    }
                    Ok(f)
                };
                styles.push(Style { one_line: make(false)?, wrapped: make(true)? });
            }
            Ok(Gfx { factory, write, styles, target: None, bitmap: None, _loader: loader })
        }
    }

    /// Gets ready to draw. `size` is in pixels.
    pub fn begin(&mut self, window: HWND, size: (u32, u32), scale: f32, background: u32) -> Result<()> {
        unsafe {
            let pixels = D2D_SIZE_U { width: size.0.max(1), height: size.1.max(1) };
            if self.target.is_none() {
                let t = self.factory.CreateHwndRenderTarget(
                    &D2D1_RENDER_TARGET_PROPERTIES::default(),
                    &D2D1_HWND_RENDER_TARGET_PROPERTIES { hwnd: window, pixelSize: pixels, presentOptions: D2D1_PRESENT_OPTIONS_NONE },
                )?;
                let brush = t.CreateSolidColorBrush(&color(0), None)?;
                self.bitmap = None;
                self.target = Some((t, brush));
            }
            let (t, _) = self.target.as_ref().unwrap();
            let now = t.GetPixelSize();
            if (now.width, now.height) != (pixels.width, pixels.height) {
                t.Resize(&pixels)?;
            }
            t.SetDpi(scale * 96.0, scale * 96.0);
            t.BeginDraw();
            t.Clear(Some(&color(background)));
        }
        Ok(())
    }

    /// Shows what was drawn. Returns false when Windows wants everything drawn again.
    pub fn end(&mut self) -> bool {
        let ok = self.target.as_ref().is_some_and(|(t, _)| unsafe { t.EndDraw(None, None) }.is_ok());
        if !ok {
            self.target = None;
            self.bitmap = None;
        }
        ok
    }

    pub fn has_bitmap(&self) -> bool {
        self.bitmap.is_some()
    }

    pub fn set_bitmap(&mut self, pixels: &[u32], width: u32, height: u32) {
        let Some((t, _)) = &self.target else { return };
        self.bitmap = None;
        if width == 0 || height == 0 || pixels.len() != width as usize * height as usize {
            return;
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        self.bitmap = unsafe { t.CreateBitmap(D2D_SIZE_U { width, height }, Some(pixels.as_ptr().cast()), width * 4, &props) }.ok();
    }

    pub fn draw_bitmap(&self, r: Rect) {
        if let (Some((t, _)), Some(b)) = (&self.target, &self.bitmap) {
            unsafe { t.DrawBitmap(b, Some(&r.d2d()), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None) };
        }
    }

    fn with(&self, rgb: u32, alpha: f32, draw: impl FnOnce(&ID2D1RenderTarget, &ID2D1Brush)) {
        if let Some((t, brush)) = &self.target {
            unsafe { brush.SetColor(&D2D1_COLOR_F { a: alpha, ..color(rgb) }) };
            draw(t, brush);
        }
    }

    pub fn fill(&self, r: Rect, rgb: u32) {
        self.with(rgb, 1.0, |t, b| unsafe { t.FillRectangle(&r.d2d(), b) });
    }

    pub fn veil(&self, r: Rect, rgb: u32, alpha: f32) {
        self.with(rgb, alpha, |t, b| unsafe { t.FillRectangle(&r.d2d(), b) });
    }

    pub fn round(&self, r: Rect, radius: f32, rgb: u32) {
        let r = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        self.with(rgb, 1.0, |t, b| unsafe { t.FillRoundedRectangle(&r, b) });
    }

    /// An outline just inside `r`.
    pub fn outline(&self, r: Rect, radius: f32, thick: f32, rgb: u32) {
        let r = D2D1_ROUNDED_RECT { rect: r.grow(-thick / 2.0).d2d(), radiusX: radius, radiusY: radius };
        self.with(rgb, 1.0, |t, b| unsafe { t.DrawRoundedRectangle(&r, b, thick, None) });
    }

    /// One line, centred up and down in `r`, cut with "…" when it is too long.
    pub fn text(&self, s: &str, font: Font, r: Rect, rgb: u32, align: Align) {
        if r.w <= 1.0 {
            return;
        }
        let format = &self.styles[font as usize].one_line;
        let text: Vec<u16> = s.encode_utf16().collect();
        self.with(rgb, 1.0, |t, b| unsafe {
            _ = format.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            });
            t.DrawText(&text, format, &r.d2d(), b, D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, DWRITE_MEASURING_MODE_NATURAL);
        });
    }

    /// Several lines from the top of `r`. Returns their height.
    pub fn paragraph(&self, s: &str, font: Font, r: Rect, rgb: u32) -> f32 {
        let format = &self.styles[font as usize].wrapped;
        let text: Vec<u16> = s.encode_utf16().collect();
        self.with(rgb, 1.0, |t, b| unsafe {
            t.DrawText(&text, format, &Rect { h: 4000.0, ..r }.d2d(), b, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        });
        self.measure(s, format, r.w).1
    }

    pub fn paragraph_height(&self, s: &str, font: Font, width: f32) -> f32 {
        self.measure(s, &self.styles[font as usize].wrapped, width).1
    }

    pub fn width(&self, s: &str, font: Font) -> f32 {
        self.measure(s, &self.styles[font as usize].one_line, 4000.0).0
    }

    fn measure(&self, s: &str, format: &IDWriteTextFormat, width: f32) -> (f32, f32) {
        let text: Vec<u16> = HSTRING::from(s).to_vec();
        unsafe {
            _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let mut m = DWRITE_TEXT_METRICS::default();
            let ok = self.write.CreateTextLayout(&text, format, width, 4000.0).and_then(|l| l.GetMetrics(&mut m));
            if ok.is_ok() { (m.widthIncludingTrailingWhitespace.ceil(), m.height.ceil()) } else { (0.0, 0.0) }
        }
    }

    pub fn clip(&self, r: Rect) {
        if let Some((t, _)) = &self.target {
            unsafe { t.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_ALIASED) };
        }
    }

    pub fn unclip(&self) {
        if let Some((t, _)) = &self.target {
            unsafe { t.PopAxisAlignedClip() };
        }
    }
}
