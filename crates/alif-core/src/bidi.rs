//! The reader returns a line as printed, left to right. This turns it back into reading order.
//! Ported from Waraqa's `bidi.py` (Apache-2.0), which follows Unicode UAX #9.

use unicode_bidi::{bidi_class, BidiClass as B};

/// Visual (left-to-right, as printed) text to logical (reading) order.
pub fn logical_from_visual(visual: &str) -> String {
    let visual: Vec<char> = visual.chars().collect();
    logical_with_places(&visual).into_iter().map(|(c, _)| c).collect()
}

/// Reading order to visual (left-to-right, as printed) order.
pub fn visual_from_logical(text: &str) -> String {
    as_printed(&text.chars().collect::<Vec<_>>(), is_rtl(text) as u8).into_iter().collect()
}

/// The same as [`logical_from_visual`], and for each character its place in `visual`.
pub fn logical_with_places(visual: &[char]) -> Vec<Placed> {
    if !has_rtl(visual) {
        return visual.iter().copied().zip(0..).collect();
    }
    let [a, b, c] = [islands(visual, true), reverse_runs(visual), islands(visual, false)];
    let chars = [&a, &b, &c].map(|x| x.iter().map(|p| p.0).collect::<Vec<char>>());
    for base in [1u8, 0] {
        for (chars, candidate) in chars.iter().zip([&a, &b, &c]) {
            if as_printed(chars, base) == visual {
                return candidate.clone();
            }
        }
    }
    a
}

/// A character and its place in the line as printed.
pub type Placed = (char, usize);

/// Whether a paragraph should be laid out right to left.
pub fn is_rtl(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    if !has_rtl(&chars) {
        return false;
    }
    for &c in &chars {
        match bidi_class(c) {
            B::R | B::AL => return true,
            B::L => return false,
            _ => {}
        }
    }
    true
}

fn mirror(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        '‹' => '›',
        '›' => '‹',
        c => c,
    }
}

fn has_rtl(s: &[char]) -> bool {
    if s.iter().any(|&c| matches!(bidi_class(c), B::R | B::AL)) {
        return true;
    }
    if s.iter().any(|&c| bidi_class(c) == B::L) {
        return false;
    }
    s.iter().any(|&c| bidi_class(c) == B::AN || "،؛؟«»".contains(c))
}

fn as_printed(text: &[char], base: u8) -> Vec<char> {
    let levels = levels(text, base);
    visual_order(&levels).into_iter().map(|i| if levels[i] % 2 == 1 { mirror(text[i]) } else { text[i] }).collect()
}

/// (start, end) of each longest stretch of items that pass `test`.
fn runs<T>(items: &[T], test: impl Fn(&T) -> bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (k, item) in items.iter().enumerate() {
        match (test(item), start) {
            (true, None) => start = Some(k),
            (false, Some(s)) => {
                out.push((s, k));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, items.len()));
    }
    out
}

fn is_number(c: B) -> bool {
    matches!(c, B::EN | B::AN)
}

/// Numbers count as right to left when they sit beside neutral characters.
fn strong(c: B) -> Option<B> {
    match c {
        B::R | B::EN | B::AN => Some(B::R),
        B::L => Some(B::L),
        _ => None,
    }
}

/// Embedding level of each character. The rule names are those of UAX #9.
fn levels(text: &[char], base: u8) -> Vec<u8> {
    let n = text.len();
    let types: Vec<B> = text.iter().map(|&c| bidi_class(c)).collect();
    let real: Vec<usize> = (0..n).filter(|&i| types[i] != B::BN).collect(); // X9
    let mut t: Vec<B> = real.iter().map(|&i| types[i]).collect();
    let sos = if base % 2 == 1 { B::R } else { B::L };

    for k in 0..t.len() {
        if t[k] == B::NSM {
            t[k] = if k > 0 { t[k - 1] } else { sos }; // W1
        }
    }
    let mut last = sos;
    for x in t.iter_mut() {
        match *x {
            B::R | B::L | B::AL => last = *x,
            B::EN if last == B::AL => *x = B::AN, // W2
            _ => {}
        }
    }
    for x in t.iter_mut().filter(|x| **x == B::AL) {
        *x = B::R; // W3
    }
    for k in 1..t.len().saturating_sub(1) {
        if t[k] == B::ES && t[k - 1] == B::EN && t[k + 1] == B::EN {
            t[k] = B::EN; // W4
        } else if t[k] == B::CS && t[k - 1] == t[k + 1] && is_number(t[k - 1]) {
            t[k] = t[k - 1];
        }
    }
    for (s, e) in runs(&t, |x| *x == B::ET) {
        if (s > 0 && t[s - 1] == B::EN) || (e < t.len() && t[e] == B::EN) {
            t[s..e].fill(B::EN); // W5
        }
    }
    let mut last = sos;
    for x in t.iter_mut() {
        match *x {
            B::ES | B::ET | B::CS => *x = B::ON, // W6
            B::R | B::L => last = *x,
            B::EN if last == B::L => *x = B::L, // W7
            _ => {}
        }
    }
    let chars: Vec<char> = real.iter().map(|&i| text[i]).collect();
    for (open, close) in bracket_pairs(&chars, &t) {
        let inside: Vec<B> = t[open + 1..close].iter().filter_map(|&x| strong(x)).collect(); // N0
        if inside.is_empty() {
            continue;
        }
        let direction =
            if inside.contains(&sos) { sos } else { t[..open].iter().rev().find_map(|&x| strong(x)).unwrap_or(sos) };
        t[open] = direction;
        t[close] = direction;
    }
    for (s, e) in runs(&t, |x| matches!(x, B::B | B::S | B::WS | B::ON)) {
        let side = |x: B| strong(x).unwrap_or(x); // N1, N2
        let before = if s > 0 { side(t[s - 1]) } else { sos };
        let after = if e < t.len() { side(t[e]) } else { sos };
        t[s..e].fill(if before == after { before } else { sos });
    }

    let mut levels = vec![base; n];
    for (&i, &x) in real.iter().zip(&t) {
        levels[i] = base // I1, I2
            + if base.is_multiple_of(2) {
                match x {
                    B::R => 1,
                    B::AN | B::EN => 2,
                    _ => 0,
                }
            } else {
                u8::from(matches!(x, B::L | B::EN | B::AN))
            };
    }
    for i in 0..n {
        if types[i] == B::BN {
            levels[i] = if i > 0 { levels[i - 1] } else { levels.get(1).copied().unwrap_or(base) };
        }
    }
    for i in (0..n).rev() {
        if !matches!(types[i], B::WS | B::BN) {
            break;
        }
        levels[i] = base; // L1
    }
    levels
}

