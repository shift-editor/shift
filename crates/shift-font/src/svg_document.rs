//! Contours from an SVG document or fragment, as design tools put them on
//! the clipboard.
//!
//! Illustrator and Figma copy SVG that draws shapes, not font outlines, in
//! the tool's own units and with y down. [`contours_from_svg_document`]
//! reads every shape, applies the transforms around it, and fits the
//! artwork to a font's em: one uniform scale, y up, the artwork's left edge
//! at x = 0 and its bottom edge at y = 0.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use kurbo::{Affine, BezPath, ParamCurve, PathEl, Rect, Shape};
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

/// The most closed contours one even-odd element may hold.
const MAX_EVEN_ODD_CONTOURS: usize = 1_000;

/// The most flattened vertices a document's even-odd elements may hold in
/// all, counted as each curve is flattened.
const MAX_EVEN_ODD_VERTICES: usize = 100_000;

/// The most vertex-edge comparisons orienting a document's even-odd
/// elements may make.
const MAX_EVEN_ODD_WORK: usize = 50_000_000;

/// How far a flattened outline may stray from its curves, in font units.
const FLATTEN_TOLERANCE: f64 = 0.25;

/// How near a point must be to an edge to lie on it, in font units.
const ON_EDGE: f64 = 1e-6;

/// The longest entity name a reference is read by, in bytes.
const MAX_ENTITY_NAME: usize = 256;

/// The most distinct class and property pairs the style sheets may declare.
const MAX_CLASS_RULES: usize = 100_000;

/// The most text a document's entity references may add, in bytes.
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

    #[error("the SVG's DOCTYPE cannot be read")]
    Doctype,

    #[error("the SVG nests deeper than {MAX_DEPTH} elements")]
    TooDeep,

    #[error("the SVG draws more than {MAX_POINTS} points")]
    TooManyPoints,

    #[error("the SVG has more than {MAX_EVEN_ODD_CONTOURS} even-odd contours in one element")]
    TooManyContours,

    #[error("the SVG's even-odd shapes are too complex to orient")]
    TooComplex,

    #[error("the SVG has coordinates that are not finite numbers")]
    NotFinite,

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
/// `fill-rule` and `display` come from the element's `style`, then from
/// local class rules in a `<style>` block (`.a`, `.a, .b`; later rules win),
/// then from the attribute.
///
/// Outer contours all run counter-clockwise, so overlapping elements add in a
/// font's nonzero fill whatever their rules or drawing directions. An element
/// whose `fill-rule` is `evenodd`, inherited from its parents, has its closed
/// contours oriented by how deeply they nest: even depths counter-clockwise,
/// odd depths clockwise. A contour touching its container still nests in it,
/// and contours that coincide cancel in pairs. A nonzero element keeps its own
/// holes: it is turned as a whole. Contours of one element that cross each
/// other are not resolved.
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
/// XML parser, under a fixed budget.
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
    fn draw(&mut self, document: &Document, sheet: &StyleSheet) -> Result<(), SvgDocumentError> {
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
            if !in_svg_namespace(node) || property(node, "display", sheet) == Some("none") {
                continue;
            }

            let even_odd = match property(node, "fill-rule", sheet) {
                Some("evenodd") => true,
                Some("nonzero") => false,
                _ => inherited.even_odd,
            };
            let transform = inherited.transform * transform_of(node)?;
            if !transform.is_finite() {
                return Err(SvgDocumentError::NotFinite);
            }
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
                        contour.place(transform);
                        contour.ensure_finite()?;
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
        let mut budget = Budget::default();
        for mut element in self.elements {
            for contour in &mut element.contours {
                contour.fit_point_positions(bounds, scale);
                contour.ensure_finite()?;
            }
            if element.even_odd {
                orient_by_depth(&mut element.contours, &mut budget)?;
            } else {
                face_outer_contours_alike(&mut element.contours);
            }
            contours.extend(element.contours);
        }
        if contours.is_empty() {
            return Err(SvgDocumentError::NoShapes);
        }
        Ok(SvgImport {
            contours,
            skipped: self.skipped,
        })
    }
}

/// What a document's DOCTYPE declared that is worth reading: entities with a
/// plain quoted value.
type Entities<'a> = HashMap<&'a str, &'a str>;

