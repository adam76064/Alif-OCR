//! Runs the program with a stand-in for Chrome's library, because the real one may not be passed on.
#![cfg(target_os = "linux")]

use alif_screen_ai::{ReadLine, ScreenAi, LIBRARY};
use std::path::Path;
use std::process::Command;

fn stand_in(folder: &Path) {
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand_in.c");
    let made = Command::new("cc").args(["-shared", "-fPIC", "-o"]).arg(folder.join(LIBRARY)).arg(source).status();
    assert!(made.unwrap().success());
    std::fs::create_dir(folder.join("models")).unwrap();
}

#[test]
fn pictures_are_read_and_a_crash_is_an_error() {
    let folder = tempfile::tempdir().unwrap();
    let start = || ScreenAi::start(Path::new(env!("CARGO_BIN_EXE_alif-screen-ai")), folder.path(), Default::default());
    let error = |e: anyhow::Error| format!("{e:#}");
    assert_eq!(error(start().err().unwrap()), "ScreenAI has stopped");
    stand_in(folder.path());
    assert_eq!(error(start().err().unwrap()), "ScreenAI could not load its models");

    std::fs::write(folder.path().join("models/word.txt"), "سطر").unwrap();
    let mut reader = start().unwrap();
    assert_eq!(reader.max_side(), 2048);
    for (first, last) in [(3, 4), (5, 6)] {
        let mut grey = vec![0; 60 * 40];
        (grey[0], grey[60 * 40 - 1]) = (first, last);
        let line = ReadLine { x: first.into(), y: last.into(), width: 60., height: 40., text: "سطر".into() };
        assert_eq!(reader.read(&grey, 60, 40).unwrap(), [line]);
    }
    assert_eq!(error(reader.read(&[14; 4], 2, 2).err().unwrap()), "ScreenAI could not read this page");
    assert!(reader.read(&[7; 4], 2, 2).is_ok());
    assert_eq!(error(reader.read(&[13; 4], 2, 2).err().unwrap()), "ScreenAI has stopped");
}
