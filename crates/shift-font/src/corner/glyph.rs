//! Rounding one corner in the edited drawing of a glyph, or in every drawing at once (ADR 0002).
//!
//! A [`CornerScope`] says which. [`CornerScope::EditedLayer`] is a point edit like
//! any other: it rounds the corner in the drawing it names and reads, opens,
//! checks and changes no other. The glyph's drawings may stop matching as a
//! result, which the outline check ([`crate::check`]) reports.
//!
//! [`CornerScope::EveryDrawing`] keeps the drawings interpolating. A corner's
//! point has a counterpart in each of the glyph's other drawings
//! ([`GlyphLayer::match_with`]), and rounding changes the point structure, so
//! the edit reaches every drawing that takes part in interpolation
//! ([`Glyph::located_layers`]) or none: each must match the edited one
//! completely and line up with it point for point, recognise the corner, and
//! agree on whether it is sharp, rounded, and which way it turns. It never
//! shrinks to the edited drawing alone.
//!
//! The radius a gesture asks for is the edited drawing's. In every drawing the
//! others follow its *accepted* radius, so dragging past the edited drawing's
//! own limit changes nothing anywhere:
//!
//! - from a sharp corner, every drawing takes that radius, clamped to its own limit;
//! - from a rounded corner, every drawing keeps its own radius's ratio to the
//!   edited drawing's, clamped to its own limit;
//! - a radius that snaps to sharp in the edited drawing sharpens every drawing,
//!   and so does a resize that snaps in any other; a new fillet that cannot be
//!   held in some drawing is refused.
//!
//! Every drawing is edited on a copy of that drawing, and the copies replace
//! the drawings only when each came out as planned.
//!
//! A gesture replays one request every frame against the drawings it began
//! with, which cannot change meanwhile, so an every-drawing gesture checks that
//! they match and line up once, when it begins ([`Font::corner_targets`]), and
//! hands that verdict to each frame's [`SetCornerRadius`](crate::SetCornerRadius)
//! in [`CornerScope::EveryDrawing`]. Its commit hands none, so the drawings are
//! checked again as the font has them then.

use std::collections::HashMap;

use super::*;
use crate::check::OutlineThresholds;
use crate::contour_edit::CornerRefusal;
use crate::{Font, LayerId};

/// Which drawings of a glyph a corner edit changes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "pack", derive(pack::Pack))]
pub enum CornerScope {
    /// Only the edited drawing. No other drawing is read, opened, checked or changed.
    EditedLayer,
    /// Every drawing of the glyph that interpolates, or none.
    EveryDrawing {
        /// What [`Font::corner_targets`] found when the gesture began, so each
        /// frame reads the drawings it checked then rather than matching and
        /// aligning them again. Empty checks every drawing as it is now, as the
        /// commit does; so does a verdict that no longer names the glyph's drawings.
        verified: Vec<CornerTarget>,
    },
}

/// A drawing of the edited glyph, and the point in it that is the corner.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "pack", derive(pack::Pack))]
pub struct CornerTarget {
    pub layer_id: LayerId,
    /// The edited point's counterpart in this drawing.
    pub point_id: PointId,
}

/// The identities of the points rounding adds in one drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "pack", derive(pack::Pack))]
pub struct LayerCornerIds {
    pub layer_id: LayerId,
    pub ids: CornerIds,
}

/// One drawing's reading of the corner.
struct Reading {
    target: CornerTarget,
    site: Site,
}

impl Reading {
    fn is_rounded(&self) -> bool {
        matches!(self.site.span, Span::Fillet { .. })
    }
}

impl Font {
    /// The drawings a corner edit at `point_id` of `layer_id` reaches, each with
    /// that corner's point there, the edited drawing's first.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::LayerNotFound`] for a layer the font lacks, and
    /// [`ContourEditError::CornerRefused`] when some drawing cannot take
    /// part: see [`CornerRefusal`].
    pub fn corner_targets(
        &self,
        layer_id: LayerId,
        point_id: &PointId,
    ) -> CoreResult<Vec<CornerTarget>> {
        let readings = self.read_corner(layer_id, point_id, &[])?;
        Ok(readings.into_iter().map(|reading| reading.target).collect())
    }

    /// Every drawing of `layer_id`'s glyph that an every-drawing corner edit
    /// reaches, for loading them before the edit applies.
    pub fn corner_layer_ids(&self, layer_id: LayerId) -> Vec<LayerId> {
        let drawings = self
            .glyph_id_by_layer(layer_id)
            .and_then(|glyph_id| self.glyph(glyph_id))
            .into_iter()
            .flat_map(|glyph| glyph.located_layers(self))
            .map(|located| located.layer.id());
        let mut ids: Vec<LayerId> = std::iter::once(layer_id).chain(drawings).collect();
        ids.dedup();
        ids
    }

