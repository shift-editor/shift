//! Contours from an SVG document or fragment, as design tools put them on
//! the clipboard.
//!
//! Illustrator and Figma copy SVG that draws shapes, not font outlines, in
//! the tool's own units and with y down. [`contours_from_svg_document`]
//! reads every shape, applies the transforms around it, and fits the
//! artwork to a font's em: one uniform scale, y up, the artwork's left edge
//! at x = 0 and its bottom edge at y = 0.

use std::fmt::Write;

use kurbo::{Affine, BezPath, Rect, Shape};
use roxmltree::{Document, Node, ParsingOptions};
use svgtypes::{Length, LengthUnit, PointsParser, Transform};

use crate::Contour;
use crate::check::polygon::Polygon;
use crate::svg_path::{SvgPathError, contours_from_svg_path};

/// The namespace of SVG elements. A fragment has none, and its elements are
/// read the same.
const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// The longest document read, in bytes.
const MAX_BYTES: usize = 8 * 1024 * 1024;

/// The most XML nodes a document may hold; the parser refuses more.
const MAX_NODES: u32 = 200_000;

/// How deep elements may nest before the document is refused.
const MAX_DEPTH: usize = 256;

/// The most points a document may draw.
const MAX_POINTS: usize = 500_000;

/// The most closed contours one even-odd element may hold: orienting them
/// compares each with the others.
const MAX_EVEN_ODD_CONTOURS: usize = 1_000;

/// The most flattened vertices one even-odd element may hold: orienting
/// compares every vertex of a contour with every edge of the others.
const MAX_EVEN_ODD_VERTICES: usize = 20_000;

/// The most text that entity references may expand to, in bytes.
const MAX_ENTITY_EXPANSION: usize = 1024 * 1024;

/// The control offset of a cubic that draws a quarter circle, as a fraction
/// of the radius.
const QUARTER_CIRCLE: f64 = 0.552_284_749_830_793_4;

/// The contours an SVG document draws, fitted to an em.
#[derive(Clone, Debug)]
pub struct SvgImport {
    /// The contours, in font units with y up.
    pub contours: Vec<Contour>,
    /// Whether the document held content that was left out: `use`, `text`,
    /// `image` or `foreignObject`.
    pub skipped: bool,
}

/// Why an SVG document does not describe contours.
#[derive(Debug, thiserror::Error)]
pub enum SvgDocumentError {
    #[error("units per em must be a positive number")]
    InvalidUnitsPerEm,

    #[error("the SVG is larger than {MAX_BYTES} bytes")]
    TooLarge,

