//! Checks that a glyph's masters interpolate into the shapes between them.
//!
//! Structural compatibility is [`GlyphLayer::match_with`]'s job. These checks
//! go further: two layers can have matching structure and still interpolate
//! badly, because a contour starts at a different point, runs the other way,
//! or sits in a different position in the list.

use kurbo::{BezPath, Shape};

use crate::{Contour, CoreResult, Font, Glyph, GlyphId, GlyphLayer, PointType, Source};

use super::polygon::Polygon;
use super::{Check, Finding, designspace::number};

/// Tolerances for the geometric checks.
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineThresholds {
    /// A rotation or reordering is reported when it costs at most this
    /// fraction of the authored order's cost.
    pub improvement: f64,
}

impl Default for OutlineThresholds {
    fn default() -> Self {
        Self { improvement: 0.5 }
    }
}

/// Positions between two masters where shapes are sampled.
const SAMPLES: [f64; 3] = [0.25, 0.5, 0.75];

pub(super) fn check(
    font: &Font,
    glyph_id: GlyphId,
    thresholds: &OutlineThresholds,
) -> CoreResult<Vec<Finding>> {
    let glyph = font.require_glyph(glyph_id)?;
    let mut findings = Vec::new();
    if !font.is_variable() {
        return Ok(findings);
    }

    let layers = font.masters_with_layers(glyph).collect::<Vec<_>>();
    if layers.is_empty() {
        return Ok(findings);
    }

    let default = font.default_master().map(Source::id);
    let reference = match &default {
        Some(default) => layers.iter().find(|(source, _)| source.id() == *default),
        None => None,
    };
    let Some((reference_source, reference)) = reference.copied() else {
        if default.is_some() && layers.len() > 1 {
            findings.push(Finding::glyph(
                Check::MissingDefaultLayer,
                glyph.id(),
                format!(
                    "'{}' is drawn in {} masters but not in the default master",
                    glyph.name(),
                    layers.len()
                ),
            ));
        }
        return Ok(findings);
    };

    let mut compatible = 0;
    for (source, layer) in &layers {
        if source.id() == reference_source.id() {
            continue;
        }

        let layer_match = reference.match_with(layer);
        if let Some(difference) = layer_match.differences().first() {
            if decomposes_alike(font, glyph, reference_source, source) {
                findings.push(
                    Finding::glyph(
                        Check::MixedComponents,
                        glyph.id(),
                        format!(
                            "'{}' in '{}' uses components differently from '{}' ({}); compilers decompose it to match, but Shift's preview leaves this master out",
                            glyph.name(),
                            source.name(),
                            reference_source.name(),
                            difference
                        ),
                    )
                    .in_source(source.id()),
                );
                continue;
            }
            findings.push(
                Finding::glyph(
                    Check::IncompatibleMaster,
                    glyph.id(),
                    format!(
                        "'{}' in '{}' doesn't match '{}': {}",
                        glyph.name(),
                        source.name(),
                        reference_source.name(),
                        difference
                    ),
                )
                .in_source(source.id()),
            );
            continue;
        }

        compatible += 1;
        let pair = Pair {
            glyph,
            reference_source,
            reference,
            source,
            layer,
            thresholds,
        };
        findings.extend(pair.findings());
    }

    if compatible > 0 && font.glyph_interpolation(glyph_id)?.is_none() {
        findings.push(Finding::glyph(
            Check::NotInterpolatable,
            glyph.id(),
            format!(
                "'{}' has compatible layers in {} masters but can't be interpolated from them",
                glyph.name(),
                compatible + 1
            ),
        ));
    }

    Ok(findings)
}

/// Whether `glyph` decomposes to outlines of the same structure in two
/// masters, as a compiler sees it once components are flattened.
fn decomposes_alike(font: &Font, glyph: &Glyph, a: &Source, b: &Source) -> bool {
    let outline = |source: &Source| {
        font.projection(source.location())
            .glyph(glyph.id())
            .ok()
            .flatten()
            .map(|resolved| {
                resolved
                    .contours()
                    .iter()
                    .map(|contour| {
                        let kinds = contour
                            .points
                            .iter()
                            .map(crate::Point::point_type)
                            .collect::<Vec<_>>();
                        (contour.closed, kinds)
                    })
                    .collect::<Vec<_>>()
            })
    };
    matches!((outline(a), outline(b)), (Some(a), Some(b)) if !a.is_empty() && a == b)
}

