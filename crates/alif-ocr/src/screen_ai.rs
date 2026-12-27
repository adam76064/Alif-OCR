//! Reads a page with ScreenAI, from the person's own copy of Chrome. Nothing is sent anywhere.

use crate::combine::{beside, common, letters};
use crate::lens::{OnlineLine, Unavailable};
use crate::page::Found;
use alif_core::bidi::is_rtl;
use alif_core::spelling::is_mark;
use alif_core::BBox;
use alif_screen_ai::{find_copy, find_program, ScreenAi};
use anyhow::{anyhow, Result};
use image::GrayImage;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// On the sample pages more detail than this was no better.
const MAX_SIDE: u32 = 1600;

/// Whether this computer has a copy of ScreenAI that can be used.
pub fn has_screen_ai() -> bool {
    find_program().is_some() && find_copy().is_some()
}

#[derive(Default)]
pub(crate) struct Screen {
    running: Option<ScreenAi>,
    /// Set when the page is not wanted any more.
    pub stop: Arc<AtomicBool>,
}

impl Screen {
    /// Returns the lines of the page, in no particular order.
    pub fn read(&mut self, page: &GrayImage) -> Result<Vec<OnlineLine>> {
        let mut reader = match self.running.take() {
            Some(reader) => reader,
            None => start(self.stop.clone())?,
        };
        let most = reader.max_side().min(MAX_SIDE);
        let scale = (most as f32 / page.width().max(page.height()) as f32).min(1.0);
        let side = |v: u32| ((v as f32 * scale).round() as u32).max(1);
        let (w, h) = (side(page.width()), side(page.height()));
        let small = (scale < 1.0).then(|| crate::image_ops::resize_area(page, w, h));
        let lines = reader.read(small.as_ref().unwrap_or(page), w, h)?;
        // Only kept when all went well; otherwise the next page gets a new one.
        self.running = Some(reader);
        let (sx, sy) = (page.width() as f32 / w as f32, page.height() as f32 / h as f32);
        let line = |l: alif_screen_ai::ReadLine| OnlineLine {
            bbox: BBox::new(l.x * sx, l.y * sy, (l.x + l.width) * sx, (l.y + l.height) * sy),
            text: l.text,
            role: None,
        };
        Ok(lines.into_iter().map(line).collect())
    }
}

fn start(stop: Arc<AtomicBool>) -> Result<ScreenAi> {
    let missing = || anyhow!(Unavailable("ScreenAI was not found on this computer".into()));
    let (program, copy) = (find_program().ok_or_else(missing)?, find_copy().ok_or_else(missing)?);
    ScreenAi::start(&program, &copy, stop)
        .map_err(|e| anyhow!(Unavailable(format!("ScreenAI could not be started: {e:#}"))))
}

/// ScreenAI often finds a printed line in several pieces. Those that lie on one line of the built-in reader are put
/// together again. Where a piece is missing, a line the built-in reader is sure of is better.
pub(crate) fn join_pieces(pieces: Vec<OnlineLine>, offline: &[Found]) -> Vec<OnlineLine> {
    let line_of = |p: &OnlineLine| {
        offline.iter().position(|f| {
            let (a, b) = (&p.bbox, &f.bbox);
            a.overlap_x(b) > 0.8 * a.width() && a.overlap_y(b) > 0.5 * a.height().min(b.height())
        })
    };
    let mut lines: Vec<(Option<usize>, Vec<OnlineLine>)> = Vec::new();
    for piece in pieces {
        let line = line_of(&piece);
        match lines.iter_mut().find(|l| line.is_some() && l.0 == line) {
            // Two lines of text can lie in one box of the built-in reader.
            Some((_, others)) if others.iter().all(|o| o.bbox.overlap_x(&piece.bbox) < 0.2 * piece.bbox.width()) => {
                others.push(piece)
            }
            _ => lines.push((line, vec![piece])),
        }
    }
    let join = |(line, mut pieces): (Option<usize>, Vec<OnlineLine>)| {
        pieces.sort_by(|a, b| b.bbox.x1.total_cmp(&a.bbox.x1));
        if line.is_some_and(|i| !is_rtl(&offline[i].text)) {
            pieces.reverse();
        }
        let mut bbox = pieces[0].bbox;
        for p in &pieces {
            bbox = BBox::new(
                bbox.x0.min(p.bbox.x0),
                bbox.y0.min(p.bbox.y0),
                bbox.x1.max(p.bbox.x1),
                bbox.y1.max(p.bbox.y1),
            );
        }
        let text: Vec<String> = pieces.into_iter().map(|p| p.text).collect();
        OnlineLine { bbox, text: text.join(" "), role: None }
    };
    let whole = |(line, pieces): &(Option<usize>, Vec<OnlineLine>)| {
        line.map(|i| &offline[i]).is_none_or(|f| {
            f.confidence < 0.8 || pieces.iter().map(|p| p.bbox.overlap_x(&f.bbox)).sum::<f32>() > 0.7 * f.bbox.width()
        })
    };
    lines.into_iter().filter(whole).map(join).collect()
}

