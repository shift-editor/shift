use super::*;
use crate::{
    Axis, ContourId, CreateSource, DesignLocation, Font, FontIntentSet, Glyph, GlyphId, LayerId,
    MaterializeGlyphLayer, SetCornerRadius, SourceId,
};

const TOLERANCE: f64 = 1e-9;

fn id(raw: &str) -> PointId {
    PointId::from_raw(raw)
}

fn ids() -> CornerIds {
    CornerIds {
        control_in: id("new-in"),
        control_out: id("new-out"),
        end: id("new-end"),
    }
}

/// A closed contour of on-curve points `p0`, `p1`, … at `corners`.
fn polygon(corners: &[(f64, f64)]) -> Contour {
    let mut contour = Contour::with_id(ContourId::from_raw("c"));
    for (index, &(x, y)) in corners.iter().enumerate() {
        let point_id = id(&format!("p{index}"));
        contour.push_point(Point::new(point_id, x, y, PointType::OnCurve, false));
    }
    contour.close();
    contour
}

fn square() -> Contour {
    polygon(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)])
}

fn layer_of(contour: Contour) -> GlyphLayer {
    let mut layer = GlyphLayer::with_width(LayerId::from_raw("l"), SourceId::from_raw("s"), 500.0);
    layer.add_contour(contour);
    layer
}

fn contour_of(layer: &GlyphLayer) -> &Contour {
    layer.contours_iter().next().unwrap()
}

fn round(layer: &mut GlyphLayer, point: &str, radius: f64) -> CoreResult<()> {
    layer.set_corner_radius(&id(point), radius, &ids())
}

fn corner(layer: &GlyphLayer, point: &str) -> Corner {
    layer.corner_of(&id(point)).unwrap()
}

fn geometry(corner: Corner) -> CornerGeometry {
    match corner {
        Corner::Sharp { geometry } | Corner::Round { geometry } => geometry,
        Corner::Unsupported => panic!("expected a supported corner"),
    }
}

fn position(layer: &GlyphLayer, point: &str) -> KurboPoint {
    contour_of(layer).get_point(&id(point)).unwrap().position()
}

fn assert_near(actual: KurboPoint, x: f64, y: f64) {
    assert!(
        (actual.x - x).abs() < 1e-6 && (actual.y - y).abs() < 1e-6,
        "expected ({x}, {y}), got ({}, {})",
        actual.x,
        actual.y
    );
}

#[test]
fn sharp_right_angle_reports_its_vertex_bisector_and_limit() {
    let layer = layer_of(square());

    let Corner::Sharp { geometry } = corner(&layer, "p1") else {
        panic!("a square's corner is sharp");
    };

    assert_eq!(geometry.radius, 0.0);
    assert!((geometry.vertex_x - 100.0).abs() < TOLERANCE && geometry.vertex_y.abs() < TOLERANCE);
    assert!((geometry.interior_angle - PI / 2.0).abs() < TOLERANCE);
    let diagonal = std::f64::consts::FRAC_1_SQRT_2;
    assert!((geometry.bisector_x + diagonal).abs() < TOLERANCE);
    assert!((geometry.bisector_y - diagonal).abs() < TOLERANCE);
    assert!((geometry.max_radius - 100.0 * MAX_SETBACK_SHARE).abs() < TOLERANCE);
}

#[test]
fn rounding_a_right_angle_places_the_arc_by_the_adr_math() {
    let mut layer = layer_of(square());

    round(&mut layer, "p1", 10.0).unwrap();

    let handle = (4.0 * 10.0 / 3.0) * libm::tan(PI / 8.0);
    assert_near(position(&layer, "p1"), 90.0, 0.0);
    assert_near(position(&layer, "new-in"), 90.0 + handle, 0.0);
    assert_near(position(&layer, "new-out"), 100.0, 10.0 - handle);
    assert_near(position(&layer, "new-end"), 100.0, 10.0);
    assert_eq!(contour_of(&layer).len(), 7);
}

