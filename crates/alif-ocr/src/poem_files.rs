//! Reads the files of poetry that people can find: tables with a poem on each row (.csv, .tsv and .parquet, such as
//! Ashaar on Hugging Face), and plain text with a verse on each line.

use alif_core::poems::{write_poems, Poem};
use anyhow::{bail, Context, Result};
use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::record::{Field, Row};
use parquet::schema::types::Type;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use std::sync::Arc;

/// The names that columns have in the known collections, the best first.
const POET: [&str; 4] = ["poet name", "poet", "author", "الشاعر"];
const TITLE: [&str; 5] = ["poem title", "title", "name", "عنوان القصيدة", "العنوان"];
const TEXT: [&str; 8] = ["poem verses", "poem text", "full text", "verses", "text", "poem", "القصيدة", "البيت"];
const HALVES: [&str; 2] = ["الشطر الايمن", "الشطر الايسر"];

/// The endings of the files that can be read.
pub const POEM_FILES: [&str; 4] = ["parquet", "csv", "tsv", "txt"];

/// Which columns of a table hold what.
struct Columns {
    poet: Option<usize>,
    title: Option<usize>,
    /// The poem in one column, or the halves of one verse in two.
    text: Vec<usize>,
}

impl Columns {
    fn new<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<Self> {
        let names: Vec<String> = names
            .into_iter()
            .map(|n| n.trim_matches(['\u{feff}', ' ']).to_lowercase().replace('_', " ").replace('أ', "ا"))
            .collect();
        let place = |known: &[&str]| known.iter().find_map(|k| names.iter().position(|n| n == k));
        let halves: Vec<usize> = HALVES.iter().filter_map(|h| place(&[h])).collect();
        let text = if halves.len() == 2 { halves } else { place(&TEXT).into_iter().collect() };
        if text.is_empty() {
            bail!("no poems were found in the file");
        }
        Ok(Self { poet: place(&POET), title: place(&TITLE), text })
    }

    /// `text` has the poem, or the two halves, each with its lines.
    fn poem(&self, poet: &str, title: &str, text: &[Vec<String>]) -> Poem {
        match text {
            [first, second] => {
                let verse = format!("{}\t{}", first.join(" "), second.join(" "));
                Poem::new(poet, title, [verse.as_str()])
            }
            _ => Poem::new(poet, title, text.iter().flatten().map(String::as_str)),
        }
    }
}

/// Makes a collection of the poems in a file, and tells how many verses it has. `progress` gets the part of the file
/// that was read, from 0 to 1.
pub fn add_poems(from: &Path, to: &Path, progress: &mut dyn FnMut(f32)) -> Result<usize> {
    let ending = from.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let file = File::open(from).with_context(|| format!("cannot read {}", from.display()))?;
    match &ending[..] {
        "parquet" => from_parquet(file, to, progress),
        "csv" => from_table(file, b',', to, progress),
        "tsv" => from_table(file, b'\t', to, progress),
        "txt" => from_text(file, to),
        _ => bail!("no poems were found in the file"),
    }
}

fn from_table(file: File, between: u8, to: &Path, progress: &mut dyn FnMut(f32)) -> Result<usize> {
    let size = file.metadata()?.len().max(1) as f32;
    let mut rows = csv::ReaderBuilder::new().delimiter(between).flexible(true).from_reader(BufReader::new(file));
    let columns = Columns::new(rows.byte_headers()?.iter().map(|n| std::str::from_utf8(n).unwrap_or_default()))?;
    let poems = rows.byte_records().map(|row| {
        let row = row?;
        progress(row.position().map_or(0.0, |p| p.byte() as f32 / size));
        let cell = |i: usize| String::from_utf8_lossy(row.get(i).unwrap_or_default());
        let named = |i: Option<usize>| i.map(cell).unwrap_or_default();
        let text: Vec<Vec<String>> =
            columns.text.iter().map(|&i| cell(i).lines().map(str::to_owned).collect()).collect();
        Ok(columns.poem(&named(columns.poet), &named(columns.title), &text))
    });
    write_poems(poems, to)
}

