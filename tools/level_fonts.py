"""Makes app/ui/src/level: copies of the window's Arabic fonts for WebKit on Linux.

    pip install "fonttools[woff]" uharfbuzz
    python tools/level_fonts.py            makes them again from the fonts in app/ui/node_modules
    python tools/level_fonts.py words.txt  also compares both on every word of a text

A font says how far up or down each mark goes: a fatha higher over a lam than over a dal. WebKitGTK up to
2.54 forgets that. It draws a whole word at the height of its last mark, so words with tashkeel stand higher
or lower than their line, and in some fonts a kasra looks like a fatha. (Repaired in WebKit's own source,
buildTextBlob in FontSkia.cpp, for the versions after 2.54. Then these copies can go.)

In the copies no mark has to move. Every mark has a glyph for each height it is needed at, and the feature
"mset", which is made for this, puts the right one after each letter.
"""

import collections
import concurrent.futures
import copy
import io
import itertools
import pathlib
import re
import sys

import uharfbuzz as hb
from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables import otTables as ot
from fontTools.ttLib.tables._g_l_y_f import Glyph, GlyphComponent

HOME = pathlib.Path(__file__).parent.parent
FROM, TO = HOME / "app/ui/node_modules/@fontsource", HOME / "app/ui/src/level"
PLAIN = HOME / "crates/alif-core/data/quran-simple-plain.txt"
FONTS = {
    "amiri": [400, 700],
    "noto-naskh-arabic": [400, 700],
    "scheherazade-new": [400, 700],
    "ibm-plex-sans-arabic": [400, 600],
}

LETTERS = "ءآأؤإئابةتثجحخدذرزسشصضطظعغفقكلمنهوىيـٱپچژگکیۥۦ"
VOWELS = "\u064b\u064c\u064d\u064e\u064f\u0650\u0652\u06e1"
SHADDA, DAGGER, MADDA = "\u0651", "\u0670", "\u0653"
# Signs of the Quran and rarer marks. These have fewer heights, so that the files stay small.
SIGNS = "\u0610\u0611\u0612\u0613\u0656\u0657\u065e\u06d6\u06d7\u06d8\u06da\u06db\u06dc\u06df\u06e0\u06e2\u06e4\u06e7\u06e8\u06ec\u06ed"


def sequences():
    """The marks that can stand on one letter."""
    some = lambda marks: ["", *marks]
    for hamza, shadda, vowel, last in itertools.product(some("\u0654\u0655"), some(SHADDA), some(VOWELS), some([DAGGER, MADDA, DAGGER + MADDA])):
        yield hamza + shadda + vowel + last
    for shadda, vowel, sign in itertools.product(some(SHADDA), some(VOWELS + DAGGER + "\u0656\u0657\u065e"), SIGNS):
        yield shadda + vowel + sign


# Shaping.

def shaper(font):
    data, font.flavor = io.BytesIO(), None
    font.save(data)
    hb_font, names = hb.Font(hb.Face(data.getvalue())), font.getGlyphOrder()

    def shape(text):
        """The glyphs in the order of reading, with their places: name, letter, x, y, advance."""
        buffer = hb.Buffer()
        buffer.add_str(text)
        buffer.direction, buffer.script, buffer.language = "rtl", "Arab", "ar"
        hb.shape(hb_font, buffer)
        out = [(names[i.codepoint], i.cluster, p.x_offset, p.y_offset, p.x_advance) for i, p in zip(buffer.glyph_infos, buffer.glyph_positions)]
        return out[::-1]

    return shape


# Parts of font tables.

def coverage(font, glyphs):
    out = ot.Coverage()
    out.glyphs = sorted(set(glyphs), key=font.getGlyphID)
    return out


def classes(cls, of):
    out = cls()
    out.classDefs = of
    return out


def lookup(kind, tables, flag=0):
    out = ot.Lookup()
    out.LookupType, out.LookupFlag, out.SubTable, out.SubTableCount = kind, flag, tables, len(tables)
    return out


def single(mapping):
    table = ot.SingleSubst()
    table.mapping = mapping
    return lookup(1, [table])


def call(index):
    out = ot.SubstLookupRecord()
    out.SequenceIndex, out.LookupListIndex = 0, index
    return out


def unwrap(table, extension):
    for l in table.LookupList.Lookup:
        if l.LookupType == extension:
            l.SubTable = [s.ExtSubTable for s in l.SubTable]
            l.LookupType = l.SubTable[0].LookupType


