"""Writes crates/snapflare-core/src/geist_tables.rs from the Geist TTFs.

ab_glyph and skrifa read outlines but do no shaping, and Geist keeps its
kerning only in GPOS, its tabular digits in GSUB `tnum` and its standard
ligatures in GSUB `liga`. This lifts exactly those three out, keyed by glyph
id, for `text::ui` to apply:

- kern: each `kern` feature lookup, in order, as its subtables in order:
  format-1 pair lists (sorted, zero values kept: a listed pair stops the
  lookup) and format-2 class matrices gated by their Coverage (class 0 rows
  kept). Only XAdvance is used (Geist has no other pair values).
- tnum: the single substitutions of the `tnum` feature.
- liga: the ligature substitutions of the `liga` feature, in the font's
  order (the first that matches wins).

Each face's SHA-256 is written too; a test checks it against the embedded
TTF, so the tables can never drift from the font.

  python tools/geist_tables.py crates/snapflare-core/assets/fonts
(needs fontTools: pip install fonttools)
"""
import hashlib
import os
import sys

from fontTools.ttLib import TTFont

FACES = [("REGULAR", "Geist-Regular.ttf"), ("MEDIUM", "Geist-Medium.ttf"),
         ("SEMIBOLD", "Geist-SemiBold.ttf"), ("BOLD", "Geist-Bold.ttf")]


def lookups_for(table, tag):
    idx = []
    for fr in table.FeatureList.FeatureRecord:
        if fr.FeatureTag == tag:
            for i in fr.Feature.LookupListIndex:
                if i not in idx:
                    idx.append(i)
    return [table.LookupList.Lookup[i] for i in sorted(idx)]


def subtables(lookup, ext_type):
    for st in lookup.SubTable:
        yield st.ExtSubTable if lookup.LookupType == ext_type else st


def x_advance(value):
    return int(getattr(value, "XAdvance", 0) or 0) if value is not None else 0


def kern(font):
    gid = font.getGlyphID
    out = []
    for lookup in lookups_for(font["GPOS"].table, "kern"):
        subs = []
        for st in subtables(lookup, 9):
            if st.Format == 1:
                pairs = []
                for first, ps in zip(st.Coverage.glyphs, st.PairSet):
                    for rec in ps.PairValueRecord:
                        pairs.append((gid(first), gid(rec.SecondGlyph), x_advance(rec.Value1)))
                subs.append(("pairs", sorted(pairs)))
            elif st.Format == 2:
                coverage = sorted(gid(g) for g in st.Coverage.glyphs)
                c1 = sorted((gid(g), c) for g, c in st.ClassDef1.classDefs.items())
                c2 = sorted((gid(g), c) for g, c in st.ClassDef2.classDefs.items())
                n2 = st.Class2Count
                values = [x_advance(r.Value1) for row in st.Class1Record for r in row.Class2Record]
                assert len(values) == st.Class1Count * n2
                subs.append(("classes", coverage, c1, c2, n2, values))
        out.append(subs)
    return out


def tnum(font):
    gid = font.getGlyphID
    pairs = {}
    for lookup in lookups_for(font["GSUB"].table, "tnum"):
        for st in subtables(lookup, 7):
            for a, b in st.mapping.items():
                pairs[gid(a)] = gid(b)
    return sorted(pairs.items())


def liga(font):
    gid = font.getGlyphID
    rows = []
    for lookup in lookups_for(font["GSUB"].table, "liga"):
        for st in subtables(lookup, 7):
            for first, ligs in st.ligatures.items():
                for lig in ligs:
                    rows.append((gid(first), [gid(c) for c in lig.Component], gid(lig.LigGlyph)))
    return rows


def arr(items, per_line=12):
    items = list(items)
    lines = [", ".join(items[i:i + per_line]) for i in range(0, len(items), per_line)]
    return ",\n        ".join(lines)


def emit(name, path):
    font = TTFont(path)
    sha = hashlib.sha256(open(path, "rb").read()).hexdigest()
    parts = [f"pub static {name}: FaceTables = FaceTables {{\n    sha256: \"{sha}\",\n    kern: &["]
    for subs in kern(font):
        parts.append("        &[")
        for sub in subs:
            if sub[0] == "pairs":
                parts.append("            Sub::Pairs(&[\n        " + arr(f"({a}, {b}, {v})" for a, b, v in sub[1]) + "\n            ]),")
            else:
                _, cov, c1, c2, n2, values = sub
                parts.append("            Sub::Classes(Classes {")
                parts.append("                coverage: &[" + arr(str(g) for g in cov) + "],")
                parts.append("                class1: &[" + arr(f"({g}, {c})" for g, c in c1) + "],")
                parts.append("                class2: &[" + arr(f"({g}, {c})" for g, c in c2) + "],")
                parts.append(f"                class2_count: {n2},")
                parts.append("                values: &[" + arr(str(v) for v in values) + "],")
                parts.append("            }),")
        parts.append("        ],")
    parts.append("    ],")
    parts.append("    tnum: &[" + arr(f"({a}, {b})" for a, b in tnum(font)) + "],")
    parts.append("    liga: &[")
    for first, rest, glyph in liga(font):
        parts.append(f"        Liga {{ first: {first}, rest: &[{', '.join(map(str, rest))}], glyph: {glyph} }},")
    parts.append("    ],\n};\n")
    return "\n".join(parts)


HEADER = '''//! Geist's kerning, tabular digits and ligatures, keyed by glyph id.
//! Generated by `tools/geist_tables.py` from Geist 1.9.2; do not edit by
//! hand. `text::ui` applies them; a test checks each `sha256` against the
//! embedded font.

#![allow(clippy::complexity, clippy::correctness, clippy::perf, clippy::suspicious)]

/// One kerning subtable.
pub enum Sub {
    /// Format 1: `(left, right, x advance)` sorted by glyph pair. A listed
    /// pair ends its lookup, even with 0.
    Pairs(&'static [(u16, u16, i16)]),
    /// Format 2: class-based.
    Classes(Classes),
}

/// A class-pair kerning subtable: applies when the left glyph is in
/// `coverage`; glyphs missing from a class list are class 0.
pub struct Classes {
    pub coverage: &'static [u16],
    pub class1: &'static [(u16, u16)],
    pub class2: &'static [(u16, u16)],
    pub class2_count: u16,
    pub values: &'static [i16],
}

/// `first` followed by `rest` becomes `glyph`.
pub struct Liga {
    pub first: u16,
    pub rest: &'static [u16],
    pub glyph: u16,
}

pub struct FaceTables {
    pub sha256: &'static str,
    /// The `kern` lookups in order, each its subtables in order.
    pub kern: &'static [&'static [Sub]],
    /// Proportional digit glyph to tabular, sorted.
    pub tnum: &'static [(u16, u16)],
    pub liga: &'static [Liga],
}

'''


def main():
    folder = sys.argv[1]
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "crates", "snapflare-core", "src", "geist_tables.rs")
    body = HEADER + "\n".join(emit(name, os.path.join(folder, f)) for name, f in FACES)
    with open(out, "w", newline="\n") as f:
        f.write(body)
    print("wrote", os.path.normpath(out), len(body), "bytes")


if __name__ == "__main__":
    main()
