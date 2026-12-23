//! Rounding one corner in every drawing of a glyph at once.

use super::tests::id;
use super::*;
use crate::{
    Axis, ContourId, CornerRefusal, CreateSource, DesignLocation, Font, FontIntentSet, Glyph,
    GlyphId, LayerId, LayerLocation, MaterializeGlyphLayer, SetCornerRadius, SourceId,
};

const SQUARE: [(f64, f64); 4] = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];

/// A closed contour whose points are named `{prefix}0`, `{prefix}1`, …
fn named_polygon(prefix: &str, corners: &[(f64, f64)]) -> Contour {
    let points = corners.iter().enumerate().map(|(index, &(x, y))| {
        Point::new(
            id(&format!("{prefix}{index}")),
            x,
            y,
            PointType::OnCurve,
            false,
        )
    });
    let mut contour = Contour::with_id(ContourId::from_raw(format!("{prefix}-contour")));
    points.for_each(|point| contour.push_point(point));
    contour.close();
    contour
}

/// A glyph drawn on one master per entry of `masters`, named `a`, `b`, …, in a
/// font whose weight axis the extra masters sit along.
struct Drawings {
    font: Font,
    axis: crate::AxisId,
    glyph_id: GlyphId,
    layers: Vec<LayerId>,
    sources: Vec<SourceId>,
}

const PREFIXES: [&str; 4] = ["a", "b", "c", "d"];

impl Drawings {
    fn new(masters: &[&[(f64, f64)]]) -> Self {
        let mut font = Font::new();
        let axis = Axis::weight();
        let axis_id = axis.id();
        font.add_axis(axis).unwrap();
        let mut sources = vec![font.default_source_id().unwrap()];
        for index in 1..masters.len() {
            let source_id = SourceId::new();
            let weight = 400.0 + 100.0 * index as f64;
            font.apply_intents(&FontIntentSet::from(CreateSource {
                source_id,
                name: format!("Master {index}"),
                location: DesignLocation::from([(axis_id, weight)]),
            }))
            .unwrap();
            sources.push(source_id);
        }

        let glyph_id = GlyphId::new();
        let mut glyph = Glyph::with_id(glyph_id, "A");
        let mut layers = Vec::new();
        for (index, corners) in masters.iter().enumerate() {
            let layer_id = LayerId::new();
            let mut layer = GlyphLayer::with_width(layer_id, sources[index], 500.0);
            layer.add_contour(named_polygon(PREFIXES[index], corners));
            glyph.set_layer(layer);
            layers.push(layer_id);
        }
        font.insert_glyph(glyph).unwrap();
        Self {
            font,
            axis: axis_id,
            glyph_id,
            layers,
            sources,
        }
    }

    /// Adds a drawing between the first two masters, named `prefix`.
    fn add_intermediate(&mut self, prefix: &str, corners: &[(f64, f64)]) -> LayerId {
        let layer_id = LayerId::new();
        let location = LayerLocation::new(
            Some(self.sources[0]),
            DesignLocation::from([(self.axis, 550.0)]),
        );
        let mut layer = GlyphLayer::located(layer_id, location);
        layer.set_width(500.0);
        layer.add_contour(named_polygon(prefix, corners));
        self.font.insert_glyph_layer(self.glyph_id, layer).unwrap();
        layer_id
    }

    /// Asks for `radius` at the corner at index 1 of the first drawing, minting
    /// ids for every drawing of the glyph tagged `tag`.
    fn round(&mut self, radius: f64, tag: &str) -> CoreResult<()> {
        self.round_from(0, radius, tag)
    }

    fn round_from(&mut self, master: usize, radius: f64, tag: &str) -> CoreResult<()> {
        let intent = self.rounding(master, radius, tag, every_drawing(Vec::new()));
        self.font
            .apply_intents(&FontIntentSet::from(intent))
            .map(drop)
    }

