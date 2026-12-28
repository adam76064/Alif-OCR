//! Two people with the same PDF get the same pages, though only the text goes from one to the other.

use alif_core::project::Reader;
use alif_core::{Project, Shape};
use alif_ocr::*;
use std::path::PathBuf;

fn here(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

fn pass(from: &mut Project, to: &mut Project) {
    for page in from.unsent().unwrap() {
        let s = from.hand_in(page).unwrap();
        to.take_in(page, s.version + 1, &s.place, &s.text, None).unwrap();
        from.handed_in(page, s.version + 1).unwrap();
    }
    let order: Vec<i64> = from.pages().unwrap().iter().map(|p| p.id).collect();
    to.take_order("t", &order).unwrap();
}

fn go(_: usize, _: usize) -> bool {
    true
}

#[test]
fn the_same_file_gives_the_same_pictures() {
    let runtime = here("runtime");
    if !runtime.is_dir() {
        eprintln!("skipped: run tools/get-files.sh first");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = here("app/src-tauri/sample/sample.pdf");
    let mut a = Project::create(&dir.path().join("a.alif"), "t").unwrap();
    let steps = Steps { split: true, straighten: true, trim: true, whiten: true, ..Steps::default() };
    add_files(&mut a, std::slice::from_ref(&file), &runtime, Some(steps), Reader::Offline, &mut go).unwrap();
    let ids: Vec<i64> = a.pages().unwrap().iter().map(|p| p.id).collect();
    let mut b = Project::create(&dir.path().join("b.alif"), "").unwrap();
    a.start_team(0).unwrap();
    b.start_team(1).unwrap();
    pass(&mut a, &mut b);

    let needed = needed_files(&b).unwrap();
    assert_eq!(needed, [Needed { name: "sample.pdf".into(), pages: ids.len() }]);
    // Another file, even one with the same name, is not taken.
    let other = dir.path().join("sample.pdf");
    std::fs::write(&other, b"%PDF-1.4 something else").unwrap();
    assert_eq!(give_files(&mut b, std::slice::from_ref(&other)).unwrap(), [other]);
    assert!(!has_work(&b).unwrap());
    assert!(redraw(&mut b, ids[0]).unwrap_err().to_string().contains(NO_PICTURE));

    // It may have any name.
    let mine = dir.path().join("كتابي.pdf");
    std::fs::copy(&file, &mine).unwrap();
    assert!(give_files(&mut b, std::slice::from_ref(&mine)).unwrap().is_empty());
    // It is not asked for again while its pages are drawn, only when it is gone before that.
    assert!(has_work(&b).unwrap() && needed_files(&b).unwrap().is_empty());
    let away = dir.path().join("away.pdf");
    std::fs::rename(&mine, &away).unwrap();
    assert_eq!(needed_files(&b).unwrap(), needed);
    std::fs::rename(&away, &mine).unwrap();
    assert!(use_given(&mut b, &runtime, &mut go).unwrap());
    assert!(needed_files(&b).unwrap().is_empty() && !has_work(&b).unwrap());
    for &id in &ids {
        assert!(a.image(id).unwrap() == b.image(id).unwrap(), "page {id} looks different");
        assert_eq!(a.printed_words(id).unwrap(), b.printed_words(id).unwrap());
    }
    assert!(b.unsent().unwrap().is_empty());

    // The leader cuts a page in two. The second half comes from the scan the other has.
    a.split(&ids[..1], Some(0.5), Shape::default()).unwrap_err();
    a.set_head(ids[0], "{}", i64::MAX, false).unwrap();
    a.split(&ids[..1], Some(0.5), Shape::default()).unwrap();
    redraw_all(&mut a, &mut go).unwrap();
    pass(&mut a, &mut b);
    redraw_all(&mut b, &mut go).unwrap();
    assert_eq!(b.pages().unwrap().len(), ids.len() + 1);
    for page in a.pages().unwrap() {
        assert!(a.image(page.id).unwrap() == b.image(page.id).unwrap());
    }
}

#[test]
fn a_book_from_before_finds_its_pages_in_the_file() {
    let runtime = here("runtime");
    if !runtime.is_dir() {
        eprintln!("skipped: run tools/get-files.sh first");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = here("app/src-tauri/sample/sample.pdf");
    let mut a = Project::create(&dir.path().join("a.alif"), "t").unwrap();
    let steps = Steps { straighten: true, trim: true, ..Steps::default() };
    add_files(&mut a, std::slice::from_ref(&file), &runtime, Some(steps), Reader::Offline, &mut go).unwrap();
    let ids: Vec<i64> = a.pages().unwrap().iter().map(|p| p.id).collect();
    let before: Vec<_> = ids.iter().map(|&id| a.source(id).unwrap().unwrap()).collect();
    assert_eq!(ids.len(), 2);
    a.forget_sources().unwrap();
    assert_eq!(a.without_source().unwrap(), ids);
    give_files(&mut a, &[file]).unwrap();
    assert!(use_given(&mut a, &runtime, &mut go).unwrap());
    assert_eq!(ids.iter().map(|&id| a.source(id).unwrap().unwrap()).collect::<Vec<_>>(), before);
}