/// One master's layer compared with the reference layer, after their
/// structures matched.
struct Pair<'a> {
    glyph: &'a Glyph,
    reference_source: &'a Source,
    reference: &'a GlyphLayer,
    source: &'a Source,
    layer: &'a GlyphLayer,
    thresholds: &'a OutlineThresholds,
}

impl Pair<'_> {
    fn findings(&self) -> Vec<Finding> {
        let reference = self.reference.contours_iter().collect::<Vec<_>>();
        let target = self.layer.contours_iter().collect::<Vec<_>>();

        let swaps = swapped_contours(&reference, &target, self.thresholds);
        let swapped = swaps
            .iter()
            .copied()
            .flat_map(<[usize; 2]>::from)
            .collect::<Vec<_>>();
        let order = swaps.iter().map(|&(i, j)| {
            self.finding(
                Check::WrongContourOrder,
                i,
                &format!(
                    "and contour {} are in each other's place in '{}'",
                    j + 1,
                    self.source.name()
                ),
            )
        });
        let contours = reference
            .iter()
            .zip(&target)
            .enumerate()
            .filter(|(index, (a, _))| !swapped.contains(index) && a.is_closed())
            .filter_map(|(index, (a, b))| self.contour_finding(index, a, b));
        order.chain(contours).collect()
    }

    /// The first problem with one contour pair that keeps its place: a
    /// reversed direction, a moved start point, or turning inside out.
    fn contour_finding(&self, index: usize, a: &Contour, b: &Contour) -> Option<Finding> {
        let (area_a, area_b) = (a.signed_area(), b.signed_area());
        let collapsed = area_a.abs().min(area_b.abs()) < area_a.abs().max(area_b.abs()) * 0.01;
        if collapsed {
            return None;
        }
        if area_a * area_b < 0.0 {
            return Some(self.finding(
                Check::WrongContourDirection,
                index,
                &format!("runs the other way in '{}'", self.source.name()),
            ));
        }
        if let Some(shift) = self.start_point(a, b) {
            return Some(self.finding(
                Check::WrongStartPoint,
                index,
                &format!(
                    "starts {shift} point{} later in '{}' than in '{}'",
                    if shift == 1 { "" } else { "s" },
                    self.source.name(),
                    self.reference_source.name()
                ),
            ));
        }
        let t = a.turns_inside_out_toward(b, area_a)?;
        Some(self.finding(
            Check::ContourInsideOut,
            index,
            &format!(
                "turns inside out {}% of the way to '{}'",
                number(t * 100.0),
                self.source.name()
            ),
        ))
    }

    fn finding(&self, check: Check, contour: usize, what: &str) -> Finding {
        Finding::glyph(
            check,
            self.glyph.id(),
            format!("'{}' contour {} {what}", self.glyph.name(), contour + 1),
        )
        .in_source(self.source.id())
        .in_contour(contour)
    }

    /// Returns how many points later `b` starts than `a`, when starting
    /// elsewhere would match `a` much better.
    fn start_point(&self, a: &Contour, b: &Contour) -> Option<usize> {
        let ordering = a.better_ordering(b, self.thresholds, Reversal::Excluded)?;

        // A better-matching start alone isn't a fault: masters far apart in
        // shape match loosely either way. Report it only when the authored
        // order breaks the shape halfway.
        a.breaks_halfway_to(b).then_some(ordering.shift)
    }
}

/// Pairs of contours that sit in each other's place.
fn swapped_contours(
    reference: &[&Contour],
    target: &[&Contour],
    thresholds: &OutlineThresholds,
) -> Vec<(usize, usize)> {
    let mut swaps = Vec::new();
    let mut swapped = Vec::new();
    if reference.len() < 2 {
        return swaps;
    }

    let a = descriptors(reference);
    let b = descriptors(target);
    let cost = |i: usize, j: usize| a[i].distance(&b[j]);
    for i in 0..reference.len() {
        for j in i + 1..reference.len() {
            if swapped.contains(&i) || swapped.contains(&j) {
                continue;
            }
            if !reference[i].same_structure(reference[j]) {
                continue;
            }

            let kept = cost(i, i) + cost(j, j);
            let exchanged = cost(i, j) + cost(j, i);
            if exchanged >= kept * thresholds.improvement {
                continue;
            }

            swapped.extend([i, j]);
            swaps.push((i, j));
        }
    }
    swaps
}