    /// Rounds the corner at `point_id` of `layer_id` to `requested`, or sharpens
    /// it at zero, in the drawings `scope` names, and returns the layers it
    /// edited. The font is unchanged when this fails.
    ///
    /// With [`CornerScope::EveryDrawing`], `verified` is what
    /// [`Self::corner_targets`] found when the gesture began: while it still names
    /// every drawing, the drawings are not matched and aligned again, only read.
    ///
    /// # Errors
    ///
    /// Returns [`ContourEditError::NonFiniteRadius`] when `requested` is not a
    /// number, [`ContourEditError::CornerRefused`] when a drawing cannot take
    /// part or `ids` lack one, and the layer's own error
    /// ([`GlyphLayer::set_corner_radius`]) when an id is taken.
    pub(crate) fn set_corner_radius(
        &mut self,
        layer_id: LayerId,
        point_id: &PointId,
        requested: f64,
        ids: &[LayerCornerIds],
        scope: &CornerScope,
    ) -> CoreResult<Vec<LayerId>> {
        if !requested.is_finite() {
            return Err(ContourEditError::NonFiniteRadius(requested).into());
        }
        let (readings, radii) = match scope {
            CornerScope::EditedLayer => {
                let reading = self.require_layer(layer_id)?.read_corner(point_id)?;
                let radius = reading.site.frame.admissible_radius(requested);
                (vec![reading], vec![radius])
            }
            CornerScope::EveryDrawing { verified } => {
                let readings = self.read_corner(layer_id, point_id, verified)?;
                let radii = planned_radii(&readings, requested)?;
                (readings, radii)
            }
        };

        let ids: HashMap<LayerId, &CornerIds> = ids
            .iter()
            .map(|entry| (entry.layer_id, &entry.ids))
            .collect();
        let mut staged = Vec::with_capacity(readings.len());
        for (reading, radius) in readings.iter().zip(&radii) {
            let target = &reading.target;
            let corner_ids =
                ids.get(&target.layer_id)
                    .copied()
                    .ok_or(CornerRefusal::MissingIds {
                        layer: target.layer_id,
                    })?;
            let mut layer = self.require_layer(target.layer_id)?.clone();
            layer.set_corner_radius(&target.point_id, *radius, corner_ids)?;
            staged.push(layer);
        }
        require_uniform_outcome(&readings, &radii, &staged)?;

        self.replace_layers(staged)?;
        Ok(readings
            .into_iter()
            .map(|reading| reading.target.layer_id)
            .collect())
    }

    /// Reads the corner in every drawing, refusing unless they all agree.
    ///
    /// Drawings are matched and aligned with the edited one unless `verified`
    /// names exactly the drawings the glyph has now, edited one first, which
    /// then supply the corner's point in each.
    fn read_corner(
        &self,
        layer_id: LayerId,
        point_id: &PointId,
        verified: &[CornerTarget],
    ) -> CoreResult<Vec<Reading>> {
        let glyph_id = self.require_layer_owner(layer_id)?;
        let glyph = self.require_glyph(glyph_id)?;
        let edited = self.require_layer(layer_id)?;
        let drawings: Vec<&GlyphLayer> = glyph
            .located_layers(self)
            .map(|located| located.layer.as_ref())
            .collect();
        let reaches_edited = drawings.iter().any(|drawing| drawing.id() == layer_id);
        if !reaches_edited {
            return Err(CornerRefusal::NotADrawing { layer: layer_id }.into());
        }

        let verified = covers(verified, layer_id, point_id, &drawings).then_some(verified);
        let thresholds = OutlineThresholds::default();
        let mut readings = Vec::with_capacity(drawings.len());
        readings.push(edited.read_corner(point_id)?);
        for drawing in drawings
            .into_iter()
            .filter(|drawing| drawing.id() != layer_id)
        {
            let layer = drawing.id();
            let counterpart = match verified {
                Some(verified) => counterpart_in(verified, layer),
                None => aligned_counterpart(edited, drawing, point_id, &thresholds)?,
            };
            readings.push(drawing.read_corner(&counterpart)?);
        }

        let first = &readings[0];
        for reading in &readings[1..] {
            let layer = reading.target.layer_id;
            if reading.is_rounded() != first.is_rounded() {
                return Err(CornerRefusal::MixedState { layer }.into());
            }
            if reading.site.frame.turns_left() != first.site.frame.turns_left() {
                return Err(CornerRefusal::OppositeTurn { layer }.into());
            }
        }
        Ok(readings)
    }
}