/// `text` with its DOCTYPE removed and the entities it declared substituted.
///
/// Illustrator declares namespace entities in an internal subset and uses
/// them in `xmlns` attributes. The XML parser never sees a DTD (it refuses
/// one), so it cannot expand anything: this reads the declarations itself,
/// splices each reference's value in under one budget for the whole document,
/// and leaves what it cannot read for the parser to reject. A mistake here
/// can lose an entity or refuse a document, never expand without bound.
/// Entities that nest, that are external or that are parameters are not
/// substituted, so a reference to one is an error.
fn resolve_entities(text: &str) -> Result<Cow<'_, str>, SvgDocumentError> {
    let Some(doctype) = find_doctype(text) else {
        return Ok(Cow::Borrowed(text));
    };
    let Doctype {
        before,
        entities,
        after,
    } = doctype.read()?;

    let mut resolved = String::with_capacity(text.len());
    resolved.push_str(before);
    let mut expanded = 0usize;
    let mut rest = after;
    while let Some((plain, reference)) = rest.split_once('&') {
        resolved.push_str(plain);

        let value = entity_name(reference)
            .filter(|name| !is_predefined_reference(name))
            .and_then(|name| Some((name, entities.get(name)?)));
        let Some((name, value)) = value else {
            resolved.push('&');
            rest = reference;
            continue;
        };

        expanded = expanded.saturating_add(value.len());
        if expanded > MAX_ENTITY_EXPANSION {
            return Err(SvgDocumentError::TooLarge);
        }
        resolved.push_str(value);
        rest = reference
            .strip_prefix(name)
            .and_then(|tail| tail.strip_prefix(';'))
            .unwrap_or_default();
    }
    resolved.push_str(rest);
    Ok(Cow::Owned(resolved))
}

/// The name a reference starting at `text` (just past its `&`) spells, when a
/// `;` ends it within the longest name read.
fn entity_name(text: &str) -> Option<&str> {
    let end = text
        .bytes()
        .take(MAX_ENTITY_NAME + 1)
        .position(|byte| byte == b';')?;
    text.get(..end)
}

/// Whether `name` is a character reference or one of XML's five entities,
/// which a DOCTYPE cannot redefine.
fn is_predefined_reference(name: &str) -> bool {
    name.starts_with('#') || matches!(name, "amp" | "lt" | "gt" | "quot" | "apos")
}

fn is_xml_space(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\r' | '\n')
}

/// A document split where its DOCTYPE starts: the text before, and the text
/// from just past `<!DOCTYPE`.
struct Split<'a> {
    before: &'a str,
    doctype: &'a str,
}

/// Splits `text` at its DOCTYPE, which is the first thing in the prolog after
/// any comments and processing instructions. `None` when there is none.
fn find_doctype(text: &str) -> Option<Split<'_>> {
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|c| c == '\u{feff}' || is_xml_space(c));
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.split_once("-->")?.1;
        } else if let Some(instruction) = rest.strip_prefix("<?") {
            rest = instruction.split_once("?>")?.1;
        } else {
            break;
        }
    }
    let doctype = rest.strip_prefix("<!DOCTYPE")?;
    Some(Split {
        before: text.get(..text.len() - rest.len())?,
        doctype,
    })
}

/// A DOCTYPE read: what came before it, the entities it declared, and what
/// follows it.
struct Doctype<'a> {
    before: &'a str,
    entities: Entities<'a>,
    after: &'a str,
}

impl<'a> Split<'a> {
    /// Reads the DOCTYPE this found. The first declaration of a name is the one
    /// that counts, as in XML.
    fn read(&self) -> Result<Doctype<'a>, SvgDocumentError> {
        let split = self;
        let unreadable = || SvgDocumentError::Doctype;
        let mut entities = Entities::new();
        let mut in_subset = false;
        let mut rest = split.doctype;

        while let Some(character) = rest.chars().next() {
            let tail = rest.get(character.len_utf8()..).ok_or_else(unreadable)?;
            rest = match character {
                '"' | '\'' => tail.split_once(character).ok_or_else(unreadable)?.1,
                '[' if !in_subset => {
                    in_subset = true;
                    tail
                }
                ']' if in_subset => {
                    in_subset = false;
                    tail
                }
                '>' if !in_subset => {
                    return Ok(Doctype {
                        before: split.before,
                        entities,
                        after: tail,
                    });
                }
                '<' if in_subset => {
                    if let Some(comment) = rest.strip_prefix("<!--") {
                        comment.split_once("-->").ok_or_else(unreadable)?.1
                    } else if let Some(instruction) = rest.strip_prefix("<?") {
                        instruction.split_once("?>").ok_or_else(unreadable)?.1
                    } else if rest.starts_with("<!ENTITY") {
                        let declaration = entity_declaration(rest).ok_or_else(unreadable)?;
                        if let Some((name, value)) = declaration.entity {
                            entities.entry(name).or_insert(value);
                        }
                        declaration.after
                    } else {
                        tail
                    }
                }
                _ => tail,
            };
        }
        Err(unreadable())
    }
}

/// An `<!ENTITY ...>` declaration read, and the text after it.
struct Declaration<'a> {
    /// Its name and quoted value; `None` for a parameter or external entity.
    entity: Option<(&'a str, &'a str)>,
    after: &'a str,
}

