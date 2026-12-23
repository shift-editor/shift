//! Round corners, recognised from geometry alone (ADR 0002).
//!
//! A corner is an on-curve point whose two flanking segments are straight
//! lines. Rounding it replaces the point with a circular-arc fillet: two
//! on-curve points on the lines, each `d` from the virtual corner `V` where
//! the lines meet, joined by a cubic whose controls approximate the arc.
//! Nothing records that a corner was rounded; [`ContourShape::corner_at`]
//! recognises a fillet by the strict rule below, so sources stay plain outline
//! data.
//!
//! A fillet is recognised only when both flanking segments are lines whose
//! extensions meet at a finite `V` with correctly oriented tangents, the two
//! setbacks `|V-T1|` and `|V-T2|` are equal within a scale-aware tolerance,
//! and the cubic's controls match the canonical arc. Anything else (asymmetric
//! rounding, edited handles, near-parallel or zero-length edges, reversals) is
//! [`Corner::Unsupported`]: no widget, never a silent reshape. Rounding
//! refuses what recognition would reject: a setback under [`MIN_SETBACK`]
//! collapses to a sharp corner.
//!
//! For interior angle `α` and setback `d`, the radius is `r = d·tan(α/2)` and
//! each handle is `h = (4r/3)·tan((π-α)/4)` long.

use std::f64::consts::PI;

use kurbo::{Point as KurboPoint, Vec2};

use crate::error::{CoreError, CoreResult, Require};
use crate::{Contour, ContourEditError, GlyphLayer, Point, PointId, PointType};

/// The smallest sine of the turn between a corner's two edges. A smaller turn
/// is a straight join or a reversal, which has no fillet to draw.
const MIN_TURN_SINE: f64 = 1e-3;

/// The share of the shorter edge a setback may use, so a short straight span
/// always remains between the fillet and the edge's far end.
const MAX_SETBACK_SHARE: f64 = 0.98;

/// An edge shorter than this has no direction.
const MIN_EDGE_LENGTH: f64 = 1e-6;

/// The smallest setback a fillet may have. Rounding collapses a smaller request
/// to a sharp corner and recognition rejects a smaller fillet, so the two agree
/// on what a fillet is.
const MIN_SETBACK: f64 = 1e-3;

/// The share of [`MIN_SETBACK`] recognition forgives, for the error of
/// rebuilding a setback from the fillet's points.
const SETBACK_SLACK: f64 = 1e-6;

/// How far a recognised fillet's points may sit from the canonical ones, per
/// unit of its setback.
const RECOGNITION_TOLERANCE: f64 = 1e-4;

/// What [`ContourShape::corner_at`] makes of one point.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "pack", derive(pack::Pack))]
pub enum Corner {
    /// A point between two lines, which can be rounded.
    Sharp { geometry: CornerGeometry },
    /// One end of a fillet between two lines, which can be resized.
    Round { geometry: CornerGeometry },
    /// Anything the rule does not recognise: no widget, no edit.
    Unsupported,
}

impl Corner {
    /// Where the corner is and how far it may round; none for [`Corner::Unsupported`].
    pub fn geometry(self) -> Option<CornerGeometry> {
        match self {
            Self::Sharp { geometry } | Self::Round { geometry } => Some(geometry),
            Self::Unsupported => None,
        }
    }
}

/// Where a corner is and how far it may round.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "pack", derive(pack::Pack))]
pub struct CornerGeometry {
    /// The virtual corner: the sharp point, or where a fillet's lines meet.
    pub vertex_x: f64,
    pub vertex_y: f64,
    /// The unit direction from the vertex into the corner, halfway between its edges.
    pub bisector_x: f64,
    pub bisector_y: f64,
    /// The angle between the edges at the vertex, in radians.
    pub interior_angle: f64,
    /// The fillet's radius; zero for a sharp corner.
    pub radius: f64,
    /// The largest radius the edges allow.
    pub max_radius: f64,
}