#[test]
fn rounded_corner_is_recognised_from_either_end_with_its_radius() {
    let mut layer = layer_of(square());
    round(&mut layer, "p1", 10.0).unwrap();

    for end in ["p1", "new-end"] {
        let Corner::Round { geometry } = corner(&layer, end) else {
            panic!("{end} ends a fillet");
        };
        assert!((geometry.radius - 10.0).abs() < 1e-6);
        assert!((geometry.vertex_x - 100.0).abs() < 1e-6 && geometry.vertex_y.abs() < 1e-6);
    }
    assert_eq!(corner(&layer, "new-in"), Corner::Unsupported);
}

#[test]
fn fillet_resizes_in_place_without_new_points() {
    let mut layer = layer_of(square());
    round(&mut layer, "p1", 10.0).unwrap();

    layer
        .set_corner_radius(
            &id("new-end"),
            30.0,
            &CornerIds {
                control_in: id("other-a"),
                control_out: id("other-b"),
                end: id("other-c"),
            },
        )
        .unwrap();

    assert_eq!(contour_of(&layer).len(), 7);
    assert_near(position(&layer, "p1"), 70.0, 0.0);
    assert_near(position(&layer, "new-end"), 100.0, 30.0);
    let Corner::Round { geometry } = corner(&layer, "p1") else {
        panic!("still a fillet");
    };
    assert!((geometry.radius - 30.0).abs() < 1e-6);
}

#[test]
fn radius_zero_collapses_the_fillet_to_one_sharp_point() {
    let mut layer = layer_of(square());
    round(&mut layer, "p1", 10.0).unwrap();

    round_with_fresh_ids(&mut layer, "p1", 0.0);

    assert_eq!(contour_of(&layer).len(), 4);
    assert_near(position(&layer, "p1"), 100.0, 0.0);
    assert!(!contour_of(&layer).get_point(&id("p1")).unwrap().is_smooth());
    assert!(matches!(corner(&layer, "p1"), Corner::Sharp { .. }));
}

#[test]
fn sharpening_from_the_second_end_keeps_that_point() {
    let mut layer = layer_of(square());
    round(&mut layer, "p1", 10.0).unwrap();

    round_with_fresh_ids(&mut layer, "new-end", 0.0);

    assert_eq!(contour_of(&layer).len(), 4);
    assert_near(position(&layer, "new-end"), 100.0, 0.0);
    assert!(contour_of(&layer).get_point(&id("p1")).is_none());
}

fn fresh_ids() -> CornerIds {
    CornerIds {
        control_in: id("fresh-in"),
        control_out: id("fresh-out"),
        end: id("fresh-end"),
    }
}

fn round_with_fresh_ids(layer: &mut GlyphLayer, point: &str, radius: f64) {
    layer
        .set_corner_radius(&id(point), radius, &fresh_ids())
        .unwrap();
}

#[test]
fn radius_clamps_to_the_limit() {
    let mut layer = layer_of(square());
    let limit = geometry(corner(&layer, "p1")).max_radius;

    round(&mut layer, "p1", 1_000.0).unwrap();

    let Corner::Round { geometry } = corner(&layer, "p1") else {
        panic!("clamped, not refused");
    };
    assert!((geometry.radius - limit).abs() < 1e-6);
}

#[test]
fn negative_radius_clamps_to_sharp() {
    let mut layer = layer_of(square());

    round(&mut layer, "p1", -5.0).unwrap();

    assert_eq!(contour_of(&layer).len(), 4);
}

#[test]
fn acute_corner_round_trips() {
    // A narrow wedge: the corner at the origin is about 28°.
    let mut layer = layer_of(polygon(&[(0.0, 0.0), (200.0, 0.0), (200.0, 106.0)]));

    round(&mut layer, "p0", 12.0).unwrap();

    let Corner::Round { geometry } = corner(&layer, "p0") else {
        panic!("recognised");
    };
    assert!((geometry.radius - 12.0).abs() < 1e-6);
    assert!(geometry.interior_angle < PI / 4.0);
}

