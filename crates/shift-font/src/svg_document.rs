//! Contours from an SVG document or fragment, as design tools put them on
//! the clipboard.
//!
//! Illustrator and Figma copy SVG that draws shapes, not font outlines, in
//! the tool's own units and with y down. [`contours_from_svg_document`]
//! reads every shape, applies the transforms around it, and fits the
//! artwork to a font's em: one uniform scale, y up, the artwork's left edge
//! at x = 0 and its bottom edge at y = 0.

mod contours;
mod entities;
mod orient;
mod shapes;
mod style;
#[cfg(test)]
mod tests;

use kurbo::{Affine, BezPath, Shape};
use roxmltree::{Document, Node, ParsingOptions};
use svgtypes::Transform;

use crate::Contour;
use contours::ContourExt;
use entities::resolve_entities;
use orient::{Budget, orient_even_odd, orient_nonzero};
use shapes::shape;
use style::{Display, FillRule, StyleSheet};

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

/// The most closed contours one shape may hold when its contours must be
/// compared: an even-odd shape, or a nonzero one that runs both ways.
const MAX_NESTED_CONTOURS: usize = 1_000;

/// The most flattened vertices those comparisons may hold in all, counted as
/// each curve is flattened.
const MAX_NESTED_VERTICES: usize = 100_000;

/// The most vertex-edge comparisons those shapes may make in all.
const MAX_NESTED_WORK: usize = 50_000_000;

/// The longest entity name a reference is read by, in bytes.
const MAX_ENTITY_NAME: usize = 256;

/// The most text a document's entity references may add, in bytes.
const MAX_ENTITY_EXPANSION: usize = 1024 * 1024;

/// Whether an import drew everything its document held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completeness {
    /// Every shape was drawn and nothing else was there.
    Whole,
    /// The document also held `use`, `text`, `image` or `foreignObject`
    /// content, which is left out.
    Partial,
}

/// The contours an SVG document draws, fitted to an em.
#[derive(Clone, Debug)]
pub struct SvgImport {
    /// The contours, in font units with y up.
    pub contours: Vec<Contour>,
    pub completeness: Completeness,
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

    #[error("the SVG's DOCTYPE cannot be read")]
    Doctype,

    #[error("the SVG's entity {0} holds a quote, `<`, `&` or `--`")]
    EntityValue(String),

    #[error("the SVG nests deeper than {MAX_DEPTH} elements")]
    TooDeep,

    #[error("the SVG draws more than {MAX_POINTS} points")]
    TooManyPoints,

    #[error("the SVG has more than {MAX_NESTED_CONTOURS} contours to compare in one shape")]
    TooManyContours,

    #[error("the SVG's shapes are too complex to orient")]
    TooComplex,

    #[error("the SVG has coordinates that are not finite numbers")]
    NotFinite,

    #[error("the SVG's {attribute} is not usable: {detail}")]
    Attribute {
        attribute: &'static str,
        detail: String,
    },