def add_feature(table, tag, index):
    record = ot.FeatureRecord()
    record.FeatureTag, record.Feature = tag, ot.Feature()
    record.Feature.FeatureParams, record.Feature.LookupListIndex, record.Feature.LookupCount = None, [index], 1
    features = table.FeatureList.FeatureRecord
    old = list(features)
    features.append(record)
    features.sort(key=lambda r: r.FeatureTag)
    place = {id(r): k for k, r in enumerate(features)}
    for script in table.ScriptList.ScriptRecord:
        for system in [script.Script.DefaultLangSys, *(r.LangSys for r in script.Script.LangSysRecord)]:
            if system:
                system.FeatureIndex = sorted([place[id(old[k])] for k in system.FeatureIndex] + [place[id(record)]])
                system.FeatureCount = len(system.FeatureIndex)
                if system.ReqFeatureIndex != 0xFFFF:
                    system.ReqFeatureIndex = place[id(old[system.ReqFeatureIndex])]


def insert_lookup(table, at, new):
    """Puts a lookup before another, in the same features."""
    def later(k):
        return k + (k >= at)

    for record in table.FeatureList.FeatureRecord:
        feature = record.Feature
        feature.LookupListIndex = sorted([later(k) for k in feature.LookupListIndex] + ([at] if at in feature.LookupListIndex else []))
        feature.LookupCount = len(feature.LookupListIndex)
    for l in table.LookupList.Lookup:
        for s in l.SubTable:
            if l.LookupType in (5, 6):
                assert s.Format == 3, "a kind of rule this tool does not know"
                for record in s.SubstLookupRecord:
                    record.LookupListIndex = later(record.LookupListIndex)
    table.LookupList.Lookup.insert(at, new)


def add_glyphs(font, new):
    """Copies of marks, {name: (mark, how much higher)}, which everything but the letters' own rules treats as that mark."""
    font.setGlyphOrder(font.getGlyphOrder() + list(new))
    glyf, hmtx, gdef = font["glyf"], font["hmtx"], font["GDEF"].table
    copies = {}
    for name, (mark, up) in new.items():
        part = GlyphComponent()
        part.glyphName, part.x, part.y, part.flags = mark, 0, up, 2
        glyph = Glyph()
        glyph.numberOfContours, glyph.components = -1, [part]
        if glyf[mark].numberOfContours == 0:
            glyph = Glyph()
        glyf.glyphs[name], hmtx[name] = glyph, hmtx[mark]
        copies.setdefault(mark, []).append((name, up))
    glyf.glyphOrder = font.getGlyphOrder()

    def cover(cov, *arrays, make=None):
        """Adds the copies to a list of glyphs, and to the lists that go with it."""
        rows = list(zip(cov.glyphs, *arrays))
        for row in list(rows):
            rows += [(name, *(make(a, up) if make else a for a in row[1:])) for name, up in copies.get(row[0], [])]
        rows.sort(key=lambda row: font.getGlyphID(row[0]))
        cov.glyphs = [row[0] for row in rows]
        for k, array in enumerate(arrays):
            array[:] = [row[k + 1] for row in rows]

    def classify(definition):
        if definition:
            for mark, group in copies.items():
                if mark in definition.classDefs:
                    definition.classDefs.update({name: definition.classDefs[mark] for name, _ in group})

    def raised(record, up):
        out = copy.deepcopy(record)
        for anchor in [out.MarkAnchor] if hasattr(out, "MarkAnchor") else out.Mark2Anchor:
            if anchor:
                anchor.YCoordinate += up
        return out

    classify(gdef.GlyphClassDef)
    classify(gdef.MarkAttachClassDef)
    for cov in gdef.MarkGlyphSetsDef.Coverage if getattr(gdef, "MarkGlyphSetsDef", None) else []:
        cover(cov)
    for l in font["GPOS"].table.LookupList.Lookup:
        for s in l.SubTable:
            if l.LookupType == 1:
                cover(s.Coverage, *([s.Value] if s.Format == 2 else []))
            elif l.LookupType == 2 and s.Format == 2:
                cover(s.Coverage)
                classify(s.ClassDef1)
                classify(s.ClassDef2)
            elif l.LookupType == 2:
                cover(s.Coverage, s.PairSet)
                for pairs in s.PairSet:
                    pairs.PairValueRecord += [with_second(r, name) for r in pairs.PairValueRecord for name, _ in copies.get(r.SecondGlyph, [])]
                    pairs.PairValueRecord.sort(key=lambda r: font.getGlyphID(r.SecondGlyph))
            elif l.LookupType in (4, 5):
                cover(s.MarkCoverage, s.MarkArray.MarkRecord, make=raised)
            elif l.LookupType == 6:
                cover(s.Mark1Coverage, s.Mark1Array.MarkRecord, make=raised)
                cover(s.Mark2Coverage, s.Mark2Array.Mark2Record, make=raised)
            elif l.LookupType == 8 and s.Format == 3:
                for cov in s.BacktrackCoverage + s.InputCoverage + s.LookAheadCoverage:
                    cover(cov)
            elif l.LookupType == 8:
                named = [s.Coverage.glyphs, s.BacktrackClassDef.classDefs, s.InputClassDef.classDefs, s.LookAheadClassDef.classDefs]
                assert s.Format == 2 and not any(mark in part for mark in copies for part in named), "a kind of rule this tool does not know"


