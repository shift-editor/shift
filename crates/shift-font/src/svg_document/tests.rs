//! The fixtures below are handwritten to follow the shape of what the tools
//! export, not copied from the tools.

use std::mem::size_of;

use kurbo::{BezPath, Shape};

use super::style::{ClassStyle, StyleSheet};
use super::*;

const EM: f64 = 1000.0;

fn svg_contours(svg: &str) -> SvgImport {
    contours_from_svg_document(svg, EM).unwrap()
}

fn svg_refusal(svg: &str) -> SvgDocumentError {
    contours_from_svg_document(svg, EM).unwrap_err()
}

/// The tight bounds of `contours` as left, bottom, right, top.
fn artwork_bounds(contours: &[Contour]) -> [f64; 4] {
    let rect = contours
        .iter()
        .map(|contour| BezPath::from(contour).bounding_box())
        .reduce(|left, right| left.union(right))
        .unwrap();
    [rect.x0, rect.y0, rect.x1, rect.y1]
}

fn assert_artwork_bounds(contours: &[Contour], expected: [f64; 4]) {
    let actual = artwork_bounds(contours);
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "bounds {actual:?} differ from {expected:?}"
        );
    }
}

/// The area of a contour of straight segments: positive when it runs
/// counter-clockwise with y up.
fn signed_area(contour: &Contour) -> f64 {
    let points = contour.points();
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a.x() * b.y() - b.x() * a.y())
        .sum::<f64>()
        / 2.0
}

fn point_counts(contours: &[Contour]) -> Vec<usize> {
    contours.iter().map(Contour::len).collect()
}

/// Whether each contour of the import runs counter-clockwise.
fn runs_counter_clockwise(imported: &SvgImport) -> Vec<bool> {
    imported
        .contours
        .iter()
        .map(|contour| signed_area(contour) > 0.0)
        .collect()
}

