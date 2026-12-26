use alif_ocr::{Detail, PdfFile};
use std::fmt::Write;
use std::path::Path;

/// A PDF of one word, كتاب, in an Arabic font that it names but does not carry.
fn pdf() -> Vec<u8> {
    let page = "BT /F 40 Tf 40 40 Td <0004000300020001> Tj ET";
    let letters = "begincmap 1 begincodespacerange <0000> <FFFF> endcodespacerange 4 beginbfchar \
        <0001> <0643> <0002> <062A> <0003> <0627> <0004> <0628> endbfchar endcmap";
    let stream = |s: &str| format!("<</Length {}>>stream\n{s}\nendstream", s.len());
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".into(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>".into(),
        stream(page),
        "<</Type/Font/Subtype/Type0/BaseFont/SimplifiedArabic/Encoding/Identity-H/DescendantFonts[6 0 R]\
            /ToUnicode 8 0 R>>"
            .into(),
        "<</Type/Font/Subtype/CIDFontType2/BaseFont/SimplifiedArabic/CIDSystemInfo<</Registry(Adobe)\
            /Ordering(Identity)/Supplement 0>>/DW 600/FontDescriptor 7 0 R>>"
            .into(),
        "<</Type/FontDescriptor/FontName/SimplifiedArabic/Flags 4/FontBBox[0 -300 1000 1000]/ItalicAngle 0\
            /Ascent 900/Descent -300/CapHeight 700/StemV 80>>"
            .into(),
        stream(letters),
    ];
    let mut file = String::from("%PDF-1.4\n");
    let mut places = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        places.push(file.len());
        write!(file, "{} 0 obj\n{object}\nendobj\n", i + 1).unwrap();
    }
    let table = file.len();
    write!(file, "xref\n0 9\n0000000000 65535 f \n").unwrap();
    places.iter().for_each(|place| write!(file, "{place:010} 00000 n \n").unwrap());
    write!(file, "trailer<</Size 9/Root 1 0 R>>\nstartxref\n{table}\n%%EOF").unwrap();
    file.into_bytes()
}

#[test]
#[ignore = "needs the files of tools/get-files.sh"]
fn arabic_text_without_its_font_is_drawn() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("word.pdf");
    std::fs::write(&path, pdf()).unwrap();
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime");
    let page = PdfFile::open(&path, &runtime).unwrap().render(0, Detail { dpi: 72.0, max_side: 2000.0 }).unwrap();
    let dark: Vec<_> = page.enumerate_pixels().filter(|p| p.2 .0[0] < 128).map(|p| (p.0, p.1)).collect();
    // The word stands from 40 to 136, on a line 40 above the bottom. Its middle is one joined stroke there.
    assert!(dark.iter().all(|&(x, y)| (36..=142).contains(&x) && (20..=80).contains(&y)), "{dark:?}");
    let joined = (70..110).filter(|x| dark.iter().any(|d| d.0 == *x && (54..=61).contains(&d.1))).count();
    assert!(joined > 30, "{joined} of 40");
}