/// The identities of the three points rounding a sharp corner adds, minted by
/// the caller so a gesture can replay the edit and keep drawing from them.
///
/// The corner's own point stays the fillet's first end.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "pack", derive(pack::Pack))]
pub struct CornerIds {
    /// The control leaving the first end.
    pub control_in: PointId,
    /// The control reaching the second end.
    pub control_out: PointId,
    /// The fillet's second end.
    pub end: PointId,
}

/// A contour's point types and positions, which is all corner recognition reads.
#[derive(Clone, Debug, PartialEq)]
pub struct ContourShape {
    types: Vec<PointType>,
    positions: Vec<KurboPoint>,
    closed: bool,
}

impl ContourShape {
    /// The shape of points given by type and position, in contour order.
    ///
    /// Extra types or positions beyond the shorter list are ignored.
    pub fn new(
        types: impl IntoIterator<Item = PointType>,
        positions: impl IntoIterator<Item = KurboPoint>,
        closed: bool,
    ) -> Self {
        let (types, positions) = types.into_iter().zip(positions).unzip();
        Self {
            types,
            positions,
            closed,
        }
    }

    /// The shape of `contour`.
    pub fn of(contour: &Contour) -> Self {
        Self::new(
            contour.points().iter().map(Point::point_type),
            contour.points().iter().map(Point::position),
            contour.is_closed(),
        )
    }

    /// What the point at `index` is as a corner.
    pub fn corner_at(&self, index: usize) -> Corner {
        let Some(site) = self.site(index) else {
            return Corner::Unsupported;
        };
        let geometry = site.frame.geometry(site.radius);
        match site.span {
            Span::Sharp(_) => Corner::Sharp { geometry },
            Span::Fillet { .. } => Corner::Round { geometry },
        }
    }

    fn len(&self) -> usize {
        self.types.len()
    }

    /// The index `delta` places from `index`, wrapping on a closed contour.
    fn step(&self, index: usize, delta: isize) -> Option<usize> {
        let count = isize::try_from(self.len()).ok()?;
        let target = isize::try_from(index).ok()?.checked_add(delta)?;
        match self.closed {
            true => usize::try_from(target.rem_euclid(count)).ok(),
            false => usize::try_from(target).ok().filter(|&at| at < self.len()),
        }
    }

    fn is_on_curve(&self, index: usize) -> bool {
        self.types.get(index) == Some(&PointType::OnCurve)
    }

    fn is_off_curve(&self, index: usize) -> bool {
        self.types.get(index) == Some(&PointType::OffCurve)
    }

    fn position(&self, index: usize) -> Option<KurboPoint> {
        self.positions.get(index).copied()
    }

    /// The corner the point at `index` belongs to, as a point between two
    /// lines or one end of a fillet.
    fn site(&self, index: usize) -> Option<Site> {
        if index >= self.len() || !self.is_on_curve(index) {
            return None;
        }
        let previous = self.step(index, -1)?;
        let next = self.step(index, 1)?;
        match (self.is_on_curve(previous), self.is_on_curve(next)) {
            (true, true) => self.sharp_site(previous, index, next),
            (true, false) => self.fillet_site(index, self.step(index, 3)?),
            (false, true) => self.fillet_site(self.step(index, -3)?, index),
            (false, false) => None,
        }
    }

    fn sharp_site(&self, previous: usize, at: usize, next: usize) -> Option<Site> {
        if previous == next {
            return None;
        }
        let frame = Frame::new(
            self.position(at)?,
            self.position(previous)?,
            self.position(next)?,
        )?;
        Some(Site {
            frame,
            radius: 0.0,
            span: Span::Sharp(at),
        })
    }