#[test]
fn obtuse_corner_round_trips() {
    let mut layer = layer_of(polygon(&[
        (0.0, 0.0),
        (100.0, 0.0),
        (160.0, 80.0),
        (60.0, 140.0),
    ]));

    round(&mut layer, "p1", 20.0).unwrap();

    let Corner::Round { geometry } = corner(&layer, "p1") else {
        panic!("recognised");
    };
    assert!((geometry.radius - 20.0).abs() < 1e-6);
    assert!(geometry.interior_angle > PI / 2.0);
}

#[test]
fn concave_corner_rounds_into_the_notch() {
    // An L: the corner at (50, 50) is the reflex one.
    let mut layer = layer_of(polygon(&[
        (0.0, 0.0),
        (100.0, 0.0),
        (100.0, 50.0),
        (50.0, 50.0),
        (50.0, 100.0),
        (0.0, 100.0),
    ]));

    round(&mut layer, "p3", 10.0).unwrap();

    assert_near(position(&layer, "p3"), 60.0, 50.0);
    assert_near(position(&layer, "new-end"), 50.0, 60.0);
    let Corner::Round { geometry } = corner(&layer, "p3") else {
        panic!("recognised");
    };
    assert!((geometry.radius - 10.0).abs() < 1e-6);
    assert!((geometry.vertex_x - 50.0).abs() < 1e-6 && (geometry.vertex_y - 50.0).abs() < 1e-6);
}

#[test]
fn corner_at_the_wrapping_end_of_a_closed_contour_rounds() {
    let mut layer = layer_of(square());

    round(&mut layer, "p3", 10.0).unwrap();

    assert_eq!(contour_of(&layer).len(), 7);
    assert!(matches!(corner(&layer, "p3"), Corner::Round { .. }));
    assert!(matches!(corner(&layer, "p0"), Corner::Sharp { .. }));
}

#[test]
fn asymmetric_rounding_is_unsupported() {
    let mut layer = layer_of(square());
    round(&mut layer, "p1", 10.0).unwrap();

    layer
        .require_contour_mut(&ContourId::from_raw("c"))
        .unwrap()
        .get_point_mut(&id("new-end"))
        .unwrap()
        .set_position(100.0, 14.0);

    assert_eq!(corner(&layer, "p1"), Corner::Unsupported);
    assert_eq!(corner(&layer, "new-end"), Corner::Unsupported);
}

#[test]
fn hand_edited_handle_is_unsupported_and_refuses_to_reshape() {
    let mut layer = layer_of(square());
    round(&mut layer, "p1", 10.0).unwrap();
    layer
        .require_contour_mut(&ContourId::from_raw("c"))
        .unwrap()
        .get_point_mut(&id("new-in"))
        .unwrap()
        .set_position(97.0, 3.0);
    let before = contour_of(&layer).clone();

    let fresh = CornerIds {
        control_in: id("fresh-in"),
        control_out: id("fresh-out"),
        end: id("fresh-end"),
    };
    let result = layer.set_corner_radius(&id("p1"), 20.0, &fresh);

    assert!(matches!(
        result,
        Err(CoreError::ContourEdit(ContourEditError::UnsupportedCorner(
            _
        )))
    ));
    assert_eq!(contour_of(&layer), &before);
}

#[test]
fn near_parallel_edges_are_unsupported() {
    // Almost straight through (100, 0): a turn of about 0.03°.
    let layer = layer_of(polygon(&[
        (0.0, 0.0),
        (100.0, 0.0),
        (200.0, 0.05),
        (100.0, 80.0),
    ]));

    assert_eq!(corner(&layer, "p1"), Corner::Unsupported);
}

#[test]
fn reversing_edges_are_unsupported() {
    let layer = layer_of(polygon(&[
        (0.0, 0.0),
        (100.0, 0.0),
        (0.0, 0.0),
        (0.0, 80.0),
    ]));

    assert_eq!(corner(&layer, "p1"), Corner::Unsupported);
}

#[test]
fn zero_length_edges_are_unsupported() {
    let layer = layer_of(polygon(&[
        (0.0, 0.0),
        (100.0, 0.0),
        (100.0, 0.0),
        (100.0, 100.0),
    ]));

    assert_eq!(corner(&layer, "p1"), Corner::Unsupported);
    assert_eq!(corner(&layer, "p2"), Corner::Unsupported);
}

