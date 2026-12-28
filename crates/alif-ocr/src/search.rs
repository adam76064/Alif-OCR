//! Looks for other copies of a picture with Google Lens.

use base64::prelude::{Engine, BASE64_STANDARD};

/// The page a browser sends a picture to for "Search with Google Lens".
const ADDRESS: &str = "https://lens.google.com/v3/upload?ep=ccm";

/// A web page that sends a picture, a JPEG, to Google as soon as it is opened, and so becomes the page with what
/// Google found. The window sends it itself, as any browser does, for Google does not show the answer to one visitor
/// what another asked. It is for a person to look at: Google may first ask them whether they are one.
pub fn search_page(jpeg: &[u8], language: &str) -> String {
    let language: String = language.chars().filter(char::is_ascii_alphabetic).collect();
    let picture = BASE64_STANDARD.encode(jpeg);
    format!(
        r#"<!doctype html><meta charset="utf-8"><meta name="referrer" content="no-referrer"><title>Google Lens</title>
<form method="post" enctype="multipart/form-data" action="{ADDRESS}&hl={language}"><input type="file" name="encoded_image" hidden></form>
<script>
const bytes = Uint8Array.from(atob("{picture}"), (c) => c.charCodeAt(0));
const files = new DataTransfer();
files.items.add(new File([bytes], "picture.jpg", {{ type: "image/jpeg" }}));
document.querySelector("input").files = files.files;
document.querySelector("form").submit();
</script>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_holds_the_picture_and_nothing_else_gets_in() {
        let page = search_page(b"jpeg", "ar\"><script>");
        assert!(page.contains(r#"action="https://lens.google.com/v3/upload?ep=ccm&hl=arscript""#), "{page}");
        assert!(page.contains(r#"atob("anBlZw==")"#), "{page}");
    }
}
