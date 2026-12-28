pub mod ai;
pub mod cannibalization;
pub mod destinations;
pub mod google_indexing;
pub mod images;
pub mod memory;
pub mod research;
pub mod slug;
pub mod trends;
pub mod validator;

use quick_xml::events::BytesRef;

/// Appends a resolved entity/character reference to `out`.
///
/// quick-xml >= 0.38 emits `&amp;`, `&#38;` etc. as separate
/// `Event::GeneralRef` events (and removed `BytesText::unescape()`),
/// so text collectors must accumulate Text/CData/GeneralRef chunks
/// until the closing tag instead of pushing each chunk. Unknown
/// named entities are kept literally instead of dropping the text.
pub(crate) fn push_general_ref(out: &mut String, e: &BytesRef<'_>) {
    if let Ok(Some(ch)) = e.resolve_char_ref() {
        out.push(ch);
        return;
    }
    if let Ok(name) = e.xml10_content() {
        match quick_xml::escape::resolve_predefined_entity(&name) {
            Some(value) => out.push_str(value),
            None => {
                out.push('&');
                out.push_str(&name);
                out.push(';');
            }
        }
    }
}