#[test]
fn open_contour_ends_and_curve_neighbours_are_unsupported() {
    let mut open = Contour::with_id(ContourId::from_raw("c"));
    open.push_point(Point::new(id("p0"), 0.0, 0.0, PointType::OnCurve, false));
    open.push_point(Point::new(id("p1"), 100.0, 0.0, PointType::OnCurve, false));
    open.push_point(Point::new(
        id("p2"),
        100.0,
        100.0,
        PointType::OnCurve,
        false,
    ));
    let layer = layer_of(open);

    assert_eq!(corner(&layer, "p0"), Corner::Unsupported);
    assert!(matches!(corner(&layer, "p1"), Corner::Sharp { .. }));
    assert_eq!(corner(&layer, "p2"), Corner::Unsupported);

    let mut curved = Contour::with_id(ContourId::from_raw("c"));
    for (name, x, y, kind) in [
        ("p0", 0.0, 0.0, PointType::OnCurve),
        ("p1", 100.0, 0.0, PointType::OnCurve),
        ("h1", 120.0, 30.0, PointType::OffCurve),
        ("h2", 120.0, 70.0, PointType::OffCurve),
        ("p2", 100.0, 100.0, PointType::OnCurve),
    ] {
        curved.push_point(Point::new(id(name), x, y, kind, false));
    }
    curved.close();

    assert_eq!(corner(&layer_of(curved), "p1"), Corner::Unsupported);
}

#[test]
fn reusing_a_point_id_is_refused_without_changing_the_layer() {
    let mut layer = layer_of(square());
    let before = contour_of(&layer).clone();
    let clashing = CornerIds {
        control_in: id("p0"),
        control_out: id("b"),
        end: id("c"),
    };

    let result = layer.set_corner_radius(&id("p1"), 10.0, &clashing);

    assert!(matches!(result, Err(CoreError::DuplicatePointId(_))));
    assert_eq!(contour_of(&layer), &before);
}

#[test]
fn a_non_finite_radius_is_refused() {
    let mut layer = layer_of(square());

    let result = round(&mut layer, "p1", f64::NAN);

    assert!(matches!(
        result,
        Err(CoreError::ContourEdit(ContourEditError::NonFiniteRadius(_)))
    ));
}

fn open_polyline(corners: &[(f64, f64)]) -> Contour {
    let mut contour = Contour::with_id(ContourId::from_raw("c"));
    for (index, &(x, y)) in corners.iter().enumerate() {
        let point_id = id(&format!("p{index}"));
        contour.push_point(Point::new(point_id, x, y, PointType::OnCurve, false));
    }
    contour
}

#[test]
fn a_radius_below_the_smallest_setback_leaves_the_corner_sharp() {
    let mut layer = layer_of(square());
    let before = layer.clone();

    round(&mut layer, "p1", 1e-8).unwrap();

    assert_eq!(layer, before);
    assert!(matches!(corner(&layer, "p1"), Corner::Sharp { .. }));
}

#[test]
fn the_smallest_admissible_radius_round_trips_and_sharpens() {
    let mut layer = layer_of(square());

    round(&mut layer, "p1", MIN_SETBACK).unwrap();

    let Corner::Round { geometry } = corner(&layer, "p1") else {
        panic!("a fillet at the smallest setback is recognised");
    };
    assert!((geometry.radius - MIN_SETBACK).abs() < 1e-9);
    assert_eq!(contour_of(&layer).len(), 7);

    round_with_fresh_ids(&mut layer, "p1", 0.0);

    assert_eq!(contour_of(&layer).len(), 4);
    assert!(matches!(corner(&layer, "p1"), Corner::Sharp { .. }));
    assert_near(position(&layer, "p1"), 100.0, 0.0);
}

#[test]
fn shrinking_a_fillet_under_the_smallest_setback_sharpens_it() {
    let mut layer = layer_of(square());
    round(&mut layer, "p1", 10.0).unwrap();

    round_with_fresh_ids(&mut layer, "p1", 1e-8);

    assert_eq!(contour_of(&layer).len(), 4);
    assert_near(position(&layer, "p1"), 100.0, 0.0);
}