def with_second(record, glyph):
    out = copy.copy(record)
    out.SecondGlyph = glyph
    return out


# The work itself.

def tell_parts(font):
    """In a font that draws lam and alef as one glyph, a mark on the lam becomes another glyph than one on the alef."""
    gsub, gpos = font["GSUB"].table, font["GPOS"].table
    joined = {g for l in gpos.LookupList.Lookup if l.LookupType == 5 for s in l.SubTable
              for g, a in zip(s.LigatureCoverage.glyphs, s.LigatureArray.LigatureAttach) if len(a.ComponentRecord) == 2}
    if not joined:
        return joined
    marks = sorted({g for l in gpos.LookupList.Lookup if l.LookupType == 5 for s in l.SubTable for g in s.MarkCoverage.glyphs}, key=font.getGlyphID)
    first = {mark: mark + ".1" for mark in marks}
    add_glyphs(font, {name: (mark, 0) for mark, name in first.items()})

    # Between its two letters.
    at = next(k for k, l in enumerate(gsub.LookupList.Lookup) if l.LookupType == 4 and any(x.LigGlyph in joined for s in l.SubTable for group in s.ligatures.values() for x in group))
    after = {}
    for s in gsub.LookupList.Lookup[at].SubTable:
        for a, group in s.ligatures.items():
            after.setdefault(a, set()).update(x.Component[0] for x in group if len(x.Component) == 1)
    starts = {}
    for a, ends in after.items():
        starts.setdefault(frozenset(ends), []).append(a)
    gsub.LookupList.Lookup.append(single(first))
    any_mark, rules = marks + list(first.values()), []
    for ends, begins in starts.items():
        for before, behind in ((0, 0), (0, 1), (1, 0), (0, 2), (1, 1), (2, 0)):
            rule = ot.ChainContextSubst()
            rule.Format = 3
            rule.BacktrackCoverage = [coverage(font, any_mark) for _ in range(before)] + [coverage(font, begins)]
            rule.InputCoverage = [coverage(font, marks)]
            rule.LookAheadCoverage = [coverage(font, any_mark) for _ in range(behind)] + [coverage(font, ends)]
            # The lookup that changes the mark is the last one, also once this one stands before it.
            rule.SubstLookupRecord = [call(len(gsub.LookupList.Lookup))]
            rules.append(rule)
    insert_lookup(gsub, at, lookup(6, rules))
    for l in gsub.LookupList.Lookup[at + 1:-1]:
        for s in l.SubTable:
            if l.LookupType in (5, 6):
                for cov in (s.Coverage if l.LookupType == 5 else s.BacktrackCoverage + s.InputCoverage + s.LookAheadCoverage):
                    cov.glyphs = coverage(font, cov.glyphs + [first[g] for g in cov.glyphs if g in first]).glyphs
            elif l.LookupType == 1:
                s.mapping.update({first[g]: first.get(to, to) for g, to in list(s.mapping.items()) if g in first})
            elif l.LookupType == 2:
                s.mapping.update({first[g]: [first.get(x, x) for x in to] for g, to in list(s.mapping.items()) if g in first})

    # Each kind has a place of its own on the joined glyph, and marks of different letters do not stand on each other.
    for l in gpos.LookupList.Lookup:
        if l.LookupType == 5:
            tables = []
            for s in l.SubTable:
                for part, mine in enumerate((set(first.values()), set(marks))):
                    table = ot.MarkBasePos()
                    table.Format, table.ClassCount = 1, s.ClassCount
                    kept = [(g, r) for g, r in zip(s.MarkCoverage.glyphs, s.MarkArray.MarkRecord) if g in mine]
                    table.MarkCoverage, table.MarkArray = coverage(font, [g for g, _ in kept]), ot.MarkArray()
                    table.MarkArray.MarkRecord = [copy.deepcopy(r) for _, r in kept]
                    table.BaseCoverage, table.BaseArray = coverage(font, s.LigatureCoverage.glyphs), ot.BaseArray()
                    table.BaseArray.BaseRecord = []
                    for attach in s.LigatureArray.LigatureAttach:
                        record = ot.BaseRecord()
                        record.BaseAnchor = copy.deepcopy(attach.ComponentRecord[-part].LigatureAnchor)
                        table.BaseArray.BaseRecord.append(record)
                    tables.append(table)
            l.LookupType, l.SubTable, l.SubTableCount = 4, tables, len(tables)
        elif l.LookupType == 6:
            for s in l.SubTable:
                count, mine = s.ClassCount, set(first.values())
                s.ClassCount = 2 * count
                for g, record in zip(s.Mark1Coverage.glyphs, s.Mark1Array.MarkRecord):
                    record.Class += count * (g in mine)
                for g, record in zip(s.Mark2Coverage.glyphs, s.Mark2Array.Mark2Record):
                    none = [None] * count
                    record.Mark2Anchor = none + record.Mark2Anchor if g in mine else record.Mark2Anchor + none
    return joined


