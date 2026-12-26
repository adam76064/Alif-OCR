# Alif-OCR

A free, light, Arabic-first OCR app for Windows, Linux and Mac. It turns scanned books and
documents into text you can review and edit, then saves them as Word files. Everything runs on
your own computer.

**Early development.** There is no release to download yet.

## Building

You need [Rust](https://rustup.rs). The models and libraries are not stored here; fetch them once
(on Windows, run this in Git Bash):

    tools/get-files.sh
    cargo test
    cargo run --release -p alif-cli -- read book.pdf -o book.docx

## Parts

| Folder | What it does |
| --- | --- |
| `crates/alif-core` | Pages, right-to-left text order, the project file |
| `crates/alif-ocr` | Opens PDFs and pictures and reads them |
| `crates/alif-export` | Writes Word files |
| `crates/alif-cli` | The `alif` command |

`NOTICE` lists the projects Alif-OCR is built on.