#[test]
fn edges_too_short_for_a_fillet_report_no_room_and_stay_sharp() {
    let mut layer = layer_of(polygon(&[
        (0.0, 0.0),
        (1e-3, 0.0),
        (1e-3, 1e-3),
        (0.0, 1e-3),
    ]));
    assert_eq!(geometry(corner(&layer, "p1")).max_radius, 0.0);

    round(&mut layer, "p1", 1.0).unwrap();

    assert_eq!(contour_of(&layer).len(), 4);
    assert!(matches!(corner(&layer, "p1"), Corner::Sharp { .. }));
}

#[test]
fn a_reversed_tiny_handle_is_unsupported() {
    let mut layer = layer_of(square());
    round(&mut layer, "p1", MIN_SETBACK).unwrap();
    let first_end = position(&layer, "p1");
    let handle = position(&layer, "new-in");
    let reversed = first_end + (first_end - handle);
    layer
        .contours_iter_mut()
        .next()
        .unwrap()
        .get_point_at_mut(2)
        .unwrap()
        .set_position(reversed.x, reversed.y);

    assert_eq!(corner(&layer, "p1"), Corner::Unsupported);
    assert!(matches!(
        layer.set_corner_radius(&id("p1"), 0.0, &fresh_ids()),
        Err(CoreError::ContourEdit(ContourEditError::UnsupportedCorner(
            _
        )))
    ));
}

#[test]
fn an_open_contour_interior_corner_rounds_then_sharpens() {
    let mut layer = layer_of(open_polyline(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)]));

    round(&mut layer, "p1", 20.0).unwrap();

    assert_eq!(contour_of(&layer).len(), 6);
    assert!(!contour_of(&layer).is_closed());
    let Corner::Round { geometry } = corner(&layer, "p1") else {
        panic!("the interior corner rounds");
    };
    assert!((geometry.radius - 20.0).abs() < 1e-6);
    assert_eq!(corner(&layer, "p0"), Corner::Unsupported);

    round_with_fresh_ids(&mut layer, "p1", 0.0);

    assert_eq!(contour_of(&layer).len(), 3);
    assert_near(position(&layer, "p1"), 100.0, 0.0);
}

#[test]
fn rounding_on_a_multi_master_glyph_is_refused_and_leaves_every_master_unchanged() {
    let mut font = Font::new();
    let default_source_id = font.default_source_id().unwrap();
    let axis = Axis::weight();
    let axis_id = axis.id();
    font.add_axis(axis).unwrap();
    let glyph_id = GlyphId::new();
    let regular_id = LayerId::new();
    let mut regular = GlyphLayer::with_width(regular_id, default_source_id, 500.0);
    regular.add_contour(square());
    let mut glyph = Glyph::with_id(glyph_id, "A");
    glyph.set_layer(regular);
    font.insert_glyph(glyph).unwrap();
    let bold_source_id = SourceId::new();
    font.apply_intents(&FontIntentSet::from(CreateSource {
        source_id: bold_source_id,
        name: "Bold".to_string(),
        location: DesignLocation::from([(axis_id, 700.0)]),
    }))
    .unwrap();
    let bold_id = LayerId::new();
    font.apply_intents(&FontIntentSet::from(MaterializeGlyphLayer {
        layer_id: bold_id,
        glyph_id,
        source_id: bold_source_id,
        from_layer_id: regular_id,
        values: font.layer(regular_id).unwrap().interpolation_values(),
    }))
    .unwrap();
    let original = font.clone();

    for layer_id in [regular_id, bold_id] {
        let point_id = font
            .layer(layer_id)
            .unwrap()
            .contours_iter()
            .next()
            .unwrap()
            .points()[1]
            .id();
        let result = font.apply_intents(&FontIntentSet::from(SetCornerRadius {
            layer_id,
            point_id,
            radius: 10.0,
            ids: ids(),
        }));

        assert!(matches!(
            result,
            Err(CoreError::ContourEdit(ContourEditError::CornerNeedsOneMaster(id))) if id == glyph_id
        ));
        assert_eq!(font, original);
    }
}

