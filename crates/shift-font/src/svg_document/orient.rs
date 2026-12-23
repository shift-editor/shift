//! Turning each shape's contours so a font's nonzero fill draws what the SVG
//! drew, and so overlapping shapes add instead of cancelling.

use std::collections::{HashMap, HashSet};

use kurbo::{BezPath, ParamCurve, PathEl, Rect, Shape};

use super::contours::{ContourExt, OutlinePoint};
use super::{MAX_NESTED_CONTOURS, MAX_NESTED_VERTICES, MAX_NESTED_WORK, SvgDocumentError};
use crate::Contour;
use crate::check::polygon::Polygon;

/// How far a flattened outline may stray from its curves, in font units.
const FLATTEN_TOLERANCE: f64 = 0.25;

/// How near a point must be to an edge to lie on it, in font units.
const ON_EDGE: f64 = 1e-6;

/// What orienting shapes may still spend, across the document.
pub(super) struct Budget {
    vertices: usize,
    work: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            vertices: MAX_NESTED_VERTICES,
            work: MAX_NESTED_WORK,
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

/// A closed contour as an outline to test containment against.
struct Ring {
    outline: Polygon,
    bounds: Rect,
    area: f64,
}

impl Ring {
    fn of(contour: &Contour, budget: &mut Budget) -> Result<Self, SvgDocumentError> {
        let outline = budget.flatten(contour)?;
        let area = outline.area();
        Ok(Self {
            outline,
            bounds: BezPath::from(contour).bounding_box(),
            area,
        })
    }

    /// Whether this ring has an inside to nest in or be nested in.
    fn has_area(&self) -> bool {
        self.outline.len() >= 3 && self.area != 0.0
    }
}

/// How deep each closed contour of one shape nests: how many others contain
/// it.
struct Nesting {
    depths: Vec<usize>,
}

impl Nesting {
    fn of(rings: &[Ring], budget: &mut Budget) -> Result<Self, SvgDocumentError> {
        let mut depths = Vec::with_capacity(rings.len());
        for (position, ring) in rings.iter().enumerate() {
            let mut depth = 0;
            if ring.has_area() {
                for (other, outer) in rings.iter().enumerate() {
                    let candidate = other != position
                        && outer.has_area()
                        && outer.bounds.contains_rect(ring.bounds);
                    if candidate && budget.nests_in(&ring.outline, &outer.outline)? {
                        depth += 1;
                    }
                }
            }
            depths.push(depth);
        }
        Ok(Self { depths })
    }
}

/// Whether two bounding boxes share more than an edge or a corner.
fn overlap(left: Rect, right: Rect) -> bool {
    left.x0 < right.x1 && right.x0 < left.x1 && left.y0 < right.y1 && right.y0 < left.y1
}

/// The closed contours of one shape grouped by bounding boxes that overlap,
/// transitively: `component[i]` is the first ring of the group ring `i`
/// belongs to. Rings without an inside stay alone.
fn components(rings: &[Ring], budget: &mut Budget) -> Result<Vec<usize>, SvgDocumentError> {
    budget.spend_work(rings.len().saturating_mul(rings.len()))?;
    let mut component: Vec<usize> = (0..rings.len()).collect();
    for (position, ring) in rings.iter().enumerate() {
        if !ring.has_area() {
            continue;
        }
        for (other, candidate) in rings.iter().enumerate().skip(position + 1) {
            if !candidate.has_area() || !overlap(ring.bounds, candidate.bounds) {
                continue;
            }
            let (Some(&kept), Some(&merged)) = (component.get(position), component.get(other))
            else {
                continue;
            };
            if kept == merged {
                continue;
            }
            let (low, high) = (kept.min(merged), kept.max(merged));
            for member in &mut component {
                if *member == high {
                    *member = low;
                }
            }
        }
    }
    Ok(component)
}

/// The closed contours of one shape as rings, for nesting; at most
/// [`MAX_NESTED_CONTOURS`] of them.
fn rings_of(contours: &[Contour], budget: &mut Budget) -> Result<Vec<Ring>, SvgDocumentError> {
    let closed = || contours.iter().filter(|contour| contour.is_closed());
    if closed().count() > MAX_NESTED_CONTOURS {
        return Err(SvgDocumentError::TooManyContours);
    }
    closed().map(|contour| Ring::of(contour, budget)).collect()
}

/// Reverses the closed contours that `reverse` flags, in order.
fn reverse_closed(contours: &mut [Contour], reverse: impl IntoIterator<Item = bool>) {
    let closed = contours.iter_mut().filter(|contour| contour.is_closed());
    for (contour, reverse) in closed.zip(reverse) {
        if reverse {
            contour.reverse();
        }
    }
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

/// Orients an even-odd shape's closed contours so a nonzero fill draws what
/// even-odd drew: contours nested an even number of contours deep run
/// counter-clockwise, odd ones clockwise. Contours that coincide cancel in
/// pairs, and ones that touch an outline still nest in it. Open contours stay
/// as they are.
pub(super) fn orient_even_odd(
    contours: &mut Vec<Contour>,
    budget: &mut Budget,
) -> Result<(), SvgDocumentError> {
    cancel_coincident(contours);

    let rings = rings_of(contours, budget)?;
    let nesting = Nesting::of(&rings, budget)?;
    let reversals = rings.iter().zip(&nesting.depths).map(|(ring, depth)| {
        let counter_clockwise = depth % 2 == 0;
        ring.has_area() && (ring.area > 0.0) != counter_clockwise
    });
    reverse_closed(contours, reversals);
    Ok(())
}

/// Turns a nonzero shape so each group of interacting contours runs
/// counter-clockwise, and separate shapes never cancel where they overlap.
///
/// Contours whose bounding boxes overlap, transitively, form a group. A group
/// is turned as a whole when its largest contour runs clockwise, so what
/// happens inside it is kept: holes and islands keep their direction against
/// their outer contour, and overlapping or coincident contours of opposite
/// directions still cancel as the SVG drew them. Groups that only touch or
/// do not meet are turned apart.
///
/// A shape whose contours already all run one way is turned as a whole, with
/// no comparisons. A group that runs both ways can still cancel against
/// another element drawn over it, which is not resolved.
pub(super) fn orient_nonzero(
    contours: &mut [Contour],
    budget: &mut Budget,
) -> Result<(), SvgDocumentError> {
    let areas: Vec<f64> = contours
        .iter()
        .filter(|contour| contour.is_closed())
        .map(ContourExt::control_polygon_area)
        .collect();
    if areas.iter().all(|area| *area >= 0.0) {
        return Ok(());
    }
    if areas.iter().all(|area| *area <= 0.0) {
        reverse_closed(contours, areas.iter().map(|_| true));
        return Ok(());
    }

    let rings = rings_of(contours, budget)?;
    let component = components(&rings, budget)?;
    let mut largest: HashMap<usize, &Ring> = HashMap::new();
    for (ring, group) in rings.iter().zip(&component) {
        let current = largest.entry(*group).or_insert(ring);
        if ring.area.abs() > current.area.abs() {
            *current = ring;
        }
    }
    let reversals = component
        .iter()
        .map(|group| largest.get(group).is_some_and(|ring| ring.area < 0.0));
    reverse_closed(contours, reversals);
    Ok(())
}
