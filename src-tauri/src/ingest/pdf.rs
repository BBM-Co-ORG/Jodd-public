//! Pure-Rust PDF text extraction (`lopdf`, zero C/C++ deps for Android NDK).
//! Used by both URL PDF ingest (`ingest/web.rs`) and local PDF import.

use lopdf::Document;

pub const MAX_PDF_URL_BYTES: usize = 15 * 1024 * 1024;
pub const MAX_PDF_LOCAL_BYTES: usize = 25 * 1024 * 1024;
pub const NO_TEXT_LAYER_MSG: &str = "This PDF has no selectable text layer.";

/// Extract readable UTF-8 text from an in-memory PDF, preserving page breaks
/// when the document has more than one page. Returns `NO_TEXT_LAYER_MSG` if
/// the PDF contains only scanned images / no selectable text.
pub fn extract_pdf_text(bytes: &[u8]) -> Result<String, String> {
    if !bytes.starts_with(b"%PDF-") {
        return Err("Not a valid PDF file.".to_string());
    }
    let doc = Document::load_mem(bytes).map_err(|e| format!("Could not read PDF: {e}"))?;
    let pages = doc.get_pages();
    if pages.is_empty() {
        return Err(NO_TEXT_LAYER_MSG.to_string());
    }
    let multi = pages.len() > 1;
    let mut parts = Vec::new();
    for (&page_num, _) in &pages {
        let raw = doc.extract_text(&[page_num]).unwrap_or_default();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if multi {
            parts.push(format!("## Page {page_num}\n\n{trimmed}"));
        } else {
            parts.push(trimmed.to_string());
        }
    }
    let combined = parts.join("\n\n");
    if combined.trim().is_empty() {
        return Err(NO_TEXT_LAYER_MSG.to_string());
    }
    Ok(combined)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{dictionary, Object, Stream};

    fn minimal_pdf(stream_bytes: &[u8]) -> Vec<u8> {
        let mut doc = Document::with_version("1.4");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let resources_id = doc.add_object(dictionary! {
            "Font" => dictionary! { "F1" => font_id },
        });
        let content_id = doc.add_object(Stream::new(dictionary! {}, stream_bytes.to_vec()));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => content_id,
            "Resources" => resources_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page_id.into()],
                "Count" => 1,
            }),
        );
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn extracts_text_from_valid_pdf() {
        let pdf = minimal_pdf(b"BT /F1 12 Tf 72 720 Td (Hello Jodd PDF) Tj ET");
        let text = extract_pdf_text(&pdf).unwrap();
        assert!(text.contains("Hello Jodd PDF"), "{text}");
    }

    #[test]
    fn empty_or_scanned_pdf_refuses_honestly() {
        let empty = minimal_pdf(b"");
        let err = extract_pdf_text(&empty).unwrap_err();
        assert_eq!(err, NO_TEXT_LAYER_MSG);
        assert!(extract_pdf_text(b"not a pdf").is_err());
    }
}