/// Whether [`better_ordering`] may read a contour backwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reversal {
    Excluded,
    Allowed,
}

/// A way to read a contour's points: from `shift` points on, forwards or backwards.
#[derive(Clone, Copy, Debug)]
struct Reordering {
    shift: usize,
    reversed: bool,
}

impl Reordering {
    /// The index in a contour of `count` points that this reading puts at `position`.
    fn index(self, position: usize, count: usize) -> usize {
        match self.reversed {
            true => (self.shift + count - position) % count,
            false => (self.shift + position) % count,
        }
    }
}

impl Contour {
    /// The reading of `b`'s points that matches this contour much better than the authored
    /// one, when there is one: a closed contour may start elsewhere, and either
    /// kind may run the other way when `reversal` allows.
    fn better_ordering(
        &self,
        b: &Self,
        thresholds: &OutlineThresholds,
        reversal: Reversal,
    ) -> Option<Reordering> {
        let count = self.points().len();
        if count < 3 {
            return None;
        }

        let a_points = self.normalized();
        let b_points = b.normalized();
        let types = b
            .points()
            .iter()
            .map(crate::Point::point_type)
            .collect::<Vec<_>>();
        let a_types = a_points.iter().map(|p| p.2).collect::<Vec<_>>();
        let cost = |reading: Reordering| {
            (0..count)
                .map(|i| {
                    let (x, y, _) = a_points[i];
                    let (u, v, _) = b_points[reading.index(i, count)];
                    (x - u).powi(2) + (y - v).powi(2)
                })
                .sum::<f64>()
        };
        // A reading that already costs the limit before its last point cannot win.
        let cost_under = |reading: Reordering, limit: f64| {
            let mut total = 0.0;
            for i in 0..count {
                let (x, y, _) = a_points[i];
                let (u, v, _) = b_points[reading.index(i, count)];
                total += (x - u).powi(2) + (y - v).powi(2);
                if total >= limit {
                    return None;
                }
            }
            Some(total)
        };

        let authored = cost(Reordering {
            shift: 0,
            reversed: false,
        });
        let limit = authored * thresholds.improvement;
        let readings: Vec<Reordering> = match (self.is_closed(), reversal) {
            (true, Reversal::Excluded) => (1..count)
                .map(|shift| Reordering {
                    shift,
                    reversed: false,
                })
                .collect(),
            (true, Reversal::Allowed) => (0..count)
                .flat_map(|shift| [false, true].map(|reversed| Reordering { shift, reversed }))
                .filter(|reading| reading.shift != 0 || reading.reversed)
                .collect(),
            (false, Reversal::Excluded) => Vec::new(),
            (false, Reversal::Allowed) => vec![Reordering {
                shift: count - 1,
                reversed: true,
            }],
        };
        readings
            .into_iter()
            .filter_map(|reading| Some((reading, cost_under(reading, limit)?)))
            .filter(|(reading, _)| (0..count).all(|i| a_types[i] == types[reading.index(i, count)]))
            .min_by(|left, right| left.1.total_cmp(&right.1))
            .map(|(reading, _)| reading)
    }
}

/// How a layer's outline fails to line up point for point with the layer it
/// matched structurally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Misalignment {
    /// Two contours sit in each other's place.
    ContourOrder,
    /// A contour runs the other way, or starts at a different point.
    PointOrder,
}

impl GlyphLayer {
    /// Why `layer` does not line up point for point with this layer, which it
    /// matches structurally; none when they line up. Stricter than the check
    /// report: a start point or direction that would match much better refuses
    /// even when the masters interpolate without breaking, because an edit
    /// that follows a matched point would land on a different corner.
    pub(crate) fn misalignment_with(
        &self,
        layer: &Self,
        thresholds: &OutlineThresholds,
    ) -> Option<Misalignment> {
        let reference_contours = self.contours_iter().collect::<Vec<_>>();
        let layer_contours = layer.contours_iter().collect::<Vec<_>>();
        if !swapped_contours(&reference_contours, &layer_contours, thresholds).is_empty() {
            return Some(Misalignment::ContourOrder);
        }

        reference_contours
            .iter()
            .zip(&layer_contours)
            .any(|(a, b)| a.misaligned_with(b, thresholds))
            .then_some(Misalignment::PointOrder)
    }
}