    #[error("the SVG's path data is invalid: {0}")]
    Path(#[from] crate::svg_path::SvgPathError),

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
/// `fill-rule` and `display` come from the element's `style`, then from
/// local class rules in a `<style>` block (`.a`, `.a, .b`; later rules win),
/// then from the attribute. The class rules keep each value as a small enum and
/// nothing else of a declaration.
///
/// Outer contours all run counter-clockwise, so overlapping elements add in a
/// font's nonzero fill whatever their rules or drawing directions. An element
/// whose `fill-rule` is `evenodd`, inherited from its parents, has its closed
/// contours oriented by how deeply they nest: even depths counter-clockwise,
/// odd ones clockwise. A contour touching its container still nests in it,
/// and contours that coincide cancel in pairs, however their straight edges
/// are split into vertices. A nonzero element is turned one outer contour at a
/// time, each with everything nested in it, so its holes and islands keep
/// their direction against their own outer. Contours of one element that
/// cross each other are not resolved: each is an outer contour.
///
/// Anything outside this is not drawn, and `skipped` says so for `use`,
/// `text`, `image` and `foreignObject`.
///
/// # Errors
///
/// Returns an [`SvgDocumentError`] for text that is not well-formed XML or
/// is over a size, depth or point limit, for an attribute or path data that
/// cannot be read, for a document that draws nothing or only content that
/// is skipped, for even-odd shapes too complex to orient, for coordinates that
/// overflow, and for artwork with no width and no height. Nothing is
/// fetched, so an external entity or a stylesheet link is never followed, and
/// entity declarations in a DOCTYPE are read and substituted here, not by the
/// XML parser, under a fixed budget, outside comments and CDATA, and only when
/// the value holds no quote, `<`, `&` or `--`.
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

    let text = resolve_entities(text)?;
    let wrapped;
    let source = if text.contains("<svg") {
        &*text
    } else {
        wrapped = format!("<svg>{text}</svg>");
        &wrapped
    };
    let options = ParsingOptions {
        // The DOCTYPE is gone by now; one the above did not find is refused.
        allow_dtd: false,
        nodes_limit: MAX_NODES,
        // Nothing is fetched.
        entity_resolver: None,
    };
    let document = Document::parse_with_options(source, options)?;

    let mut drawing = Drawing::default();
    drawing.draw(&document, &StyleSheet::of(&document)?)?;
    drawing.fitted(units_per_em)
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
    fill_rule: FillRule,
}

/// What an element inherits from the ones around it.
#[derive(Clone, Copy)]
struct Inherited {
    transform: Affine,
    fill_rule: FillRule,
    depth: usize,
}

impl Drawing {
    fn draw(&mut self, document: &Document, sheet: &StyleSheet) -> Result<(), SvgDocumentError> {
        let root = Inherited {
            transform: Affine::IDENTITY,
            fill_rule: FillRule::NonZero,
            depth: 0,
        };
        let mut pending = vec![(document.root_element(), root)];

        while let Some((node, inherited)) = pending.pop() {
            if inherited.depth > MAX_DEPTH {
                return Err(SvgDocumentError::TooDeep);
            }
            if !in_svg_namespace(node) || sheet.display(node) == Some(Display::Hidden) {
                continue;
            }

            let fill_rule = sheet.fill_rule(node).unwrap_or(inherited.fill_rule);
            let transform = inherited.transform * transform_of(node)?;
            if !transform.is_finite() {
                return Err(SvgDocumentError::NotFinite);
            }
            let name = node.tag_name().name();

            match name {
                "svg" | "g" | "a" | "switch" => {
                    let inside = Inherited {
                        transform,
                        fill_rule,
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
                        contour.place(transform);
                        contour.ensure_finite()?;
                    }
                    self.points += contours.iter().map(Contour::len).sum::<usize>();
                    if self.points > MAX_POINTS {
                        return Err(SvgDocumentError::TooManyPoints);
                    }
                    self.elements.push(Element {
                        contours,
                        fill_rule,
                    });
                }
            }
        }
        Ok(())
    }

    /// The drawing fitted to `units_per_em`.
    fn fitted(mut self, units_per_em: f64) -> Result<SvgImport, SvgDocumentError> {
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
        let mut budget = Budget::default();
        for mut element in self.elements {
            for contour in &mut element.contours {
                contour.fit_point_positions(bounds, scale);
                contour.ensure_finite()?;
            }
            match element.fill_rule {
                FillRule::EvenOdd => orient_even_odd(&mut element.contours, &mut budget)?,
                FillRule::NonZero => orient_nonzero(&mut element.contours, &mut budget)?,
            }
            contours.extend(element.contours);
        }
        if contours.is_empty() {
            return Err(SvgDocumentError::NoShapes);
        }
        let completeness = if self.skipped {
            Completeness::Partial
        } else {
            Completeness::Whole
        };
        Ok(SvgImport {
            contours,
            completeness,
        })
    }
}

fn in_svg_namespace(node: Node) -> bool {
    node.tag_name()
        .namespace()
        .is_none_or(|namespace| namespace == SVG_NAMESPACE)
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