    /// The fillet from `first` to `last`: a line, two controls, a line.
    fn fillet_site(&self, first: usize, last: usize) -> Option<Site> {
        let before = self.step(first, -1)?;
        let after = self.step(last, 1)?;
        let control_in = self.step(first, 1)?;
        let control_out = self.step(control_in, 1)?;
        let shape_holds = self.step(control_out, 1)? == last
            && self.is_on_curve(first)
            && self.is_on_curve(last)
            && self.is_on_curve(before)
            && self.is_on_curve(after)
            && self.is_off_curve(control_in)
            && self.is_off_curve(control_out);
        let indices = [before, first, control_in, control_out, last, after];
        let distinct = indices
            .iter()
            .enumerate()
            .all(|(slot, index)| !indices.iter().take(slot).any(|other| other == index));
        if !shape_holds || !distinct {
            return None;
        }

        let (point_before, point_after) = (self.position(before)?, self.position(after)?);
        let (first_end, last_end) = (self.position(first)?, self.position(last)?);
        let travel_in = (first_end - point_before).normalize_or_none()?;
        let travel_out = (point_after - last_end).normalize_or_none()?;
        let turn = travel_in.cross(travel_out);
        if turn.abs() < MIN_TURN_SINE {
            return None;
        }

        // The lines meet at `first_end + setback_in * travel_in`, which is
        // also `last_end - setback_out * travel_out`.
        let gap = last_end - first_end;
        let setback_in = gap.cross(travel_out) / turn;
        let setback_out = -gap.cross(travel_in) / turn;
        // Rebuilding a setback from points loses a few ulps, so a fillet that
        // generation admitted at exactly `MIN_SETBACK` must still pass.
        let floor = MIN_SETBACK * (1.0 - SETBACK_SLACK);
        if setback_in < floor || setback_out < floor {
            return None;
        }
        let tolerance = RECOGNITION_TOLERANCE * setback_in.max(setback_out);
        if (setback_in - setback_out).abs() > tolerance {
            return None;
        }

        let vertex = first_end + travel_in * setback_in;
        let frame = Frame::new(vertex, point_before, point_after)?;
        let radius = setback_in * frame.half_angle_tangent();
        let canonical = frame.fillet(radius);
        let (handle_in, handle_out) = (self.position(control_in)?, self.position(control_out)?);

        // Each handle must leave its end along the line's own direction.
        if (handle_in - first_end).dot(travel_in) <= 0.0
            || (last_end - handle_out).dot(travel_out) <= 0.0
        {
            return None;
        }
        let found = [first_end, handle_in, handle_out, last_end];
        let matches = canonical
            .iter()
            .zip(found)
            .all(|(wanted, found)| (*wanted - found).hypot() <= tolerance);
        matches.then_some(Site {
            frame,
            radius,
            span: Span::Fillet {
                first,
                control_in,
                control_out,
                last,
            },
        })
    }
}

/// The corner a point belongs to: its frame and which points make it up.
struct Site {
    frame: Frame,
    radius: f64,
    span: Span,
}

enum Span {
    Sharp(usize),
    Fillet {
        first: usize,
        control_in: usize,
        control_out: usize,
        last: usize,
    },
}

/// A corner's vertex and the two edges leaving it.
struct Frame {
    vertex: KurboPoint,
    /// The unit direction from the vertex along the edge it was reached by.
    to_previous: Vec2,
    /// The unit direction from the vertex along the edge it leaves by.
    to_next: Vec2,
    previous_length: f64,
    next_length: f64,
}

impl Frame {
    /// The frame at `vertex` between lines to `previous` and `next`, or none
    /// when an edge has no length or the two are near straight or reversed.
    fn new(vertex: KurboPoint, previous: KurboPoint, next: KurboPoint) -> Option<Self> {
        let previous_edge = previous - vertex;
        let next_edge = next - vertex;
        let to_previous = previous_edge.normalize_or_none()?;
        let to_next = next_edge.normalize_or_none()?;
        if to_previous.cross(to_next).abs() < MIN_TURN_SINE {
            return None;
        }
        Some(Self {
            vertex,
            to_previous,
            to_next,
            previous_length: previous_edge.hypot(),
            next_length: next_edge.hypot(),
        })
    }

    /// Whether the contour turns left here, which tells a convex corner from a
    /// concave one once the contour's direction is fixed.
    fn turns_left(&self) -> bool {
        self.to_previous.cross(self.to_next) > 0.0
    }

    /// The angle between the edges, strictly between 0 and π.
    fn interior_angle(&self) -> f64 {
        self.to_previous.dot(self.to_next).clamp(-1.0, 1.0).acos()
    }