/// The name and quoted value of the declaration `<!ENTITY ...>` at the start
/// of `rest` (`None` for a parameter or external entity), and the text after
/// it. `None` overall when it never ends.
fn entity_declaration(rest: &str) -> Option<Declaration<'_>> {
    let mut quote = None;
    let mut end = None;
    for (offset, character) in rest.char_indices() {
        match (quote, character) {
            (None, '"' | '\'') => quote = Some(character),
            (Some(open), character) if open == character => quote = None,
            (None, '>') => {
                end = Some(offset);
                break;
            }
            _ => {}
        }
    }
    let end = end?;

    let body = rest.get(..end)?.strip_prefix("<!ENTITY")?;
    let declaration = body
        .trim_start_matches(is_xml_space)
        .split_once(is_xml_space)
        .filter(|(name, _)| !name.starts_with('%'))
        .and_then(|(name, after)| {
            let after = after.trim_start_matches(is_xml_space);
            let open = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, _) = after.strip_prefix(open)?.split_once(open)?;
            Some((name, value))
        });
    Some(Declaration {
        entity: declaration,
        after: rest.get(end + 1..)?,
    })
}

fn in_svg_namespace(node: Node) -> bool {
    node.tag_name()
        .namespace()
        .is_none_or(|namespace| namespace == SVG_NAMESPACE)
}

/// The `fill-rule` and `display` declarations of a document's local class
/// rules.
///
/// Only `.name` selectors, alone or in a comma list, are read, and only
/// these two properties; anything else in a `<style>` block is left out.
/// Each class and property keeps the value its latest rule gave it, with that
/// rule's place in the source.
#[derive(Default)]
struct StyleSheet {
    declared: HashMap<(String, &'static str), (usize, String)>,
    blocks: usize,
}

impl StyleSheet {
    fn of(document: &Document) -> Result<Self, SvgDocumentError> {
        let mut sheet = Self::default();
        let styles = document.descendants().filter(|node| {
            node.is_element()
                && node.tag_name().name() == "style"
                && in_svg_namespace(*node)
                && node
                    .attribute("type")
                    .is_none_or(|kind| kind.trim() == "text/css")
        });
        for style in styles {
            let text: String = style.children().filter_map(|child| child.text()).collect();
            sheet.read(&text)?;
        }
        Ok(sheet)
    }

