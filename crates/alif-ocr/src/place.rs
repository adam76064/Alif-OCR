//! Finds where on the page the lines of an AI service stand. The service only gives text, so its words are
//! laid over those the built-in reader found, which knows the places.

use crate::ai::AiLine;
use crate::combine::{common, letters};
use crate::lens::OnlineLine;
use crate::page::Found;
use alif_core::bidi::is_rtl;
use alif_core::order::{reading_order, typical_height};
use alif_core::{BBox, Role};
use std::collections::HashSet;

/// The words of one AI line that stand in one printed line.
struct Piece {
    line: usize,
    text: String,
    place: Option<usize>,
}

pub(crate) fn place(lines: Vec<AiLine>, offline: &[Found], width: f32, height: f32) -> Vec<OnlineLine> {
    let boxes: Vec<BBox> = offline.iter().map(|f| f.bbox).collect();
    let usual = typical_height(&boxes);
    let owners = owners(&lines, offline, usual);
    let mut pieces: Vec<Piece> = Vec::new();
    for (line, owners) in owners.iter().enumerate() {
        for (word, &place) in lines[line].text.split_whitespace().zip(owners) {
            match pieces.last_mut() {
                Some(p) if p.line == line && p.place == place => p.text = format!("{} {word}", p.text),
                _ => pieces.push(Piece { line, text: word.to_owned(), place }),
            }
        }
    }
    // What is left on both sides may still be the same line, read badly.
    let mut free: Vec<usize> = (0..offline.len()).filter(|&i| pieces.iter().all(|p| p.place != Some(i))).collect();
    for piece in pieces.iter_mut().filter(|p| p.place.is_none()) {
        let likeness = |i: usize| alike(&piece.text, &offline[i].text);
        let best = (0..free.len()).max_by(|&a, &b| likeness(free[a]).total_cmp(&likeness(free[b])));
        if let Some(at) = best.filter(|&at| likeness(free[at]) > 0.4) {
            piece.place = Some(free.swap_remove(at));
        }
    }
    // Some models say "Here is the text:" first.
    if pieces.first().is_some_and(|p| p.place.is_none() && p.text == lines[0].text && p.text.ends_with(':')) {
        pieces.remove(0);
    }
    // A lone dash or star that has no place is not worth a line.
    pieces.retain(|p| p.place.is_some() || p.text.contains(char::is_alphanumeric));
    // A model that marks titles and notes also means it when it marks nothing.
    let signs = lines.iter().any(|l| l.role.is_some());
    let mut out: Vec<(Option<usize>, OnlineLine)> = Vec::new();
    for (n, piece) in pieces.iter().enumerate() {
        let role = lines[piece.line].role.or(signs.then_some(Role::Body));
        if let Some((_, same)) = out.iter_mut().find(|(p, _)| p.is_some() && *p == piece.place) {
            same.text = format!("{} {}", same.text, piece.text);
            continue;
        }
        let bbox = piece.place.map_or_else(
            || {
                let before = out.last().map(|(_, l)| l.bbox);
                let after = pieces[n..].iter().find_map(|p| p.place).map(|i| boxes[i]);
                between(before, after, usual, width, height)
            },
            |i| boxes[i],
        );
        out.push((piece.place, OnlineLine { bbox, text: piece.text.clone(), role }));
    }
    out.into_iter().map(|(_, line)| line).collect()
}

/// The printed line and the word in it that a word of the AI met.
type Met = Option<(usize, usize)>;

/// For every word of every line, the printed line it stands in, if that is clear.
fn owners(lines: &[AiLine], offline: &[Found], usual: f32) -> Vec<Vec<Option<usize>>> {
    let words = |text: &str| text.split_whitespace().map(letters).collect::<Vec<_>>();
    let a: Vec<Vec<String>> = lines.iter().map(|l| words(&l.text)).collect();
    let b: Vec<Vec<String>> = offline.iter().map(|f| words(&f.text)).collect();
    let boxes: Vec<BBox> = offline.iter().map(|f| f.bbox).collect();
    // Text in columns, or the halves of verses and the cells of a table: the order that fits best is taken.
    let all: Vec<(usize, usize)> = (0..a.len()).flat_map(|l| (0..a[l].len()).map(move |k| (l, k))).collect();
    let none: Vec<Vec<Met>> = a.iter().map(|l| vec![None; l.len()]).collect();
    let in_order = |order: &[usize]| {
        let mut met = none.clone();
        tie(&mut met, &a, &b, &all, order);
        met
    };
    let count = |met: &Vec<Vec<Met>>| met.iter().flatten().flatten().count();
    let (columns, rows) = (in_order(&reading_order(&boxes, usual)), in_order(&row_order(offline)));
    let mut met = if count(&rows) > count(&columns) { rows } else { columns };
    // Blocks that the two still put in another order are looked for one by one.
    let taken: HashSet<usize> = met.iter().flatten().flatten().map(|m| m.0).collect();
    let mut left: Vec<usize> = (0..b.len()).filter(|i| !taken.contains(i)).collect();
    left.sort_by_key(|&i| std::cmp::Reverse(b[i].len()));
    for i in left {
        let y = boxes[i].center_y();
        let far = |l: usize| {
            let ys = met[l].iter().flatten().map(|m| (boxes[m.0].center_y() - y).abs());
            ys.min_by(f32::total_cmp)
        };
        let open = |l: usize| -> Vec<(usize, usize)> {
            (0..a[l].len()).filter(|&k| met[l][k].is_none() && !a[l][k].is_empty()).map(|k| (l, k)).collect()
        };
        let mut best: Option<(usize, f32, Vec<(usize, usize)>)> = None;
        for l in 0..a.len() {
            let own = far(l);
            // The other words of an AI line stand beside or just above or below.
            if own.is_some_and(|d| d > 2.5 * usual) {
                continue;
            }
            let open = open(l);
            let list: Vec<String> = open.iter().map(|&(l, k)| a[l][k].clone()).collect();
            let shared = common(&list, &b[i]).len();
            let near = || (0..l).rev().find_map(far).into_iter().chain((l + 1..a.len()).find_map(far));
            let distance = own.unwrap_or_else(|| near().min_by(f32::total_cmp).unwrap_or(0.0));
            if shared > 0 && best.as_ref().is_none_or(|b| shared > b.0 || shared == b.0 && distance < b.1) {
                best = Some((shared, distance, open));
            }
        }
        if let Some((_, _, open)) = best {
            tie(&mut met, &a, &b, &open, &[i]);
        }
    }
    met.iter().zip(lines).map(|(met, line)| fill(met, &line.text, &b)).collect()
}