impl Contour {
    /// Whether `b` runs the other way, or starts at a point that matches this
    /// contour's much better than its own.
    fn misaligned_with(&self, b: &Self, thresholds: &OutlineThresholds) -> bool {
        if self.is_closed() {
            let (area_a, area_b) = (self.signed_area(), b.signed_area());
            let collapsed = area_a.abs().min(area_b.abs()) < area_a.abs().max(area_b.abs()) * 0.01;
            if collapsed {
                return false;
            }
            if area_a * area_b < 0.0 {
                return true;
            }
        }
        self.better_ordering(b, thresholds, Reversal::Allowed)
            .is_some()
    }
}

/// Whether a closed path's flattened outline crosses itself.
fn crosses_itself(path: &BezPath) -> bool {
    let polygon = Polygon::flatten(path, 1.0);
    (4..=4000).contains(&polygon.len()) && polygon.crosses_itself()
}

impl Contour {
    /// Whether the contour, interpolated halfway from this one to `b` in its
    /// authored point order, crosses itself or keeps less than 60% of the
    /// smaller end's ink: the twisting and collapse a misaligned start causes.
    fn breaks_halfway_to(&self, b: &Self) -> bool {
        let middle = BezPath::from(&self.blend(b, 0.5));
        let ends = self.signed_area().abs().min(b.signed_area().abs());
        middle.area().abs() < ends * 0.6 || crosses_itself(&middle)
    }

    /// Returns the first sample position on the way to `b` at which the
    /// contour's area has the opposite sign from this end's `area`.
    fn turns_inside_out_toward(&self, b: &Self, area: f64) -> Option<f64> {
        SAMPLES
            .into_iter()
            .find(|&t| self.blend(b, t).signed_area() * area < 0.0)
    }

    /// This contour's points moved the fraction `t` of the way to `b`'s.
    fn blend(&self, b: &Self, t: f64) -> Self {
        let mut contour = self.clone();
        for (point, other) in contour.points_mut().iter_mut().zip(b.points()) {
            point.set_position(
                point.x() + (other.x() - point.x()) * t,
                point.y() + (other.y() - point.y()) * t,
            );
        }
        contour
    }

    fn signed_area(&self) -> f64 {
        BezPath::from(self).area()
    }

    /// Whether `b` has the same closure and point types in the same order.
    fn same_structure(&self, b: &Self) -> bool {
        self.is_closed() == b.is_closed()
            && self.points().len() == b.points().len()
            && self
                .points()
                .iter()
                .zip(b.points())
                .all(|(p, q)| p.point_type() == q.point_type())
    }

    /// Returns the contour's points centred on their mean and scaled to unit
    /// spread, so masters of different weight and width compare by shape.
    fn normalized(&self) -> Vec<(f64, f64, PointType)> {
        let points = self.points();
        let count = points.len() as f64;
        let (cx, cy) = points.iter().fold((0.0, 0.0), |(x, y), p| {
            (x + p.x() / count, y + p.y() / count)
        });
        let spread = (points
            .iter()
            .map(|p| (p.x() - cx).powi(2) + (p.y() - cy).powi(2))
            .sum::<f64>()
            / count)
            .sqrt()
            .max(1e-9);
        points
            .iter()
            .map(|p| ((p.x() - cx) / spread, (p.y() - cy) / spread, p.point_type()))
            .collect()
    }
}

/// Where a contour sits and how big it is, relative to its whole layer.
struct Descriptor {
    x: f64,
    y: f64,
    size: f64,
}

impl Descriptor {
    fn distance(&self, other: &Self) -> f64 {
        (self.x - other.x).powi(2) + (self.y - other.y).powi(2) + (self.size - other.size).powi(2)
    }
}

fn descriptors(contours: &[&Contour]) -> Vec<Descriptor> {
    let points = contours.iter().flat_map(|contour| contour.points());
    let (mut left, mut bottom, mut right, mut top) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for point in points {
        left = left.min(point.x());
        right = right.max(point.x());
        bottom = bottom.min(point.y());
        top = top.max(point.y());
    }
    let width = (right - left).max(1e-9);
    let height = (top - bottom).max(1e-9);

    contours
        .iter()
        .map(|contour| {
            let points = contour.points();
            let count = points.len().max(1) as f64;
            let (x, y) = points.iter().fold((0.0, 0.0), |(x, y), p| {
                (x + p.x() / count, y + p.y() / count)
            });
            Descriptor {
                x: (x - left) / width,
                y: (y - bottom) / height,
                size: (contour.signed_area().abs() / (width * height)).sqrt(),
            }
        })
        .collect()
}