/// ScreenAI leaves out most brackets, dashes and small numbers, or turns them, and writes some letters and digits
/// the Persian way. The built-in reader gives back what stands on the page.
pub(crate) fn mend(mut lines: Vec<OnlineLine>, offline: &[Found]) -> Vec<OnlineLine> {
    let count = |of: fn(char) -> bool| lines.iter().flat_map(|l| l.text.chars()).filter(|&c| of(c)).count();
    let persian = 100 * count(|c| matches!(c, 'پ' | 'چ' | 'ژ' | 'گ')) > count(char::is_alphabetic);
    lines.retain_mut(|line| {
        if !persian {
            line.text = line.text.chars().map(arabic).collect();
        }
        let mut found: Vec<&Found> = beside(&line.bbox, offline).into_iter().map(|i| &offline[i]).collect();
        if !is_rtl(&line.text) && !found.iter().any(|f| is_rtl(&f.text)) {
            found.reverse();
        }
        if found.is_empty() {
            // One letter where the other reader saw nothing is a speck.
            return letters(&line.text).chars().count() > 1;
        }
        let seen: Vec<&str> = found.iter().flat_map(|f| f.text.split_whitespace()).collect();
        line.text = without_echoes(&line.text, &seen);
        // A page number such as «٥٧» comes back as «OA».
        if found.iter().all(|f| is_number(&f.text) && f.confidence > 0.5) && !line.text.chars().any(char::is_numeric) {
            line.text = found.iter().map(|f| f.text.as_str()).collect::<Vec<_>>().join(" ");
        } else if found.iter().all(|f| f.confidence > 0.7) {
            line.text = with_signs(&line.text, &seen);
        } else {
            line.text = in_brackets(std::mem::take(&mut line.text), &seen);
        }
        !line.text.is_empty()
    });
    lines
}

/// `text` without a last letter that is read once more, as in «الرحمن ن الرحيم».
fn without_echoes(text: &str, other: &[&str]) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let echo = |k: usize| {
        let word = letters(words[k]);
        let single = word.chars().count() == 1 && word != "و" && has_letters(&word);
        single && k > 0 && letters(words[k - 1]).ends_with(&word) && !other.iter().any(|o| letters(o) == word)
    };
    (0..words.len()).filter(|&k| !echo(k)).map(|k| words[k]).collect::<Vec<_>>().join(" ")
}

fn arabic(c: char) -> char {
    match c {
        'ی' => 'ي',
        'ک' => 'ك',
        '۰'..='۹' => char::from_u32(c as u32 - '۰' as u32 + '٠' as u32).unwrap_or(c),
        c => c,
    }
}

/// Digits, with or without dashes and brackets around them.
fn is_number(text: &str) -> bool {
    text.chars().any(char::is_numeric) && !has_letters(text)
}

fn has_letters(text: &str) -> bool {
    letters(text).chars().any(char::is_alphabetic)
}