fn from_parquet(file: File, to: &Path, progress: &mut dyn FnMut(f32)) -> Result<usize> {
    let file = SerializedFileReader::new(file).context("no poems were found in the file")?;
    let schema = file.metadata().file_metadata().schema();
    let all = schema.get_fields();
    let found = Columns::new(all.iter().map(|f| f.name()))?;
    // Only those columns are read. They keep the order they have in the file.
    let mut wanted: Vec<usize> = found.poet.into_iter().chain(found.title).chain(found.text).collect();
    wanted.sort_unstable();
    let fields: Vec<Arc<Type>> = wanted.iter().map(|&i| all[i].clone()).collect();
    let columns = Columns::new(fields.iter().map(|f| f.name()))?;
    let part = Type::group_type_builder(schema.name()).with_fields(fields).build()?;
    let count = file.metadata().file_metadata().num_rows().max(1) as f32;
    let poems = file.get_row_iter(Some(part))?.enumerate().map(|(i, row)| {
        let row = row?;
        progress(i as f32 / count);
        let named = |i: Option<usize>| i.map(|i| lines_of(&row, i).join(" ")).unwrap_or_default();
        let text: Vec<Vec<String>> = columns.text.iter().map(|&i| lines_of(&row, i)).collect();
        Ok(columns.poem(&named(columns.poet), &named(columns.title), &text))
    });
    write_poems(poems, to)
}

/// The lines of text in a cell, which holds a text or a list of them.
fn lines_of(row: &Row, column: usize) -> Vec<String> {
    match row.get_column_iter().nth(column).map(|c| c.1) {
        Some(Field::Str(text)) => text.lines().map(str::to_owned).collect(),
        Some(Field::ListInternal(list)) => {
            let texts =
                list.elements().iter().filter_map(|f| if let Field::Str(t) = f { Some(t.clone()) } else { None });
            texts.collect()
        }
        _ => Vec::new(),
    }
}

/// Empty lines part the poems. A line alone before a poem is its title.
fn from_text(file: File, to: &Path) -> Result<usize> {
    let mut text = String::new();
    BufReader::new(file).read_to_string(&mut text).context("the file is not saved as UTF-8 text")?;
    let lines: Vec<&str> = text.trim_start_matches('\u{feff}').lines().collect();
    let mut title = String::new();
    let poems = lines.split(|l| l.trim().is_empty()).filter_map(|poem| match poem {
        [] => None,
        [one] if Poem::new("", "", [*one]).verses.is_empty() => {
            title = one.trim().to_owned();
            None
        }
        _ => Some(Ok(Poem::new("", &title, poem.iter().copied()))),
    });
    write_poems(poems, to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alif_core::poems::Poems;

    fn added(name: &str, content: &str) -> Result<usize> {
        let folder = tempfile::tempdir()?;
        let from = folder.path().join(name);
        std::fs::write(&from, content)?;
        let to = folder.path().join("a.poems");
        let verses = add_poems(&from, &to, &mut |_| {})?;
        assert_eq!(Poems::open(&to)?.verses, verses);
        Ok(verses)
    }

    #[test]
    fn tables_and_text_are_read() {
        let poem = "على قدر أهل العزم تأتي العزائم\nوتأتي على قدر الكرام المكارم";
        assert_eq!(
            added("a.csv", &format!("\u{feff}poet_name,poem_title,poem_text\nالمتنبي,العزم,\"{poem}\"\n")).unwrap(),
            1
        );
        assert_eq!(
            added("a.csv", "البحر,الشطر الأيسر,الشطر الأيمن\nالطويل,وتأتي على قدر,على قدر أهل العزم\n").unwrap(),
            1
        );
        assert_eq!(added("a.txt", &format!("العزم\n\n{poem}\nصدر بيت آخر *** وعجز بيت آخر\n\n{poem}\n")).unwrap(), 3);
        assert!(added("a.csv", "a,b\n1,2\n").is_err());
        assert!(added("a.txt", "").is_err());
    }
}