    /// Asks for `radius` at the corner at index 1 of master `master`, in that drawing alone.
    fn round_edited(&mut self, master: usize, radius: f64, tag: &str) -> CoreResult<()> {
        let intent = self.rounding(master, radius, tag, CornerScope::EditedLayer);
        self.font
            .apply_intents(&FontIntentSet::from(intent))
            .map(drop)
    }

    /// The intent asking for `radius` at the corner at index 1 of master `master`, minting
    /// ids for every drawing of the glyph tagged `tag`, in the drawings `scope` names.
    fn rounding(
        &self,
        master: usize,
        radius: f64,
        tag: &str,
        scope: CornerScope,
    ) -> SetCornerRadius {
        let glyph = self.font.glyph(self.glyph_id).unwrap();
        let ids = glyph
            .layers()
            .keys()
            .map(|&layer_id| LayerCornerIds {
                layer_id,
                ids: CornerIds {
                    control_in: id(&format!("{tag}-{layer_id}-in")),
                    control_out: id(&format!("{tag}-{layer_id}-out")),
                    end: id(&format!("{tag}-{layer_id}-end")),
                },
            })
            .collect();
        SetCornerRadius {
            layer_id: self.layers[master],
            point_id: id(&format!("{}1", PREFIXES[master])),
            radius,
            ids,
            scope,
        }
    }

    /// What the gesture checks when it begins: the drawings the corner reaches.
    fn verdict(&self, master: usize) -> Vec<CornerTarget> {
        self.font
            .corner_targets(self.layers[master], &id(&format!("{}1", PREFIXES[master])))
            .unwrap()
    }

    /// Moves master `master`'s points, in order, to `corners`, as an edit from elsewhere would.
    fn move_corners(&mut self, master: usize, corners: &[(f64, f64)]) {
        let layer = self.font.require_layer_mut(self.layers[master]).unwrap();
        let contour = layer.contours_iter_mut().next().unwrap();
        for (point, &(x, y)) in contour.points_mut().iter_mut().zip(corners) {
            point.set_position(x, y);
        }
    }

    /// Rounds one drawing's corner alone, to set up masters rounded to different radii.
    fn round_alone(&mut self, master: usize, radius: f64) {
        let point_id = id(&format!("{}1", PREFIXES[master]));
        let tag = PREFIXES[master];
        let ids = CornerIds {
            control_in: id(&format!("{tag}-seed-in")),
            control_out: id(&format!("{tag}-seed-out")),
            end: id(&format!("{tag}-seed-end")),
        };
        self.font
            .edit_layer(self.layers[master], |layer| {
                layer.set_corner_radius(&point_id, radius, &ids)
            })
            .unwrap();
    }

    fn corner(&self, layer_id: LayerId, master: usize) -> Corner {
        let point_id = id(&format!("{}1", PREFIXES[master]));
        self.font
            .layer(layer_id)
            .unwrap()
            .corner_of(&point_id)
            .unwrap()
    }

    /// The radius of the corner in each master, zero for a sharp one.
    fn radii(&self) -> Vec<f64> {
        self.layers
            .iter()
            .enumerate()
            .map(|(master, &layer_id)| match self.corner(layer_id, master) {
                Corner::Sharp { .. } => 0.0,
                Corner::Round { geometry } => geometry.radius,
                Corner::Unsupported => panic!("master {master} lost its corner"),
            })
            .collect()
    }

    fn point_counts(&self) -> Vec<usize> {
        self.layers
            .iter()
            .map(|&layer_id| {
                self.font
                    .layer(layer_id)
                    .unwrap()
                    .contours_iter()
                    .next()
                    .unwrap()
                    .len()
            })
            .collect()
    }
}

/// A square master and one twice its size.
fn two_masters() -> Drawings {
    Drawings::new(&[&SQUARE, &scaled(2.0)])
}