/// Rounds a square of `side` at `origin` to `radius` and checks a radius whose
/// setback reaches [`MIN_SETBACK`] stays a recognised fillet that sharpens back,
/// and a smaller one leaves the corner sharp.
fn assert_boundary_round_trips(origin: f64, side: f64, radius: f64) {
    let mut layer = layer_of(polygon(&[
        (origin, origin),
        (origin + side, origin),
        (origin + side, origin + side),
        (origin, origin + side),
    ]));

    round(&mut layer, "p1", radius).unwrap();

    match radius >= MIN_SETBACK {
        true => assert!(
            matches!(corner(&layer, "p1"), Corner::Round { .. }),
            "radius {radius} on side {side} at {origin} did not stay a recognised fillet"
        ),
        false => assert!(
            matches!(corner(&layer, "p1"), Corner::Sharp { .. }),
            "radius {radius} on side {side} at {origin} did not stay sharp"
        ),
    }
    round_with_fresh_ids(&mut layer, "p1", 0.0);

    assert_eq!(contour_of(&layer).len(), 4);
    assert!(matches!(corner(&layer, "p1"), Corner::Sharp { .. }));
}

#[test]
fn radii_at_the_setback_boundary_stay_recognisable_on_any_square() {
    let above = MIN_SETBACK * (1.0 + f64::EPSILON);
    for radius in [
        MIN_SETBACK,
        above,
        MIN_SETBACK * 1.000001,
        MIN_SETBACK * 0.999999,
    ] {
        for (origin, side) in [
            (0.0, 10.0),
            (12345.678, 10.0),
            (-987.65, 10.0),
            (0.0, 1e4),
            (5e3, 1e4),
        ] {
            assert_boundary_round_trips(origin, side, radius);
        }
    }
}

/// The select tool's radius gesture relies on this: a radius `set_corner_radius`
/// accepts is read back as a fillet, never as a corner it no longer recognises.
#[test]
fn accepted_radii_read_back_as_round_or_sharp_across_angles_and_scales() {
    for degrees in [15.0_f64, 30.0, 60.0, 90.0, 120.0, 150.0, 170.0] {
        let angle = degrees.to_radians();
        for scale in [1.0, 10.0, 1e3, 1e4] {
            for fraction in [0.0, 1e-4, 0.01, 0.1, 0.5, 0.9, 1.0, 2.0] {
                let arm = 100.0 * scale;
                let mut layer = layer_of(polygon(&[
                    (0.0, 0.0),
                    (arm, 0.0),
                    (arm * angle.cos(), arm * angle.sin()),
                ]));
                let limit = geometry(corner(&layer, "p0")).max_radius;
                let radius = limit * fraction;

                round(&mut layer, "p0", radius).unwrap();

                let setback = radius.min(limit) / (angle / 2.0).tan();
                match corner(&layer, "p0") {
                    Corner::Round { geometry } => {
                        assert!(geometry.radius <= limit + 1e-6 * scale);
                        assert!(setback >= MIN_SETBACK * 0.999);
                    }
                    Corner::Sharp { .. } => assert!(
                        setback < MIN_SETBACK * 1.001,
                        "{degrees}° at scale {scale}: radius {radius} (setback {setback}) read back sharp"
                    ),
                    Corner::Unsupported => panic!(
                        "{degrees}° at scale {scale}: radius {radius} left a corner no longer recognised"
                    ),
                }
            }
        }
    }
}

fn rounded_pair(first: f64, second: f64) -> GlyphLayer {
    rounded_pair_of(square(), first, second)
}