def round_heights(font, step):
    """Few heights are enough: a hundredth of the size of the letters is not seen."""
    near = lambda y: step * round(y / step)
    kinds = font["GDEF"].table.GlyphClassDef.classDefs
    for l in font["GPOS"].table.LookupList.Lookup:
        for s in l.SubTable:
            anchors = []
            if l.LookupType in (4, 5):
                anchors += [r.MarkAnchor for r in s.MarkArray.MarkRecord]
                records = s.BaseArray.BaseRecord if l.LookupType == 4 else [c for a in s.LigatureArray.LigatureAttach for c in a.ComponentRecord]
                anchors += [a for r in records for a in (r.BaseAnchor if l.LookupType == 4 else r.LigatureAnchor)]
            elif l.LookupType == 6:
                anchors += [r.MarkAnchor for r in s.Mark1Array.MarkRecord] + [a for r in s.Mark2Array.Mark2Record for a in r.Mark2Anchor]
            elif l.LookupType == 1 and any(kinds.get(g) == 3 for g in s.Coverage.glyphs):
                # A few rules move a mark away from its neighbour. That is given up.
                for value in [s.Value] if s.Format == 1 else s.Value:
                    if getattr(value, "YPlacement", 0):
                        value.YPlacement = 0
            for anchor in filter(None, anchors):
                assert anchor.Format == 1
                anchor.YCoordinate = near(anchor.YCoordinate)


class Heights:
    """What the font says about marks: which glyph each one stands on, and how high."""

    def __init__(self, font):
        self.kinds, self.on = {}, {}
        table = font["GPOS"].table
        for number in sorted({k for r in table.FeatureList.FeatureRecord for k in r.Feature.LookupListIndex}):
            l = table.LookupList.Lookup[number]
            for s in l.SubTable:
                if l.LookupType in (4, 5):
                    marks, records = s.MarkCoverage.glyphs, s.MarkArray.MarkRecord
                    if l.LookupType == 4:
                        places = [(g, r.BaseAnchor) for g, r in zip(s.BaseCoverage.glyphs, s.BaseArray.BaseRecord)]
                    else:
                        places = [(g, a.ComponentRecord[-1].LigatureAnchor) for g, a in zip(s.LigatureCoverage.glyphs, s.LigatureArray.LigatureAttach)]
                elif l.LookupType == 6:
                    marks, records = s.Mark1Coverage.glyphs, s.Mark1Array.MarkRecord
                    places = [(g, r.Mark2Anchor) for g, r in zip(s.Mark2Coverage.glyphs, s.Mark2Array.Mark2Record)]
                else:
                    continue
                part = len(self.on)
                self.on[part] = {(g, k): a.YCoordinate for g, anchors in places for k, a in enumerate(anchors) if a}
                for g, r in zip(marks, records):
                    self.kinds.setdefault(g, []).append((part, r.Class, r.MarkAnchor.YCoordinate))

    def group(self, mark):
        """Marks of one group stand on the same places."""
        return tuple((part, k) for part, k, _ in self.kinds.get(mark, []))

    def place(self, mark, glyph):
        """Where the mark stands on a glyph: the rule that counts, which is the last one, and the height there."""
        return next(((part, self.on[part][glyph, k]) for part, k, _ in reversed(self.kinds.get(mark, [])) if (glyph, k) in self.on[part]), None)

    def own(self, mark, part):
        return next(y for p, _, y in self.kinds[mark] if p == part)


