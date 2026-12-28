//! Turns page images into [`alif_core::Page`]s.

mod ai;
mod book;
mod combine;
mod files;
mod flatten;
mod font_match;
mod fonts;
mod guess;
mod gutters;
mod hadith_books;
mod image_ops;
mod layout;
mod lens;
mod lines;
mod page;
mod pdf;
mod persian;
mod picture;
mod place;
mod poem_files;
mod printed;
mod reader;
mod readers;
mod runtime;
mod screen_ai;
mod search;
mod signs;
mod small;
mod suggest;
mod tables;
mod tashkeel;
mod updates;
mod words;
mod yeh;

pub use ai::{AiSettings, Price, Purse, Service, PRICES};
pub use alif_clean::Steps;
pub use alif_core::project::Reader;
pub use alif_core::Tongue;
pub use book::{
    add_files, add_planned, better_copied, better_picture, clean_files, count_pages, draw_page, draw_pages, find_fold,
    plan_files, read_offline, read_waiting, reading_picture, redraw, redraw_all, turn_pages, unopened, PagePicture,
    PageRange, Plan, Progress, Scanned, CORRECT_VERSES, NO_PICTURE,
};
pub use files::{give_files, has_work, needed_files, use_given, Needed};
pub use font_match::{book_font, choose_font, chosen_font, Fonts};
pub use hadith_books::fetch_hadiths;
pub use lens::Unavailable;
pub use page::{differences, make_picture, make_table, put_read, take_lines, Other};
pub use pdf::{Detail, PdfFile};
pub use picture::open_picture;
pub use poem_files::{add_poems, POEM_FILES};
pub use reader::Strictness;
pub use readers::Readers;
pub use runtime::{find_folder, Runtime};
pub use screen_ai::has_screen_ai;
pub use search::search_page;
pub use suggest::{describe_with_ai, Describer};
pub use tashkeel::Vowels;
pub use updates::{newer_version, DOWNLOADS};