    fn read(&mut self, css: &str) -> Result<(), SvgDocumentError> {
        let mut plain = String::with_capacity(css.len());
        let mut rest = css;
        while let Some((code, comment)) = rest.split_once("/*") {
            plain.push_str(code);
            rest = comment.split_once("*/").map_or("", |(_, after)| after);
        }
        plain.push_str(rest);

        for block in plain.split('}') {
            let Some((selectors, declarations)) = block.split_once('{') else {
                continue;
            };
            self.blocks += 1;

            // The last declaration of a property in a block is the one that counts.
            let mut values: Vec<(&'static str, &str)> = Vec::new();
            for declaration in declarations.split(';') {
                let Some((name, value)) = declaration.split_once(':') else {
                    continue;
                };
                if let Some(property) = styled_property(name.trim()) {
                    values.retain(|(known, _)| *known != property);
                    values.push((property, strip_important(value)));
                }
            }
            if values.is_empty() {
                continue;
            }

            let classes = selectors
                .split(',')
                .filter_map(|selector| selector.trim().strip_prefix('.'))
                .filter(|name| {
                    !name.is_empty()
                        && name
                            .chars()
                            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
                });
            for class in classes {
                for &(property, value) in &values {
                    self.declared.insert(
                        (class.to_owned(), property),
                        (self.blocks, value.to_owned()),
                    );
                }
                if self.declared.len() > MAX_CLASS_RULES {
                    return Err(SvgDocumentError::TooLarge);
                }
            }
        }
        Ok(())
    }

    /// The value the class rules give `name` on `node`; of the element's
    /// classes, the one declared latest wins.
    fn value(&self, node: Node, name: &'static str) -> Option<&str> {
        node.attribute("class")?
            .split_whitespace()
            .filter_map(|class| self.declared.get(&(class.to_owned(), name)))
            .max_by_key(|(order, _)| *order)
            .map(|(_, value)| value.as_str())
    }
}

fn styled_property(name: &str) -> Option<&'static str> {
    ["fill-rule", "display"]
        .into_iter()
        .find(|known| known.eq_ignore_ascii_case(name))
}

fn strip_important(value: &str) -> &str {
    let value = value.trim();
    value
        .strip_suffix("important")
        .and_then(|rest| rest.trim_end().strip_suffix('!'))
        .map_or(value, str::trim)
}

/// The value of a presentation property: the element's `style` declaration
/// when there is one, then the document's class rules, then its attribute.
fn property<'a>(node: Node<'a, '_>, name: &'static str, sheet: &'a StyleSheet) -> Option<&'a str> {
    let declared = node.attribute("style").and_then(|style| {
        style
            .split(';')
            .filter_map(|declaration| declaration.split_once(':'))
            .filter(|(declared, _)| declared.trim().eq_ignore_ascii_case(name))
            .map(|(_, value)| strip_important(value))
            .next_back()
    });
    declared
        .or_else(|| sheet.value(node, name))
        .or_else(|| node.attribute(name).map(str::trim))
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

/// What this module asks of a contour beyond what it offers.
trait ContourExt {
    /// Drops a closed contour's last on-curve point when it sits on the
    /// first, as a path that returns to its start before `Z` leaves it.
    fn drop_closing_repeat(&mut self);

    /// Moves every point by `transform`.
    fn place(&mut self, transform: Affine);

    /// Moves every point into the em: scaled by `scale`, flipped so y runs
    /// up, with the left edge of `bounds` at x = 0 and its bottom edge at
    /// y = 0.
    fn fit_point_positions(&mut self, bounds: Rect, scale: f64);

    /// An error unless every coordinate is a finite number.
    fn ensure_finite(&self) -> Result<(), SvgDocumentError>;

    /// A key shared by contours that draw the same outline, wherever they
    /// start and whichever way they run.
    fn outline_key(&self) -> Vec<OutlinePoint>;

    /// The signed area of the points taken as a polygon: positive when they
    /// run counter-clockwise.
    fn control_polygon_area(&self) -> f64;
}

/// A point of an outline in ten-thousandths of a unit, and whether it is on
/// the curve.
type OutlinePoint = (i64, i64, bool);

impl ContourExt for Contour {
    fn drop_closing_repeat(&mut self) {
        if !self.is_closed() || self.len() < 3 {
            return;
        }
        let points = self.points_mut();
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return;
        };
        let repeats = last.is_on_curve() && last.x() == first.x() && last.y() == first.y();
        if repeats {
            points.pop();
        }
    }

    fn place(&mut self, transform: Affine) {
        for point in self.points_mut() {
            let moved = transform * kurbo::Point::new(point.x(), point.y());
            point.set_position(moved.x, moved.y);
        }
    }

    fn fit_point_positions(&mut self, bounds: Rect, scale: f64) {
        for point in self.points_mut() {
            let x = (point.x() - bounds.x0) * scale;
            let y = (bounds.y1 - point.y()) * scale;
            point.set_position(x, y);
        }
    }

    fn ensure_finite(&self) -> Result<(), SvgDocumentError> {
        let finite = self
            .points()
            .iter()
            .all(|point| point.x().is_finite() && point.y().is_finite());
        if finite {
            Ok(())
        } else {
            Err(SvgDocumentError::NotFinite)
        }
    }

    fn outline_key(&self) -> Vec<OutlinePoint> {
        // Fitted coordinates lie within a few em, so ten-thousandths fit an i64.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "fitted coordinates are a few thousand at most"
        )]
        let quantised = |value: f64| (value * 1e4).round() as i64;
        let mut forward: Vec<OutlinePoint> = self
            .points()
            .iter()
            .map(|point| {
                (
                    quantised(point.x()),
                    quantised(point.y()),
                    point.is_on_curve(),
                )
            })
            .collect();
        let mut backward = forward.clone();
        backward.reverse();

        for points in [&mut forward, &mut backward] {
            let start = points
                .iter()
                .enumerate()
                .min_by_key(|(_, point)| **point)
                .map_or(0, |(index, _)| index);
            points.rotate_left(start);
        }
        forward.min(backward)
    }

    fn control_polygon_area(&self) -> f64 {
        let points = self.points();
        points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(a, b)| a.x() * b.y() - b.x() * a.y())
            .sum::<f64>()
            / 2.0
    }
}

/// What orienting even-odd elements may still spend, across the document.
struct Budget {
    vertices: usize,
    work: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            vertices: MAX_EVEN_ODD_VERTICES,
            work: MAX_EVEN_ODD_WORK,
        }
    }
}

impl Budget {
    fn spend_work(&mut self, amount: usize) -> Result<(), SvgDocumentError> {
        self.work = self
            .work
            .checked_sub(amount)
            .ok_or(SvgDocumentError::TooComplex)?;
        Ok(())
    }

    fn spend_vertices(&mut self, amount: usize) -> Result<(), SvgDocumentError> {
        self.vertices = self
            .vertices
            .checked_sub(amount)
            .ok_or(SvgDocumentError::TooComplex)?;
        Ok(())
    }