impl GlyphLayer {
    /// The corner at `point_id` in this layer, or the reason the drawing cannot take part.
    fn read_corner(&self, point_id: &PointId) -> CoreResult<Reading> {
        let layer_id = self.id();
        let unsupported = CornerRefusal::Unsupported { layer: layer_id };
        let contour_id = self
            .require_point_contour(point_id)
            .map_err(|_| unsupported.clone())?;
        let contour = self.contour(&contour_id).require(&contour_id)?;
        let site = contour.site_of(point_id).ok_or(unsupported)?;
        let no_room = matches!(site.span, Span::Sharp(_)) && site.frame.max_radius() <= 0.0;
        if no_room {
            return Err(CornerRefusal::NoRoom { layer: layer_id }.into());
        }
        Ok(Reading {
            target: CornerTarget {
                layer_id,
                point_id: point_id.clone(),
            },
            site,
        })
    }
}

/// Whether `verified` names `point_id` in the edited drawing and exactly the
/// glyph's `drawings`, so it can stand for matching and aligning them again.
fn covers(
    verified: &[CornerTarget],
    layer_id: LayerId,
    point_id: &PointId,
    drawings: &[&GlyphLayer],
) -> bool {
    let [first, ..] = verified else {
        return false;
    };
    first.layer_id == layer_id
        && first.point_id == *point_id
        && verified.len() == drawings.len()
        && drawings.iter().all(|drawing| {
            verified
                .iter()
                .any(|target| target.layer_id == drawing.id())
        })
}

/// The corner's point in the drawing `layer` among `verified`, which [`covers`] it.
fn counterpart_in(verified: &[CornerTarget], layer: LayerId) -> PointId {
    verified
        .iter()
        .find(|target| target.layer_id == layer)
        .map(|target| target.point_id.clone())
        .expect("verified targets cover every drawing")
}

/// `point_id`'s counterpart in `drawing`, which must line up with `edited` point for point.
fn aligned_counterpart(
    edited: &GlyphLayer,
    drawing: &GlyphLayer,
    point_id: &PointId,
    thresholds: &OutlineThresholds,
) -> CoreResult<PointId> {
    let layer = drawing.id();
    let counterpart = edited
        .match_with(drawing)
        .point_for(point_id)
        .ok_or(CornerRefusal::Unmatched { layer })?
        .clone();
    if edited.misalignment_with(drawing, thresholds).is_some() {
        return Err(CornerRefusal::Misaligned { layer }.into());
    }
    Ok(counterpart)
}

/// Checks that every staged drawing came out sharp or rounded as planned,
/// which recognition may overrule where a fillet would not read back.
fn require_uniform_outcome(
    readings: &[Reading],
    radii: &[f64],
    staged: &[GlyphLayer],
) -> CoreResult<()> {
    for ((reading, radius), layer) in readings.iter().zip(radii).zip(staged) {
        let corner = layer.corner_of(&reading.target.point_id)?;
        let planned_round = *radius > 0.0;
        let holds = match corner {
            Corner::Sharp { .. } => !planned_round,
            Corner::Round { .. } => planned_round,
            Corner::Unsupported => false,
        };
        if !holds {
            return Err(CornerRefusal::Unsustainable {
                layer: reading.target.layer_id,
            }
            .into());
        }
    }
    Ok(())
}

/// The radius each drawing takes, in the order of `readings`, whose first is the edited one.
///
/// Every radius is zero or every one is positive: the sharp result is the
/// whole glyph's, or none of it.
fn planned_radii(readings: &[Reading], requested: f64) -> CoreResult<Vec<f64>> {
    let [edited, ..] = readings else {
        return Ok(Vec::new());
    };
    let accepted = edited.site.frame.admissible_radius(requested);
    let all_sharp = vec![0.0; readings.len()];
    if accepted <= 0.0 {
        return Ok(all_sharp);
    }

    // A zero radius is never a denominator: it is the from-sharp case.
    let original = edited.site.radius;
    let ratio = (original > 0.0).then(|| accepted / original);
    let radii: Vec<f64> = readings
        .iter()
        .map(|reading| {
            let wanted = match ratio {
                Some(ratio) if reading.site.radius > 0.0 => reading.site.radius * ratio,
                _ => accepted,
            };
            reading.site.frame.admissible_radius(wanted)
        })
        .collect();
    let collapsed = radii
        .iter()
        .zip(readings)
        .find(|(radius, _)| **radius <= 0.0);
    match (collapsed, ratio) {
        (None, _) => Ok(radii),
        (Some(_), Some(_)) => Ok(all_sharp),
        (Some((_, reading)), None) => Err(CornerRefusal::Unsustainable {
            layer: reading.target.layer_id,
        }
        .into()),
    }
}