def reachable(font):
    """The glyphs that these letters and marks can become."""
    data = io.BytesIO()
    font.save(data)
    small, options = TTFont(data), subset.Options()
    options.layout_features = ["*"]
    work = subset.Subsetter(options)
    work.populate(text=LETTERS + "".join(sequences()))
    names = small.getGlyphOrder()
    work.subset(small)
    kept = set(small.getGlyphOrder())
    return {g for g, there in zip(font.getGlyphOrder(), names) if there in kept}


def level(font):
    """Gives every mark a glyph for each of its heights, and the rules that choose among them."""
    gsub, gdef = font["GSUB"].table, font["GDEF"].table
    unwrap(gsub, 7)
    unwrap(font["GPOS"].table, 9)
    round_heights(font, font["head"].unitsPerEm // 100)
    joined = tell_parts(font)
    heights, shape = Heights(font), shaper(font)
    is_mark = {g for g, k in gdef.GlyphClassDef.classDefs.items() if k == 3}
    step = font["head"].unitsPerEm // 100
    signs = {font.getBestCmap().get(ord(c)) for c in SIGNS}
    signs |= {f"{g}.1" for g in signs}

    def rise(mark, part, y):
        up = y - heights.own(mark, part)
        return 5 * step * round(up / step / 5) if mark in signs else up

    def clusters(text):
        """Each letter's glyph with the marks after it."""
        out = []
        for glyph, *_ in shape(text):
            if glyph not in is_mark:
                out.append((glyph,))
            elif out:
                out[-1] += (glyph,)
        return out

    # Every form of every letter, with the marks that are part of it, as the dots are in one of the fonts.
    letters = {c for word in itertools.product(LETTERS, repeat=3) for c in clusters("".join(word))}
    letters |= {(g,) for g in reachable(font) - is_mark - {c[0] for c in letters}}
    # Every row of marks.
    rows = set()
    for text, at in (("ب", 1), ("ببب", 2), ("ل", 1), ("ا", 1), ("ححح", 1)):
        own = len(clusters(text)[at - 1])
        rows |= {clusters(text[:at] + marks + text[at:])[at - 1][own:] for marks in sequences()}
    if parts := {g for g in font.getGlyphOrder() if g.endswith(".1")}:
        rows |= {tuple(f"{g}.1" for g in row) for row in rows if all(f"{g}.1" in parts for g in row)}

    # What stands before each mark, and the height it then needs.
    name = lambda mark, up: f"{mark}.y{up}" if up else mark
    new, rules, through, deepest = {}, {}, {}, 0
    # The heights that a text needs most are looked for first.
    often = collections.Counter(c[0] for word in set(PLAIN.read_text().split()) for c in clusters(word))
    use = collections.Counter()
    for letter, row in itertools.product(sorted(letters), sorted(rows)):
        if parts.intersection(row) and letter[0] not in joined:
            continue
        chain = []
        for mark in letter[1:] + row:
            group, skipped = heights.group(mark), []
            under, up = letter[0], 0
            for other, high in reversed(chain):
                if heights.place(mark, other):
                    under, up = other, high
                    break
                skipped.append(other)
            place = heights.place(mark, under)
            if not place:
                chain.append((mark, 0))
                continue
            part, y = place
            through.setdefault(group, set()).update(skipped)
            deepest = max(deepest, len(skipped))
            rules.setdefault(group, {})[name(under, up)] = (part, y + up)
            use[group, (part, y + up)] += often[letter[0]] / 9 ** len(row)
            up = rise(mark, part, y + up)
            if up:
                new[name(mark, up)] = (mark, up)
            chain.append((mark, up))
    # Marks on the second letter of a joined pair come after those on the first.
    if parts:
        for group, places in rules.items():
            if not any(heights.group(g) == group for g in parts):
                through.setdefault(group, set()).update(parts)
        deepest += 2
    add_glyphs(font, new)

    tables, lookups = [], gsub.LookupList.Lookup
    copies = {}
    for glyph, (mark, up) in new.items():
        copies.setdefault(mark, []).append(glyph)
    for group, places in rules.items():
        marks = [m for m in heights.kinds if heights.group(m) == group]
        kinds, chosen = {}, []
        for place in sorted(set(places.values()), key=lambda place: (-use[group, place], place)):
            part, y = place
            swap = {m: name(m, rise(m, part, y)) for m in marks}
            swap = {m: to for m, to in swap.items() if to in new}
            if swap:
                lookups.append(single(swap))
            kinds[place] = len(kinds) + 2
            chosen.append((kinds[place], [call(len(lookups) - 1)] if swap else []))
        table = ot.ChainContextSubst()
        table.Format, table.Coverage = 2, coverage(font, marks)
        skip = {g for m in through.get(group, ()) for g in (m, *copies.get(m, []))}
        back = {g: 1 for g in skip} | {g: kinds[p] for g, p in places.items()}
        table.BacktrackClassDef = classes(ot.BacktrackClassDef, back)
        table.InputClassDef, table.LookAheadClassDef = classes(ot.InputClassDef, {}), classes(ot.LookAheadClassDef, {})
        rule_set = ot.ChainSubClassSet()
        rule_set.ChainSubClassRule = []
        for skipped in range(deepest + 1 if skip else 1):
            for kind, change in chosen:
                rule = ot.ChainSubClassRule()
                rule.Backtrack, rule.Input, rule.LookAhead = [1] * skipped + [kind], [], []
                rule.SubstLookupRecord = change
                rule_set.ChainSubClassRule.append(rule)
        table.ChainSubClassSet = [rule_set]
        tables.append(table)
    lookups.append(lookup(6, tables))
    add_feature(gsub, "mset", len(lookups) - 1)
    return new


def rename(font, name):
    """The licence keeps the names of some of these fonts for the originals."""
    table = font["name"]
    for number in (1, 3, 4, 6, 16):
        for record in [r for r in table.names if r.nameID == number]:
            record.string = name.replace(" ", "") if number == 6 else name


def compare(old, new, copies, words):
    """How far the marks of the copy are from those of the original, in hundredths of the size of the letters."""
    size = old["head"].unitsPerEm / 100
    before, after = shaper(old), shaper(new)
    marks = moved = 0
    far, other = [], []
    for word in words:
        a, b = before(word), after(word)
        plain = [copies.get(g, (g, 0)) for g, *_ in b]
        if [(g, wide) for g, *_, wide in a] != [(g.removesuffix(".1"), wide) for (g, _), (*_, wide) in zip(plain, b)]:
            other.append(word)
            continue
        for (_, _, x, y, _), (_, up), (_, _, x2, y2, _) in zip(a, plain, b):
            marks += 1
            moved += y2 != 0
            off = max(abs(x - x2), abs(y - y2 - up), abs(y2)) / size
            if off > 2:
                far.append((round(off), word))
    return (f"  {len(words)} words of {marks} glyphs: {moved} still move, {len(far)} are more than 2/100 away, {len(other)} words have other glyphs\n"
            f"  {sorted(far, reverse=True)[:6]} {other[:6]}")


def make(job):
    family, weight, words = job
    file = FROM / f"{family}/files/{family}-arabic-{weight}-normal.woff2"
    old, new = TTFont(file), TTFont(file, recalcTimestamp=False)
    copies = level(new)
    report = compare(old, new, copies, words) if words else ""
    rename(new, "Alif Level " + family[0].upper())
    new.flavor = "woff2"
    new.save(TO / f"{family}-{weight}.woff2")
    face = (FROM / f"{family}/arabic-{weight}.css").read_text()
    face = re.sub(r"url\(.*?\) format\(.*?\)", f'url(./{family}-{weight}.woff2) format("woff2")', face)
    return face.strip() + "\n", f"{family} {weight}: {len(copies)} copies of marks\n{report}"


if __name__ == "__main__":
    words = sorted(set(pathlib.Path(sys.argv[1]).read_text().split())) if len(sys.argv) > 1 else []
    TO.mkdir(exist_ok=True)
    with concurrent.futures.ProcessPoolExecutor() as pool:
        faces, reports = zip(*pool.map(make, [(family, weight, words) for family, weights in FONTS.items() for weight in weights]))
    (TO / "level.css").write_text("/* Made by tools/level_fonts.py. */\n" + "".join(faces))
    print("\n".join(reports))
