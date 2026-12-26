# Alif-OCR First Slice Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Open a scanned Arabic PDF or images, read them offline, review the lines in a window beside the page image, and export a right-to-left Word file.

**Architecture:** A Rust workspace. `alif-core` holds the page model, text order and the SQLite project file and knows nothing about engines or screens. `alif-ocr` turns page images into core pages through an engine trait, with Waraqa's ONNX models as the first engine. `alif-export` writes files. The command line tool and the Tauri window are thin layers over these three.

**Tech Stack:** Rust, ONNX Runtime (`ort`, loaded at run time), PDFium (`pdfium-render`), SQLite (`rusqlite`, bundled), Tauri 2, plain TypeScript-free JavaScript UI.

**Spec:** https://claude.ai/artifact/KKfuLmqLPqaqF2eEWmPn3d

## Global Constraints

- Windows, Linux and Mac; Windows and Linux are equally important.
- Must run on 4 GB of RAM with no graphics card.
- No Python in the finished app.
- Original OCR text is never overwritten; every edit is saved at once.
- Google Lens is off by default and shows a notice before first use.
- ScreenAI is never shipped; it is used only from the person's own Chrome.
- App licence is undecided: add no LICENSE file; keep third-party notices in `NOTICE`.
- Models, ONNX Runtime and PDFium are not committed.

## Review Focus

1. A blank or picture-only page: gives an empty page, not an error.
2. A PDF where one page fails to render: the other pages are still read, and the failure is reported.
3. Closing the app halfway through a book: finished pages and edits are still there on reopening.
4. Mixed Arabic, English and numbers on one line: stored in reading order.
5. Project or book paths with Arabic letters and spaces: open and save normally.

---

### Task 1: Core page model and text order
**Files:** `crates/alif-core/src/{lib,geom,model,bidi,order}.rs`
**Interfaces:** `BBox{x0,y0,x1,y1: f32}`; `Role`; `Line{id,bbox,ocr_text,text,confidence,role,starts_paragraph,reviewed}`; `Page{index,width,height,lines}`; `logical_from_visual(&str) -> String`; `reading_order(&[BBox], page_width: f32) -> Vec<usize>`
- [ ] Tests: `bidi` matches Waraqa's Python output on every line it read from the sample pages; two columns read right column first; a full-width heading in the middle of two columns splits them; a blank page gives an empty order.
- [ ] Implement, run `cargo test -p alif-core`, commit.

### Task 2: Project file
**Files:** `crates/alif-core/src/project.rs`
**Interfaces:** `Project::create(&Path, title)`, `Project::open(&Path)`, `add_page(image_png, w, h) -> i64`, `set_page_result(page_id, &Page)`, `page(page_id) -> Page`, `edit_line(line_id, &str)`, `undo() -> Option<i64>`, `pages() -> Vec<PageInfo>`
- [ ] Tests: an edit keeps `ocr_text`; undo works after closing and reopening; an Arabic path with spaces works; reading a page again keeps nothing half-written if it fails.
- [ ] Implement, run, commit.

### Task 3: Reading engine
**Files:** `crates/alif-ocr/src/{lib,runtime,pdf,lines,reader,layout,page}.rs`
**Interfaces:** `trait Engine { fn name(&self) -> &str; fn read_page(&mut self, &GrayImage) -> Result<Page> }`; `WaraqaEngine::load(&Path models, threads)`; `PdfFile::open(&Path)`, `page_count()`, `render(i, dpi)`
- [ ] Tests: blank page gives no lines; on the sample pages, character errors stay within 1 point of the Python version (local check, samples are not committed).
- [ ] Implement, run, commit.

### Task 4: Word export and one-click command
**Files:** `crates/alif-export/src/{lib,docx}.rs`, `crates/alif-cli/src/main.rs`
**Interfaces:** `write_docx(&[Page], &Path) -> Result<()>`; `alif read <input>... -o out.docx [--project p.alif]`
- [ ] Tests: paragraphs are right to left; English-only paragraphs are left to right; special characters are escaped; LibreOffice opens the file and gives back the same text.
- [ ] Implement, run, commit.

### Task 5: First window
**Files:** `app/src-tauri/*`, `app/ui/{index.html,main.js,style.css}`
- [ ] Open a book, see progress page by page, click a line to see its place on the page image, edit it, export to Word. Arabic and English interface. Every control reachable by keyboard and named for screen readers.
- [ ] Check on Linux with a page of 600 boxes; build on Windows in CI once the repository is reachable.
- [ ] Commit.

## After this slice
Page cleanup and its stand-alone export, doubtful-word marking, ScreenAI through Locro, Google Lens, the formatting editor, then the rest of stage 1.