    /// `contour` flattened, refusing at the first segment that takes the
    /// vertices past what is left. Fitted artwork lies within the em, so one
    /// segment flattens to a bounded few hundred vertices.
    fn flatten(&mut self, contour: &Contour) -> Result<Polygon, SvgDocumentError> {
        let path = BezPath::from(contour);
        let mut vertices = Vec::new();
        for segment in path.segments() {
            let start = segment.start();
            if vertices.is_empty() {
                vertices.push(start);
            }
            let piece = BezPath::from_vec(vec![PathEl::MoveTo(start), segment.as_path_el()]);
            let before = vertices.len();
            kurbo::flatten(piece, FLATTEN_TOLERANCE, |element| {
                if let PathEl::LineTo(point) = element {
                    vertices.push(point);
                }
            });
            self.spend_vertices(vertices.len() - before)?;
        }
        self.spend_vertices(1)?;
        Ok(vertices.into_iter().collect())
    }
    /// Where `point` lies against `outline`.
    fn side_of(
        &mut self,
        point: kurbo::Point,
        outline: &Polygon,
    ) -> Result<Side, SvgDocumentError> {
        self.spend_work(2 * outline.len())?;
        let on_edge = outline.edges().any(|edge| {
            let along = edge.p1 - edge.p0;
            let length = along.hypot2();
            let t = if length == 0.0 {
                0.0
            } else {
                ((point - edge.p0).dot(along) / length).clamp(0.0, 1.0)
            };
            (edge.p0 + along * t).distance(point) < ON_EDGE
        });
        if on_edge {
            return Ok(Side::On);
        }
        Ok(if outline.contains(point) {
            Side::Inside
        } else {
            Side::Outside
        })
    }

