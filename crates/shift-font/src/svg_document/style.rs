//! The `fill-rule` and `display` an element gets from its inline `style`, a
//! document's local class rules and its attributes.

use std::collections::HashMap;
use std::mem::size_of;
use std::str::FromStr;

use roxmltree::{Document, Node};

use super::SvgDocumentError;

/// The most memory the class rules may retain, in bytes: the class names and
/// what each declares.
const MAX_STYLE_BYTES: usize = 1024 * 1024;

/// A class or attribute value is a keyword this long at most; anything longer
/// is not a value of either property.
const MAX_KEYWORD: usize = 32;

/// How a shape's contours fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FillRule {
    NonZero,
    EvenOdd,
}

impl FillRule {
    fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "nonzero" => Some(Self::NonZero),
            "evenodd" => Some(Self::EvenOdd),
            _ => None,
        }
    }
}

/// Whether an element draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Display {
    Hidden,
    Shown,
}

impl Display {
    /// `none` hides; any other keyword shows. Text that is not a keyword is
    /// not a value.
    fn parse(value: &str) -> Option<Self> {
        let keyword = value.trim();
        if keyword.eq_ignore_ascii_case("none") {
            return Some(Self::Hidden);
        }
        let is_keyword = !keyword.is_empty()
            && keyword.len() <= MAX_KEYWORD
            && keyword.chars().all(|c| c.is_ascii_alphabetic() || c == '-');
        is_keyword.then_some(Self::Shown)
    }
}

/// A value and the rule that gave it: a later rule outranks an earlier one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ranked<T> {
    rank: usize,
    value: T,
}

/// What the class rules declare for one class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ClassStyle {
    fill_rule: Option<Ranked<FillRule>>,
    display: Option<Ranked<Display>>,
}

/// The `fill-rule` and `display` declarations of a document's local class
/// rules.
///
/// Only `.name` selectors, alone or in a comma list, are read, and only these
/// two properties, and each value is parsed into its small enum as it is read:
/// the text of a declaration is never kept. Each class retains the latest
/// value of each property, so what the sheet holds grows with its class
/// names, not with what its rules say.
#[derive(Default)]
pub(super) struct StyleSheet {
    pub(super) classes: HashMap<String, ClassStyle>,
    retained: usize,
}

impl FromStr for StyleSheet {
    type Err = SvgDocumentError;

    fn from_str(css: &str) -> Result<Self, Self::Err> {
        let mut sheet = Self::default();
        let mut rank = 0;
        for block in without_comments(css).split('}') {
            let Some((selectors, declarations)) = block.split_once('{') else {
                continue;
            };
            rank += 1;
            let declared = ClassStyle::declared(declarations, rank);
            if declared == ClassStyle::default() {
                continue;
            }

            for class in class_names(selectors) {
                sheet.retain(class)?.merge(declared);
            }
        }
        Ok(sheet)
    }
}

impl StyleSheet {
    /// The class rules of every `<style>` block of `document`.
    pub(super) fn of(document: &Document) -> Result<Self, SvgDocumentError> {
        let styles = document.descendants().filter(|node| {
            node.is_element()
                && node.tag_name().name() == "style"
                && super::in_svg_namespace(*node)
                && node
                    .attribute("type")
                    .is_none_or(|kind| kind.trim() == "text/css")
        });
        let mut css = String::new();
        for style in styles {
            css.extend(style.children().filter_map(|child| child.text()));
            css.push('}');
        }
        css.parse()
    }

    /// The style kept for `class`, added empty when the sheet has none.
    fn retain(&mut self, class: &str) -> Result<&mut ClassStyle, SvgDocumentError> {
        if !self.classes.contains_key(class) {
            self.retained += class.len() + size_of::<ClassStyle>();
            if self.retained > MAX_STYLE_BYTES {
                return Err(SvgDocumentError::TooLarge);
            }
        }
        Ok(self.classes.entry(class.to_owned()).or_default())
    }

    /// The `fill-rule` of `node`: its inline `style`, then the class rules,
    /// then its attribute.
    pub(super) fn fill_rule(&self, node: Node) -> Option<FillRule> {
        let ranked = |style: &ClassStyle| style.fill_rule;
        inline(node, "fill-rule")
            .and_then(FillRule::parse)
            .or_else(|| self.of_classes(node, ranked))
            .or_else(|| node.attribute("fill-rule").and_then(FillRule::parse))
    }

    /// The `display` of `node`, resolved as [`Self::fill_rule`] is.
    pub(super) fn display(&self, node: Node) -> Option<Display> {
        let ranked = |style: &ClassStyle| style.display;
        inline(node, "display")
            .and_then(Display::parse)
            .or_else(|| self.of_classes(node, ranked))
            .or_else(|| node.attribute("display").and_then(Display::parse))
    }

    /// The value the class rules give `node`; of its classes, the one
    /// declared latest wins.
    fn of_classes<T: Copy>(
        &self,
        node: Node,
        declared: impl Fn(&ClassStyle) -> Option<Ranked<T>>,
    ) -> Option<T> {
        node.attribute("class")?
            .split_whitespace()
            .filter_map(|class| declared(self.classes.get(class)?))
            .max_by_key(|ranked| ranked.rank)
            .map(|ranked| ranked.value)
    }
}

impl ClassStyle {
    /// What the declarations of one rule give, ranked by `rank`. The last
    /// valid declaration of a property is the one that counts.
    fn declared(declarations: &str, rank: usize) -> Self {
        let mut style = Self::default();
        for declaration in declarations.split(';') {
            let Some((name, value)) = declaration.split_once(':') else {
                continue;
            };
            let value = without_important(value);
            match name.trim().to_ascii_lowercase().as_str() {
                "fill-rule" => {
                    let parsed = FillRule::parse(value);
                    style.fill_rule = parsed
                        .map(|value| Ranked { rank, value })
                        .or(style.fill_rule);
                }
                "display" => {
                    let parsed = Display::parse(value);
                    style.display = parsed.map(|value| Ranked { rank, value }).or(style.display);
                }
                _ => {}
            }
        }
        style
    }

    /// Takes `later`'s values over this style's, where it declares any.
    fn merge(&mut self, later: Self) {
        self.fill_rule = later.fill_rule.or(self.fill_rule);
        self.display = later.display.or(self.display);
    }
}

/// `css` with its comments removed.
fn without_comments(css: &str) -> String {
    let mut plain = String::with_capacity(css.len());
    let mut rest = css;
    while let Some((code, comment)) = rest.split_once("/*") {
        plain.push_str(code);
        rest = comment.split_once("*/").map_or("", |(_, after)| after);
    }
    plain.push_str(rest);
    plain
}

/// The class names a selector list names, skipping every other selector.
fn class_names(selectors: &str) -> impl Iterator<Item = &str> {
    selectors
        .split(',')
        .filter_map(|selector| selector.trim().strip_prefix('.'))
        .filter(|name| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        })
}

fn without_important(value: &str) -> &str {
    let value = value.trim();
    value
        .strip_suffix("important")
        .and_then(|rest| rest.trim_end().strip_suffix('!'))
        .map_or(value, str::trim)
}

/// The value an element's `style` attribute declares for `name`; the last
/// declaration wins.
fn inline<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    let style = node.attribute("style")?;
    let declarations = style
        .split(';')
        .filter_map(|declaration| declaration.split_once(':'));
    let named = declarations.filter(|(declared, _)| declared.trim().eq_ignore_ascii_case(name));
    named.map(|(_, value)| without_important(value)).next_back()
}