/// L2: character positions in left-to-right display order.
fn visual_order(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let Some(&lowest) = levels.iter().filter(|l| **l % 2 == 1).min() else {
        return order;
    };
    let highest = levels.iter().copied().max().unwrap_or(0);
    for level in (lowest..=highest).rev() {
        for (s, e) in runs(&order, |&i| levels[i] >= level) {
            order[s..e].reverse();
        }
    }
    order
}

fn closing(c: char) -> Option<char> {
    match c {
        '(' | '[' | '{' => Some(mirror(c)),
        _ => None,
    }
}

fn bracket_pairs(chars: &[char], types: &[B]) -> Vec<(usize, usize)> {
    let mut stack: Vec<(char, usize)> = Vec::new();
    let mut pairs = Vec::new();
    for (k, &c) in chars.iter().enumerate() {
        if types[k] != B::ON {
            continue;
        }
        if let Some(close) = closing(c) {
            if stack.len() < 63 {
                stack.push((close, k));
            }
        } else if let Some(depth) = stack.iter().rposition(|&(close, _)| close == c) {
            pairs.push((stack[depth].1, k));
            stack.truncate(depth);
        }
    }
    pairs.sort_unstable();
    pairs
}

/// Candidate: reverse the whole line, then restore its left-to-right runs.
fn reverse_runs(visual: &[char]) -> Vec<Placed> {
    let mut out: Vec<Placed> = visual.iter().enumerate().rev().map(|(i, &c)| (mirror(c), i)).collect();
    let levels = levels(&out.iter().map(|p| p.0).collect::<Vec<_>>(), 1);
    for (s, e) in runs(&levels, |l| l % 2 == 0) {
        out[s..e].reverse();
        for (c, _) in &mut out[s..e] {
            *c = mirror(*c);
        }
    }
    out
}

/// Candidate: reverse the line but keep each left-to-right stretch (Latin words, numbers and
/// the punctuation between them) together and in its own order.
fn islands(visual: &[char], digits_join: bool) -> Vec<Placed> {
    #[derive(PartialEq, Clone, Copy)]
    enum Kind {
        Ltr,
        Digit,
        Rtl,
        Neutral,
    }
    let kinds: Vec<Kind> = visual
        .iter()
        .map(|&c| match bidi_class(c) {
            B::L => Kind::Ltr,
            B::EN | B::AN if digits_join => Kind::Ltr,
            B::EN | B::AN => Kind::Digit,
            B::R | B::AL => Kind::Rtl,
            _ => Kind::Neutral,
        })
        .collect();
    let mut tokens: Vec<Vec<Placed>> = Vec::new();
    let mut i = 0;
    while i < visual.len() {
        let k = kinds[i];
        if k != Kind::Ltr && k != Kind::Digit {
            tokens.push(vec![(mirror(visual[i]), i)]);
            i += 1;
            continue;
        }
        let mut last = i;
        for (j, &kj) in kinds.iter().enumerate().skip(i) {
            if kj == k {
                last = j;
            } else if kj != Kind::Neutral {
                break;
            }
        }
        // A stretch that opens a bracket also takes its closing bracket.
        while last + 1 < visual.len()
            && matches!(visual[last + 1], ')' | ']' | '}')
            && open_brackets(&visual[i..=last]) > 0
        {
            last += 1;
        }
        tokens.push((i..=last).map(|k| (visual[k], k)).collect());
        i = last + 1;
    }
    tokens.into_iter().rev().flatten().collect()
}

fn open_brackets(s: &[char]) -> i32 {
    s.iter()
        .map(|c| match c {
            '(' | '[' | '{' => 1,
            ')' | ']' | '}' => -1,
            _ => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_reference_on_mixed_lines() {
        let cases: Vec<(String, String)> = serde_json::from_str(include_str!("../tests/data/bidi.json")).unwrap();
        assert!(cases.len() > 400);
        for (visual, logical) in cases {
            assert_eq!(logical_from_visual(&visual), logical, "visual: {visual:?}");
            let chars: Vec<char> = visual.chars().collect();
            let mut places: Vec<usize> = logical_with_places(&chars)
                .into_iter()
                .map(|(c, i)| {
                    assert!(c == chars[i] || c == mirror(chars[i]));
                    i
                })
                .collect();
            places.sort_unstable();
            assert!(places.into_iter().eq(0..chars.len()));
        }
    }

    #[test]
    fn paragraph_direction_follows_the_first_strong_letter() {
        assert!(is_rtl("١- قال word"));
        assert!(is_rtl("«١٢»"));
        assert!(!is_rtl("The word كتاب"));
        assert!(!is_rtl("2026"));
    }
}