    /// Whether `inner` lies within `outer`, touching its edges allowed.
    /// Contours that cross are not told apart from ones that do not nest.
    fn nests_in(&mut self, inner: &Polygon, outer: &Polygon) -> Result<bool, SvgDocumentError> {
        let midpoints: Vec<kurbo::Point> = inner
            .edges()
            .map(|edge| edge.p0.midpoint(edge.p1))
            .collect();
        let vertices: Vec<kurbo::Point> = inner.edges().map(|edge| edge.p0).collect();
        for samples in [vertices, midpoints] {
            let mut strictly_inside = false;
            for point in samples {
                match self.side_of(point, outer)? {
                    Side::Outside => return Ok(false),
                    Side::Inside => strictly_inside = true,
                    Side::On => {}
                }
            }
            if strictly_inside {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Where a point lies against an outline.
enum Side {
    Inside,
    On,
    Outside,
}

/// Drops closed contours that cancel by even-odd parity: of contours drawing
/// the same outline, none survive when their count is even and one when it
/// is odd.
fn cancel_coincident(contours: &mut Vec<Contour>) {
    let mut seen: HashMap<Vec<OutlinePoint>, usize> = HashMap::new();
    for contour in contours.iter().filter(|contour| contour.is_closed()) {
        *seen.entry(contour.outline_key()).or_default() += 1;
    }
    let mut kept_once: HashSet<Vec<OutlinePoint>> = HashSet::new();
    contours.retain(|contour| {
        if !contour.is_closed() {
            return true;
        }
        let key = contour.outline_key();
        let count = seen.get(&key).copied().unwrap_or(1);
        count % 2 == 1 && kept_once.insert(key)
    });
}

/// Orients closed contours so a nonzero fill draws what even-odd drew:
/// contours nested an even number of contours deep run counter-clockwise,
/// odd ones clockwise. Contours that coincide cancel in pairs, and ones that
/// touch an outline still nest in it. Open contours stay as they are.
fn orient_by_depth(
    contours: &mut Vec<Contour>,
    budget: &mut Budget,
) -> Result<(), SvgDocumentError> {
    let closed_count = contours
        .iter()
        .filter(|contour| contour.is_closed())
        .count();
    if closed_count > MAX_EVEN_ODD_CONTOURS {
        return Err(SvgDocumentError::TooManyContours);
    }
    cancel_coincident(contours);

    let rings = contours
        .iter()
        .filter(|contour| contour.is_closed())
        .map(|contour| Ring::of(contour, budget))
        .collect::<Result<Vec<Ring>, _>>()?;

    let mut reversals = Vec::with_capacity(rings.len());
    for (position, ring) in rings.iter().enumerate() {
        let area = ring.outline.area();
        if ring.outline.len() < 3 || area == 0.0 {
            reversals.push(false);
            continue;
        }

        let mut depth = 0;
        for (_, outer) in rings
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != position)
        {
            let candidate = outer.outline.len() >= 3 && outer.bounds.contains_rect(ring.bounds);
            if candidate && budget.nests_in(&ring.outline, &outer.outline)? {
                depth += 1;
            }
        }
        let counter_clockwise = depth % 2 == 0;
        reversals.push((area > 0.0) != counter_clockwise);
    }

    let closed = contours.iter_mut().filter(|contour| contour.is_closed());
    for (contour, reverse) in closed.zip(reversals) {
        if reverse {
            contour.reverse();
        }
    }
    Ok(())
}

/// A closed contour as an outline to test containment against.
struct Ring {
    outline: Polygon,
    bounds: Rect,
}

impl Ring {
    fn of(contour: &Contour, budget: &mut Budget) -> Result<Self, SvgDocumentError> {
        Ok(Self {
            outline: budget.flatten(contour)?,
            bounds: BezPath::from(contour).bounding_box(),
        })
    }
}

/// Turns a nonzero element so its largest closed contour runs
/// counter-clockwise, reversing every closed contour together so the
/// element's own holes keep running against their containers. Separate
/// elements then never cancel where they overlap.
fn face_outer_contours_alike(contours: &mut [Contour]) {
    let outer_area = contours
        .iter()
        .filter(|contour| contour.is_closed())
        .map(ContourExt::control_polygon_area)
        .max_by(|left, right| left.abs().total_cmp(&right.abs()));
    if outer_area.is_some_and(|area| area < 0.0) {
        for contour in contours.iter_mut().filter(|contour| contour.is_closed()) {
            contour.reverse();
        }
    }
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

        assert_eq!(points, [(0.0, 0.0), (1000.0, 0.0), (500.0, 1000.0)]);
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
    fn illustrators_namespace_entities_do_not_count_against_ordinary_text() {
        let entities: Vec<String> = (0..10)
            .map(|i| format!(r#"<!ENTITY ns_{i} "http://ns.adobe.com/Extensibility/{i}.0/">"#))
            .collect();
        let entities = entities.concat();
        let text = "Tom &amp; Jerry ".repeat(5_000);
        let svg = format!(
            r#"<?xml version="1.0"?><!DOCTYPE svg [ {entities} ]><svg xmlns:x="&ns_0;"><desc>{text}</desc><rect width="1" height="1"/></svg>"#
        );

        assert_eq!(on_curve_count(&import(&svg).contours), [4]);
    }

    #[test]
    fn a_decoy_declaration_cannot_hide_a_large_entity() {
        let big = "a".repeat(100_000);
        let svg = format!(
            "<?xml version=\"1.0\"?><!DOCTYPE svg [ <!ENTITY note \"a > b\"> <!-- <!ENTITY big \"x\"> --> <!ENTITY big \"{big}\"> ]><svg><desc>{}</desc><rect width=\"1\" height=\"1\"/></svg>",
            "&big;".repeat(200),
        );

        assert!(matches!(fail(&svg), SvgDocumentError::TooLarge));
    }

    #[test]
    fn a_commented_decoy_with_an_open_quote_cannot_hide_references() {
        let big = "a".repeat(100_000);
        let svg = format!(
            "<?xml version=\"1.0\"?><!DOCTYPE svg [ <!-- <!ENTITY decoy \" --> <!ENTITY big \"{big}\"> ]><svg><desc>{}</desc><rect width=\"1\" height=\"1\"/></svg>",
            "&big;".repeat(200),
        );

        assert!(matches!(fail(&svg), SvgDocumentError::TooLarge));
    }

    #[test]
    fn a_doctype_that_repeats_an_unfinished_declaration_stays_linear() {
        let svg = format!(
            "<?xml version=\"1.0\"?><!DOCTYPE svg [ {} ]><svg><rect width=\"1\" height=\"1\"/></svg>",
            "<!ENTITY a ".repeat(100_000),
        );

        assert!(matches!(fail(&svg), SvgDocumentError::Doctype));
    }

    #[test]
    fn a_reference_to_an_entity_inside_a_value_is_an_error_not_an_expansion() {
        let svg = r#"<?xml version="1.0"?><!DOCTYPE svg [ <!ENTITY a "x"> <!ENTITY b "&a;&a;"> ]><svg><desc>&b;</desc><rect width="1" height="1"/></svg>"#;

        assert!(matches!(fail(svg), SvgDocumentError::Xml(_)));
    }

    #[test]
    fn a_doctype_cannot_redefine_the_predefined_entities() {
        let big = "a".repeat(2_000_000);
        let svg = format!(
            "<?xml version=\"1.0\"?><!DOCTYPE svg [ <!ENTITY amp \"{big}\"> ]><svg><desc>{}</desc><rect width=\"1\" height=\"1\"/></svg>",
            "&amp;".repeat(50),
        );

        assert_eq!(on_curve_count(&import(&svg).contours), [4]);
    }

    #[test]
    fn an_entity_declaration_that_cannot_be_read_is_refused() {
        let svg = "<?xml version=\"1.0\"?><!DOCTYPE svg [ <!ENTITY a \"unterminated> ]><svg><rect width=\"1\" height=\"1\"/></svg>";

        assert!(matches!(fail(svg), SvgDocumentError::Doctype));
    }

    #[test]
    fn a_style_sheet_with_endless_selectors_and_declarations_stays_linear() {
        let classes: Vec<String> = (0..5_000).map(|i| format!(".c{i},")).collect();
        let classes = classes.concat();
        let declarations = "fill-rule:evenodd;".repeat(5_000);
        let svg = format!(
            r#"<svg><style>{classes}.last {{ {declarations} }}</style><rect class="c1" width="1" height="1"/></svg>"#
        );

        assert_eq!(on_curve_count(&import(&svg).contours), [4]);
    }

    #[test]
    fn a_style_sheet_that_declares_too_many_classes_is_refused() {
        let rules: Vec<String> = (0..100_001)
            .map(|i| format!(".c{i}{{display:none}}"))
            .collect();
        let rules = rules.concat();
        let svg = format!(r#"<svg><style>{rules}</style><rect width="1" height="1"/></svg>"#);

        assert!(matches!(fail(&svg), SvgDocumentError::TooLarge));
    }

    #[test]
    fn nested_entities_are_not_expanded() {
        let big = "a".repeat(10_000);
        let svg = format!(
            r#"<?xml version="1.0"?><!DOCTYPE svg [ <!ENTITY a "{big}"> <!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;"> ]><svg><desc>{}</desc><rect width="1" height="1"/></svg>"#,
            "&b;".repeat(20),
        );

        assert!(matches!(fail(&svg), SvgDocumentError::Xml(_)));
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

        assert!(matches!(
            fail(laughs),
            SvgDocumentError::TooLarge | SvgDocumentError::Xml(_)
        ));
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

    /// A closed square outline of `count` vertices, `radius` from its centre,
    /// as path data.
    fn ring(count: usize, radius: f64) -> String {
        let side = count / 4;
        let step = 2.0 * radius / side as f64;
        let along = |i: usize| -radius + step * i as f64;
        let mut vertices = Vec::with_capacity(side * 4);
        vertices.extend((0..side).map(|i| format!("{:.3},{:.3}", along(i), -radius)));
        vertices.extend((0..side).map(|i| format!("{:.3},{:.3}", radius, along(i))));
        vertices.extend((0..side).map(|i| format!("{:.3},{:.3}", -along(i), radius)));
        vertices.extend((0..side).map(|i| format!("{:.3},{:.3}", -radius, -along(i))));
        format!("M{} L{} Z", vertices[0], vertices[1..].join(" L"))
    }

    #[test]
    fn an_even_odd_element_with_too_many_vertices_is_refused() {
        let svg = format!(
            r#"<svg><path fill-rule="evenodd" d="{} {}"/></svg>"#,
            ring(60_000, 1000.0),
            ring(60_000, 500.0),
        );

        assert!(matches!(fail(&svg), SvgDocumentError::TooComplex));
    }

    #[test]
    fn nested_even_odd_contours_past_the_comparison_budget_are_refused() {
        let svg = format!(
            r#"<svg><path fill-rule="evenodd" d="{} {}"/></svg>"#,
            ring(45_000, 1000.0),
            ring(45_000, 500.0),
        );

        assert!(matches!(fail(&svg), SvgDocumentError::TooComplex));
    }

    #[test]
    fn a_large_realistic_even_odd_shape_still_imports() {
        // 400 rings, each a circle with a hole, laid out on a grid.
        let rings: Vec<String> = (0..400)
            .map(|i| {
                let (x, y) = ((i % 20) * 30, (i / 20) * 30);
                format!(
                    "M{x},{y} m-10,0 a10,10 0 1 0 20,0 a10,10 0 1 0 -20,0 Z \
                     M{x},{y} m-5,0 a5,5 0 1 0 10,0 a5,5 0 1 0 -10,0 Z "
                )
            })
            .collect();
        let rings = rings.concat();
        let svg = format!(r#"<svg><path fill-rule="evenodd" d="{rings}"/></svg>"#);

        let imported = import(&svg);

        assert_eq!(imported.contours.len(), 800);
        assert_eq!(
            imported.contours.iter().filter(|c| area(c) > 0.0).count(),
            400
        );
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
    fn nonzero_elements_keep_their_holes_but_face_outer_contours_one_way() {
        // Drawn clockwise on screen, which is counter-clockwise once y flips,
        // with the hole drawn the other way round.
        let imported = import(r#"<svg><path d="M0,0 H100 V100 H0 Z M25,25 V75 H75 V25 Z"/></svg>"#);
        let signs: Vec<bool> = imported.contours.iter().map(|c| area(c) > 0.0).collect();

        // Outer contours run one way whatever way they were drawn; the hole
        // stays opposite its container.
        assert_eq!(signs, [true, false]);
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

    fn signs(imported: &SvgImport) -> Vec<bool> {
        imported.contours.iter().map(|c| area(c) > 0.0).collect()
    }

    #[test]
    fn an_even_odd_cutout_touching_the_outline_stays_a_cutout() {
        let imported = import(
            r#"<svg><path fill-rule="evenodd" d="M0 0H100V100H0Z M25 25H100V75H25Z"/></svg>"#,
        );

        assert_eq!(signs(&imported), [true, false]);
    }

    #[test]
    fn an_even_odd_contour_drawn_twice_cancels() {
        let twice = import(
            r#"<svg><path fill-rule="evenodd" d="M0 0H100V100H0Z M0 0H100V100H0Z"/><rect x="200" width="10" height="10"/></svg>"#,
        );
        let thrice = import(
            r#"<svg><path fill-rule="evenodd" d="M0 0H100V100H0Z M100 0V100H0V0Z M0 0H100V100H0Z"/></svg>"#,
        );

        assert_eq!(on_curve_count(&twice.contours), [4]);
        assert_eq!(on_curve_count(&thrice.contours), [4]);
        assert_eq!(signs(&thrice), [true]);
    }

    #[test]
    fn overlapping_elements_never_cancel_whatever_their_rules_or_directions() {
        let mixed = import(
            r#"<svg><rect width="100" height="100"/><path fill-rule="evenodd" d="M0 0H100V100H0Z"/></svg>"#,
        );
        let opposite =
            import(r#"<svg><path d="M0 0H100V100H0Z"/><path d="M0 0V100H100V0Z"/></svg>"#);

        assert_eq!(signs(&mixed), [true, true]);
        assert_eq!(signs(&opposite), [true, true]);
    }

    #[test]
    fn a_nonzero_element_keeps_its_own_holes_when_normalised() {
        let clockwise_outer =
            import(r#"<svg><path d="M0,0 V100 H100 V0 Z M25,25 H75 V75 H25 Z"/></svg>"#);
        let counter_clockwise_outer =
            import(r#"<svg><path d="M0,0 H100 V100 H0 Z M25,25 V75 H75 V25 Z"/></svg>"#);

        assert_eq!(signs(&clockwise_outer), [true, false]);
        assert_eq!(signs(&counter_clockwise_outer), [true, false]);
    }

    #[test]
    fn coordinates_that_overflow_after_a_transform_are_a_typed_error() {
        let svg = r#"<svg><path transform="scale(1e308) scale(1e308)" d="M0 0L10 0L0 10Z"/><rect width="10" height="10"/></svg>"#;

        assert!(matches!(fail(svg), SvgDocumentError::NotFinite));
    }

    #[test]
    fn class_rules_resolve_fill_rule_and_display() {
        let imported = import(
            r#"<svg><style>/* c */ .st0 { fill-rule: evenodd; } .hide, .other { display:none }</style>
              <path class="st0" d="M0,0 H100 V100 H0 Z M25,25 H75 V75 H25 Z"/>
              <rect class="x hide" x="5000" width="10" height="10"/>
              <rect class="other" x="9000" width="10" height="10"/></svg>"#,
        );

        assert_eq!(signs(&imported), [true, false]);
        assert_bounds(&imported.contours, [0.0, 0.0, 1000.0, 1000.0]);
    }

    #[test]
    fn style_blocks_in_cdata_and_with_several_classes_apply() {
        let imported = import(
            r#"<svg><style type="text/css"><![CDATA[ .a{fill:red} .b{fill-rule:evenodd} ]]></style>
              <path class="a b" d="M0,0 H100 V100 H0 Z M25,25 H75 V75 H25 Z"/></svg>"#,
        );

        assert_eq!(signs(&imported), [true, false]);
    }

    #[test]
    fn inline_style_beats_class_rules_which_beat_the_attribute() {
        let svg = |attributes: &str| {
            format!(
                r#"<svg><style>.a{{fill-rule:nonzero}} .b{{fill-rule:evenodd}}</style>
                <path {attributes} d="M0,0 H100 V100 H0 Z M25,25 H75 V75 H25 Z"/></svg>"#
            )
        };
        let hole = |imported: SvgImport| signs(&imported) == [true, false];

        assert!(!hole(import(&svg(r#"class="a" fill-rule="evenodd""#))));
        assert!(hole(import(&svg(r#"class="b" fill-rule="nonzero""#))));
        assert!(hole(import(&svg(r#"class="a b""#))));
        // The later rule wins whatever order the classes are listed in.
        assert!(hole(import(&svg(r#"class="b a""#))));
        assert!(!hole(import(&svg(
            r#"class="b" style="fill-rule:nonzero""#
        ))));
    }

    #[test]
    fn display_and_fill_rule_from_classes_keep_their_inheritance() {
        let imported = import(
            r#"<svg><style>.g{fill-rule:evenodd} .gone{display:none}</style>
              <g class="g"><path d="M0,0 H100 V100 H0 Z M25,25 H75 V75 H25 Z"/></g>
              <g class="gone"><rect x="9000" width="10" height="10"/></g></svg>"#,
        );

        assert_eq!(signs(&imported), [true, false]);
    }
}