/// `contour` with its first two corners rounded to `first` then `second`, ids `a-*` and `b-*`.
fn rounded_pair_of(contour: Contour, first: f64, second: f64) -> GlyphLayer {
    let mut layer = layer_of(contour);
    let first_ids = CornerIds {
        control_in: id("a-in"),
        control_out: id("a-out"),
        end: id("a-end"),
    };
    let second_ids = CornerIds {
        control_in: id("b-in"),
        control_out: id("b-out"),
        end: id("b-end"),
    };
    layer
        .set_corner_radius(&id("p0"), first, &first_ids)
        .unwrap();
    layer
        .set_corner_radius(&id("p1"), second, &second_ids)
        .unwrap();
    layer
}

/// The bottom edge's straight span: from the first fillet's far end to the second's near end.
fn straight_span(layer: &GlyphLayer) -> f64 {
    let first_far = position(layer, "a-end");
    let second_near = position(layer, "p1");
    second_near.x - first_far.x
}

#[test]
fn adjacent_fillets_never_overlap_on_their_shared_edge() {
    let layer = rounded_pair(1_000.0, 1_000.0);

    assert!(straight_span(&layer) > 0.0, "{}", straight_span(&layer));
    assert!(matches!(corner(&layer, "p0"), Corner::Round { .. }));
    assert!(matches!(corner(&layer, "p1"), Corner::Round { .. }));
}

#[test]
fn growing_a_fillet_stops_at_its_neighbour() {
    let layer = rounded_pair(60.0, 1_000.0);

    let limit = geometry(corner(&layer, "p1")).radius;

    assert!((limit - 40.0 * MAX_SETBACK_SHARE).abs() < 1e-6, "{limit}");
    assert!(straight_span(&layer) > 0.0);
}

#[test]
fn sharpening_a_fillet_frees_its_neighbours_budget() {
    let mut layer = rounded_pair(60.0, 0.0);
    let before = geometry(corner(&layer, "p1")).max_radius;

    round(&mut layer, "p0", 0.0).unwrap();
    let after = geometry(corner(&layer, "p1")).max_radius;

    assert!(after > before);
    assert!((after - 100.0 * MAX_SETBACK_SHARE).abs() < 1e-6, "{after}");
}

/// The setback of the fillet at `point`: how far its ends sit from the vertex.
fn setback(layer: &GlyphLayer, point: &str) -> f64 {
    let geometry = geometry(corner(layer, point));
    geometry.radius / libm::tan(geometry.interior_angle / 2.0)
}

#[test]
fn enlarging_an_existing_fillet_stops_at_the_other_fillet() {
    let mut layer = rounded_pair(30.0, 30.0);

    round(&mut layer, "p0", 1_000.0).unwrap();

    // The other fillet starts 70 along the edge, so 98% of that is the most this one takes.
    let first = geometry(corner(&layer, "p0"));
    assert!(
        (first.radius - 70.0 * MAX_SETBACK_SHARE).abs() < 1e-6,
        "{}",
        first.radius
    );
    assert!((first.max_radius - first.radius).abs() < 1e-6);
    assert!(straight_span(&layer) > 0.0, "{}", straight_span(&layer));
    assert!((geometry(corner(&layer, "p1")).radius - 30.0).abs() < 1e-6);
}

#[test]
fn sharpening_one_of_two_fillets_lets_the_other_grow_again() {
    let mut layer = rounded_pair(60.0, 1_000.0);
    let stopped = geometry(corner(&layer, "p1"));
    assert!((stopped.radius - 40.0 * MAX_SETBACK_SHARE).abs() < 1e-6);

    round(&mut layer, "p0", 0.0).unwrap();
    round(&mut layer, "p1", 1_000.0).unwrap();

    let freed = geometry(corner(&layer, "p1"));
    assert!(
        (freed.radius - 100.0 * MAX_SETBACK_SHARE).abs() < 1e-6,
        "{}",
        freed.radius
    );
    assert!(freed.radius > stopped.radius);
    assert_eq!(
        corner(&layer, "p0"),
        Corner::Sharp {
            geometry: geometry(corner(&layer, "p0"))
        }
    );
}