fn scaled(factor: f64) -> Vec<(f64, f64)> {
    SQUARE
        .iter()
        .map(|&(x, y)| (x * factor, y * factor))
        .collect()
}

fn assert_radii(actual: &[f64], expected: &[f64]) {
    assert_eq!(actual.len(), expected.len());
    for (actual, expected) in actual.iter().zip(expected) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "radii {actual:?} are not {expected:?}"
        );
    }
}

/// The scope of a gesture that rounds every drawing and trusts `verified`.
fn every_drawing(verified: Vec<CornerTarget>) -> CornerScope {
    CornerScope::EveryDrawing { verified }
}

fn refusal_of(result: CoreResult<()>) -> CornerRefusal {
    match result {
        Err(CoreError::ContourEdit(ContourEditError::CornerRefused(refusal))) => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_sharp_corner_rounds_in_every_master_to_the_edited_masters_radius() {
    let mut drawings = two_masters();

    drawings.round(10.0, "first").unwrap();

    assert_radii(&drawings.radii(), &[10.0, 10.0]);
    assert_eq!(drawings.point_counts(), [7, 7]);
}

#[test]
fn editing_the_second_master_rounds_the_first_to_match() {
    let mut drawings = two_masters();

    drawings.round_from(1, 30.0, "first").unwrap();

    assert_radii(&drawings.radii(), &[30.0, 30.0]);
}

#[test]
fn resizing_keeps_each_masters_ratio_to_the_edited_one() {
    let mut drawings = two_masters();
    drawings.round_alone(0, 10.0);
    drawings.round_alone(1, 30.0);

    drawings.round(20.0, "resize").unwrap();

    assert_radii(&drawings.radii(), &[20.0, 60.0]);
}

#[test]
fn a_master_with_less_room_clamps_while_the_other_keeps_its_ratio() {
    let mut drawings = Drawings::new(&[&scaled(0.3), &SQUARE]);
    let limit = drawings
        .corner(drawings.layers[0], 0)
        .geometry()
        .unwrap()
        .max_radius;
    drawings.round_alone(0, 5.0);
    drawings.round_alone(1, 10.0);

    drawings.round_from(1, 80.0, "resize").unwrap();

    assert_radii(&drawings.radii(), &[limit, 80.0]);
}

#[test]
fn dragging_past_the_edited_masters_limit_changes_nothing_anywhere() {
    let mut at_limit = Drawings::new(&[&scaled(0.3), &SQUARE]);
    at_limit.round_alone(0, 5.0);
    at_limit.round_alone(1, 10.0);
    let limit = at_limit
        .corner(at_limit.layers[0], 0)
        .geometry()
        .unwrap()
        .max_radius;
    let mut past_limit = Drawings {
        font: at_limit.font.clone(),
        axis: at_limit.axis,
        glyph_id: at_limit.glyph_id,
        layers: at_limit.layers.clone(),
        sources: at_limit.sources.clone(),
    };

    at_limit.round(limit, "same").unwrap();
    past_limit.round(limit * 10.0, "same").unwrap();

    assert_eq!(at_limit.font, past_limit.font);
    assert_radii(&at_limit.radii(), &[limit, 10.0 * limit / 5.0]);
}

#[test]
fn a_request_that_ends_sharp_in_the_edited_master_sharpens_every_master() {
    let below_the_smallest_fillet = MIN_SETBACK / 2.0;
    for (label, request) in [
        ("under the smallest fillet", below_the_smallest_fillet),
        ("zero", 0.0),
    ] {
        let mut drawings = two_masters();
        drawings.round(10.0, "first").unwrap();

        drawings.round(request, "sharpen").unwrap();

        assert_radii(&drawings.radii(), &[0.0, 0.0]);
        assert_eq!(drawings.point_counts(), [4, 4], "a request of {label}");
    }
}

#[test]
fn a_resize_that_snaps_to_sharp_in_another_master_sharpens_them_all() {
    let mut drawings = two_masters();
    drawings.round_alone(0, 10.0);
    drawings.round_alone(1, MIN_SETBACK * 4.0);

    // The second master's radius would fall to 0.8 of the minimum.
    drawings.round(2.0, "resize").unwrap();

    assert_radii(&drawings.radii(), &[0.0, 0.0]);
    assert_eq!(drawings.point_counts(), [4, 4]);
}

#[test]
fn a_sharp_corner_asked_for_zero_stays_sharp_without_dividing() {
    let mut drawings = two_masters();
    let original = drawings.font.clone();

    drawings.round(0.0, "zero").unwrap();

    assert_eq!(drawings.font, original);
    assert_radii(&drawings.radii(), &[0.0, 0.0]);
}

#[test]
fn a_master_that_does_not_line_up_refuses_and_leaves_every_layer_untouched() {
    let reflex = [(0.0, 0.0), (40.0, 60.0), (100.0, 100.0), (0.0, 100.0)];
    let shifted = [(100.0, 0.0), (100.0, 100.0), (0.0, 100.0), (0.0, 0.0)];
    let reversed = [(0.0, 0.0), (0.0, 100.0), (100.0, 100.0), (100.0, 0.0)];
    for (label, other) in [
        ("turns the other way", reflex),
        ("starts elsewhere", shifted),
        ("runs the other way", reversed),
    ] {
        let mut drawings = Drawings::new(&[&SQUARE, &other]);
        let original = drawings.font.clone();

        let refusal = refusal_of(drawings.round(10.0, "first"));

        let expected = match label {
            "turns the other way" => CornerRefusal::OppositeTurn {
                layer: drawings.layers[1],
            },
            _ => CornerRefusal::Misaligned {
                layer: drawings.layers[1],
            },
        };
        assert_eq!(refusal, expected, "a master whose contour {label}");
        assert_eq!(drawings.font, original, "a master whose contour {label}");
    }
}

#[test]
fn a_master_whose_contours_are_reordered_refuses() {
    let near = [(0.0, 0.0), (50.0, 0.0), (50.0, 50.0), (0.0, 50.0)];
    let far = [
        (200.0, 200.0),
        (300.0, 200.0),
        (300.0, 300.0),
        (200.0, 300.0),
    ];
    let mut drawings = Drawings::new(&[&near, &far]);
    for (master, other) in [(0, &far), (1, &near)] {
        let layer_id = drawings.layers[master];
        drawings
            .font
            .require_layer_mut(layer_id)
            .unwrap()
            .add_contour(named_polygon(&format!("{}x", PREFIXES[master]), other));
    }
    // The second master draws the same two squares in the other order.
    let original = drawings.font.clone();

    let refusal = refusal_of(drawings.round(10.0, "first"));

    assert!(matches!(refusal, CornerRefusal::Misaligned { .. }));
    assert_eq!(drawings.font, original);
}

#[test]
fn a_verdict_from_the_gestures_start_gives_the_result_of_checking_every_frame() {
    let drawings = two_masters();
    let verified = drawings.verdict(0);
    let mut checked = drawings.font.clone();
    let mut trusting = drawings.font.clone();

    checked
        .apply_intents(&FontIntentSet::from(drawings.rounding(
            0,
            10.0,
            "frame",
            every_drawing(Vec::new()),
        )))
        .unwrap();
    trusting
        .apply_intents(&FontIntentSet::from(drawings.rounding(
            0,
            10.0,
            "frame",
            every_drawing(verified),
        )))
        .unwrap();

    assert_eq!(trusting, checked);
    assert_ne!(trusting, drawings.font);
}

#[test]
fn the_commit_checks_the_masters_again_where_a_frame_trusted_the_start() {
    let mut drawings = two_masters();
    let verified = drawings.verdict(0);
    // Another edit then moves the second master's points so it starts elsewhere.
    let rotated = [(200.0, 0.0), (200.0, 200.0), (0.0, 200.0), (0.0, 0.0)];
    drawings.move_corners(1, &rotated);
    let moved = drawings.font.clone();

    // A frame reads the drawings the gesture checked, which it takes as they were.
    let frame = drawings.rounding(0, 10.0, "frame", every_drawing(verified));
    let mut previewed = drawings.font.clone();
    previewed
        .apply_intents(&FontIntentSet::from(frame))
        .unwrap();
    // The commit carries no verdict, so it finds the second master no longer lines up.
    let refusal = refusal_of(drawings.round(10.0, "commit"));

    assert_eq!(
        refusal,
        CornerRefusal::Misaligned {
            layer: drawings.layers[1]
        }
    );
    assert_eq!(drawings.font, moved);
}

#[test]
fn a_verdict_that_names_fewer_drawings_than_the_glyph_has_is_not_trusted() {
    let mut drawings = two_masters();
    let verified = drawings.verdict(0);
    let mut five = scaled(1.5);
    five.push((0.0, 50.0));
    drawings.add_intermediate("c", &five);
    let original = drawings.font.clone();

    let frame = drawings.rounding(0, 10.0, "frame", every_drawing(verified));
    let result = drawings
        .font
        .apply_intents(&FontIntentSet::from(frame))
        .map(drop);

    assert!(matches!(
        refusal_of(result),
        CornerRefusal::Unmatched { .. }
    ));
    assert_eq!(drawings.font, original);
}

#[test]
fn a_verdict_from_before_a_drawing_was_added_still_rounds_that_drawing() {
    let mut drawings = two_masters();
    let verified = drawings.verdict(0);
    let brace = drawings.add_intermediate("c", &scaled(1.5));

    let frame = drawings.rounding(0, 10.0, "frame", every_drawing(verified));
    drawings
        .font
        .apply_intents(&FontIntentSet::from(frame))
        .unwrap();

    let rounded = drawings
        .font
        .layer(brace)
        .unwrap()
        .corner_of(&id("c1"))
        .unwrap();
    assert!((rounded.geometry().unwrap().radius - 10.0).abs() < 1e-6);
}

#[test]
fn an_intermediate_drawing_is_rounded_with_the_masters() {
    let mut drawings = two_masters();
    let brace = drawings.add_intermediate("c", &scaled(1.5));

    drawings.round(10.0, "first").unwrap();

    assert_radii(&drawings.radii(), &[10.0, 10.0]);
    let rounded = drawings
        .font
        .layer(brace)
        .unwrap()
        .corner_of(&id("c1"))
        .unwrap();
    assert!((rounded.geometry().unwrap().radius - 10.0).abs() < 1e-6);
}

#[test]
fn an_intermediate_drawing_that_does_not_match_refuses_every_layer_untouched() {
    let mut drawings = two_masters();
    let mut five = scaled(1.5);
    five.push((0.0, 50.0));
    drawings.add_intermediate("c", &five);
    let original = drawings.font.clone();

    let refusal = refusal_of(drawings.round(10.0, "first"));

    assert!(matches!(refusal, CornerRefusal::Unmatched { .. }));
    assert_eq!(drawings.font, original);
}

#[test]
fn a_master_that_failed_midway_leaves_every_layer_untouched() {
    let mut drawings = Drawings::new(&[&SQUARE, &scaled(2.0), &scaled(3.0)]);
    let original = drawings.font.clone();
    // The third master's ids are already taken in the first, so only its edit fails.
    let mut ids: Vec<LayerCornerIds> = drawings
        .layers
        .iter()
        .map(|&layer_id| LayerCornerIds {
            layer_id,
            ids: CornerIds {
                control_in: id(&format!("{layer_id}-in")),
                control_out: id(&format!("{layer_id}-out")),
                end: id(&format!("{layer_id}-end")),
            },
        })
        .collect();
    ids[2].ids.end = id("a0");

    let result = drawings
        .font
        .apply_intents(&FontIntentSet::from(SetCornerRadius {
            layer_id: drawings.layers[0],
            point_id: id("a1"),
            radius: 10.0,
            ids,
            scope: every_drawing(Vec::new()),
        }));

    assert!(matches!(result, Err(CoreError::DuplicatePointId(_))));
    assert_eq!(drawings.font, original);
}

#[test]
fn a_drawing_without_minted_points_refuses_every_layer_untouched() {
    let mut drawings = two_masters();
    let original = drawings.font.clone();

    let result = drawings
        .font
        .apply_intents(&FontIntentSet::from(SetCornerRadius {
            layer_id: drawings.layers[0],
            point_id: id("a1"),
            radius: 10.0,
            ids: Vec::new(),
            scope: every_drawing(Vec::new()),
        }));

    assert!(matches!(
        result,
        Err(CoreError::ContourEdit(ContourEditError::CornerRefused(
            CornerRefusal::MissingIds { .. }
        )))
    ));
    assert_eq!(drawings.font, original);
}

#[test]
fn masters_rounded_in_only_one_refuse() {
    // A fillet adds points, so the masters no longer match structurally.
    let mut drawings = two_masters();
    drawings.round_alone(0, 10.0);
    let original = drawings.font.clone();

    let refusal = refusal_of(drawings.round(20.0, "first"));

    assert!(matches!(refusal, CornerRefusal::Unmatched { .. }));
    assert_eq!(drawings.font, original);
}

#[test]
fn a_sharp_corner_with_no_room_in_one_master_refuses() {
    let tiny = scaled(0.00001);
    let mut drawings = Drawings::new(&[&SQUARE, &tiny]);
    let original = drawings.font.clone();

    let refusal = refusal_of(drawings.round(10.0, "first"));

    assert!(matches!(refusal, CornerRefusal::NoRoom { .. }));
    assert_eq!(drawings.font, original);
}

#[test]
fn an_edited_layer_scope_rounds_that_drawing_and_leaves_every_other_byte_for_byte() {
    let mut drawings = two_masters();
    let brace = drawings.add_intermediate("c", &scaled(1.5));
    let before = drawings.font.clone();

    drawings.round_edited(0, 10.0, "alone").unwrap();

    assert_radii(&drawings.radii()[..1], &[10.0]);
    assert_eq!(drawings.point_counts(), [7, 4]);
    for layer in [drawings.layers[1], brace] {
        assert_eq!(
            drawings.font.layer(layer).unwrap(),
            before.layer(layer).unwrap()
        );
    }
}

#[test]
fn an_edited_layer_scope_rounds_where_the_other_drawings_do_not_match() {
    let mut five = scaled(2.0);
    five.push((0.0, 100.0));
    let reversed = [(0.0, 0.0), (0.0, 100.0), (100.0, 100.0), (100.0, 0.0)];
    let mut drawings = Drawings::new(&[&SQUARE, &five, &reversed]);
    drawings.round_alone(1, 20.0);
    let before = drawings.font.clone();

    drawings.round_edited(0, 10.0, "alone").unwrap();

    assert_radii(&drawings.radii()[..1], &[10.0]);
    for layer in &drawings.layers[1..] {
        assert_eq!(
            drawings.font.layer(*layer).unwrap(),
            before.layer(*layer).unwrap()
        );
    }
}

#[test]
fn an_edited_layer_scope_sharpens_and_clamps_in_the_edited_drawing_alone() {
    let mut drawings = two_masters();
    drawings.round_edited(0, 10_000.0, "far").unwrap();
    let limit = drawings
        .corner(drawings.layers[0], 0)
        .geometry()
        .unwrap()
        .radius;
    assert!(limit > 0.0 && limit < 100.0);
    let other = drawings.font.layer(drawings.layers[1]).unwrap().clone();

    drawings.round_edited(0, 0.0, "sharpen").unwrap();

    assert_radii(&drawings.radii()[..1], &[0.0]);
    assert_eq!(drawings.point_counts(), [4, 4]);
    assert_eq!(drawings.font.layer(drawings.layers[1]).unwrap(), &other);
}

#[test]
fn an_edited_layer_scope_reads_only_the_layer_it_loads() {
    let drawings = two_masters();
    let intent = drawings.rounding(0, 10.0, "alone", CornerScope::EditedLayer);
    let every = drawings.rounding(0, 10.0, "all", every_drawing(Vec::new()));

    let loaded = |intent: SetCornerRadius| {
        FontIntentSet::from(intent)
            .required_layer_ids(&drawings.font)
            .into_iter()
            .collect::<Vec<_>>()
    };
    assert_eq!(loaded(intent), vec![drawings.layers[0]]);
    assert_eq!(loaded(every).len(), 2);
}

#[test]
fn an_edited_layer_scope_still_refuses_its_own_drawing_untouched() {
    let tiny = scaled(0.00001);
    let mut drawings = Drawings::new(&[&tiny, &SQUARE]);
    let original = drawings.font.clone();

    let refusal = refusal_of(drawings.round_edited(0, 10.0, "alone"));

    assert_eq!(
        refusal,
        CornerRefusal::NoRoom {
            layer: drawings.layers[0]
        }
    );
    assert_eq!(drawings.font, original);
}

#[test]
fn rounding_the_same_corner_in_the_other_master_makes_the_masters_match_again() {
    let mut drawings = two_masters();
    drawings.round_edited(0, 10.0, "first").unwrap();
    assert!(matches!(
        refusal_of(drawings.round(20.0, "every")),
        CornerRefusal::Unmatched { .. }
    ));

    drawings.round_edited(1, 20.0, "second").unwrap();

    assert_eq!(drawings.point_counts(), [7, 7]);
    drawings.round(5.0, "every").unwrap();
    assert_radii(&drawings.radii(), &[5.0, 10.0]);
}

#[test]
fn an_every_drawing_commit_refuses_when_one_layer_edits_stopped_the_drawings_lining_up() {
    let mut drawings = two_masters();
    drawings.round_edited(1, 20.0, "elsewhere").unwrap();
    let after_the_other_edit = drawings.font.clone();

    let refusal = refusal_of(drawings.round_from(0, 10.0, "commit"));

    assert!(matches!(refusal, CornerRefusal::Unmatched { .. }));
    assert_eq!(drawings.font, after_the_other_edit);
    assert_eq!(drawings.point_counts(), [4, 7]);
}

#[test]
fn corner_targets_name_every_drawing_with_its_counterpart_point() {
    let mut drawings = two_masters();
    let brace = drawings.add_intermediate("c", &scaled(1.5));

    let targets = drawings
        .font
        .corner_targets(drawings.layers[0], &id("a1"))
        .unwrap();

    let named = |layer_id| {
        targets
            .iter()
            .find(|target| target.layer_id == layer_id)
            .cloned()
    };
    assert_eq!(targets.len(), 3);
    assert_eq!(targets[0].layer_id, drawings.layers[0]);
    assert_eq!(named(drawings.layers[1]).unwrap().point_id, id("b1"));
    assert_eq!(named(brace).unwrap().point_id, id("c1"));
}

#[test]
fn a_glyph_the_font_has_one_drawing_of_rounds_as_before() {
    let mut drawings = Drawings::new(&[&SQUARE]);

    drawings.round(10.0, "first").unwrap();

    assert_radii(&drawings.radii(), &[10.0]);
}

#[test]
fn materialized_masters_round_together() {
    let mut drawings = Drawings::new(&[&SQUARE]);
    let source_id = SourceId::new();
    drawings
        .font
        .apply_intents(&FontIntentSet::from(CreateSource {
            source_id,
            name: "Bold".to_string(),
            location: DesignLocation::from([(drawings.axis, 700.0)]),
        }))
        .unwrap();
    let bold = LayerId::new();
    let values = drawings
        .font
        .layer(drawings.layers[0])
        .unwrap()
        .interpolation_values();
    drawings
        .font
        .apply_intents(&FontIntentSet::from(MaterializeGlyphLayer {
            layer_id: bold,
            glyph_id: drawings.glyph_id,
            source_id,
            from_layer_id: drawings.layers[0],
            values,
        }))
        .unwrap();

    let targets = drawings
        .font
        .corner_targets(drawings.layers[0], &id("a1"))
        .unwrap();

    assert_eq!(targets.len(), 2);
}

/// A square outline of `count` points, collinear along its sides, starting one
/// point before its bottom-right corner so that the corner is point 1.
fn square_outline(count: usize, side: f64) -> Vec<(f64, f64)> {
    let half = side / 2.0;
    let corners = [(-half, -half), (half, -half), (half, half), (-half, half)];
    let per_side = count / 4;
    let outline: Vec<(f64, f64)> = (0..count)
        .map(|index| {
            let (from, to) = (
                corners[index / per_side % 4],
                corners[(index / per_side + 1) % 4],
            );
            let along = (index % per_side) as f64 / per_side as f64;
            (
                from.0 + (to.0 - from.0) * along,
                from.1 + (to.1 - from.1) * along,
            )
        })
        .collect();
    (0..count)
        .map(|index| outline[(index + per_side - 1) % count])
        .collect()
}

/// Prints how long one preview frame of a dot drag takes on glyphs drawn in 1, 2 and 4
/// masters of 2000 points each: the font-level intent as the window's engine applies it,
/// on a copy of the font the gesture began with.
///
/// Timing varies by machine, so this is run by hand:
/// `cargo test -p shift-font --release corner_drag_frame_time -- --ignored --nocapture`.
#[test]
#[ignore = "timing report, run by hand"]
fn corner_drag_frame_time_on_glyphs_of_several_masters() {
    const FRAMES: usize = 200;
    for masters in [1_usize, 2, 4] {
        let outlines: Vec<Vec<(f64, f64)>> = (0..masters)
            .map(|index| square_outline(2_000, 5_000.0 + 50.0 * index as f64))
            .collect();
        let refs: Vec<&[(f64, f64)]> = outlines.iter().map(Vec::as_slice).collect();
        let drawings = Drawings::new(&refs);
        let ids: Vec<LayerCornerIds> = drawings
            .layers
            .iter()
            .map(|&layer_id| LayerCornerIds {
                layer_id,
                ids: CornerIds {
                    control_in: id(&format!("{layer_id}-in")),
                    control_out: id(&format!("{layer_id}-out")),
                    end: id(&format!("{layer_id}-end")),
                },
            })
            .collect();

        let verified = drawings
            .font
            .corner_targets(drawings.layers[0], &id("a1"))
            .unwrap();
        for (label, verified) in [
            ("checked each frame", Vec::new()),
            ("checked once", verified),
        ] {
            let mut times: Vec<std::time::Duration> = (0..FRAMES)
                .map(|frame| {
                    let intent = SetCornerRadius {
                        layer_id: drawings.layers[0],
                        point_id: id("a1"),
                        radius: 0.1 * (frame % 50 + 1) as f64,
                        ids: ids.clone(),
                        scope: every_drawing(verified.clone()),
                    };
                    let mut font = drawings.font.clone();
                    let before = std::time::Instant::now();
                    font.apply_intents(&FontIntentSet::from(intent)).unwrap();
                    before.elapsed()
                })
                .collect();
            times.sort();
            println!(
                "SetCornerRadius on {masters} master(s) of 2000 points, {label}: median {:?}, slowest {:?}",
                times[FRAMES / 2],
                times[FRAMES - 1],
            );
        }
    }
}