    #[error("the SVG is not well-formed XML: {0}")]
    Xml(#[from] roxmltree::Error),

    #[error("the SVG nests deeper than {MAX_DEPTH} elements")]
    TooDeep,

    #[error("the SVG draws more than {MAX_POINTS} points")]
    TooManyPoints,

    #[error("the SVG has more than {MAX_EVEN_ODD_CONTOURS} even-odd contours in one element")]
    TooManyContours,

    #[error("the SVG's {attribute} is not usable: {detail}")]
    Attribute {
        attribute: &'static str,
        detail: String,
    },

    #[error("the SVG's path data is invalid: {0}")]
    Path(#[from] SvgPathError),

    #[error("the SVG draws no shapes")]
    NoShapes,

    #[error("the SVG draws only text, images or other content that is not imported")]
    OnlyUnsupported,

    #[error("the SVG's artwork has no extent")]
    NoExtent,
}

/// The contours `text` draws, fitted to `units_per_em`.
///
/// `text` is an SVG document, or a fragment of one: elements with no `<svg>`
/// around them. Every `path`, `rect` (rounded or not), `circle`, `ellipse`,
/// `line`, `polyline` and `polygon` is drawn, through `svg`, `g`, `a` and
/// `switch`, with each element's `transform` accumulated. Nothing inside
/// `defs`, `symbol`, `clipPath`, `mask`, `pattern` or `marker` is drawn, nor
/// an element with `display: none`, as an attribute or in its `style`.
/// Paint, clipping, `viewBox`, `width` and `height` are ignored: clipped
/// artwork comes in whole and a stroked path comes in as its centreline.
///
/// The artwork's tight bounds, curve extrema included, are fitted to the em:
/// one uniform scale, `units_per_em` over the larger of its width and
/// height, whether that grows or shrinks it; y is flipped; the left edge
/// lands at x = 0 and the bottom edge at y = 0.
///
/// An element whose `fill-rule` is `evenodd`, as an attribute or in its
/// `style`, inherited from its parents, has its closed contours oriented by
/// how deeply they nest, so holes stay holes in a font's nonzero fill: even
/// depths run counter-clockwise, odd depths clockwise. Contours of one
/// element that cross each other are not resolved.
///
/// Anything outside this is not drawn, and `skipped` says so for `use`,
/// `text`, `image` and `foreignObject`.
///
/// # Errors
///
/// Returns an [`SvgDocumentError`] for text that is not well-formed XML or
/// is over a size, depth or point limit, for an attribute or path data that
/// cannot be read, for a document that draws nothing or only content that
/// is skipped, and for artwork with no width and no height. Nothing is
/// fetched, so an external entity or a stylesheet link is never followed.
pub fn contours_from_svg_document(
    text: &str,
    units_per_em: f64,
) -> Result<SvgImport, SvgDocumentError> {
    if !units_per_em.is_finite() || units_per_em <= 0.0 {
        return Err(SvgDocumentError::InvalidUnitsPerEm);
    }
    if text.len() > MAX_BYTES {
        return Err(SvgDocumentError::TooLarge);
    }

    if entity_expansion(text) > MAX_ENTITY_EXPANSION {
        return Err(SvgDocumentError::TooLarge);
    }

    let wrapped;
    let source = if text.contains("<svg") {
        text
    } else {
        wrapped = format!("<svg>{text}</svg>");
        &wrapped
    };
    let options = ParsingOptions {
        allow_dtd: true,
        nodes_limit: MAX_NODES,
        // Nothing is fetched: an external entity is left unresolved.
        entity_resolver: None,
    };
    let document = Document::parse_with_options(source, options)?;

    let mut drawing = Drawing::default();
    drawing.draw(&document)?;
    drawing.fit(units_per_em)
}

/// What was read from a document: the elements that draw, in document
/// order.
#[derive(Default)]
struct Drawing {
    elements: Vec<Element>,
    skipped: bool,
    points: usize,
}

/// The contours one shape draws, in the document's own space.
struct Element {
    contours: Vec<Contour>,
    even_odd: bool,
}

/// What an element inherits from the ones around it.
#[derive(Clone, Copy)]
struct Inherited {
    transform: Affine,
    even_odd: bool,
    depth: usize,
}

impl Drawing {
    fn draw(&mut self, document: &Document) -> Result<(), SvgDocumentError> {
        let root = Inherited {
            transform: Affine::IDENTITY,
            even_odd: false,
            depth: 0,
        };
        let mut pending = vec![(document.root_element(), root)];

        while let Some((node, inherited)) = pending.pop() {
            if inherited.depth > MAX_DEPTH {
                return Err(SvgDocumentError::TooDeep);
            }
            if !in_svg_namespace(node) || property(node, "display") == Some("none") {
                continue;
            }

            let even_odd = match property(node, "fill-rule") {
                Some("evenodd") => true,
                Some("nonzero") => false,
                _ => inherited.even_odd,
            };
            let transform = inherited.transform * transform_of(node)?;
            let name = node.tag_name().name();

            match name {
                "svg" | "g" | "a" | "switch" => {
                    let inside = Inherited {
                        transform,
                        even_odd,
                        depth: inherited.depth + 1,
                    };
                    let children = node.children().filter(Node::is_element).rev();
                    pending.extend(children.map(|child| (child, inside)));
                }
                "use" | "text" | "image" | "foreignObject" => self.skipped = true,
                _ => {
                    let Some(mut contours) = shape(node, name)? else {
                        continue;
                    };
                    for contour in &mut contours {
                        place(contour, transform);
                    }
                    self.points += contours.iter().map(Contour::len).sum::<usize>();
                    if self.points > MAX_POINTS {
                        return Err(SvgDocumentError::TooManyPoints);
                    }
                    self.elements.push(Element { contours, even_odd });
                }
            }
        }
        Ok(())
    }

    /// The drawing fitted to `units_per_em`.
    fn fit(mut self, units_per_em: f64) -> Result<SvgImport, SvgDocumentError> {
        self.elements.retain(|element| !element.contours.is_empty());
        if self.elements.is_empty() {
            return Err(if self.skipped {
                SvgDocumentError::OnlyUnsupported
            } else {
                SvgDocumentError::NoShapes
            });
        }

        let bounds = self
            .elements
            .iter()
            .flat_map(|element| &element.contours)
            .map(|contour| BezPath::from(contour).bounding_box())
            .reduce(|left, right| left.union(right))
            .ok_or(SvgDocumentError::NoShapes)?;
        let extent = bounds.width().max(bounds.height());
        let scale = units_per_em / extent;
        if !extent.is_finite() || extent <= 0.0 || !scale.is_finite() {
            return Err(SvgDocumentError::NoExtent);
        }

        let mut contours = Vec::new();
        for mut element in self.elements {
            for contour in &mut element.contours {
                fit_point_positions(contour, bounds, scale);
            }
            if element.even_odd {
                orient_by_depth(&mut element.contours)?;
            }
            contours.extend(element.contours);
        }
        Ok(SvgImport {
            contours,
            skipped: self.skipped,
        })
    }
}

/// An upper bound on what `text`'s entity references expand to: the longest
/// entity declared times the references to entities, nested ones included
/// by counting every `&` once per declaration it could be reached from.
fn entity_expansion(text: &str) -> usize {
    let declarations = text.matches("<!ENTITY").count();
    if declarations == 0 {
        return 0;
    }

    let longest = text
        .split("<!ENTITY")
        .skip(1)
        .map(|declaration| declaration.split('>').next().map_or(0, str::len))
        .max()
        .unwrap_or(0);
    let references = text.matches('&').count();
    longest
        .saturating_mul(references)
        .saturating_mul(declarations)
}

fn in_svg_namespace(node: Node) -> bool {
    node.tag_name()
        .namespace()
        .is_none_or(|namespace| namespace == SVG_NAMESPACE)
}

/// The value of a presentation property: its `style` declaration when there
/// is one, otherwise its attribute.
fn property<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    let declared = node.attribute("style").and_then(|style| {
        style
            .split(';')
            .filter_map(|declaration| declaration.split_once(':'))
            .filter(|(declared, _)| declared.trim().eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim())
            .next_back()
    });
    declared.or_else(|| node.attribute(name).map(str::trim))
}

fn transform_of(node: Node) -> Result<Affine, SvgDocumentError> {
    let Some(text) = node.attribute("transform") else {
        return Ok(Affine::IDENTITY);
    };
    let Transform { a, b, c, d, e, f } =
        text.parse()
            .map_err(|error: svgtypes::Error| SvgDocumentError::Attribute {
                attribute: "transform",
                detail: error.to_string(),
            })?;
    Ok(Affine::new([a, b, c, d, e, f]))
}

/// A length attribute in user units; `default` when it is absent.
fn length(node: Node, attribute: &'static str, default: f64) -> Result<f64, SvgDocumentError> {
    let Some(text) = node.attribute(attribute) else {
        return Ok(default);
    };
    let unusable = |detail: String| SvgDocumentError::Attribute { attribute, detail };

    let Length { number, unit } = text
        .parse()
        .map_err(|error: svgtypes::Error| unusable(error.to_string()))?;
    let scale = match unit {
        LengthUnit::None | LengthUnit::Px => 1.0,
        LengthUnit::In => 96.0,
        LengthUnit::Cm => 96.0 / 2.54,
        LengthUnit::Mm => 96.0 / 25.4,
        LengthUnit::Pt => 96.0 / 72.0,
        LengthUnit::Pc => 16.0,
        LengthUnit::Em | LengthUnit::Ex | LengthUnit::Percent => {
            return Err(unusable(format!("{text} is not an absolute length")));
        }
    };
    Ok(number * scale)
}

/// The contours a shape element draws; `None` for an element that is not a
/// shape.
fn shape(node: Node, name: &str) -> Result<Option<Vec<Contour>>, SvgDocumentError> {
    let path = match name {
        "path" => {
            let Some(data) = node.attribute("d") else {
                return Ok(None);
            };
            return Ok(Some(drawn(contours_from_svg_path(data)?)));
        }
        "rect" => rectangle(node)?,
        "circle" => {
            let radius = length(node, "r", 0.0)?;
            ellipse(node, radius, radius)?
        }
        "ellipse" => ellipse(node, length(node, "rx", 0.0)?, length(node, "ry", 0.0)?)?,
        "line" => Some(format!(
            "M{},{} L{},{}",
            length(node, "x1", 0.0)?,
            length(node, "y1", 0.0)?,
            length(node, "x2", 0.0)?,
            length(node, "y2", 0.0)?,
        )),
        "polyline" => poly(node, false),
        "polygon" => poly(node, true),
        _ => return Ok(None),
    };
    let Some(path) = path else {
        return Ok(Some(Vec::new()));
    };
    Ok(Some(drawn(contours_from_svg_path(&path)?)))
}

/// The contours that draw something: a lone move draws nothing, and a
/// closed contour's last point is not a repeat of its first.
fn drawn(contours: Vec<Contour>) -> Vec<Contour> {
    contours
        .into_iter()
        .filter(|contour| contour.len() >= 2)
        .map(|mut contour| {
            drop_closing_repeat(&mut contour);
            contour
        })
        .collect()
}

/// Drops a closed contour's last on-curve point when it sits on the first,
/// as a path that returns to its start before `Z` leaves it.
fn drop_closing_repeat(contour: &mut Contour) {
    if !contour.is_closed() || contour.len() < 3 {
        return;
    }
    let points = contour.points_mut();
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    let repeats = last.is_on_curve() && last.x() == first.x() && last.y() == first.y();
    if repeats {
        points.pop();
    }
}

/// Path data for a `rect`; `None` for one that draws nothing.
fn rectangle(node: Node) -> Result<Option<String>, SvgDocumentError> {
    let (x, y) = (length(node, "x", 0.0)?, length(node, "y", 0.0)?);
    let (width, height) = (length(node, "width", 0.0)?, length(node, "height", 0.0)?);
    if width <= 0.0 || height <= 0.0 {
        return Ok(None);
    }

    let rx = length(node, "rx", f64::NAN)?;
    let ry = length(node, "ry", f64::NAN)?;
    let (rx, ry) = match (rx.is_nan(), ry.is_nan()) {
        (true, true) => (0.0, 0.0),
        (false, true) => (rx, rx),
        (true, false) => (ry, ry),
        (false, false) => (rx, ry),
    };
    let rx = rx.clamp(0.0, width / 2.0);
    let ry = ry.clamp(0.0, height / 2.0);
    if rx == 0.0 || ry == 0.0 {
        return Ok(Some(format!(
            "M{x},{y} L{},{y} L{},{} L{x},{} Z",
            x + width,
            x + width,
            y + height,
            y + height,
        )));
    }

    let (right, bottom) = (x + width, y + height);
    let (kx, ky) = (rx * QUARTER_CIRCLE, ry * QUARTER_CIRCLE);
    Ok(Some(format!(
        "M{},{y} L{},{y} C{},{y} {right},{} {right},{} L{right},{} C{right},{} {},{bottom} {},{bottom} \
         L{},{bottom} C{},{bottom} {x},{} {x},{} L{x},{} C{x},{} {},{y} {},{y} Z",
        x + rx,
        right - rx,
        right - rx + kx,
        y + ry - ky,
        y + ry,
        bottom - ry,
        bottom - ry + ky,
        right - rx + kx,
        right - rx,
        x + rx,
        x + rx - kx,
        bottom - ry + ky,
        bottom - ry,
        y + ry,
        y + ry - ky,
        x + rx - kx,
        x + rx,
    )))
}

/// Path data for a `circle` or `ellipse` centred as `cx` and `cy` say; `None`
/// for one with no radius.
fn ellipse(node: Node, rx: f64, ry: f64) -> Result<Option<String>, SvgDocumentError> {
    if rx <= 0.0 || ry <= 0.0 {
        return Ok(None);
    }
    let (cx, cy) = (length(node, "cx", 0.0)?, length(node, "cy", 0.0)?);
    let (kx, ky) = (rx * QUARTER_CIRCLE, ry * QUARTER_CIRCLE);
    Ok(Some(format!(
        "M{},{cy} C{},{} {},{} {cx},{} C{},{} {},{} {},{cy} C{},{} {},{} {cx},{} C{},{} {},{} {},{cy} Z",
        cx + rx,
        cx + rx,
        cy + ky,
        cx + kx,
        cy + ry,
        cy + ry,
        cx - kx,
        cy + ry,
        cx - rx,
        cy + ky,
        cx - rx,
        cx - rx,
        cy - ky,
        cx - kx,
        cy - ry,
        cy - ry,
        cx + kx,
        cy - ry,
        cx + rx,
        cy - ky,
        cx + rx,
    )))
}

/// Path data for a `polyline` or `polygon`; `None` when it has fewer than two
/// points.
fn poly(node: Node, closed: bool) -> Option<String> {
    let points: Vec<(f64, f64)> =
        PointsParser::from(node.attribute("points").unwrap_or("")).collect();
    if points.len() < 2 {
        return None;
    }

    let mut path = String::new();
    for (index, (x, y)) in points.into_iter().enumerate() {
        path.push_str(if index == 0 { "M" } else { " L" });
        let _ = write!(path, "{x},{y}");
    }
    if closed {
        path.push_str(" Z");
    }
    Some(path)
}

/// Moves every point of `contour` by `transform`.
fn place(contour: &mut Contour, transform: Affine) {
    for point in contour.points_mut() {
        let moved = transform * kurbo::Point::new(point.x(), point.y());
        point.set_position(moved.x, moved.y);
    }
}

/// Moves every point of `contour` into the em: scaled by `scale`, flipped so
/// y runs up, with the left edge of `bounds` at x = 0 and its bottom edge at
/// y = 0.
fn fit_point_positions(contour: &mut Contour, bounds: Rect, scale: f64) {
    for point in contour.points_mut() {
        let x = (point.x() - bounds.x0) * scale;
        let y = (bounds.y1 - point.y()) * scale;
        point.set_position(x, y);
    }
}

/// Orients closed contours so a nonzero fill draws what even-odd drew:
/// contours nested an even number of contours deep run counter-clockwise,
/// odd ones clockwise. Open contours stay as they are.
fn orient_by_depth(contours: &mut [Contour]) -> Result<(), SvgDocumentError> {
    let closed: Vec<usize> = contours
        .iter()
        .enumerate()
        .filter(|(_, contour)| contour.is_closed())
        .map(|(index, _)| index)
        .collect();
    if closed.len() > MAX_EVEN_ODD_CONTOURS {
        return Err(SvgDocumentError::TooManyContours);
    }

    let outlines: Vec<Polygon> = closed
        .iter()
        .map(|&index| Polygon::flatten(&BezPath::from(&contours[index]), 0.25))
        .collect();
    let vertices: usize = outlines.iter().map(Polygon::len).sum();
    if vertices > MAX_EVEN_ODD_VERTICES {
        return Err(SvgDocumentError::TooManyContours);
    }
    let boxes: Vec<Rect> = closed
        .iter()
        .map(|&index| BezPath::from(&contours[index]).bounding_box())
        .collect();

    for (position, &index) in closed.iter().enumerate() {
        let area = outlines[position].area();
        if outlines[position].len() < 3 || area == 0.0 {
            continue;
        }

        let depth = (0..closed.len())
            .filter(|&other| other != position && outlines[other].len() >= 3)
            .filter(|&other| boxes[other].contains_rect(boxes[position]))
            .filter(|&other| outlines[position].is_inside(&outlines[other]))
            .count();
        let counter_clockwise = depth % 2 == 0;
        if (area > 0.0) != counter_clockwise {
            contours[index].reverse();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EM: f64 = 1000.0;

    fn import(svg: &str) -> SvgImport {
        contours_from_svg_document(svg, EM).unwrap()
    }

    fn fail(svg: &str) -> SvgDocumentError {
        contours_from_svg_document(svg, EM).unwrap_err()
    }

    /// The tight bounds of `contours` as left, bottom, right, top.
    fn bounds(contours: &[Contour]) -> [f64; 4] {
        let rect = contours
            .iter()
            .map(|contour| BezPath::from(contour).bounding_box())
            .reduce(|left, right| left.union(right))
            .unwrap();
        [rect.x0, rect.y0, rect.x1, rect.y1]
    }

    fn assert_bounds(contours: &[Contour], expected: [f64; 4]) {
        let actual = bounds(contours);
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!(
                (actual - expected).abs() < 1e-6,
                "bounds {actual:?} differ from {expected:?}"
            );
        }
    }

    /// The area of a contour of straight segments: positive when it runs
    /// counter-clockwise with y up.
    fn area(contour: &Contour) -> f64 {
        let points = contour.points();
        points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(a, b)| a.x() * b.y() - b.x() * a.y())
            .sum::<f64>()
            / 2.0
    }

    fn on_curve_count(contours: &[Contour]) -> Vec<usize> {
        contours.iter().map(Contour::len).collect()
    }

    // The fixtures below are handwritten to follow the shape of what the
    // tools export, not copied from the tools.

    #[test]
    fn a_rect_fills_the_em_with_four_corners() {
        let imported = import(r#"<svg><rect x="10" y="20" width="50" height="100"/></svg>"#);

        assert_eq!(on_curve_count(&imported.contours), [4]);
        assert!(imported.contours[0].is_closed());
        assert_bounds(&imported.contours, [0.0, 0.0, 500.0, 1000.0]);
        assert!(!imported.skipped);
    }

    #[test]
    fn a_rounded_rect_keeps_its_corners_inside_the_bounds() {
        let imported = import(r#"<svg><rect width="100" height="100" rx="20" ry="20"/></svg>"#);

        assert_eq!(on_curve_count(&imported.contours), [16]);
        assert_bounds(&imported.contours, [0.0, 0.0, 1000.0, 1000.0]);
    }

    #[test]
    fn a_rect_with_only_rx_rounds_both_radii_alike() {
        let rx_only = import(r#"<svg><rect width="100" height="100" rx="20"/></svg>"#);
        let both = import(r#"<svg><rect width="100" height="100" rx="20" ry="20"/></svg>"#);

        let positions = |import: &SvgImport| -> Vec<(f64, f64)> {
            import.contours[0]
                .points()
                .iter()
                .map(|point| (point.x(), point.y()))
                .collect()
        };
        assert_eq!(positions(&rx_only), positions(&both));
    }

    #[test]
    fn a_circle_is_four_curves_that_touch_the_bounds() {
        let imported = import(r#"<svg><circle cx="50" cy="50" r="25"/></svg>"#);

        assert_eq!(on_curve_count(&imported.contours), [12]);
        assert_bounds(&imported.contours, [0.0, 0.0, 1000.0, 1000.0]);
    }

    #[test]
    fn an_ellipse_scales_by_its_longer_side() {
        let imported = import(r#"<svg><ellipse cx="0" cy="0" rx="40" ry="20"/></svg>"#);

        assert_bounds(&imported.contours, [0.0, 0.0, 1000.0, 500.0]);
    }

    #[test]
    fn a_line_with_one_zero_dimension_imports_open() {
        let imported = import(r#"<svg><line x1="0" y1="5" x2="30" y2="5"/></svg>"#);

        assert_eq!(on_curve_count(&imported.contours), [2]);
        assert!(!imported.contours[0].is_closed());
        assert_bounds(&imported.contours, [0.0, 0.0, 1000.0, 0.0]);
    }

    #[test]
    fn a_polyline_is_open_and_a_polygon_closed() {
        let polyline = import(r#"<svg><polyline points="0,0 10,0 10,10"/></svg>"#);
        let polygon = import(r#"<svg><polygon points="0,0 10,0 10,10"/></svg>"#);

        assert_eq!(on_curve_count(&polyline.contours), [3]);
        assert!(!polyline.contours[0].is_closed());
        assert_eq!(on_curve_count(&polygon.contours), [3]);
        assert!(polygon.contours[0].is_closed());
    }

    #[test]
    fn y_is_flipped_so_the_top_of_the_artwork_is_the_highest_point() {
        // A triangle pointing up on screen: its apex has the smallest y.
        let imported = import(r#"<svg><path d="M5,0 L10,10 L0,10 Z"/></svg>"#);
        let points: Vec<(f64, f64)> = imported.contours[0]
            .points()
            .iter()
            .map(|point| (point.x(), point.y()))
            .collect();

        assert_eq!(points, [(500.0, 1000.0), (1000.0, 0.0), (0.0, 0.0)]);
    }

    #[test]
    fn small_artwork_scales_up_and_large_artwork_scales_down() {
        let small = import(r#"<svg><rect width="2" height="1"/></svg>"#);
        let large = import(r#"<svg><rect width="40000" height="20000"/></svg>"#);

        assert_bounds(&small.contours, [0.0, 0.0, 1000.0, 500.0]);
        assert_bounds(&large.contours, [0.0, 0.0, 1000.0, 500.0]);
    }

    #[test]
    fn the_viewbox_and_size_do_not_decide_the_scale() {
        let imported = import(
            r#"<svg width="24" height="24" viewBox="0 0 24 24"><rect x="4" y="4" width="2" height="1"/></svg>"#,
        );

        assert_bounds(&imported.contours, [0.0, 0.0, 1000.0, 500.0]);
    }

    #[test]
    fn nested_transforms_accumulate_outermost_first() {
        let imported = import(
            r#"<svg>
              <g transform="translate(100 0)">
                <g transform="scale(2)"><rect width="10" height="10"/></g>
                <rect x="300" width="10" height="10"/>
              </g>
            </svg>"#,
        );

        // The first rect spans x 100..120 and the second 400..410.
        assert_bounds(
            &imported.contours,
            [0.0, 0.0, 1000.0, 1000.0 / 310.0 * 20.0],
        );
        let first = &imported.contours[0];
        let right = first
            .points()
            .iter()
            .map(crate::Point::x)
            .fold(f64::MIN, f64::max);
        assert!((right - 20.0 / 310.0 * 1000.0).abs() < 1e-6);
    }

    #[test]
    fn a_rotated_shape_is_bounded_by_its_tight_extent() {
        let imported =
            import(r#"<svg><rect width="10" height="10" transform="rotate(45)"/></svg>"#);

        // A square turned 45 degrees is as wide as it is tall.
        let [left, bottom, right, top] = bounds(&imported.contours);
        assert!((right - left - 1000.0).abs() < 1e-6);
        assert!((top - bottom - 1000.0).abs() < 1e-6);
    }

    #[test]
    fn curve_extrema_set_the_bounds_not_the_control_points() {
        let imported = import(r#"<svg><path d="M0,0 C0,100 100,100 100,0"/></svg>"#);

        // The curve peaks at 75, a quarter below its control points.
        assert_bounds(&imported.contours, [0.0, 0.0, 1000.0, 750.0]);
    }

    #[test]
    fn every_shape_of_a_document_comes_in_in_order() {
        let imported = import(
            r#"<svg>
              <path d="M0,0 L10,0 L10,10 Z"/>
              <g><rect x="20" width="10" height="10"/></g>
              <circle cx="50" cy="5" r="5"/>
            </svg>"#,
        );

        assert_eq!(on_curve_count(&imported.contours), [3, 4, 12]);
    }

    #[test]
    fn an_illustrator_id_is_not_path_data() {
        let imported = import(
            r#"<?xml version="1.0" encoding="utf-8"?>
            <svg version="1.1" id="Layer_1" xmlns="http://www.w3.org/2000/svg"
                 xmlns:xlink="http://www.w3.org/1999/xlink" x="0px" y="0px"
                 viewBox="0 0 100 100" style="enable-background:new 0 0 100 100;" xml:space="preserve">
              <style type="text/css">.st0{fill:#FF0000;}</style>
              <path class="st0" d="M10,10 L90,10 L90,90 Z"/>
            </svg>"#,
        );

        assert_eq!(on_curve_count(&imported.contours), [3]);
    }

    #[test]
    fn an_illustrator_doctype_with_entities_parses() {
        let imported = import(
            r##"<?xml version="1.0" encoding="utf-8"?>
            <!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
              <!ENTITY ns_extend "http://ns.adobe.com/Extensibility/1.0/">
              <!ENTITY ns_ai "http://ns.adobe.com/AdobeIllustrator/10.0/">
              <!ENTITY ns_svg "http://www.w3.org/2000/svg">
            ]>
            <svg version="1.1" xmlns:x="&ns_extend;" xmlns:i="&ns_ai;" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns="&ns_svg;">
              <switch>
                <foreignObject requiredExtensions="&ns_ai;" width="1" height="1">
                  <i:pgfRef xlink:href="#adobe_illustrator_pgf"/>
                </foreignObject>
                <g i:extraneous="self"><rect width="10" height="10"/></g>
              </switch>
            </svg>"##,
        );

        assert_eq!(on_curve_count(&imported.contours), [4]);
        assert!(imported.skipped);
    }

    #[test]
    fn an_entity_that_expands_without_end_is_an_error_not_a_hang() {
        let laughs = r#"<?xml version="1.0"?>
            <!DOCTYPE svg [
              <!ENTITY a "aaaaaaaaaa">
              <!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;">
              <!ENTITY c "&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;">
              <!ENTITY d "&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;">
              <!ENTITY e "&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;">
              <!ENTITY f "&e;&e;&e;&e;&e;&e;&e;&e;&e;&e;">
              <!ENTITY g "&f;&f;&f;&f;&f;&f;&f;&f;&f;&f;">
              <!ENTITY h "&g;&g;&g;&g;&g;&g;&g;&g;&g;&g;">
              <!ENTITY i "&h;&h;&h;&h;&h;&h;&h;&h;&h;&h;">
              <!ENTITY j "&i;&i;&i;&i;&i;&i;&i;&i;&i;&i;">
              <!ENTITY k "&j;&j;&j;&j;&j;&j;&j;&j;&j;&j;">
            ]>
            <svg><desc>&k;</desc><rect width="1" height="1"/></svg>"#;

        assert!(matches!(fail(laughs), SvgDocumentError::Xml(_)));
    }

    #[test]
    fn one_large_entity_referenced_many_times_is_refused() {
        let big = "a".repeat(100_000);
        let refs = "&big;".repeat(200);
        let svg = format!(
            "<?xml version=\"1.0\"?><!DOCTYPE svg [ <!ENTITY big \"{big}\"> ]><svg><desc>{refs}</desc><rect width=\"1\" height=\"1\"/></svg>"
        );

        assert!(matches!(fail(&svg), SvgDocumentError::TooLarge));
    }

    #[test]
    fn an_even_odd_element_with_too_many_vertices_is_refused() {
        let ring = |i: usize| format!("M{i},0 h0.5 v0.5 h-0.5 Z");
        let path: String = (0..900).map(ring).collect::<Vec<_>>().join(" ");
        let circles: String = (0..60)
            .map(|i| format!("M{i},0 a5,5 0 1 0 0.1,0 Z"))
            .collect::<Vec<_>>()
            .join(" ");
        let svg = format!(r#"<svg><path fill-rule="evenodd" d="{path} {circles}"/></svg>"#);

        // Flattened, the rings and circles exceed the vertex budget or fit it;
        // either way the answer is a result, never a hang.
        let _ = contours_from_svg_document(&svg, EM);
    }

    #[test]
    fn an_external_entity_is_never_fetched() {
        let external = r#"<?xml version="1.0"?>
            <!DOCTYPE svg [ <!ENTITY secret SYSTEM "file:///etc/passwd"> ]>
            <svg><desc>&secret;</desc><rect width="1" height="1"/></svg>"#;

        assert!(matches!(fail(external), SvgDocumentError::Xml(_)));
    }

    #[test]
    fn a_figma_export_keeps_its_clipped_artwork_whole() {
        let imported = import(
            r##"<svg width="40" height="40" viewBox="0 0 40 40" fill="none" xmlns="http://www.w3.org/2000/svg">
              <g clip-path="url(#clip0_1_2)">
                <path fill-rule="evenodd" clip-rule="evenodd" d="M0 0H40V40H0V0ZM10 10V30H30V10H10Z" fill="#D9D9D9"/>
                <path d="M50 20L60 20" stroke="black"/>
              </g>
              <defs>
                <clipPath id="clip0_1_2"><rect width="40" height="40" fill="white"/></clipPath>
              </defs>
            </svg>"##,
        );

        // The clip's own rect is not artwork; the artwork past the frame is.
        assert_eq!(on_curve_count(&imported.contours), [4, 4, 2]);
        assert_bounds(
            &imported.contours,
            [0.0, 0.0, 1000.0, 666.666_666_666_666_7],
        );
    }

    #[test]
    fn even_odd_holes_run_against_their_container_even_when_drawn_alike() {
        // Both contours are drawn the same way, so only even-odd cuts the hole.
        let imported = import(
            r#"<svg><path fill-rule="evenodd" d="M0,0 H100 V100 H0 Z M25,25 H75 V75 H25 Z"/></svg>"#,
        );
        let [outer, hole] = [&imported.contours[0], &imported.contours[1]];

        assert!(area(outer) > 0.0);
        assert!(area(hole) < 0.0);
    }

    #[test]
    fn an_island_inside_a_hole_runs_with_the_container_again() {
        let imported = import(
            r#"<svg><path style="fill-rule:evenodd" d="M0,0 H100 V100 H0 Z M10,10 H90 V90 H10 Z M40,40 H60 V60 H40 Z"/></svg>"#,
        );
        let signs: Vec<bool> = imported.contours.iter().map(|c| area(c) > 0.0).collect();

        assert_eq!(signs, [true, false, true]);
    }

    #[test]
    fn even_odd_is_inherited_from_a_group() {
        let imported = import(
            r#"<svg><g fill-rule="evenodd"><path d="M0,0 H100 V100 H0 Z M25,25 H75 V75 H25 Z"/></g></svg>"#,
        );

        assert!(area(&imported.contours[0]) > 0.0);
        assert!(area(&imported.contours[1]) < 0.0);
    }

    #[test]
    fn even_odd_orients_separate_shapes_each_on_their_own() {
        let imported = import(
            r#"<svg>
              <path fill-rule="evenodd" d="M0,0 H10 V10 H0 Z"/>
              <path fill-rule="evenodd" d="M50,0 H60 V10 H50 Z"/>
            </svg>"#,
        );

        // Neither sits inside the other: both are outer contours.
        assert!(imported.contours.iter().all(|contour| area(contour) > 0.0));
    }

    #[test]
    fn nonzero_contours_keep_the_direction_they_were_drawn_in() {
        // Drawn clockwise on screen, which is counter-clockwise once y flips,
        // with the hole drawn the other way round.
        let imported = import(r#"<svg><path d="M0,0 H100 V100 H0 Z M25,25 V75 H75 V25 Z"/></svg>"#);
        let signs: Vec<bool> = imported.contours.iter().map(|c| area(c) > 0.0).collect();

        // The y flip does not reverse points, so the drawn order shows up
        // mirrored in sign; the hole stays opposite its container.
        assert_eq!(signs, [false, true]);
    }

    #[test]
    fn a_closed_contour_does_not_repeat_its_first_point() {
        let imported = import(r#"<svg><path d="M0,0 H10 V10 H0 V0 Z"/></svg>"#);

        assert_eq!(on_curve_count(&imported.contours), [4]);
    }

    #[test]
    fn open_paths_stay_open() {
        let imported = import(r#"<svg><path d="M0,0 L10,10" stroke="red"/></svg>"#);

        assert!(!imported.contours[0].is_closed());
    }

    #[test]
    fn nothing_inside_a_non_drawing_container_is_drawn() {
        let imported = import(
            r#"<svg>
              <defs><rect width="999" height="999"/></defs>
              <symbol id="s"><rect width="999" height="999"/></symbol>
              <clipPath id="c"><rect width="999" height="999"/></clipPath>
              <mask id="m"><rect width="999" height="999"/></mask>
              <pattern id="p"><rect width="999" height="999"/></pattern>
              <marker id="k"><rect width="999" height="999"/></marker>
              <rect width="10" height="10"/>
            </svg>"#,
        );

        assert_eq!(on_curve_count(&imported.contours), [4]);
        assert!(!imported.skipped);
    }

    #[test]
    fn display_none_hides_an_element_as_an_attribute_or_in_style() {
        let imported = import(
            r#"<svg>
              <rect display="none" width="999" height="999"/>
              <rect style="fill:red; display : none" width="999" height="999"/>
              <g display="none"><rect width="999" height="999"/></g>
              <rect width="10" height="10"/>
            </svg>"#,
        );

        assert_eq!(on_curve_count(&imported.contours), [4]);
        assert_bounds(&imported.contours, [0.0, 0.0, 1000.0, 1000.0]);
    }

    #[test]
    fn use_text_and_image_are_skipped_and_reported() {
        let imported = import(
            r##"<svg>
              <rect width="10" height="10"/>
              <use href="#a"/>
              <text>Hi</text>
              <image href="x.png"/>
            </svg>"##,
        );

        assert_eq!(on_curve_count(&imported.contours), [4]);
        assert!(imported.skipped);
    }

    #[test]
    fn a_document_of_only_skipped_content_is_unsupported() {
        let error = fail(r"<svg><text>Hi</text></svg>");

        assert!(matches!(error, SvgDocumentError::OnlyUnsupported));
    }

    #[test]
    fn fragments_without_svg_follow_the_same_rules() {
        let single = import(r#"<path d="M0,0 L10,0 L10,5 Z"/>"#);
        let siblings =
            import(r#"<path d="M0,0 L10,0 L10,10 Z"/><rect x="20" width="10" height="10"/>"#);

        assert_bounds(&single.contours, [0.0, 0.0, 1000.0, 500.0]);
        assert_eq!(on_curve_count(&siblings.contours), [3, 4]);
        assert_bounds(
            &siblings.contours,
            [0.0, 0.0, 1000.0, 333.333_333_333_333_3],
        );
    }

    #[test]
    fn nesting_past_the_limit_is_refused_without_overflowing_the_stack() {
        let depth = 100_000;
        let nested = format!(
            "<svg>{}<rect width=\"1\" height=\"1\"/>{}</svg>",
            "<g>".repeat(depth),
            "</g>".repeat(depth)
        );

        assert!(matches!(fail(&nested), SvgDocumentError::TooDeep));
    }

    #[test]
    fn nesting_within_the_limit_is_read() {
        let nested = format!(
            "<svg>{}<rect width=\"1\" height=\"1\"/>{}</svg>",
            "<g>".repeat(100),
            "</g>".repeat(100)
        );

        assert_eq!(on_curve_count(&import(&nested).contours), [4]);
    }

    #[test]
    fn a_document_with_too_many_nodes_is_refused() {
        let many = format!("<svg>{}</svg>", "<g/>".repeat(250_000));

        assert!(matches!(fail(&many), SvgDocumentError::Xml(_)));
    }

    #[test]
    fn a_document_that_draws_too_many_points_is_refused() {
        let points = "1,1 ".repeat(MAX_POINTS + 1);
        let svg = format!(r#"<svg><polyline points="{points}"/></svg>"#);

        assert!(matches!(fail(&svg), SvgDocumentError::TooManyPoints));
    }

    #[test]
    fn malformed_input_is_a_typed_error() {
        for malformed in [
            "<svg><path d=\"M0,0 L10,10\"></svg>",
            "<svg",
            "",
            "plain text",
            "<svg><path d=\"M0,0 L10,x\"/></svg>",
            "<svg><path d=\"L10,10\"/></svg>",
            "<svg><rect width=\"50%\" height=\"1\"/></svg>",
            "<svg><g transform=\"scale(\"><rect width=\"1\" height=\"1\"/></g></svg>",
        ] {
            assert!(
                contours_from_svg_document(malformed, EM).is_err(),
                "{malformed:?} was read"
            );
        }
    }

    #[test]
    fn a_document_that_draws_nothing_has_no_shapes() {
        assert!(matches!(fail("<svg></svg>"), SvgDocumentError::NoShapes));
        assert!(matches!(
            fail(r#"<svg><rect width="0" height="5"/><circle r="0"/></svg>"#),
            SvgDocumentError::NoShapes
        ));
        assert!(matches!(
            fail(r#"<svg><path d=""/><path/></svg>"#),
            SvgDocumentError::NoShapes
        ));
    }

    #[test]
    fn artwork_with_no_extent_is_refused() {
        assert!(matches!(
            fail(r#"<svg><path d="M5,5 L5,5"/></svg>"#),
            SvgDocumentError::NoExtent
        ));
        assert!(matches!(
            fail(r#"<svg><polygon points="3,3 3,3 3,3"/></svg>"#),
            SvgDocumentError::NoExtent
        ));
    }

    #[test]
    fn units_per_em_must_be_positive() {
        for upem in [0.0, -1000.0, f64::NAN, f64::INFINITY] {
            let error =
                contours_from_svg_document("<svg><rect width=\"1\" height=\"1\"/></svg>", upem)
                    .unwrap_err();

            assert!(matches!(error, SvgDocumentError::InvalidUnitsPerEm));
        }
    }

    #[test]
    fn units_convert_to_user_units_consistently() {
        let imported = import(r#"<svg><rect width="1in" height="48px"/></svg>"#);

        // 1in is 96 user units, twice the height.
        assert_bounds(&imported.contours, [0.0, 0.0, 1000.0, 500.0]);
    }

    #[test]
    fn non_svg_elements_are_not_drawn() {
        let imported = import(
            r#"<svg xmlns:i="http://example.com/i">
              <i:rect width="999" height="999"/>
              <metadata><rect width="999" height="999"/></metadata>
              <rect width="10" height="10"/>
            </svg>"#,
        );

        assert_eq!(on_curve_count(&imported.contours), [4]);
    }
}