#[test]
fn a_distinctly_short_shared_edge_keeps_a_span_between_the_fillets() {
    let short = polygon(&[(0.0, 0.0), (10.0, 0.0), (10.0, 100.0), (0.0, 100.0)]);

    let layer = rounded_pair_of(short, 1_000.0, 1_000.0);

    assert!((setback(&layer, "p0") - 10.0 * MAX_SETBACK_SHARE).abs() < 1e-6);
    let second = setback(&layer, "p1");
    assert!(second >= MIN_SETBACK, "{second}");
    assert!((second - 0.2 * MAX_SETBACK_SHARE).abs() < 1e-6, "{second}");
    assert!(straight_span(&layer) > 0.0, "{}", straight_span(&layer));
    assert!(matches!(corner(&layer, "p1"), Corner::Round { .. }));
}

#[test]
fn fillets_at_unequal_angles_share_their_edge_by_setback() {
    // A trapezoid: a right angle at p0 and an acute one at p1, joined by the 100-long bottom edge.
    let trapezoid = polygon(&[(0.0, 0.0), (100.0, 0.0), (60.0, 80.0), (0.0, 80.0)]);

    let layer = rounded_pair_of(trapezoid, 1_000.0, 1_000.0);

    // The left edge (80) limits p0, which leaves 21.6 of the bottom edge for p1.
    assert!((setback(&layer, "p0") - 80.0 * MAX_SETBACK_SHARE).abs() < 1e-6);
    let leftover = 100.0 - 80.0 * MAX_SETBACK_SHARE;
    assert!((setback(&layer, "p1") - leftover * MAX_SETBACK_SHARE).abs() < 1e-6);
    assert!(geometry(corner(&layer, "p1")).interior_angle < PI / 2.0);
    assert!(straight_span(&layer) > 0.0, "{}", straight_span(&layer));
}

#[test]
fn a_curved_flank_makes_the_neighbouring_fillets_unsupported_and_refuses_edits() {
    let mut layer = rounded_pair(30.0, 30.0);
    // The straight flank between the fillets turns into a curve's end.
    layer
        .contours_iter_mut()
        .next()
        .unwrap()
        .get_point_mut(&id("a-end"))
        .unwrap()
        .set_point_type(PointType::OffCurve);
    let before = contour_of(&layer).clone();

    for point in ["p0", "p1"] {
        assert_eq!(corner(&layer, point), Corner::Unsupported, "{point}");
        let result = round(&mut layer, point, 50.0);
        assert!(
            matches!(
                result,
                Err(CoreError::ContourEdit(ContourEditError::UnsupportedCorner(
                    _
                )))
            ),
            "{point}: {result:?}"
        );
    }
    assert_eq!(contour_of(&layer), &before);
}

/// A closed polygon of `count` corners on a circle of radius `scale`.
fn large_polygon(count: usize, scale: f64) -> Contour {
    let corners: Vec<(f64, f64)> = (0..count)
        .map(|step| {
            let angle = 2.0 * PI * step as f64 / count as f64;
            (scale * libm::cos(angle), scale * libm::sin(angle))
        })
        .collect();
    polygon(&corners)
}

/// Prints how long one preview frame of a dot drag takes on a 2000-point contour.
///
/// A gesture replays each request on the layer it began with, so every frame
/// starts from a fresh copy of it. Timing varies by machine, so this is run by hand:
/// `cargo test -p shift-font --release corner_drag_frame_time -- --ignored --nocapture`.
#[test]
#[ignore = "timing report, run by hand"]
fn corner_drag_frame_time_on_a_large_contour() {
    const FRAMES: u32 = 200;
    let base = layer_of(large_polygon(2_000, 5_000.0));
    let spacing = 2.0 * PI * 5_000.0 / 2_000.0;
    let mut slowest = std::time::Duration::ZERO;
    let mut total = std::time::Duration::ZERO;
    for frame in 0..FRAMES {
        let radius = 0.01 * spacing * f64::from(frame % 50 + 1);
        let mut layer = base.clone();
        let before = std::time::Instant::now();
        round(&mut layer, "p1000", radius).unwrap();
        let took = before.elapsed();
        total += took;
        slowest = slowest.max(took);
    }
    println!(
        "set_corner_radius on 2000 points: mean {:?}, slowest {:?}",
        total / FRAMES,
        slowest
    );
}
