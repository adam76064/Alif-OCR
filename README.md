# Alif-OCR

[بالعربية](README.ar.md)

A free, light, Arabic-first OCR app for Windows, Linux and Mac. It turns scanned books and
documents into text you can review and edit, then saves them as Word, searchable PDF, EPUB, text or JSON files. It runs on your own
computer. Nothing is sent anywhere unless you [share a book with others](#working-together) or choose one of these readers:

- **Google Lens:** the page pictures go to Google. That is not an official Google service and can stop working.
- **An AI service, with your own key:** the page pictures go to the service you choose (Gemini, Claude, OpenAI, or
  another one that understands OpenAI's chat requests, also a program on your own computer). It may charge you. The
  window shows a rough price first. Your key stays on your computer, with its own passwords (Windows Credential Manager,
  the Mac's Keychain, or the Linux desktop's keyring) or, without those, in a file only you can read. You can set the most
  to pay in a month; it counts only models whose price the app knows.

![A page beside its text, with the doubtful words marked](docs/review-en.png)

**This is a beta.** It works from a scan to a Word file, but expect rough edges, and keep your scans. Reports of what goes
wrong are very welcome: see [Testing the beta](#testing-the-beta).

## Installing it

Take the file for your computer from the [releases page](https://github.com/adam76064/Alif-OCR/releases):

| Computer | File | Then |
| --- | --- | --- |
| Windows 10 or 11 | `…_x64-setup.exe` | Open it. It installs the app for you alone and needs no administrator |
| Windows, without installing | `Alif-OCR-Windows-no-install.zip` | Unpack it and start `Alif-OCR.exe` in its folder |
| Ubuntu 22.04, Debian 12 or later | `…_amd64.deb` | Open it with the software centre, or `sudo apt install ./` and its name |
| Other Linux | `…_amd64.AppImage` | Allow it to run (`chmod +x`) and start it |
| Mac with an Apple chip, macOS 13.4 or later | `Alif-OCR-Mac.dmg` | Open it and drag Alif-OCR to Applications |

The app is not signed, so Windows and Mac warn the first time. On Windows choose "More info", then "Run anyway". On a Mac
open System Settings, Privacy & Security, and choose "Open Anyway". It is made for computers from 4 GB of memory, without a graphics card.

New here? The empty library offers two sample pages and a short tour, and F1 opens the help.

Once installed, a double click on a book (`.alif`) opens it in the app. A newer version is installed over the older one and
keeps your books and settings.

Your books are saved in `Alif-OCR` in your Documents folder, or in your home folder if there is no Documents folder. You can choose another folder in the settings.

The app looks for a new version only if you turn that on or press the button under Settings, About. It asks GitHub for the
newest number and opens the download page; it changes nothing by itself.

## Testing the beta

Try it with your own books, above all old, vowelled or badly scanned ones, and tell us what went wrong in an
[issue](https://github.com/adam76064/Alif-OCR/issues/new/choose), in Arabic or English. Issues are public, so add only pages
that you may share. These things help most:

- pages that are read badly, or in the wrong order
- Word files that look wrong in Microsoft Word
- how long a page takes, and on which computer
- anything in the window that is unclear

Known limits: pages in the preview can break elsewhere than in Word; Word fills in the page numbers of the contents when
the file is opened; what you change on the Book screen does not go into the searchable PDF; handwriting is read poorly
without an online reader.

A book opened with this version can no longer be opened with an older one. A copy from before stays in the folder `Backup`
beside it. People who work on one book together all need the same version.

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
the app as above and run, in `app/src-tauri`, `../ui/node_modules/.bin/tauri bundle --config installer.json`. To
release the version in `Cargo.toml`, run "Build the app" by hand on GitHub with "release" ticked. It builds everything and makes
a draft, which stays hidden until someone publishes it. If GitHub has no free Mac, the draft comes without the Mac file, and
"Re-run failed jobs" adds it later. Do not merge anything meanwhile, as that stops the build.

## Parts

| Folder | What it does |
| --- | --- |
| `crates/alif-core` | Pages, right-to-left text order, the project file |
| `crates/alif-ocr` | Opens PDFs and pictures and reads them |
| `crates/alif-clean` | Splits, straightens, trims and whitens page pictures |
| `crates/alif-screen-ai` | A small program that runs ScreenAI from Chrome |
| `crates/alif-export` | Writes Word, PDF, EPUB, text and JSON files |
| `crates/alif-cli` | The `alif` command |
| `crates/alif-team` | The rules of a shared book: who may change which page, and its history |
| `crates/alif-share` | Connects the computers of a team, and sets up the service at Cloudflare |
| `cloud` | The same rules as a small service for Cloudflare. After a change to them, run `cloud/build.sh` |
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

The page and its text stand side by side, block by block, line under line, or one doubtful word at a time. Click a word on either side
to see it on both. Doubtful words are marked: F8 goes to the next, Alt and a number takes a suggestion, Alt+0 keeps the
word. "Fix everywhere" corrects the same doubt in the whole book, after a look at each place. Blocks and lines can be
moved, joined, split, or read again, also with another reader. "This page" compares two readers line by line. Everything can be undone,
also after closing the book.

"Block by block" shows one paragraph, table or picture at a time, large, with its text under or beside it. "Block is
right" (Ctrl Enter) notes that and goes to the next one, and after the last one the page is right too. Alt PgUp and
Alt PgDn turn the blocks.

Right-click a word, a table, a picture or the scan, or press Shift F10, for what can be done with it: take a suggestion,
change the kind of a paragraph, move or read again a block, mark text that was missed, and more.

A book from an earlier version is brought up to date when it is opened. A copy of it stays in the folder `Backup`
beside it.

## The book

The Book screen shows the whole book as one text, ready to be formatted: headings, quotes, poetry, lists, tables,
footnotes, colours and fonts. "Styles for the whole book" changes how every heading or footnote looks at once, and the
paper. What is changed here stays when a page is corrected later: the correction goes into the book, and where both
changed the same words, the words of the Book screen win. It does not work the other way round, so the PDF you can
search and the JSON data, which are made from the pages, do not get what was changed only here.

Right-click text, a table or a picture for what can be done with it, or press Shift F10. A table can get a header row
there, and a picture a description for blind readers, or a mark that it is only decoration. Descriptions go into the
Word file, the EPUB and the JSON data, and the Export screen counts the pictures that have none.

"Suggest a description" lets a model look at the picture. Mirage (22 MB) lists what it sees in English, and LFM2.5
(368 MB) writes in Arabic. Both run on your computer, and are downloaded when you first ask for one. If you have set up an
AI service, it can do it too; then the picture is sent there. All of them make mistakes: on 48 old European drawings the
Arabic model had the main subject right in about 35, and Mirage in about 17. So a suggestion stays out of the book until
you accept it.

## Themes

Settings, Appearance: light, dark, sepia, and high contrast in light or dark, or whatever the computer uses, with five
accent colours. Scans, pictures and saved files never change with it. The paper of the Book screen stays white unless
you turn that off.

## Working together

Several people can correct one book at the same time. Open it, press "Share" and choose where the shared copy is kept:

| Choice | How it works |
| --- | --- |
| Same network | On your computer, for people in the same house or office. They join with a code of six digits or an invitation |
| Over the internet | On your computer too, for people anywhere. Send them the invitation. Nobody needs an account |
| My Cloudflare account | On a small service in your own free Cloudflare account, so others can work while your computer is off |

With the first two, others can work together while your computer is on and the app is open. Windows can ask once whether
Alif-OCR may use the network: allow it, or nobody can join. For Cloudflare the app opens the page where you make a token, and sets the
service up with it. The token is used once and not kept.

The others press "Join a team" in the library, and you let each of them in. Only the text of the pages is shared, with the pictures
people put in themselves, the names and the history. Everybody adds the same PDF or pictures on their own computer, and the app checks that they are the same files.

- A page has one person at a time, so nobody overwrites anybody. It is free again once they go on to another page.
- You can give people their own pages, and ask for a second person to check every page.
- "Take pages along" keeps pages for three days, to work without a connection. If somebody else changed one all the same, you see both versions and choose.
- Every page has a history with names. The leader can go back to an earlier version, or take back all that one person did.

Not shared: what you change on the Book screen. Only the leader can move, split, crop or straighten pages.

Over the internet the computers connect directly with [iroh](https://www.iroh.computer), encrypted from end to end. Its
public servers help them find each other, and pass on the encrypted data where a direct connection is not possible, so they
see the internet addresses but not the book. You can name a relay of your own in the settings. Cloudflare can read what is kept in your account there.

## The files

![Choosing the files, with a preview](docs/export-en.png)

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
