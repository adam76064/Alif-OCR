# Alif-OCR

A free, light, Arabic-first OCR app for Windows, Linux and Mac. It turns scanned books and
documents into text you can review and edit, then saves them as Word, searchable PDF, EPUB, text or JSON files. It runs on your own
computer. Nothing is sent anywhere unless you choose one of these readers:

- **Google Lens:** the page pictures go to Google. That is not an official Google service and can stop working.
- **An AI service, with your own key:** the page pictures go to the service you choose (Gemini, Claude, OpenAI, or
  another one that understands OpenAI's chat requests, also a program on your own computer). It may charge you. The
  window shows a rough price first. Your key stays on your computer, with its own passwords (Windows Credential Manager,
  the Mac's Keychain, or the Linux desktop's keyring) or, without those, in a file only you can read. You can set the most
  to pay in a month; it counts only models whose price the app knows.

**Early development.** There is no release yet. Each upload is built for Windows, Linux and Macs with an Apple chip under
[Actions](https://github.com/adam76064/Alif-OCR/actions/workflows/app.yml): open the newest one with a green tick and take
a file at the bottom (you must be signed in to GitHub). The apps are not signed, so Windows and Mac warn once.

## Installing it

GitHub packs each download in a .zip file. Unpack it first, then:

- **Windows:** `Alif-OCR-Windows-installer` has a setup file. It installs the app for you alone and needs no administrator.
  At the warning, choose "More info", then "Run anyway". To run it without installing, take `Alif-OCR-Windows` instead,
  and start `Alif-OCR.exe` in its folder.
- **Linux:** `Alif-OCR-Linux-installer` has a .deb package for Ubuntu 22.04, Debian 12 and later, and an .AppImage that
  runs elsewhere once you allow it to (`chmod +x`). `Alif-OCR-Linux` is a plain folder; it needs WebKitGTK 4.1:
  `libwebkit2gtk-4.1-0` on Ubuntu and Debian, `webkit2gtk4.1` on Fedora, `webkit2gtk-4.1` on Arch.
- **Mac:** open the .dmg file in `Alif-OCR-Mac` and drag Alif-OCR to Applications. After the warning at its first start,
  open System Settings, Privacy & Security, and choose "Open Anyway".

Once installed, a double click on a book (`.alif`) opens it in the app. A newer version is installed over the older one and
keeps your books and settings.

Without the installer, keep the files in the folder together. Your books are saved in `Alif-OCR` in your Documents folder, or in your home folder
if there is no Documents folder. You can choose another folder in the settings.

New here? The empty library offers two sample pages and a short tour, and F1 opens the help.

The app looks for a new version only if you turn that on or press the button under Settings, About. It asks GitHub for the
newest number and opens the download page; it changes nothing by itself.

## Languages

Books in Arabic are read best, with English words and lines in them. You can also choose Persian, or Arabic and French, when you
add a book. Urdu is not read well enough offline yet; an online reader can do it.

## Building

You need [Rust](https://rustup.rs). The models and libraries are not stored here; fetch them once
(on Windows, run this in Git Bash):

    tools/get-files.sh
    cargo test
    cargo run --release -p alif-cli -- read book.pdf -o book.docx
    cargo run --release -p alif-cli -- clean book.pdf -o clean.pdf

The window needs [Node](https://nodejs.org) 22.18 or later and
[Tauri's system libraries](https://tauri.app/start/prerequisites/):

    (cd app/ui && npm ci && npm run build)
    cargo build --release -p alif-screen-ai   # only to read with ScreenAI
    cargo run --release -p alif-app --features custom-protocol

To make an installer, put `models`, `runtime`, `NOTICE`, `LICENSE` and the program `alif-screen-ai` in a folder `installer-files`, build
the app as above and run, in `app/src-tauri`, `../ui/node_modules/.bin/tauri bundle --config installer.json`. A tag such as
`v0.2.0` builds everything and makes a draft release, which stays hidden until someone publishes it.

## Parts

| Folder | What it does |
| --- | --- |
| `crates/alif-core` | Pages, right-to-left text order, the project file |
| `crates/alif-ocr` | Opens PDFs and pictures and reads them |
| `crates/alif-clean` | Splits, straightens, trims and whitens page pictures |
| `crates/alif-screen-ai` | A small program that runs ScreenAI from Chrome |
| `crates/alif-export` | Writes Word, PDF, EPUB, text and JSON files |
| `crates/alif-cli` | The `alif` command |
| `app` | The window: `ui` is what you see, in Svelte, and `src-tauri` keeps the library, the queue and the settings, and connects it to the crates |

## ScreenAI

Google Chrome comes with a reader of its own, ScreenAI. Where the app finds a copy on your computer, it offers to read
with it as well: for a book, or for one page with "Read again". On the sample pages it did better on a manuscript and a
poor scan, and worse on tashkeel, so the built-in reader fills that in, finds the tables, and marks the words the two
disagree on. Nothing is sent anywhere.

ScreenAI belongs to Google and is not part of Alif-OCR. If the choice does not
show, open `chrome://components` in Chrome and press "Check for update" under "Screen AI". It has no official
way for other programs to use it, so an update of Chrome can stop this. The app then goes on with its own reader.

## Arranging the pages

"Pages" shows all pages of a book: drag them into another order, turn or delete them, or add more files. Beside them is
one page with the tools to split facing pages, flatten, straighten, crop and clean it, for that page or for many at once. The
scans themselves are kept in the book, so all of this can be changed again later. When a page looks different after it was
read, it is read again, and Undo brings its text back. Pages that seem to lie on their side are pointed out.

## Checking the text

The page and its text stand side by side, line under line, or one doubtful word at a time. Click a word on either side
to see it on both. Doubtful words are marked: F8 goes to the next, Alt and a number takes a suggestion, Alt+0 keeps the
word. "Fix everywhere" corrects the same doubt in the whole book, after a look at each place. Blocks and lines can be
moved, joined, split, or read again, also with another reader. "This page" compares two readers line by line. Everything can be undone,
also after closing the book.

A book from an earlier version is brought up to date when it is opened. A copy of it stays in the folder `Backup`
beside it.

## The book

The Book screen shows the whole book as one text, ready to be formatted: headings, quotes, poetry, lists, tables,
footnotes, colours and fonts. "Styles for the whole book" changes how every heading or footnote looks at once, and the
paper. What is changed here stays when a page is corrected later: the correction goes into the book, and where both
changed the same words, the words of the Book screen win. It does not work the other way round, so the PDF you can
search and the JSON data, which are made from the pages, do not get what was changed only here.

## The files

The Export screen makes a Word file, a PDF you can search, an EPUB, plain text, JSON data and page pictures, several
at once if you like, and shows what they will look like. In Word the text can flow freely or keep the pages of the
scan. Word breaks lines a little differently from the preview, and fills in the page numbers of the table of contents
when it asks to update the fields.

## Tashkeel

The app can add tashkeel, only when you ask: to a paragraph or a page in the window, or to a whole book with
`--tashkeel`. Printed marks stay, and clear Quran verses take theirs from the Quran text. The rest is a guess: about
6 words in 100 came out wrong on old books. The window says where the app added it, and Undo takes it away.

## Pictures

Pictures on a page are cut out and kept, in colour, in Word files and e-books. In the window each has a button to
leave it out, and a picture that was missed can be marked by drawing a box on the page. Words inside a picture stay part of it and are not saved as text.

A picture can be exchanged for a clearer copy, from a file or copied from anywhere. "Find a clearer copy" sends that
one picture to Google Lens, after asking, and opens Google's results in a window of their own. Copy a picture
there, and the app shows it beside the page's own, with their sizes, before you exchange them. That is not an official
Google service and can stop working.

## Handwriting

The built-in reader is made for print. On a sample manuscript it got about 23 letters in 100 wrong, Google Lens about 3.
When a page was too hard, the window says so and offers to read that page with ScreenAI or, once you have
turned it on in the settings, with Google Lens, after asking.

## Fonts

Word files and e-books get the font on your computer that looks most like the book: the app draws words it has read in
each Arabic font and lays them over the page. If none clearly fits, it is Times New Roman. You can choose another
when you save. Install more Arabic fonts, such as Amiri, to give it more to choose from.

## Hadiths

The app can tell where a quoted hadith stands in the nine books and show the differences in wording. It never
changes the text. The books (37 MB) are fetched from GitHub once, when you turn this on. Hadith numbers are those of
that collection, so printed editions can differ.

## Poetry

You can add collections of poems, such as the Ashaar data set, under Settings, Text help: .parquet, .csv, .tsv or .txt files.
The app then finds the verses of a page in them, and shows the poet and the differences. None comes with the app.

## Licence

Alif-OCR is free software under the [GNU Affero General Public License, version 3](LICENSE). You may use, change and share it;
whoever shares a changed version, or lets others use one over a network, must give them its source code under the same licence.
`NOTICE` lists the projects it is built on. Their own licences stay with their parts.
