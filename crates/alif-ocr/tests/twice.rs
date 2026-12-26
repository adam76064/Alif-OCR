use alif_ocr::{Reader, Readers, Runtime};
use std::path::Path;

/// The window reads one book after another without being closed.
#[test]
#[ignore = "needs the files of tools/get-files.sh"]
fn a_second_book_can_be_read() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let image = image::open(root.join("tests/line.png")).unwrap().into_luma8();
    for _ in 0..2 {
        let runtime = Runtime::load(&root.join("runtime"), 0).unwrap();
        let mut readers = Readers::load(&runtime, &root.join("models")).unwrap();
        let (_, page) = readers.read(Reader::Offline, &image).unwrap();
        assert!(page.lines.iter().any(|l| l.text.contains("الله")), "{page:?}");
    }
}
