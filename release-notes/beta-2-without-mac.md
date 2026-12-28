The second beta of Alif-OCR, a free, Arabic-first app that turns scanned books into text you can review, edit and save as Word, searchable PDF, EPUB, text or JSON. It reads on your own computer.

**هذا الإصدار التجريبي الثاني من Alif-OCR**، وهو برنامج مجاني يحوّل الكتب المصوّرة إلى نص تراجعه وتحفظه بصيغة وورد وغيرها. [طريقة التثبيت والتجربة بالعربية](https://github.com/adam76064/Alif-OCR/blob/main/README.ar.md). أما نسخة ماك فتُضاف هنا قريبًا.

## الجديد

- **العمل معًا:** يصحّح عدة أشخاص كتابًا واحدًا، على الشبكة نفسها أو عبر الإنترنت أو في حسابك على Cloudflare.
- **المراجعة كتلة كتلة:** فقرة أو جدول أو صورة واحدة كل مرة، بحجم كبير.
- **قوائم الزر الأيمن** في المراجعة وفي شاشة الكتاب.
- **المظهر:** فاتح وداكن وبنّي هادئ وتباين قوي، مع خمسة ألوان.
- **وصف الصور للمكفوفين**، تكتبه أو تطلب اقتراحًا ثم تقبله.
- **إصلاحات في القراءة:** ترتيب النص، والشرطات، وأرقام الصفحات، والصفحات المقلوبة.

## New

- **Working together.** Several people can correct one book: on the same network, directly over the internet, or through your own free Cloudflare account. The scans are not sent: everybody adds the same PDF, and only the text, pictures people put in themselves, names and history are shared.
- **Review block by block.** One paragraph, table or picture at a time, large, with its text.
- **Right-click menus** on words, tables, pictures and scans, on the Review and Book screens. Shift F10 opens them too.
- **Themes.** Light, dark, sepia and high contrast, with five accent colours.
- **Picture descriptions for blind readers**, in Word, EPUB and JSON. Write them, or ask for a suggestion, which stays out of the book until you accept it.
- **Better reading.** The order of text on pages with columns and notes, dashes and bullets, page numbers, and pages that lie upside down or on their side.
- "Line under line" is easy to read again, and typing in long books is quicker on Linux and the Mac.

## Before you update

- Install it over the first beta. Your books and settings stay.
- A book opened with this version can no longer be opened with the first beta. A copy from before stays in the `Backup` folder beside it.
- Everybody who works on one shared book needs this version.

## Which file to take

| Computer | File |
| --- | --- |
| Windows 10 or 11 | `Alif-OCR_0.2.0-beta.2_x64-setup.exe` |
| Windows, without installing | `Alif-OCR-Windows-no-install.zip` |
| Ubuntu 22.04, Debian 12 or later | the `.deb` file |
| Other Linux | the `.AppImage` file |
| Linux, without installing | `Alif-OCR.tar.gz` |
| Mac with an Apple chip, macOS 13.4 or later | follows here soon. Until then, take the [first beta](https://github.com/adam76064/Alif-OCR/releases/tag/v0.2.0-beta.1) |

The app is not signed, so Windows and Mac warn the first time. On Windows choose "More info", then "Run anyway". On a Mac open System Settings, Privacy & Security, and choose "Open Anyway".

## Please try

- your own books, above all old, vowelled or badly scanned ones
- working on one book with somebody else
- the Word files, in Microsoft Word

Tell us what goes wrong [here](https://github.com/adam76064/Alif-OCR/issues/new/choose), in Arabic or English. Issues are public, so add only pages you may share.

## Known limits

- An older computer can need the better part of a minute for a page.
- Handwriting is read poorly without an online reader, and Urdu needs one.
- Sharing through Cloudflare has only been tried with a stand-in, not with a real account.
- Suggested picture descriptions are often wrong. The small model writes only English lists. The Arabic one (368 MB) has only been tried on Linux.
- In a dictionary from English to Arabic, the right column is read before the left one.
- A page that lies on its side can still be missed when a large picture fills its middle, or be cut in two. Turn it by hand on the Pages screen, and it is read again.
- Started again right after it was closed, the app can take some seconds to open, while it lets go of the page it was reading.
- Changes made on the Book screen are not shared with the team, and do not go into the searchable PDF or the JSON file.
- Page breaks in the preview can differ from Word. Word fills in the page numbers of the contents when the file is opened.
- The online AI services have not been tried with real keys yet, and the Mac version has only been tested by machine.