/// Notes which of these words meet those of the printed lines, taken in this order.
fn tie(met: &mut [Vec<Met>], a: &[Vec<String>], b: &[Vec<String>], words: &[(usize, usize)], order: &[usize]) {
    let printed: Vec<(usize, usize)> = order.iter().flat_map(|&i| (0..b[i].len()).map(move |k| (i, k))).collect();
    let word = |list: &[Vec<String>], at: &[(usize, usize)]| -> Vec<String> {
        at.iter().map(|&(i, k)| list[i][k].clone()).collect()
    };
    for (x, y) in common(&word(a, words), &word(b, &printed)) {
        let (l, k) = words[x];
        if !a[l][k].is_empty() {
            met[l][k] = Some(printed[y]);
        }
    }
    drop_chance(met, b);
}

/// Row by row from the top, each row in the direction of its text.
fn row_order(offline: &[Found]) -> Vec<usize> {
    let mut ids: Vec<usize> = (0..offline.len()).collect();
    ids.sort_by(|&i, &j| offline[i].bbox.center_y().total_cmp(&offline[j].bbox.center_y()));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for i in ids {
        let b = &offline[i].bbox;
        match rows.last_mut() {
            Some(row) if offline[row[0]].bbox.overlap_y(b) > 0.5 * b.height().min(offline[row[0]].bbox.height()) => {
                row.push(i)
            }
            _ => rows.push(vec![i]),
        }
    }
    for row in &mut rows {
        row.sort_by(|&i, &j| offline[i].bbox.x0.total_cmp(&offline[j].bbox.x0));
        if row.iter().any(|&i| is_rtl(&offline[i].text)) {
            row.reverse();
        }
    }
    rows.concat()
}

/// A single common word such as من can meet by chance. A printed line only counts as part of an AI line
/// when a good share of the shorter one is in the other.
fn drop_chance(met: &mut [Vec<Met>], b: &[Vec<String>]) {
    for line in met {
        let places: HashSet<usize> = line.iter().flatten().map(|m| m.0).collect();
        for i in places {
            let count = line.iter().flatten().filter(|m| m.0 == i).count();
            if (count as f32) < 0.34 * line.len().min(b[i].len()) as f32 {
                line.iter_mut().filter(|m| m.is_some_and(|m| m.0 == i)).for_each(|m| *m = None);
            }
        }
    }
}

/// Words that met no other stand with their neighbours.
fn fill(line: &[Met], text: &str, b: &[Vec<String>]) -> Vec<Option<usize>> {
    let mut out: Vec<Option<usize>> = line.iter().map(|m| m.map(|m| m.0)).collect();
    // A stop belongs to what comes before it.
    let closes = |w: &str| w.chars().all(|c| ".…:،؛,;!؟?)]»".contains(c));
    let closing: Vec<bool> = text.split_whitespace().map(closes).collect();
    let mut k = 0;
    while k < line.len() {
        if line[k].is_some() {
            k += 1;
            continue;
        }
        let end = (k..line.len()).find(|&e| line[e].is_some()).unwrap_or(line.len());
        let before = k.checked_sub(1).and_then(|p| line[p]);
        let after = line.get(end).copied().flatten();
        // As many words as the printed line before still has room for.
        let room = match (before, after) {
            (Some(p), Some(q)) if p.0 != q.0 => (b[p.0].len() - p.1 - 1).max(closing[k] as usize).min(end - k),
            (Some(_), _) => end - k,
            (None, _) => 0,
        };
        for (n, place) in out[k..end].iter_mut().enumerate() {
            *place = if n < room { before } else { after }.map(|m| m.0);
        }
        k = end;
    }
    out
}