    fn half_angle_tangent(&self) -> f64 {
        libm::tan(self.interior_angle() / 2.0)
    }

    /// The largest radius the edges allow, or zero when they are too short for
    /// a fillet of at least [`MIN_SETBACK`].
    fn max_radius(&self) -> f64 {
        let setback = self.previous_length.min(self.next_length) * MAX_SETBACK_SHARE;
        match setback < MIN_SETBACK {
            true => 0.0,
            false => setback * self.half_angle_tangent(),
        }
    }

    /// `radius` as the corner accepts it: clamped to the edges, and zero when
    /// the setback would fall under [`MIN_SETBACK`].
    fn admissible_radius(&self, radius: f64) -> f64 {
        let radius = radius.clamp(0.0, self.max_radius());
        match radius / self.half_angle_tangent() < MIN_SETBACK {
            true => 0.0,
            false => radius,
        }
    }

    fn geometry(&self, radius: f64) -> CornerGeometry {
        let bisector = (self.to_previous + self.to_next)
            .normalize_or_none()
            .unwrap_or(Vec2::ZERO);
        CornerGeometry {
            vertex_x: self.vertex.x,
            vertex_y: self.vertex.y,
            bisector_x: bisector.x,
            bisector_y: bisector.y,
            interior_angle: self.interior_angle(),
            radius,
            max_radius: self.max_radius(),
        }
    }

    /// The fillet of `radius`: its first end, the control leaving it, the
    /// control reaching the second end, and the second end.
    fn fillet(&self, radius: f64) -> [KurboPoint; 4] {
        let alpha = self.interior_angle();
        let setback = radius / self.half_angle_tangent();
        let handle = (4.0 * radius / 3.0) * libm::tan((PI - alpha) / 4.0);
        let first = self.vertex + self.to_previous * setback;
        let last = self.vertex + self.to_next * setback;
        [
            first,
            first - self.to_previous * handle,
            last - self.to_next * handle,
            last,
        ]
    }
}

/// Vectors that may have no direction.
trait Direction: Sized {
    /// This vector at length one, or none when it is too short to have a direction.
    fn normalize_or_none(self) -> Option<Self>;
}

impl Direction for Vec2 {
    fn normalize_or_none(self) -> Option<Self> {
        let length = self.hypot();
        (length > MIN_EDGE_LENGTH).then(|| self / length)
    }
}

impl Contour {
    /// The corner `point_id` belongs to, with its frame and the points that make it up.
    fn site_of(&self, point_id: &PointId) -> Option<Site> {
        ContourShape::of(self).site(self.point_index(point_id)?)
    }

    /// What the point `point_id` is as a corner.
    pub fn corner_of(&self, point_id: &PointId) -> Corner {
        let Some(index) = self.point_index(point_id) else {
            return Corner::Unsupported;
        };
        ContourShape::of(self).corner_at(index)
    }

    /// Rounds the corner at `point_id` to `radius`, or sharpens it at zero.
    ///
    /// `radius` clamps to the corner's limit, and a radius whose setback is under
    /// [`MIN_SETBACK`] sharpens. A sharp corner's point becomes
    /// the fillet's first end and `ids` name the points added after it. A
    /// fillet moves its four points in place; at zero the three points other
    /// than `point_id` go and `point_id` returns to the vertex.
    fn set_corner_radius(
        &mut self,
        point_id: &PointId,
        radius: f64,
        ids: &CornerIds,
    ) -> CoreResult<()> {
        let mut trial = self.clone();
        trial.apply_corner_radius(point_id, radius, ids)?;
        if !matches!(trial.corner_of(point_id), Corner::Unsupported) {
            *self = trial;
            return Ok(());
        }

        // The fillet would not be recognised again, so it could never be
        // resized or sharpened: leave the corner sharp instead.
        self.apply_corner_radius(point_id, 0.0, ids)
    }

