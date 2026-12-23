//! The contours each shape element draws, in the document's own space.

use roxmltree::Node;
use svgtypes::{Length, LengthUnit, PointsParser};

use super::SvgDocumentError;
use super::contours::ContourExt;
use crate::Contour;
use crate::svg_path::contours_from_svg_path;

/// The control offset of a cubic that draws a quarter circle, as a fraction
/// of the radius.
const QUARTER_CIRCLE: f64 = 0.552_284_749_830_793_4;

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
pub(super) fn shape(node: Node, name: &str) -> Result<Option<Vec<Contour>>, SvgDocumentError> {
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
            contour.drop_closing_repeat();
            contour
        })
        .collect()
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
    let points: Vec<String> = PointsParser::from(node.attribute("points").unwrap_or(""))
        .map(|(x, y)| format!("{x},{y}"))
        .collect();
    if points.len() < 2 {
        return None;
    }

    let close = if closed { " Z" } else { "" };
    Some(format!("M{}{close}", points.join(" L")))
}
