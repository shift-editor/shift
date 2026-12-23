//! What this module asks of a [`Contour`] beyond what it offers.

use kurbo::{Affine, Rect};

use super::SvgDocumentError;
use crate::Contour;

/// A point of an outline in ten-thousandths of a unit, and whether it is on
/// the curve.
pub(super) type OutlinePoint = (i64, i64, bool);

pub(super) trait ContourExt {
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
    /// start, whichever way they run and however their straight stretches
    /// are split into vertices.
    fn outline_key(&self) -> Vec<OutlinePoint>;

    /// The signed area of the points taken as a polygon: positive when they
    /// run counter-clockwise.
    fn control_polygon_area(&self) -> f64;
}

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
        let vertices: Vec<OutlinePoint> = self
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
        let mut forward = without_collinear_vertices(&vertices);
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

/// `outline` without the on-curve vertices that only continue a straight
/// edge, so one edge split in two draws what it did whole.
fn without_collinear_vertices(outline: &[OutlinePoint]) -> Vec<OutlinePoint> {
    let count = outline.len();
    if count < 4 {
        return outline.to_vec();
    }

    let before = outline.iter().cycle().skip(count.saturating_sub(1));
    let after = outline.iter().cycle().skip(1);
    let neighbours = before.zip(after);
    let kept = outline
        .iter()
        .zip(neighbours)
        .filter(|(point, (before, after))| !continues_straight(before, point, after));
    kept.map(|(point, _)| *point).collect()
}

/// Whether `point` sits on the straight edge from `before` to `after`, all
/// three on the curve, without turning back.
fn continues_straight(before: &OutlinePoint, point: &OutlinePoint, after: &OutlinePoint) -> bool {
    let (x, y, on_curve) = *point;
    let (before_x, before_y, before_on) = *before;
    let (after_x, after_y, after_on) = *after;
    if !(on_curve && before_on && after_on) {
        return false;
    }

    let (in_x, in_y) = (i128::from(x - before_x), i128::from(y - before_y));
    let (out_x, out_y) = (i128::from(after_x - x), i128::from(after_y - y));
    let on_one_line = in_x * out_y == in_y * out_x;
    let keeps_going = in_x * out_x + in_y * out_y > 0;
    on_one_line && keeps_going
}