    /// Rewrites the corner at `radius` without checking the result reads back.
    fn apply_corner_radius(
        &mut self,
        point_id: &PointId,
        radius: f64,
        ids: &CornerIds,
    ) -> CoreResult<()> {
        let index = self.point_index(point_id).require(point_id)?;
        let site = ContourShape::of(self)
            .site(index)
            .ok_or_else(|| ContourEditError::UnsupportedCorner(point_id.clone()))?;
        let radius = site.frame.admissible_radius(radius);

        match site.span {
            Span::Sharp(_) if radius <= 0.0 => {}
            Span::Sharp(at) => {
                let [first, control_in, control_out, last] = site.frame.fillet(radius);
                self.place(at, first, true);
                let added = [
                    Point::at(
                        ids.control_in.clone(),
                        control_in,
                        PointType::OffCurve,
                        false,
                    ),
                    Point::at(
                        ids.control_out.clone(),
                        control_out,
                        PointType::OffCurve,
                        false,
                    ),
                    Point::at(ids.end.clone(), last, PointType::OnCurve, true),
                ];
                for (offset, point) in added.into_iter().enumerate() {
                    self.insert_point(at + 1 + offset, point);
                }
            }
            Span::Fillet {
                first,
                control_in,
                control_out,
                last,
            } if radius <= 0.0 => {
                let removed: Vec<PointId> = [first, control_in, control_out, last]
                    .into_iter()
                    .filter(|&slot| slot != index)
                    .filter_map(|slot| self.get_point_at(slot).map(Point::id))
                    .collect();
                self.place(index, site.frame.vertex, false);
                for id in &removed {
                    self.remove_point(id);
                }
            }
            Span::Fillet {
                first,
                control_in,
                control_out,
                last,
            } => {
                let positions = site.frame.fillet(radius);
                for (slot, position) in [first, control_in, control_out, last]
                    .into_iter()
                    .zip(positions)
                {
                    let smooth = self.get_point_at(slot).is_some_and(Point::is_smooth);
                    self.place(slot, position, smooth);
                }
            }
        }
        Ok(())
    }

    fn place(&mut self, index: usize, position: KurboPoint, smooth: bool) {
        if let Some(point) = self.get_point_at_mut(index) {
            point.set_position(position.x, position.y);
            point.set_smooth(smooth);
        }
    }
}

impl GlyphLayer {
    /// What the point `point_id` is as a corner.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::PointInContourNotFound`] when no contour holds the point.
    pub fn corner_of(&self, point_id: &PointId) -> CoreResult<Corner> {
        let contour_id = self.require_point_contour(point_id)?;
        let contour = self.contour(&contour_id).require(&contour_id)?;
        Ok(contour.corner_of(point_id))
    }

    /// Rounds the corner at `point_id` to `radius` (clamped to what its edges
    /// allow), or sharpens it at zero: see [`Contour::corner_of`] for what
    /// counts as a corner.
    ///
    /// # Errors
    ///
    /// Returns [`ContourEditError::UnsupportedCorner`] when the point is not a corner
    /// the rule recognises, [`ContourEditError::NonFiniteRadius`] when `radius` is not
    /// a number, and [`CoreError::DuplicatePointId`] when one of `ids` is
    /// already in the layer or repeated.
    pub fn set_corner_radius(
        &mut self,
        point_id: &PointId,
        radius: f64,
        ids: &CornerIds,
    ) -> CoreResult<()> {
        if !radius.is_finite() {
            return Err(ContourEditError::NonFiniteRadius(radius).into());
        }
        let new_ids = [&ids.control_in, &ids.control_out, &ids.end];
        for (slot, id) in new_ids.iter().enumerate() {
            if self.has_point(id) || new_ids.iter().take(slot).any(|earlier| earlier == id) {
                return Err(CoreError::DuplicatePointId((*id).clone()));
            }
        }
        let contour_id = self.require_point_contour(point_id)?;
        self.require_contour_mut(&contour_id)?
            .set_corner_radius(point_id, radius, ids)
    }
}

mod glyph;
pub use glyph::{CornerScope, CornerTarget, LayerCornerIds};

#[cfg(test)]
mod glyph_tests;
#[cfg(test)]
mod tests;
