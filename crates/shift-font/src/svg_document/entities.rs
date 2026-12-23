//! The DOCTYPE of a pasted document: its entity declarations, read and
//! substituted here because the XML parser refuses a DTD.

use std::borrow::Cow;
use std::collections::HashMap;

use super::{MAX_ENTITY_EXPANSION, MAX_ENTITY_NAME, SvgDocumentError};

/// What a document's DOCTYPE declared that is worth reading: entities with a
/// plain quoted value.
type Entities<'a> = HashMap<&'a str, &'a str>;

/// `text` with its DOCTYPE removed and the entities it declared substituted.
///
/// Illustrator declares namespace entities in an internal subset and uses
/// them in `xmlns` attributes. The XML parser never sees a DTD (it refuses
/// one), so it cannot expand anything: this reads the declarations itself,
/// splices each reference's value in under one budget for the whole document,
/// and leaves what it cannot read for the parser to reject. Comments and
/// CDATA sections are copied as they are, since a reference there is text. A
/// mistake here can lose an entity or refuse a document, never expand without
/// bound. Entities that nest, that are external or that are parameters are
/// not substituted, so a reference to one is an error; a value holding a
/// quote, `<`, `&` or `--` is refused when it is referenced, for it would
/// change the markup around the reference.
pub(super) fn resolve_entities(text: &str) -> Result<Cow<'_, str>, SvgDocumentError> {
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
    while let Some(at) = rest.find(['&', '<']) {
        let (plain, here) = rest.split_at(at);
        resolved.push_str(plain);

        let Some(reference) = here.strip_prefix('&') else {
            let (literal, tail) = here.split_at(literal_len(here));
            resolved.push_str(literal);
            rest = tail;
            continue;
        };
        let value = entity_name(reference)
            .filter(|name| !is_predefined_reference(name))
            .and_then(|name| Some((name, entities.get(name)?)));
        let Some((name, value)) = value else {
            resolved.push('&');
            rest = reference;
            continue;
        };

        if !is_plain_text(value) {
            return Err(SvgDocumentError::EntityValue(name.to_owned()));
        }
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

/// The length of the comment or CDATA section `text` starts with, which an
/// unterminated one extends to the end; 1 for a lone `<`.
fn literal_len(text: &str) -> usize {
    for (opener, closer) in [("<!--", "-->"), ("<![CDATA[", "]]>")] {
        if let Some(inside) = text.strip_prefix(opener) {
            return inside
                .find(closer)
                .map_or(text.len(), |at| opener.len() + at + closer.len());
        }
    }
    1
}

/// Whether `value` can be spliced into markup without changing it.
fn is_plain_text(value: &str) -> bool {
    !value.contains(['"', '\'', '<', '&']) && !value.contains("--")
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