/// How much two lines look alike, from 0 to 1, by the pairs of letters they share.
fn alike(a: &str, b: &str) -> f32 {
    let pairs = |text: &str| {
        let all: Vec<char> = text.split_whitespace().flat_map(|w| letters(w).chars().collect::<Vec<_>>()).collect();
        let mut pairs: Vec<(char, char)> = all.windows(2).map(|p| (p[0], p[1])).collect();
        pairs.sort_unstable();
        pairs
    };
    let (a, mut b) = (pairs(a), pairs(b));
    let all = (a.len() + b.len()).max(1) as f32;
    let shared = a.iter().filter(|p| b.iter().position(|q| q == *p).map(|at| b.remove(at)).is_some()).count();
    2.0 * shared as f32 / all
}

/// A place for a line only the AI saw: under the line before it, or over the one after it.
fn between(before: Option<BBox>, after: Option<BBox>, usual: f32, width: f32, height: f32) -> BBox {
    let usual = if usual > 0.0 { usual } else { height / 40.0 };
    let (x0, x1, y0) = match (before, after) {
        (Some(b), _) => (b.x0, b.x1, b.y1),
        (None, Some(a)) => (a.x0, a.x1, a.y0 - usual),
        (None, None) => (0.1 * width, 0.9 * width, usual),
    };
    let y0 = y0.clamp(0.0, (height - usual).max(0.0));
    BBox::new(x0, y0, x1, y0 + usual)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(x0: f32, y: f32, x1: f32, text: &str) -> Found {
        Found {
            bbox: BBox::new(x0, y, x1, y + 20.),
            text: text.into(),
            confidence: 0.9,
            doubts: vec![],
            guesses: vec![],
            words: vec![],
            role: None,
        }
    }

    fn placed(lines: &[&str], offline: &[Found]) -> Vec<(f32, f32, String)> {
        let lines = lines.iter().map(|t| AiLine { text: t.to_string(), role: None }).collect();
        place(lines, offline, 600., 800.).into_iter().map(|l| (l.bbox.x0, l.bbox.y0, l.text)).collect()
    }

    #[test]
    fn lines_go_where_the_built_in_reader_saw_them() {
        let offline = [
            found(100., 60., 500., "وكان رجلا صالخا من اهل"),
            found(100., 20., 500., "جاء الرحل من المدينة"),
            found(100., 100., 500., "العلم والادب"),
        ];
        // The last two printed lines came back as one, with a word the other reader missed.
        let got = placed(&["جاء الرجل من المدينة", "وكان رجلًا صالحًا من أهل العلم والأدب الكبير"], &offline);
        let expected = [
            (100., 20., "جاء الرجل من المدينة"),
            (100., 60., "وكان رجلًا صالحًا من أهل"),
            (100., 100., "العلم والأدب الكبير"),
        ];
        assert_eq!(got, expected.map(|(x, y, t)| (x, y, t.to_string())));
    }

    #[test]
    fn a_line_only_the_ai_saw_stands_under_the_one_before() {
        let offline = [found(100., 20., 500., "السطر الأول هنا"), found(100., 100., 500., "السطر الثالث هناك")];
        let got = placed(&["السطر الأول هنا", "كلام لم يره أحد", "السطر الثالث هناك"], &offline);
        assert_eq!(got[1], (100., 40., "كلام لم يره أحد".to_string()));
        assert_eq!(placed(&["وحيد"], &[]).len(), 1);
        assert_eq!(placed(&["Here is the text:", "السطر الأول هنا"], &offline[..1]).len(), 1);
    }

    #[test]
    fn columns_in_another_order_and_badly_read_lines_are_found() {
        let offline = [
            found(320., 20., 580., "باب الصلاة وشروطها"),
            found(320., 50., 580., "وهي خمس في اليوم"),
            found(20., 20., 280., "باب الزكاة ومقدارها"),
            found(20., 50., 280., "وتجب علي الفني"),
        ];
        let lines = ["باب الزكاة ومقدارها", "وتجب على الغني", "باب الصلاة وشروطها", "وهي خمس في اليوم"];
        let got: Vec<_> = placed(&lines, &offline).into_iter().map(|l| (l.0, l.1)).collect();
        assert_eq!(got, [(20., 20.), (20., 50.), (320., 20.), (320., 50.)]);
        let bad = [found(0., 0., 100., "المجنمع")];
        assert_eq!(placed(&["المجتمع"], &bad)[0].1, 0.);
    }

    #[test]
    fn halves_of_a_verse_and_cells_keep_their_own_places() {
        let offline = [
            found(320., 20., 580., "قفا نبك من ذكرى حبيب ومنزل"),
            found(20., 20., 280., "بسقط اللوى بين الدخول فحومل"),
        ];
        let whole = ["قفا نبك من ذكرى حبيب ومنزل . بسقط اللوى بين الدخول فحومل"];
        let halves = ["قفا نبك من ذكرى حبيب ومنزل .", "بسقط اللوى بين الدخول فحومل"];
        assert_eq!(placed(&whole, &offline), placed(&halves, &offline));
    }
}
