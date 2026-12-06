//! SVG to PNG (resvg) and SVG to PDF (svg2pdf). Both parse the SVG with the
//! same usvg version, and text is laid out with the system font database.

use std::sync::{Arc, Mutex};

use resvg::{tiny_skia, usvg};

use crate::RenderError;

/// PNG output is rendered at this multiple of the SVG size, for legibility.
pub const PNG_SCALE: f32 = 2.0;

static FONTS: Mutex<Option<Arc<usvg::fontdb::Database>>> = Mutex::new(None);

/// The font database: the system fonts, loaded once per process (scanning fonts is slow),
/// plus any added with [`add_font`]. A browser has no system fonts to scan, so the page
/// adds the font it ships before the first render.
fn fonts() -> Arc<usvg::fontdb::Database> {
    let mut fonts = FONTS.lock().unwrap_or_else(|e| e.into_inner());
    fonts
        .get_or_insert_with(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone()
}

/// Adds a TrueType or OpenType font. Charts ask for Helvetica, Arial or sans-serif; when
/// `sans_serif` is set, this font's family becomes the sans-serif fallback.
pub fn add_font(data: Vec<u8>, sans_serif: bool) {
    let mut db = (*fonts()).clone();
    let before = db.len();
    db.load_font_data(data);
    if sans_serif {
        let family = db
            .faces()
            .skip(before)
            .find_map(|face| face.families.first().map(|(name, _)| name.clone()));
        if let Some(family) = family {
            db.set_sans_serif_family(family);
        }
    }
    *FONTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(db));
}

fn parse(svg: &str) -> Result<usvg::Tree, RenderError> {
    let options = usvg::Options {
        fontdb: fonts(),
        ..usvg::Options::default()
    };
    usvg::Tree::from_str(svg, &options)
        .map_err(|e| RenderError::Output(format!("cannot parse SVG: {e}")))
}

/// Rasterises an SVG document to PNG bytes at [`PNG_SCALE`].
pub fn png(svg: &str) -> Result<Vec<u8>, RenderError> {
    let tree = parse(svg)?;
    let size = tree.size();
    let width = (size.width() * PNG_SCALE).ceil() as u32;
    let height = (size.height() * PNG_SCALE).ceil() as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| RenderError::Output(format!("invalid image size {width}x{height}")))?;
    let transform = tiny_skia::Transform::from_scale(PNG_SCALE, PNG_SCALE);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap
        .encode_png()
        .map_err(|e| RenderError::Output(format!("cannot encode PNG: {e}")))
}

/// Converts an SVG document to a one-page PDF with vector content and text.
pub fn pdf(svg: &str) -> Result<Vec<u8>, RenderError> {
    let tree = parse(svg)?;
    svg2pdf::to_pdf(
        &tree,
        svg2pdf::ConversionOptions::default(),
        svg2pdf::PageOptions::default(),
    )
    .map_err(|e| RenderError::Output(format!("cannot convert SVG to PDF: {e}")))
}