/// `text` with the punctuation and the lone numbers of `other`, wherever the two agree on the words around them.
fn with_signs(text: &str, other: &[&str]) -> String {
    let words: Vec<&str> = text.split_whitespace().filter(|w| !letters(w).is_empty()).collect();
    let a: Vec<String> = words.iter().map(|w| without_note(&letters(w)).to_owned()).collect();
    if words.is_empty() {
        return text.to_owned();
    }
    // Signs alone must not be taken for words that agree.
    let places: Vec<usize> = (0..other.len()).filter(|&j| !letters(other[j]).is_empty()).collect();
    let b: Vec<String> = places.iter().map(|&j| without_note(&letters(other[j])).to_owned()).collect();
    let mut pairs = common(&a, &b);
    pairs.push((words.len(), places.len()));
    let mut out: Vec<String> = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (next_i, next_j) in pairs {
        let next_j = places.get(next_j).copied().unwrap_or(other.len());
        let (mine, theirs) = (&words[i..next_i], &other[j..next_j]);
        let wordy: Vec<bool> = theirs.iter().map(|w| !letters(w).is_empty()).collect();
        let named: Vec<bool> = theirs.iter().map(|w| has_letters(w)).collect();
        let places = |of: &[bool]| of.iter().filter(|&&w| w).count();
        // Which of the other's words stand for one of these; the rest are signs and numbers to put between.
        // A number never stands for a word.
        let kinds = theirs.iter().filter(|w| !letters(w).is_empty()).map(|w| has_letters(w));
        let same = if kinds.eq(mine.iter().map(|w| has_letters(w))) { wordy } else { named };
        let missing = mine.is_empty() || places(&same) == mine.len();
        let extra = places(&same) == 0 && is_stray(mine, out.last(), next_i == words.len());
        if missing || extra {
            let mut mine = mine.iter();
            for (word, same) in theirs.iter().zip(same) {
                match if same { mine.next() } else { None } {
                    Some(mine) => out.push(with_ends(mine, word)),
                    None if !has_letters(word) => out.push(word.to_string()),
                    None => {}
                }
            }
        } else {
            // Only what stands right beside a word they agree on has a sure place.
            let plain = |w: &&&str| !has_letters(w) && !mine.iter().any(|m| m.contains(char::is_numeric));
            let first = theirs.iter().take_while(plain).count();
            let last = theirs[first..].iter().rev().take_while(plain).count();
            let own = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
            out.extend(own(&theirs[..first]));
            out.extend(own(mine));
            out.extend(own(&theirs[theirs.len() - last..]));
        }
        if next_i < words.len() {
            out.push(with_ends(words[next_i], other[next_j]));
        }
        (i, j) = (next_i + 1, next_j + 1);
    }
    // A sign can stand at the end of one word for one reader, and before the next for the other.
    for k in 1..out.len() {
        let twice = out[k - 1].chars().last().filter(|c| !letters(&out[k - 1]).is_empty() && ".,،؛:".contains(*c));
        if let Some(rest) = twice.and_then(|c| out[k].strip_prefix(c)).map(str::to_owned) {
            out[k] = rest;
        }
    }
    // The same goes for the mark of a footnote.
    for k in 1..out.len() {
        let (before, mark) = (letters(&out[k - 1]), letters(&out[k]));
        let note = &before[without_note(&before).len()..];
        if note.is_empty() || note != mark {
            continue;
        }
        if out[k - 1].ends_with(char::is_numeric) && !out[k].ends_with(char::is_numeric) {
            out[k - 1] = without_note(&out[k - 1]).to_owned();
        } else {
            out[k].clear();
        }
    }
    out.retain(|w| !w.is_empty());
    in_brackets(out.join(" "), other)
}

/// `text` with the brackets that stand at the ends of the line.
fn in_brackets(mut text: String, other: &[&str]) -> String {
    // The brackets around a verse matter even where its words are hard to read.
    let opens = other.first().and_then(|w| w.chars().next()).filter(|c| "([{«﴿﴾".contains(*c));
    let closes = other.last().and_then(|w| w.chars().last()).filter(|c| ")]}»﴾﴿".contains(*c));
    if let Some(c) = opens.filter(|c| !text.starts_with(*c)) {
        text.insert(0, c);
    }
    if let Some(c) = closes.filter(|c| !text.ends_with(*c)) {
        text.push(c);
    }
    text
}

/// A single letter the other reader did not see, or the beginning of the line's last word once more.
fn is_stray(words: &[&str], before: Option<&String>, at_end: bool) -> bool {
    let [word] = words else { return false };
    let word = letters(word);
    let again = at_end && before.is_some_and(|b| letters(b).starts_with(&word)) && word.chars().count() < 4;
    !word.chars().any(char::is_numeric) && (word.chars().count() == 1 || again)
}

/// An Arabic word without the number of a footnote that is printed right after it, as in «العرب٢».
fn without_note(word: &str) -> &str {
    let rest = word.trim_end_matches(char::is_numeric);
    // More digits are a year or an amount.
    let short = word[rest.len()..].chars().count() < 3;
    if short && rest.chars().any(char::is_alphabetic) && is_rtl(rest) {
        rest
    } else {
        word
    }
}

