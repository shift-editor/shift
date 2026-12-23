//! Contours from pasted SVG, as shift-font reads it: bare path data, and whole
//! documents and fragments fitted to an em. The export is built into the
//! engine module only: the parsers are too much for the module every window
//! embeds. The interface and its types are
//! declared either way, so the generated class is the same in every build.

use pack::Pack;

use crate::geometry::ContourPoints;

/// Contours from pasted SVG, as shift-font reads it.
#[pack::interface]
pub trait SvgPaths {
    /// The contours SVG path data draws, one per subpath, as
    /// `svg_path::contours_from_svg_path` parses them; null when the path
    /// data is malformed. The editor mints the points' ids.
    fn svg_path_contours(&self, path: SvgPathData) -> Option<Vec<ContourPoints>>;

    /// The contours an SVG document or fragment draws, fitted to
    /// `units_per_em` as `svg_document::contours_from_svg_document` does:
    /// one scale, y up, left edge at 0 and bottom edge at 0. The editor
    /// mints the points' ids.
    ///
    /// # Errors
    ///
    /// Returns [`SvgDocumentFailure`] for a document that cannot be read,
    /// draws no shape with an extent, or draws only skipped content.
    fn svg_document_contours(
        &self,
        document: SvgPathData,
        units_per_em: f64,
    ) -> Result<SvgDocumentContours, SvgDocumentFailure>;
}

/// What [`SvgPaths::svg_document_contours`] read from a document.
#[derive(Clone, Debug, PartialEq, Pack)]
pub struct SvgDocumentContours {
    pub contours: Vec<ContourPoints>,
    /// Whether `use`, `text`, `image` or `foreignObject` content was left out.
    pub skipped: bool,
}

/// Why [`SvgPaths::svg_document_contours`] drew nothing.
#[derive(Clone, Debug, PartialEq, Eq, Pack, thiserror::Error)]
pub enum SvgDocumentFailure {
    /// The text is not SVG the importer can read, or is over a limit;
    /// `detail` is why.
    #[error("the SVG cannot be read: {detail}")]
    Malformed { detail: String },
    /// The document draws no shape, or none with any extent.
    #[error("the SVG draws no shapes")]
    Shapeless,
    /// The document holds only content the importer skips.
    #[error("the SVG draws only content that is not imported")]
    OnlyUnsupported,
}

/// SVG path data as UTF-16 code units. A string travels as code units,
/// not through the name table, because this module's names are its own.
#[derive(Clone, Debug, PartialEq, Pack)]
pub struct SvgPathData {
    pub code_units: Vec<f64>,
}

#[cfg(feature = "engine")]
mod exports {
    use shift_font::svg_document::{Completeness, SvgDocumentError, contours_from_svg_document};
    use shift_font::svg_path::contours_from_svg_path;
    use shift_font::{Contour, Point};
    use wasm_bindgen::prelude::wasm_bindgen;

    use super::{
        SvgDocumentContours, SvgDocumentFailure, SvgPathData, SvgPaths, svg_paths_request,
    };
    use crate::geometry::ContourPoints;
    use crate::numbers::whole;

    /// The parser [`SvgPaths`] calls.
    pub struct SvgPathParser;

    impl SvgPaths for SvgPathParser {
        fn svg_path_contours(&self, path: SvgPathData) -> Option<Vec<ContourPoints>> {
            contours_from_svg_path(&path.text())
                .ok()
                .map(|contours| contours.iter().map(ContourPoints::of).collect())
        }

        fn svg_document_contours(
            &self,
            document: SvgPathData,
            units_per_em: f64,
        ) -> Result<SvgDocumentContours, SvgDocumentFailure> {
            let imported = contours_from_svg_document(&document.text(), units_per_em)?;
            Ok(SvgDocumentContours {
                contours: imported.contours.iter().map(ContourPoints::of).collect(),
                skipped: imported.completeness == Completeness::Partial,
            })
        }
    }

    impl From<SvgDocumentError> for SvgDocumentFailure {
        fn from(error: SvgDocumentError) -> Self {
            match error {
                SvgDocumentError::NoShapes | SvgDocumentError::NoExtent => Self::Shapeless,
                SvgDocumentError::OnlyUnsupported => Self::OnlyUnsupported,
                other => Self::Malformed {
                    detail: other.to_string(),
                },
            }
        }
    }

    /// Runs one [`SvgPaths`] method for the editor's generated `SvgPaths`
    /// class.
    #[wasm_bindgen(js_name = svgPathsRequest)]
    pub fn request(
        method: u32,
        input: &[f64],
        #[wasm_bindgen(unchecked_param_type = "readonly Uint8Array[] | undefined")] blobs: Option<
            js_sys::Array,
        >,
    ) -> Vec<f64> {
        crate::blobs::answer(blobs, |blobs, names| {
            svg_paths_request(&SvgPathParser, method, input, blobs, names)
        })
    }

    impl SvgPathData {
        /// The path data; a unit that is not a UTF-16 code unit is skipped.
        fn text(&self) -> String {
            let code_units: Vec<u16> = self
                .code_units
                .iter()
                .filter_map(|&unit| u16::try_from(whole(unit)?).ok())
                .collect();
            String::from_utf16_lossy(&code_units)
        }
    }

    impl ContourPoints {
        fn of(contour: &Contour) -> Self {
            Self {
                closed: contour.is_closed(),
                point_types: contour.points().iter().map(Point::point_type).collect(),
                coordinates: contour
                    .points()
                    .iter()
                    .flat_map(|point| [point.x(), point.y()])
                    .collect(),
            }
        }
    }
}