/// A closed square outline of `count` vertices, `radius` from its centre, as
/// path data.
fn square_ring(count: usize, radius: f64) -> String {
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

/// A document declaring `entities` (name and value pairs) in its DOCTYPE,
/// with `body` inside its `svg`.
fn with_entities(entities: &[(&str, &str)], body: &str) -> String {
    let declared: Vec<String> = entities
        .iter()
        .map(|(name, value)| format!("<!ENTITY {name} {value}>"))
        .collect();
    format!(
        "<?xml version=\"1.0\"?><!DOCTYPE svg [ {} ]><svg>{body}<rect width=\"1\" height=\"1\"/></svg>",
        declared.concat()
    )
}

const HOLE: &str = "M0,0 H100 V100 H0 Z M25,25 H75 V75 H25 Z";

/// A shape, how many points it draws, whether it is closed and its fitted
/// bounds.
const SHAPES: [(&str, usize, bool, [f64; 4]); 7] = [
    (
        r#"<svg><rect x="10" y="20" width="50" height="100"/></svg>"#,
        4,
        true,
        [0.0, 0.0, 500.0, 1000.0],
    ),
    (
        r#"<svg><rect width="100" height="100" rx="20" ry="20"/></svg>"#,
        16,
        true,
        [0.0, 0.0, 1000.0, 1000.0],
    ),
    (
        r#"<svg><circle cx="50" cy="50" r="25"/></svg>"#,
        12,
        true,
        [0.0, 0.0, 1000.0, 1000.0],
    ),
    (
        r#"<svg><ellipse cx="0" cy="0" rx="40" ry="20"/></svg>"#,
        12,
        true,
        [0.0, 0.0, 1000.0, 500.0],
    ),
    (
        r#"<svg><line x1="0" y1="5" x2="30" y2="5"/></svg>"#,
        2,
        false,
        [0.0, 0.0, 1000.0, 0.0],
    ),
    (
        r#"<svg><polyline points="0,0 10,0 10,10"/></svg>"#,
        3,
        false,
        [0.0, 0.0, 1000.0, 1000.0],
    ),
    (
        r#"<svg><polygon points="0,0 10,0 10,10"/></svg>"#,
        3,
        true,
        [0.0, 0.0, 1000.0, 1000.0],
    ),
];

#[test]
fn each_shape_comes_in_with_its_points_and_bounds() {
    for (svg, points, closed, bounds) in SHAPES {
        let imported = svg_contours(svg);

        assert_eq!(point_counts(&imported.contours), [points], "{svg}");
        assert_eq!(imported.contours[0].is_closed(), closed, "{svg}");
        assert_artwork_bounds(&imported.contours, bounds);
        assert_eq!(imported.completeness, Completeness::Whole, "{svg}");
    }
}

/// What Illustrator writes: entities, a `switch` and an `foreignObject`.
const ILLUSTRATOR: &str = r##"<?xml version="1.0" encoding="utf-8"?>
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
</svg>"##;

/// Shapes in containers that draw nothing, and one that draws.
const NON_DRAWING_CONTAINERS: &str = r#"<svg>
  <defs><rect width="999" height="999"/></defs>
  <symbol id="s"><rect width="999" height="999"/></symbol>
  <clipPath id="c"><rect width="999" height="999"/></clipPath>
  <mask id="m"><rect width="999" height="999"/></mask>
  <pattern id="p"><rect width="999" height="999"/></pattern>
  <marker id="k"><rect width="999" height="999"/></marker>
  <rect width="10" height="10"/>
</svg>"#;

/// A shape beside the content the importer leaves out.
const SKIPPED_CONTENT: &str = r##"<svg>
  <rect width="10" height="10"/>
  <use href="#a"/>
  <text>Hi</text>
  <image href="x.png"/>
</svg>"##;

#[test]
fn a_document_draws_its_shapes_and_reports_what_it_leaves_out() {
    let cases = [
        (ILLUSTRATOR, Completeness::Partial),
        (NON_DRAWING_CONTAINERS, Completeness::Whole),
        (SKIPPED_CONTENT, Completeness::Partial),
    ];

    for (svg, completeness) in cases {
        let imported = svg_contours(svg);

        assert_eq!(point_counts(&imported.contours), [4], "{svg}");
        assert_eq!(imported.completeness, completeness, "{svg}");
    }
}

#[test]
fn large_ordinary_documents_still_import() {
    let entities: Vec<String> = (0..10)
        .map(|i| format!(r#"<!ENTITY ns_{i} "http://ns.adobe.com/Extensibility/{i}.0/">"#))
        .collect();
    let text = "Tom &amp; &#65; &#x42; Jerry ".repeat(5_000);
    let classes: Vec<String> = (0..5_000).map(|i| format!(".c{i},")).collect();
    let declarations = "fill-rule:evenodd;".repeat(5_000);
    let documents = [
        format!(
            r#"<?xml version="1.0"?><!DOCTYPE svg [ {} ]><svg xmlns:x="&ns_0;"><desc>{text}</desc><rect width="1" height="1"/></svg>"#,
            entities.concat()
        ),
        format!(
            r#"<svg><style>{}.last {{ {declarations} }}</style><rect class="c1" width="1" height="1"/></svg>"#,
            classes.concat()
        ),
    ];

    for svg in &documents {
        assert_eq!(point_counts(&svg_contours(svg).contours), [4], "{svg:.80}");
    }
}

#[test]
fn clipping_is_ignored_and_hidden_artwork_is_not_drawn() {
    let cases = [
        // The clip's own rect is not artwork; the artwork past the frame is.
        (
            r##"<svg width="40" height="40" viewBox="0 0 40 40" fill="none" xmlns="http://www.w3.org/2000/svg">
              <g clip-path="url(#clip0_1_2)">
                <path fill-rule="evenodd" clip-rule="evenodd" d="M0 0H40V40H0V0ZM10 10V30H30V10H10Z" fill="#D9D9D9"/>
                <path d="M50 20L60 20" stroke="black"/>
              </g>
              <defs>
                <clipPath id="clip0_1_2"><rect width="40" height="40" fill="white"/></clipPath>
              </defs>
            </svg>"##,
            vec![4, 4, 2],
            [0.0, 0.0, 1000.0, 666.666_666_666_666_7],
        ),
        (
            r#"<svg>
              <rect display="none" width="999" height="999"/>
              <rect style="fill:red; display : none" width="999" height="999"/>
              <g display="none"><rect width="999" height="999"/></g>
              <rect width="10" height="10"/>
            </svg>"#,
            vec![4],
            [0.0, 0.0, 1000.0, 1000.0],
        ),
    ];

    for (svg, counts, bounds) in cases {
        let imported = svg_contours(svg);

        assert_eq!(point_counts(&imported.contours), counts, "{svg}");
        assert_artwork_bounds(&imported.contours, bounds);
    }
}

#[test]
fn class_rules_in_cdata_with_several_classes_and_inheritance_apply() {
    let cases = [
        format!(
            r#"<svg><style type="text/css"><![CDATA[ .a{{fill:red}} .b{{fill-rule:evenodd}} ]]></style>
              <path class="a b" d="{HOLE}"/></svg>"#
        ),
        format!(
            r#"<svg><style>.g{{fill-rule:evenodd}} .gone{{display:none}}</style>
              <g class="g"><path d="{HOLE}"/></g>
              <g class="gone"><rect x="9000" width="10" height="10"/></g></svg>"#
        ),
    ];

    for svg in &cases {
        assert_eq!(
            runs_counter_clockwise(&svg_contours(svg)),
            [true, false],
            "{svg}"
        );
    }
}

#[test]
fn a_rect_with_only_rx_rounds_both_radii_alike() {
    let rx_only = svg_contours(r#"<svg><rect width="100" height="100" rx="20"/></svg>"#);
    let both = svg_contours(r#"<svg><rect width="100" height="100" rx="20" ry="20"/></svg>"#);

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
fn y_is_flipped_so_the_top_of_the_artwork_is_the_highest_point() {
    // A triangle pointing up on screen: its apex has the smallest y.
    let imported = svg_contours(r#"<svg><path d="M5,0 L10,10 L0,10 Z"/></svg>"#);
    let points: Vec<(f64, f64)> = imported.contours[0]
        .points()
        .iter()
        .map(|point| (point.x(), point.y()))
        .collect();

    assert_eq!(points, [(0.0, 0.0), (1000.0, 0.0), (500.0, 1000.0)]);
}

#[test]
fn the_fit_depends_on_the_tight_bounds_alone() {
    let cases = [
        (r#"<rect width="2" height="1"/>"#, 500.0),
        (r#"<rect width="40000" height="20000"/>"#, 500.0),
        (r#"<rect x="4" y="4" width="2" height="1"/>"#, 500.0),
        (r#"<rect width="1in" height="48px"/>"#, 500.0),
        // The curve peaks at 75, a quarter below its control points.
        (r#"<path d="M0,0 C0,100 100,100 100,0"/>"#, 750.0),
    ];

    for (shape, top) in cases {
        let svg = format!(r#"<svg width="24" height="24" viewBox="0 0 24 24">{shape}</svg>"#);

        assert_artwork_bounds(&svg_contours(&svg).contours, [0.0, 0.0, 1000.0, top]);
    }
}

#[test]
fn nested_transforms_accumulate_outermost_first() {
    let imported = svg_contours(
        r#"<svg>
          <g transform="translate(100 0)">
            <g transform="scale(2)"><rect width="10" height="10"/></g>
            <rect x="300" width="10" height="10"/>
          </g>
        </svg>"#,
    );

    // The first rect spans x 100..120 and the second 400..410.
    assert_artwork_bounds(
        &imported.contours,
        [0.0, 0.0, 1000.0, 1000.0 / 310.0 * 20.0],
    );
    let right = imported.contours[0]
        .points()
        .iter()
        .map(crate::Point::x)
        .fold(f64::MIN, f64::max);
    assert!((right - 20.0 / 310.0 * 1000.0).abs() < 1e-6);
}

#[test]
fn a_rotated_shape_is_bounded_by_its_tight_extent() {
    let imported =
        svg_contours(r#"<svg><rect width="10" height="10" transform="rotate(45)"/></svg>"#);

    // A square turned 45 degrees is as wide as it is tall.
    let [left, bottom, right, top] = artwork_bounds(&imported.contours);
    assert!((right - left - 1000.0).abs() < 1e-6);
    assert!((top - bottom - 1000.0).abs() < 1e-6);
}

#[test]
fn every_shape_of_a_document_comes_in_in_order() {
    let imported = svg_contours(
        r#"<svg>
          <path d="M0,0 L10,0 L10,10 Z"/>
          <g><rect x="20" width="10" height="10"/></g>
          <circle cx="50" cy="5" r="5"/>
        </svg>"#,
    );

    assert_eq!(point_counts(&imported.contours), [3, 4, 12]);
}

#[test]
fn an_illustrator_id_is_not_path_data() {
    let imported = svg_contours(
        r#"<?xml version="1.0" encoding="utf-8"?>
        <svg version="1.1" id="Layer_1" xmlns="http://www.w3.org/2000/svg"
             xmlns:xlink="http://www.w3.org/1999/xlink" x="0px" y="0px"
             viewBox="0 0 100 100" style="enable-background:new 0 0 100 100;" xml:space="preserve">
          <style type="text/css">.st0{fill:#FF0000;}</style>
          <path class="st0" d="M10,10 L90,10 L90,90 Z"/>
        </svg>"#,
    );

    assert_eq!(point_counts(&imported.contours), [3]);
}

#[test]
fn entity_expansion_is_bounded_whatever_hides_the_declaration_or_the_references() {
    let big = "a".repeat(100_000);
    let refs = "&big;".repeat(200);
    let document = |subset: &str| {
        format!(
            "<?xml version=\"1.0\"?><!DOCTYPE svg [ {subset} ]><svg><desc>{refs}</desc><rect width=\"1\" height=\"1\"/></svg>"
        )
    };
    let cases = [
        // One large entity referenced many times.
        document(&format!("<!ENTITY big \"{big}\">")),
        // A commented-out declaration does not stand in for the real one.
        document(&format!(
            "<!ENTITY note \"a > b\"> <!-- <!ENTITY big \"x\"> --> <!ENTITY big \"{big}\">"
        )),
        // An open quote inside a comment does not swallow the declaration.
        document(&format!(
            "<!-- <!ENTITY decoy \" --> <!ENTITY big \"{big}\">"
        )),
    ];

    for svg in &cases {
        assert!(
            matches!(svg_refusal(svg), SvgDocumentError::TooLarge),
            "{svg:.200}"
        );
    }
}

#[test]
fn a_doctype_that_cannot_be_read_is_refused_in_linear_time() {
    let repeated = format!(
        "<?xml version=\"1.0\"?><!DOCTYPE svg [ {} ]><svg><rect width=\"1\" height=\"1\"/></svg>",
        "<!ENTITY a ".repeat(100_000),
    );
    let unterminated = "<?xml version=\"1.0\"?><!DOCTYPE svg [ <!ENTITY a \"unterminated> ]><svg><rect width=\"1\" height=\"1\"/></svg>";

    for svg in [repeated.as_str(), unterminated] {
        assert!(
            matches!(svg_refusal(svg), SvgDocumentError::Doctype),
            "{svg:.100}"
        );
    }
}

/// A 10,000-character entity, and one that repeats it ten times.
fn large_entity_chain() -> String {
    let big = "a".repeat(10_000);
    format!("<!ENTITY a \"{big}\"> <!ENTITY b \"{}\">", "&a;".repeat(10))
}

/// Eleven entities, each repeating the one before it ten times.
fn entity_bomb_of_eleven_levels() -> String {
    let names: Vec<char> = ('a'..='k').collect();
    let declare = |position: usize, name: &char| match position.checked_sub(1) {
        Some(below) => {
            let repeated = names
                .get(below)
                .map_or(String::new(), |c| format!("&{c};").repeat(10));
            format!("<!ENTITY {name} \"{repeated}\"> ")
        }
        None => format!("<!ENTITY {name} \"aaaaaaaaaa\"> "),
    };
    names
        .iter()
        .enumerate()
        .map(|(i, name)| declare(i, name))
        .collect()
}

#[test]
fn an_entity_value_that_could_change_the_markup_is_a_typed_error() {
    let nested = r#"<!ENTITY a "x"> <!ENTITY b "&a;&a;">"#;
    let bomb = format!(
        "<!ENTITY a \"aaaaaaaaaa\"> <!ENTITY b \"{}\"> <!ENTITY c \"{}\">",
        "&a;".repeat(10),
        "&b;".repeat(10)
    );
    let cases = [
        (nested.to_owned(), "<desc>&b;</desc>"),
        (bomb, "<desc>&c;</desc>"),
        (
            large_entity_chain(),
            "<desc>&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;</desc>",
        ),
        (entity_bomb_of_eleven_levels(), "<desc>&k;</desc>"),
        (
            r#"<!ENTITY q '"'>"#.to_owned(),
            r#"<rect id="&q;" width="1" height="1"/>"#,
        ),
        (
            r#"<!ENTITY q "'">"#.to_owned(),
            r#"<rect id='&q;' width="1" height="1"/>"#,
        ),
        (r#"<!ENTITY m "<g>">"#.to_owned(), "<desc>&m;</desc>"),
        (r#"<!ENTITY d "--">"#.to_owned(), "<desc>&d;</desc>"),
    ];

    for (declarations, body) in cases {
        let svg = format!(
            "<?xml version=\"1.0\"?><!DOCTYPE svg [ {declarations} ]><svg>{body}<rect width=\"1\" height=\"1\"/></svg>"
        );

        assert!(
            matches!(svg_refusal(&svg), SvgDocumentError::EntityValue(_)),
            "{declarations}"
        );
    }
}

#[test]
fn references_in_comments_and_cdata_are_text_and_never_substituted() {
    let comment = svg_contours(&with_entities(
        &[("a", "\"--\"")],
        "<!-- &a; --><rect width=\"1\" height=\"1\"/>",
    ));
    let stylesheet = svg_contours(&with_entities(
        &[("h", "\"display:none\"")],
        "<style><![CDATA[ .a{ &h; } ]]></style><rect class=\"a\" x=\"9\" width=\"1\" height=\"1\"/>",
    ));

    assert_eq!(point_counts(&comment.contours), [4, 4]);
    assert_eq!(point_counts(&stylesheet.contours), [4, 4]);
}

#[test]
fn a_doctype_cannot_redefine_the_predefined_entities() {
    let big = "a".repeat(2_000_000);
    let svg = format!(
        "<?xml version=\"1.0\"?><!DOCTYPE svg [ <!ENTITY amp \"{big}\"> ]><svg><desc>{}</desc><rect width=\"1\" height=\"1\"/></svg>",
        "&amp;".repeat(50),
    );

    assert_eq!(point_counts(&svg_contours(&svg).contours), [4]);
}

#[test]
fn an_external_entity_is_never_fetched() {
    let external = r#"<?xml version="1.0"?>
        <!DOCTYPE svg [ <!ENTITY secret SYSTEM "file:///etc/passwd"> ]>
        <svg><desc>&secret;</desc><rect width="1" height="1"/></svg>"#;

    assert!(matches!(svg_refusal(external), SvgDocumentError::Xml(_)));
}

#[test]
fn class_rules_keep_each_declared_value_as_an_enum_and_drop_the_text() {
    let classes: Vec<String> = (0..512).map(|i| format!(".c{i}")).collect();
    let selectors = classes.join(",");
    let long = "x".repeat(20_000);

    let junk: StyleSheet = format!("{selectors}{{display:{long}; fill-rule:{long}}}")
        .parse()
        .unwrap();
    let declared: StyleSheet = format!("{selectors}{{display:none; fill-rule:evenodd}}")
        .parse()
        .unwrap();

    // Values that are not keywords are not kept, and a keyword is one small
    // value per class however many selectors share the rule.
    assert_eq!(junk.classes.len(), 0);
    assert_eq!(declared.classes.len(), 512);
    assert!(size_of::<ClassStyle>() <= 32);
}

#[test]
fn a_style_sheet_that_retains_too_much_is_refused() {
    let rules: Vec<String> = (0..30_000)
        .map(|i| format!(".class{i}{{display:none}}"))
        .collect();
    let svg = format!(
        r#"<svg><style>{}</style><rect width="1" height="1"/></svg>"#,
        rules.concat()
    );

    assert!(matches!(svg_refusal(&svg), SvgDocumentError::TooLarge));
}

#[test]
fn a_shape_with_too_many_vertices_to_compare_is_refused() {
    // The first holds too many vertices; the second too many comparisons.
    for (outer, inner) in [(60_000, 60_000), (45_000, 45_000)] {
        let svg = format!(
            r#"<svg><path fill-rule="evenodd" d="{} {}"/></svg>"#,
            square_ring(outer, 1000.0),
            square_ring(inner, 500.0),
        );

        assert!(matches!(svg_refusal(&svg), SvgDocumentError::TooComplex));
    }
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
    let svg = format!(
        r#"<svg><path fill-rule="evenodd" d="{}"/></svg>"#,
        rings.concat()
    );

    let imported = svg_contours(&svg);

    assert_eq!(imported.contours.len(), 800);
    assert_eq!(
        runs_counter_clockwise(&imported)
            .into_iter()
            .filter(|ccw| *ccw)
            .count(),
        400
    );
}

#[test]
fn even_odd_contours_run_by_nesting_depth_wherever_the_rule_comes_from() {
    let cases = [
        // Both contours are drawn the same way, so only even-odd cuts the hole.
        (format!(r#"<svg><path fill-rule="evenodd" d="{HOLE}"/></svg>"#), vec![true, false]),
        (
            r#"<svg><path style="fill-rule:evenodd" d="M0,0 H100 V100 H0 Z M10,10 H90 V90 H10 Z M40,40 H60 V60 H40 Z"/></svg>"#.to_owned(),
            vec![true, false, true],
        ),
        (format!(r#"<svg><g fill-rule="evenodd"><path d="{HOLE}"/></g></svg>"#), vec![true, false]),
        // Neither sits inside the other: both are outer contours.
        (
            r#"<svg><path fill-rule="evenodd" d="M0,0 H10 V10 H0 Z"/><path fill-rule="evenodd" d="M50,0 H60 V10 H50 Z"/></svg>"#.to_owned(),
            vec![true, true],
        ),
        // A cutout touching the outline is still a cutout.
        (
            r#"<svg><path fill-rule="evenodd" d="M0 0H100V100H0Z M25 25H100V75H25Z"/></svg>"#.to_owned(),
            vec![true, false],
        ),
    ];

    for (svg, expected) in cases {
        assert_eq!(
            runs_counter_clockwise(&svg_contours(&svg)),
            expected,
            "{svg}"
        );
    }
}

#[test]
fn even_odd_contours_that_coincide_cancel_by_parity() {
    let drawn_once_more = r#"<rect x="200" width="10" height="10"/>"#;
    let cases = [
        // Drawn twice, the same way and the other way, with a different start.
        ("M0 0H100V100H0Z M0 0H100V100H0Z", vec![4]),
        (
            "M0 0H100V100H0Z M100 0V100H0V0Z M0 0H100V100H0Z",
            vec![4, 4],
        ),
        // The same outline with its straight edge split into more vertices.
        ("M0 0H100V100H0Z M0 0H50H100V100H0Z", vec![4]),
        ("M0 0H100V100H0Z M0 0H25H50H100V100H0V50Z", vec![4]),
    ];

    for (path, counts) in cases {
        let svg = format!(r#"<svg><path fill-rule="evenodd" d="{path}"/>{drawn_once_more}</svg>"#);

        assert_eq!(point_counts(&svg_contours(&svg).contours), counts, "{path}");
    }
}

#[test]
fn an_outline_drawn_three_times_by_even_odd_survives_once_counter_clockwise() {
    let imported = svg_contours(
        r#"<svg><path fill-rule="evenodd" d="M0 0H100V100H0Z M100 0V100H0V0Z M0 0H100V100H0Z"/></svg>"#,
    );

    assert_eq!(point_counts(&imported.contours), [4]);
    assert_eq!(runs_counter_clockwise(&imported), [true]);
}

/// A point of the drawn path data and whether the SVG fills it.
type Probe = (f64, f64, bool);

/// Whether the nonzero fill covers `(x, y)` of the path data `d`, drawn as
/// the SVG did.
fn drawn_filled(d: &str, x: f64, y: f64) -> bool {
    BezPath::from_svg(d)
        .unwrap()
        .winding(kurbo::Point::new(x, y))
        != 0
}

/// Whether the nonzero fill of the import covers the point that `(x, y)` of
/// `d` is fitted to.
fn imported_filled(d: &str, imported: &SvgImport, x: f64, y: f64) -> bool {
    let drawn = BezPath::from_svg(d).unwrap().bounding_box();
    let scale = EM / drawn.width().max(drawn.height());
    let point = kurbo::Point::new((x - drawn.x0) * scale, (drawn.y1 - y) * scale);
    let mut path = BezPath::new();
    for contour in &imported.contours {
        path.extend(BezPath::from(contour));
    }
    path.winding(point) != 0
}

/// Path data and the points to probe, each with whether the SVG fills it.
const FILL_CASES: [(&str, &[Probe]); 7] = [
    // Crossing contours drawn the other way cancel where they overlap.
    (
        "M0 0H100V100H0Z M50 50V150H150V50Z",
        &[
            (25.0, 25.0, true),
            (75.0, 75.0, false),
            (125.0, 125.0, true),
        ],
    ),
    // The same outline drawn both ways cancels altogether.
    (
        "M0 0H100V100H0Z M0 0V100H100V0Z M200 0H250V50H200Z",
        &[(50.0, 50.0, false), (225.0, 25.0, true)],
    ),
    // Outer contours apart from each other, and a shape beside them.
    (
        "M0 0H100V100H0Z M200 0V50H250V0Z M205 5H245V45H205Z",
        &[
            (50.0, 50.0, true),
            (202.0, 25.0, true),
            (225.0, 25.0, false),
        ],
    ),
    // A hole drawn the other way.
    (
        "M0,0 V100 H100 V0 Z M25,25 H75 V75 H25 Z",
        &[(10.0, 10.0, true), (50.0, 50.0, false)],
    ),
    // A contour inside another and drawn the same way is no hole.
    (
        "M0 0H100V100H0Z M25 25H75V75H25Z",
        &[(10.0, 10.0, true), (50.0, 50.0, true)],
    ),
    // Outer contours that only touch.
    (
        "M0 0H100V100H0Z M100 0V100H200V0Z",
        &[(50.0, 50.0, true), (150.0, 50.0, true)],
    ),
    // A hole in a group that also overlaps a contour drawn the other way.
    (
        "M0 0H100V100H0Z M25 25V75H75V25Z M80 80V180H180V80Z",
        &[
            (10.0, 10.0, true),
            (50.0, 50.0, false),
            (90.0, 90.0, false),
            (150.0, 150.0, true),
        ],
    ),
];

#[test]
fn a_nonzero_shape_fills_what_the_svg_filled() {
    for (d, probes) in FILL_CASES {
        let imported = svg_contours(&format!(r#"<svg><path d="{d}"/></svg>"#));

        for (x, y, filled) in probes {
            assert_eq!(drawn_filled(d, *x, *y), *filled, "drawn: {d} at {x},{y}");
            assert_eq!(
                imported_filled(d, &imported, *x, *y),
                *filled,
                "imported: {d} at {x},{y}"
            );
        }
    }
}

#[test]
fn nonzero_shapes_keep_their_own_holes_and_face_their_outer_contours_one_way() {
    let cases = [
        // Drawn clockwise on screen, which is counter-clockwise once y flips,
        // with the hole drawn the other way round.
        (
            "M0,0 H100 V100 H0 Z M25,25 V75 H75 V25 Z",
            vec![true, false],
        ),
        (
            "M0,0 V100 H100 V0 Z M25,25 H75 V75 H25 Z",
            vec![true, false],
        ),
        // A contour inside another and drawn the same way is no hole.
        ("M0 0H100V100H0Z M25 25H75V75H25Z", vec![true, true]),
        ("M0 0V100H100V0Z M25 25V75H75V25Z", vec![true, true]),
        // Outer contours of one shape run both ways: each keeps what is
        // inside it, and none cancels another.
        ("M0 0H100V100H0Z M200 0V50H250V0Z", vec![true, true]),
        (
            "M0 0H100V100H0Z M25 25V75H75V25Z M200 0V50H250V0Z M205 5H245V45H205Z",
            vec![true, false, true, false],
        ),
        (
            "M0 0H100V100H0Z M25 25H75V75H25Z M200 0V50H250V0Z M205 5V45H245V5Z",
            vec![true, true, true, true],
        ),
    ];

    for (path, expected) in cases {
        let imported = svg_contours(&format!(r#"<svg><path d="{path}"/></svg>"#));

        assert_eq!(runs_counter_clockwise(&imported), expected, "{path}");
    }
}

#[test]
fn overlapping_shapes_never_cancel_whatever_their_rules_or_directions() {
    let cases = [
        (
            r#"<rect width="100" height="100"/><path fill-rule="evenodd" d="M0 0H100V100H0Z"/>"#,
            vec![true, true],
        ),
        (
            r#"<path d="M0 0H100V100H0Z"/><path d="M0 0V100H100V0Z"/>"#,
            vec![true, true],
        ),
        // A shape whose outer contours run both ways, over a rect.
        (
            r#"<path d="M0 0H100V100H0Z M200 0V50H250V0Z"/><rect x="200" width="50" height="50"/>"#,
            vec![true, true, true],
        ),
    ];

    for (svg, expected) in cases {
        let imported = svg_contours(&format!("<svg>{svg}</svg>"));

        assert_eq!(runs_counter_clockwise(&imported), expected, "{svg}");
    }
}

#[test]
fn a_closed_contour_does_not_repeat_its_first_point() {
    let imported = svg_contours(r#"<svg><path d="M0,0 H10 V10 H0 V0 Z"/></svg>"#);

    assert_eq!(point_counts(&imported.contours), [4]);
}

#[test]
fn open_paths_stay_open() {
    let imported = svg_contours(r#"<svg><path d="M0,0 L10,10" stroke="red"/></svg>"#);

    assert!(!imported.contours[0].is_closed());
}

#[test]
fn a_document_of_only_skipped_content_is_unsupported() {
    let error = svg_refusal(r"<svg><text>Hi</text></svg>");

    assert!(matches!(error, SvgDocumentError::OnlyUnsupported));
}

#[test]
fn fragments_without_svg_follow_the_same_rules() {
    let single = svg_contours(r#"<path d="M0,0 L10,0 L10,5 Z"/>"#);
    let siblings =
        svg_contours(r#"<path d="M0,0 L10,0 L10,10 Z"/><rect x="20" width="10" height="10"/>"#);

    assert_artwork_bounds(&single.contours, [0.0, 0.0, 1000.0, 500.0]);
    assert_eq!(point_counts(&siblings.contours), [3, 4]);
    assert_artwork_bounds(
        &siblings.contours,
        [0.0, 0.0, 1000.0, 333.333_333_333_333_3],
    );
}

#[test]
fn nesting_past_the_limit_is_refused_without_overflowing_the_stack() {
    let nested = |depth: usize| {
        format!(
            "<svg>{}<rect width=\"1\" height=\"1\"/>{}</svg>",
            "<g>".repeat(depth),
            "</g>".repeat(depth)
        )
    };

    assert!(matches!(
        svg_refusal(&nested(100_000)),
        SvgDocumentError::TooDeep
    ));
    assert_eq!(point_counts(&svg_contours(&nested(100)).contours), [4]);
}

#[test]
fn a_document_over_a_size_limit_is_refused() {
    let many_nodes = format!("<svg>{}</svg>", "<g/>".repeat(250_000));
    let many_points = format!(
        r#"<svg><polyline points="{}"/></svg>"#,
        "1,1 ".repeat(MAX_POINTS + 1)
    );

    assert!(matches!(svg_refusal(&many_nodes), SvgDocumentError::Xml(_)));
    assert!(matches!(
        svg_refusal(&many_points),
        SvgDocumentError::TooManyPoints
    ));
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
            matches!(
                contours_from_svg_document(malformed, EM),
                Err(SvgDocumentError::Xml(_)
                    | SvgDocumentError::Path(_)
                    | SvgDocumentError::Attribute { .. }
                    | SvgDocumentError::NoShapes)
            ),
            "{malformed:?} was read"
        );
    }
}

#[test]
fn a_document_that_draws_nothing_has_no_shapes() {
    for empty in [
        "<svg></svg>",
        r#"<svg><rect width="0" height="5"/><circle r="0"/></svg>"#,
        r#"<svg><path d=""/><path/></svg>"#,
    ] {
        assert!(matches!(svg_refusal(empty), SvgDocumentError::NoShapes));
    }
}

#[test]
fn artwork_with_no_extent_is_refused() {
    for flat in [
        r#"<svg><path d="M5,5 L5,5"/></svg>"#,
        r#"<svg><polygon points="3,3 3,3 3,3"/></svg>"#,
    ] {
        assert!(matches!(svg_refusal(flat), SvgDocumentError::NoExtent));
    }
}

#[test]
fn units_per_em_must_be_positive() {
    for upem in [0.0, -1000.0, f64::NAN, f64::INFINITY] {
        let error = contours_from_svg_document("<svg><rect width=\"1\" height=\"1\"/></svg>", upem)
            .unwrap_err();

        assert!(matches!(error, SvgDocumentError::InvalidUnitsPerEm));
    }
}

#[test]
fn non_svg_elements_are_not_drawn() {
    let imported = svg_contours(
        r#"<svg xmlns:i="http://example.com/i">
          <i:rect width="999" height="999"/>
          <metadata><rect width="999" height="999"/></metadata>
          <rect width="10" height="10"/>
        </svg>"#,
    );

    assert_eq!(point_counts(&imported.contours), [4]);
}

#[test]
fn coordinates_that_overflow_after_a_transform_are_a_typed_error() {
    let svg = r#"<svg><path transform="scale(1e308) scale(1e308)" d="M0 0L10 0L0 10Z"/><rect width="10" height="10"/></svg>"#;

    assert!(matches!(svg_refusal(svg), SvgDocumentError::NotFinite));
}

#[test]
fn class_rules_resolve_fill_rule_and_display() {
    let imported = svg_contours(&format!(
        r#"<svg><style>/* c */ .st0 {{ fill-rule: evenodd; }} .hide, .other {{ display:none }}</style>
          <path class="st0" d="{HOLE}"/>
          <rect class="x hide" x="5000" width="10" height="10"/>
          <rect class="other" x="9000" width="10" height="10"/></svg>"#
    ));

    assert_eq!(runs_counter_clockwise(&imported), [true, false]);
    assert_artwork_bounds(&imported.contours, [0.0, 0.0, 1000.0, 1000.0]);
}

#[test]
fn inline_style_beats_class_rules_which_beat_the_attribute() {
    let cases = [
        (r#"class="a" fill-rule="evenodd""#, false),
        (r#"class="b" fill-rule="nonzero""#, true),
        (r#"class="a b""#, true),
        // The later rule wins whatever order the classes are listed in.
        (r#"class="b a""#, true),
        (r#"class="b" style="fill-rule:nonzero""#, false),
        // A value that is not a keyword is no value: the next layer decides.
        (r#"class="b" style="fill-rule:sideways""#, true),
    ];

    for (attributes, has_hole) in cases {
        let svg = format!(
            r#"<svg><style>.a{{fill-rule:nonzero}} .b{{fill-rule:evenodd}}</style>
            <path {attributes} d="{HOLE}"/></svg>"#
        );

        let holed = runs_counter_clockwise(&svg_contours(&svg)) == [true, false];
        assert_eq!(holed, has_hole, "{attributes}");
    }
}