/// `word` with the signs that `other` has before and after its letters. Brackets come only from `other`.
fn with_ends(word: &str, other: &str) -> String {
    fn parts(word: &str) -> (&str, &str, &str) {
        let sign = |c: char| !c.is_alphanumeric() && !is_mark(c) && c != 'ـ';
        let rest = word.trim_start_matches(sign);
        let core = without_note(rest.trim_end_matches(sign)).trim_end_matches(sign);
        (&word[..word.len() - rest.len()], core, &rest[core.len()..])
    }
    let ((before, core, after), (other_before, _, other_after)) = (parts(word), parts(other));
    let pick = |mine: &str, other: &str| match other {
        "" => mine.chars().filter(|c| !"()[]{}«»﴾﴿<>\"“”".contains(*c)).collect::<String>(),
        other => other.to_owned(),
    };
    format!("{}{core}{}", pick(before, other_before), pick(after, other_after))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_come_from_the_built_in_reader() {
        let mended = |text: &str, other: &str| with_signs(text, &other.split_whitespace().collect::<Vec<_>>());
        assert_eq!(
            mended("قال تعالى والله غفور رحيم", "قال تعالى: ﴿والله غفور رحيم﴾ (١)"),
            "قال تعالى: ﴿والله غفور رحيم﴾ (١)"
        );
        assert_eq!(mended("نعم يا سيدي .", "- نعم يا سيدى."), "- نعم يا سيدي.");
        assert_eq!(mended(") الغلط هنا", "( الغلط هنا )"), "( الغلط هنا )");
        // Another word keeps its letters and gets the signs around it.
        assert_eq!(mended("في كتاب الشعر قال", "في «كتاب الشعز» (٢) قال"), "في «كتاب الشعر» (٢) قال");
        assert_eq!(mended("من الرحمن ن الرحيم", "من الرحمن الرحيم"), "من الرحمن الرحيم");
        assert_eq!(mended("على الذّهبِ الذ", "على الذّهبِ"), "على الذّهبِ");
        // Words only one of them saw stay as they are.
        assert_eq!(mended("هذا كلام طويل آخر", "هذا (كلم آخر"), "هذا كلام طويل آخر");
        assert_eq!(mended("قال تعالى كلام طويل آخر", "قال تعالى (٢) كلمطويل آخر"), "قال تعالى (٢) كلام طويل آخر");
        assert_eq!(without_echoes("الرحمن ن الرحيم", &["الوحس", "الرحيم"]), "الرحمن الرحيم");
        assert_eq!(mended("سيد العَرَبْ هنا العدد 12", "سيد العرب٢ هنا، العدد 12"), "سيد العَرَبْ٢ هنا، العدد 12");
        assert_eq!(mended("نحن بدين (١) هنا", "نحن بدين(١) هنا"), "نحن بدين(١) هنا");
        assert_eq!(mended("نحن بدين(١) هنا", "نحن بدين (١) هنا"), "نحن بدين (١) هنا");
        assert_eq!(mended("لا شيء", "كلمة أخرى"), "لا شيء");
        assert_eq!(mended("اركبوا فيها بسم الله", "﴿اركبو قيها يسم﴾"), "﴿اركبوا فيها بسم الله﴾");
        // A sign before a word that the two read differently.
        assert_eq!(mended("ذرني اتركي وإياه", "٤ ذرني : اتركني . وإياه"), "٤ ذرني : اتركي . وإياه");
        assert_eq!(mended("هذا إيجابا. وقد", "هذا إيجابا . وقد"), "هذا إيجابا. وقد");
        assert_eq!(mended("هذا البيع, وقد", "هذا البيع ,وقد"), "هذا البيع, وقد");
        assert_eq!(mended("كيف أطرده", "ـ كيف أطرده"), "ـ كيف أطرده");
    }

    #[test]
    fn numbers_and_letters_are_the_arabic_ones() {
        let found = |y: f32, text: &str, confidence| Found {
            bbox: BBox::new(0., y, 100., y + 20.),
            text: text.into(),
            confidence,
            doubts: Vec::new(),
            guesses: Vec::new(),
            words: Vec::new(),
            role: None,
        };
        let line =
            |y: f32, text: &str| OnlineLine { bbox: BBox::new(0., y, 98., y + 19.), text: text.into(), role: None };
        let offline = [found(0., "في كتابك", 0.9), found(60., "- ٥٧ -", 0.76)];
        let out = mend(vec![line(0., "فی کتابک ۱۲"), line(60., "OA"), line(100., "A")], &offline);
        assert_eq!(out.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["في كتابك ١٢", "- ٥٧ -"]);
    }

    #[test]
    fn pieces_of_a_printed_line_are_put_together() {
        let found = |x0, y0, x1, y1, text: &str| Found {
            bbox: BBox::new(x0, y0, x1, y1),
            text: text.into(),
            confidence: 1.0,
            doubts: Vec::new(),
            guesses: Vec::new(),
            words: Vec::new(),
            role: None,
        };
        let piece =
            |x0, y0, x1, y1, text: &str| OnlineLine { bbox: BBox::new(x0, y0, x1, y1), text: text.into(), role: None };
        let offline = [
            found(0., 0., 300., 30., "هذا سطر واحد"),
            found(0., 40., 300., 70., "one line"),
            found(0., 140., 300., 170., "سطر ناقص هنا"),
        ];
        let pieces = vec![
            piece(0., 2., 90., 28., "واحد"),
            piece(150., 42., 290., 68., "line"),
            piece(100., 2., 298., 28., "هذا سطر"),
            piece(0., 42., 140., 68., "one"),
            piece(0., 100., 90., 128., "وحده"),
            piece(200., 142., 300., 168., "سطر"),
        ];
        let out = join_pieces(pieces, &offline);
        let texts: Vec<_> = out.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["هذا سطر واحد", "one line", "وحده"]);
        assert_eq!(out[0].bbox, BBox::new(0., 2., 298., 28.));
    }
}
