//! Freehand ink (Pen and Marker) drawn as a smooth curve through its points
//! (Brandon 2026-11-29: "i see distinct straight line turns when trying to
//! draw something like a circle").
//!
//! The stored points stay what the pointer gave; everything that draws,
//! bounds or hits a stroke goes through [`flatten`], so the line on screen
//! while drawing, after the release, on undo and redo, when selected and
//! moved, and in a saved or copied picture is the same line.
//!
//! First a curve ([`curve`]): a centripetal Catmull-Rom spline through every
//! point, as cubic Béziers. It passes through each sample, never loops or
//! overshoots at sharp turns (centripetal, unlike the uniform kind), and
//! keeps points on a straight run on that straight line. It is flattened
//! into short chords no further than [`TOLERANCE`] from the curve, in the
//! picture's own pixels (the editor's canvas is the picture at its full
//! resolution), so no corner shows at any display scale.
//!
//! Then the hand's wobble is evened out ([`flatten`], Brandon 2026-11-29
//! after trying the curve alone: "i dont see smoothing"): a curve through
//! every sample keeps every bulge and kink of the hand. The line is
//! steadied along its length, its start and end held where the pointer
//! pressed and let go and the corners the hand meant kept.

use crate::annotation::Point2;

/// How far a flattened chord may stray from the curve, in picture pixels.
pub const TOLERANCE: f32 = 0.2;
/// Most chords per curve piece (a piece spans two pointer samples).
const MAX_CHORDS: usize = 32;

fn sub(a: Point2, b: Point2) -> Point2 { Point2::new(a.x - b.x, a.y - b.y) }
fn len(a: Point2) -> f32 { (a.x * a.x + a.y * a.y).sqrt() }

/// The cubic Bézier pieces `[from, c1, c2, to]` of the centripetal
/// Catmull-Rom spline through `points`, one per pair of neighbours. Ends
/// get a made-up neighbour that carries the stroke's bend on past them.
pub fn pieces(points: &[Point2]) -> Vec<[Point2; 4]> {
    // Repeated points add nothing to the curve and would divide by zero.
    let mut pts: Vec<Point2> = Vec::with_capacity(points.len());
    for &p in points {
        if pts.last() != Some(&p) { pts.push(p); }
    }
    if pts.len() < 2 { return Vec::new(); }
    let n = pts.len();
    // A made-up neighbour past an end, from the end `a` and the next two
    // points in: half way from the mirror of `b` (heading straight at it)
    // to where the curve through all three carries on, so a stroke keeps
    // its bend to its very end (a circle's ends sagged like chords) without
    // the full extrapolation's swing past a hooked end. On a straight run
    // both lie on the line, so it stays straight.
    let beyond = |a: Point2, b: Point2, c: Option<Point2>| match c {
        Some(c) => Point2::new((5.0 * a.x - 4.0 * b.x + c.x) / 2.0, (5.0 * a.y - 4.0 * b.y + c.y) / 2.0),
        None => Point2::new(2.0 * a.x - b.x, 2.0 * a.y - b.y),
    };
    (0..n - 1).map(|i| {
        let (p1, p2) = (pts[i], pts[i + 1]);
        let p0 = if i == 0 { beyond(p1, p2, pts.get(2).copied()) } else { pts[i - 1] };
        let p3 = if i + 2 < n { pts[i + 2] } else { beyond(p2, p1, i.checked_sub(1).map(|j| pts[j])) };
        // Centripetal: knots spaced by the square root of each chord.
        let (d1, d2, d3) = (len(sub(p1, p0)).sqrt(), len(sub(p2, p1)).sqrt(), len(sub(p3, p2)).sqrt());
        let c1 = if d1 > 0.0 {
            let (a, b, c) = (d1 * d1, d2 * d2, 2.0 * d1 * d1 + 3.0 * d1 * d2 + d2 * d2);
            let k = 3.0 * d1 * (d1 + d2);
            Point2::new((a * p2.x - b * p0.x + c * p1.x) / k, (a * p2.y - b * p0.y + c * p1.y) / k)
        } else { p1 };
        let c2 = if d3 > 0.0 {
            let (a, b, c) = (d3 * d3, d2 * d2, 2.0 * d3 * d3 + 3.0 * d3 * d2 + d2 * d2);
            let k = 3.0 * d3 * (d3 + d2);
            Point2::new((a * p1.x - b * p3.x + c * p2.x) / k, (a * p1.y - b * p3.y + c * p2.y) / k)
        } else { p2 };
        [p1, c1, c2, p2]
    }).collect()
}

/// The point `t` (0 to 1) along the cubic `b`.
fn at(b: &[Point2; 4], t: f32) -> Point2 {
    let u = 1.0 - t;
    let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    Point2::new(w0 * b[0].x + w1 * b[1].x + w2 * b[2].x + w3 * b[3].x, w0 * b[0].y + w1 * b[1].y + w2 * b[2].y + w3 * b[3].y)
}

/// How many chords keep `b` within [`TOLERANCE`]: a cubic's chords stray
/// at most `3/4 · max|second difference| / n²` from it.
fn chords(b: &[Point2; 4]) -> usize {
    let dd = |a: Point2, m: Point2, c: Point2| len(Point2::new(a.x - 2.0 * m.x + c.x, a.y - 2.0 * m.y + c.y));
    let worst = dd(b[0], b[1], b[2]).max(dd(b[1], b[2], b[3]));
    ((0.75 * worst / TOLERANCE).sqrt().ceil() as usize).clamp(1, MAX_CHORDS)
}

/// The curve through `points` as a polyline: every sample kept, the curve
/// between them in chords no further than [`TOLERANCE`] from it. A single
/// point stays a single point. [`flatten`] steadies it; everything it draws
/// lies inside this line's bounds.
pub fn curve(points: &[Point2]) -> Vec<Point2> {
    let pieces = pieces(points);
    let Some(first) = pieces.first() else { return points.first().map(|p| vec![*p]).unwrap_or_default() };
    let mut out = vec![first[0]];
    for b in &pieces {
        let n = chords(b);
        for i in 1..n { out.push(at(b, i as f32 / n as f32)); }
        out.push(b[3]);
    }
    out
}

/// How far along the stroke the hand's wobble is evened out where the line
/// runs long and gentle: the spread (one standard deviation) of the weights
/// each point of the line takes from its neighbours, in picture pixels
/// (Brandon 2026-11-29, after the curve alone: "i dont see smoothing").
/// It takes out the shake and the kinks of a quick circle or 8 and calms
/// its bulges. Bulges longer than a few of these are the hand's own path.
pub const STEADY: f32 = 10.0;
/// The line is steadied in steps this long along it, in picture pixels.
const STEP: f32 = 1.0;
/// Where the line really bends, the steadying is lighter: at most this
/// share of how tightly it bends (the radius its net turn over [`BEND`]
/// either side gives), so a small circle round a number or the tip of an
/// ellipse round a word keeps its size and shape. Shake swings the line
/// back and forth, so its net turn is small and it is still evened out.
const KEEP_BEND: f32 = 0.35;
/// The steps either side the net turn is taken over.
const BEND: usize = 10;
/// The lightest steadying, and how fast it may grow with distance from a
/// tight bend (per step), so a strongly steadied point never reaches
/// across one and pulls it.
const LIGHTEST: f32 = 2.0;
const GROWTH: f32 = 0.3;
/// The line the bends and corners are judged on is first evened out this
/// much, so the shake itself never reads as one.
const PRE: f32 = 2.0;
/// A corner the hand meant (a slow stop and turn, a v, a zigzag's tips):
/// a turn of at least 60° over [`SHORT`] steps either side that is most
/// ([`CORNER_SHARE`]) of the turn over twice that, so the turn happens in
/// a few pixels, not spread along a tight curve. It is kept where it was.
const SHORT: usize = 6;
const CORNER_COS: f32 = 0.5;
const CORNER_SHARE: f32 = 0.75;

/// `line` in points [`STEP`] apart along it, its ends kept.
fn resample(line: &[Point2]) -> Vec<Point2> {
    let total: f32 = line.windows(2).map(|w| len(sub(w[1], w[0]))).sum();
    let steps = (total / STEP).ceil() as usize;
    if steps < 2 { return line.to_vec(); }
    let gap = total / steps as f32;
    let mut out = Vec::with_capacity(steps + 1);
    out.push(line[0]);
    let (mut seg, mut into) = (0usize, 0.0f32);
    for _ in 1..steps {
        let mut want = gap;
        // Walk the segments until `want` more along the line.
        loop {
            let (a, b) = (line[seg], line[seg + 1]);
            let l = len(sub(b, a));
            if l - into >= want || seg + 2 >= line.len() {
                into = (into + want).min(l);
                let t = if l > 0.0 { into / l } else { 0.0 };
                out.push(Point2::new(a.x + t * (b.x - a.x), a.y + t * (b.y - a.y)));
                break;
            }
            want -= l - into;
            seg += 1;
            into = 0.0;
        }
    }
    out.push(*line.last().unwrap_or(&line[0]));
    out
}

/// `r` evened out by a Gaussian of `sigma[i]` steps at each point `i`,
/// between `anchors` (which stay put): each window narrows toward an anchor
/// so it is never pulled, and never reaches past one.
fn evened(r: &[Point2], anchors: &[usize], sigma: impl Fn(usize) -> f32) -> Vec<Point2> {
    let mut out = r.to_vec();
    for pair in anchors.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        for (i, slot) in out.iter_mut().enumerate().take(b).skip(a + 1) {
            let s = sigma(i).max(0.5);
            let w = ((3.0 * s).ceil() as usize).min(i - a).min(b - i);
            // The weights `exp(-d² / 2s²)` walked outward from one `exp`:
            // each is the last times `q^(2d - 1)`, `q = exp(-1 / 2s²)`.
            let q = (-1.0 / (2.0 * s * s)).exp();
            let (mut x, mut y, mut sum) = (r[i].x, r[i].y, 1.0f32);
            let (mut k, mut step) = (1.0f32, q);
            for d in 1..=w {
                k *= step;
                step *= q * q;
                let (lo, hi) = (r[i - d], r[i + d]);
                x += k * (lo.x + hi.x);
                y += k * (lo.y + hi.y);
                sum += 2.0 * k;
            }
            *slot = Point2::new(x / sum, y / sum);
        }
    }
    out
}

/// The turn (0 to π) at `i` of `r` between the way in from `span` steps
/// before and the way out to `span` steps after; none near an end.
fn turn(r: &[Point2], i: usize, span: usize) -> f32 {
    if i < span || i + span >= r.len() { return 0.0; }
    let (u, v) = (sub(r[i], r[i - span]), sub(r[i + span], r[i]));
    let (lu, lv) = (len(u), len(v));
    if lu > 0.0 && lv > 0.0 { ((u.x * v.x + u.y * v.y) / (lu * lv)).clamp(-1.0, 1.0).acos() } else { 0.0 }
}

/// The corners of `pre` (the line in [`STEP`]s, lightly evened): turns of
/// 60° or more over [`SHORT`] steps either side that carry most of the turn
/// over twice that, at the sharpest point of each (the first of equals).
fn corners(pre: &[Point2]) -> Vec<usize> {
    let n = pre.len();
    if n <= 2 * SHORT { return Vec::new(); }
    let sharp = CORNER_COS.acos();
    let short: Vec<f32> = (0..n).map(|i| turn(pre, i, SHORT)).collect();
    (SHORT..n - SHORT).filter(|&i| {
        let t = short[i];
        t >= sharp
            && t >= CORNER_SHARE * turn(pre, i, 2 * SHORT).max(t)
            && short[i - SHORT..i].iter().all(|&o| o < t)
            && short[i + 1..=i + SHORT].iter().all(|&o| o <= t)
    }).collect()
}

/// How strongly each point of `pre` is steadied: [`STEADY`] where the line
/// runs gentle, less where its net turn over [`BEND`] steps either side
/// says it bends tightly, never below [`LIGHTEST`], and growing at most
/// [`GROWTH`] a step away from a tight bend.
fn strengths(pre: &[Point2]) -> Vec<f32> {
    let n = pre.len();
    // The signed turn at each point between two others, summed:
    // `sum[k]` is the turn at every point before `k`.
    let mut sum = vec![0.0f32; n + 1];
    for j in 1..n.saturating_sub(1) {
        let (u, v) = (sub(pre[j], pre[j - 1]), sub(pre[j + 1], pre[j]));
        let t = (u.x * v.y - u.y * v.x).atan2(u.x * v.x + u.y * v.y);
        sum[j + 1] = sum[j] + t;
    }
    if n >= 2 { sum[n] = sum[n - 1]; }
    let mut s: Vec<f32> = (0..n).map(|i| {
        let (a, b) = (i.saturating_sub(BEND), (i + BEND).min(n - 1));
        // The turns at points a+1 .. b-1.
        let net = if b > a + 1 { (sum[b] - sum[a + 1]).abs() } else { 0.0 };
        let radius = if net > 1e-6 { (b - a) as f32 * STEP / net } else { f32::MAX };
        (KEEP_BEND * radius).clamp(LIGHTEST, STEADY)
    }).collect();
    for i in 1..n { s[i] = s[i].min(s[i - 1] + GROWTH); }
    for i in (0..n.saturating_sub(1)).rev() { s[i] = s[i].min(s[i + 1] + GROWTH); }
    s
}

/// The stroke through `points` as the polyline everything draws and hits:
/// the curve through the samples ([`curve`]), steadied along its length by
/// [`STEADY`] so the hand's wobble is evened out, its start and end exactly
/// where the pointer pressed and let go (so it never lags the pointer while
/// drawing, nor stops short of it), and the corners the hand meant kept.
/// A dot or a straight segment of two samples is drawn as it is.
pub fn flatten(points: &[Point2]) -> Vec<Point2> {
    // Worked out from the stroke's first point, so a stroke moved by whole
    // pixels (into a crop's own pixels to be saved, or dragged in select
    // mode) comes out the very same line, not one that rounding nudged.
    let Some(&o) = points.first() else { return Vec::new() };
    let near: Vec<Point2> = points.iter().map(|p| sub(*p, o)).collect();
    steadied(&near).into_iter().map(|p| Point2::new(p.x + o.x, p.y + o.y)).collect()
}

fn steadied(points: &[Point2]) -> Vec<Point2> {
    let line = curve(points);
    if line.len() <= 2 { return line; }
    let r = resample(&line);
    if r.len() <= 2 { return r; }
    let ends = [0, r.len() - 1];
    // Bends and corners are judged on the line with its shake evened out.
    let pre = evened(&r, &ends, |_| PRE / STEP);
    let mut anchors = vec![0];
    anchors.extend(corners(&pre));
    anchors.push(r.len() - 1);
    let strength = strengths(&pre);
    // A corner stays where the lightly evened line has it, so the shake of
    // its own sample never sticks out of it.
    let mut held = r.clone();
    for &a in &anchors[1..anchors.len() - 1] { held[a] = pre[a]; }
    let even = evened(&held, &anchors, |i| strength[i] / STEP);
    // Every second point is close enough (the curve bends little over two
    // pixels), the anchors and the ends always.
    let mut keep = vec![false; even.len()];
    for &a in &anchors { keep[a] = true; }
    even.iter().enumerate().filter(|&(i, _)| i % 2 == 0 || keep[i]).map(|(_, p)| *p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dist_to_segment(p: Point2, a: Point2, b: Point2) -> f32 {
        let (ab, ap) = (sub(b, a), sub(p, a));
        let l2 = ab.x * ab.x + ab.y * ab.y;
        let t = if l2 > 0.0 { ((ap.x * ab.x + ap.y * ab.y) / l2).clamp(0.0, 1.0) } else { 0.0 };
        len(sub(p, Point2::new(a.x + t * ab.x, a.y + t * ab.y)))
    }

    /// A fast circle: few samples, rounded to whole pixels as the pointer gives them.
    fn circle(samples: usize, r: f32) -> Vec<Point2> {
        (0..=samples).map(|i| {
            let a = i as f32 / samples as f32 * std::f32::consts::TAU;
            Point2::new((200.0 + r * a.cos()).round(), (200.0 + r * a.sin()).round())
        }).collect()
    }

    #[test]
    fn a_fast_circle_comes_out_round() {
        // 12 samples round a 120 px circle: 62 px chords meeting at 30°
        // turns, the straight turns Brandon saw.
        let r = 120.0;
        let line = flatten(&circle(12, r));
        let off = |p: &Point2| (len(sub(*p, Point2::new(200.0, 200.0))) - r).abs();
        let worst = line.iter().map(off).fold(0.0f32, f32::max);
        assert!(worst < 1.75, "strays {worst} px from the true circle");
        // The raw samples' chords sag 4 px inside it at their middles.
        let samples = circle(12, r);
        let sag = samples.windows(2).map(|w| off(&Point2::new((w[0].x + w[1].x) / 2.0, (w[0].y + w[1].y) / 2.0))).fold(0.0f32, f32::max);
        assert!(sag > 3.5, "{sag}");
        // No straight run shows: every chord is short, and even at its
        // middle it keeps within 1.5 px of the circle.
        let longest = line.windows(2).map(|w| len(sub(w[1], w[0]))).fold(0.0f32, f32::max);
        assert!(longest < 16.0, "a {longest} px straight run");
        let mids = line.windows(2).map(|w| off(&Point2::new((w[0].x + w[1].x) / 2.0, (w[0].y + w[1].y) / 2.0))).fold(0.0f32, f32::max);
        assert!(mids < 1.75, "a chord sags {mids} px off the circle");
    }

    #[test]
    fn a_straight_drag_stays_straight() {
        let pts: Vec<Point2> = (0..12).map(|i| Point2::new(10.0 + 17.0 * i as f32, 40.0 + 6.0 * i as f32)).collect();
        let (a, b) = (pts[0], pts[pts.len() - 1]);
        for p in flatten(&pts) { assert!(dist_to_segment(p, a, b) < 1e-3, "{p:?} left the line"); }
        // Uneven spacing too.
        let pts = [Point2::new(0.0, 0.0), Point2::new(3.0, 0.0), Point2::new(50.0, 0.0), Point2::new(52.0, 0.0)];
        for p in flatten(&pts) { assert!(p.y.abs() < 1e-4 && (-1e-3..=52.001).contains(&p.x), "{p:?}"); }
    }

    #[test]
    fn the_curve_passes_every_sample_and_the_steadied_line_keeps_the_ends() {
        let pts = circle(9, 60.0);
        let line = curve(&pts);
        for p in &pts { assert!(line.contains(p), "{p:?} is skipped"); }
        // Steadied: the start where the press was, the end at the pointer.
        let steadied = flatten(&pts);
        assert_eq!(steadied.first(), pts.first());
        assert_eq!(steadied.last(), pts.last());
    }

    /// A little pseudo-random jitter, the same every run.
    fn shaky(points: impl Iterator<Item = (f32, f32)>, amp: f32, seed: u32) -> Vec<Point2> {
        let mut s = seed.wrapping_mul(2_654_435_761).max(1);
        let mut next = move || { s ^= s << 13; s ^= s >> 17; s ^= s << 5; (s % 2001) as f32 / 1000.0 - 1.0 };
        points.map(|(x, y)| Point2::new((x + amp * next()).round(), (y + amp * next()).round())).collect()
    }

    fn jittered_circle(samples: usize, r: f32, amp: f32, seed: u32) -> Vec<Point2> {
        shaky((0..=samples).map(|i| {
            let a = i as f32 / samples as f32 * std::f32::consts::TAU;
            (200.0 + r * a.cos(), 200.0 + r * a.sin())
        }), amp, seed)
    }

    /// How far `line` strays from the 120 px circle round (200, 200), away
    /// from its ends (which stay where the pointer pressed and let go).
    fn off_circle(line: &[Point2]) -> f32 {
        let ends = 10;
        line[ends..line.len() - ends].iter().map(|p| (len(sub(*p, Point2::new(200.0, 200.0))) - 120.0).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn a_shaky_circle_comes_out_calm_and_round() {
        for samples in [60usize, 120, 200] {
            for seed in 1..=4 {
                let pts = jittered_circle(samples, 120.0, 2.0, seed);
                let (raw, calm) = (off_circle(&curve(&pts)), off_circle(&flatten(&pts)));
                // 60 samples is a fast circle with a whole 2 px of shake at
                // each, the hardest case; denser input does better.
                assert!(calm < 2.75, "{samples} samples, seed {seed}: {calm} px off the circle");
                assert!(calm < raw, "{samples} samples, seed {seed}: steadied {calm} against {raw} through the samples");
            }
        }
        // Three pixels of shake at every sample of a dense circle, far more
        // than a hand: so jagged that some of it reads as tight bends and
        // corners, which are kept; it never comes out worse.
        for seed in 1..=4 {
            let pts = jittered_circle(200, 120.0, 3.0, seed);
            let (raw, calm) = (off_circle(&curve(&pts)), off_circle(&flatten(&pts)));
            assert!(calm < raw, "seed {seed}: {calm} against {raw}");
        }
    }

    #[test]
    fn a_slow_stop_and_turn_stays_a_corner() {
        // Along, a stop at (100, 100), then down, a sample every 2 px with a
        // pixel of shake.
        let along = (0..40).map(|i| (20.0 + 2.0 * i as f32, 100.0));
        let down = (0..=40).map(|i| (100.0, 100.0 + 2.0 * i as f32));
        let nearest = |line: &[Point2]| line.iter().map(|p| len(sub(*p, Point2::new(100.0, 100.0)))).fold(f32::MAX, f32::min);
        // Without shake it stays sharp (a pixel's rounding, under a stroke's width).
        let clean: Vec<Point2> = along.clone().chain(down.clone()).map(|(x, y)| Point2::new(x, y)).collect();
        assert!(nearest(&flatten(&clean)) < 1.5, "a clean corner was rounded {} px away", nearest(&flatten(&clean)));
        // With a pixel of shake, nearly every one is still found and kept
        // (a missed one is steadied round, its tip 2 to 3.5 px off); judged
        // over many shakes, so one lucky shake proves nothing.
        let kept = (1..=20).filter(|&seed| nearest(&flatten(&shaky(along.clone().chain(down.clone()), 1.0, seed))) < 1.75).count();
        assert!(kept >= 16, "only {kept} of 20 shaky corners kept");
    }

    /// The sharpest bend between consecutive pieces of `line`, in degrees.
    fn sharpest(line: &[Point2]) -> f32 {
        line.windows(3).map(|w| {
            let (u, v) = (sub(w[1], w[0]), sub(w[2], w[1]));
            let (lu, lv) = (len(u), len(v));
            if lu > 0.0 && lv > 0.0 { ((u.x * v.x + u.y * v.y) / (lu * lv)).clamp(-1.0, 1.0).acos().to_degrees() } else { 0.0 }
        }).fold(0.0, f32::max)
    }

    #[test]
    fn a_small_circle_round_a_number_keeps_its_size_and_has_no_points() {
        for r in [10.0f32, 15.0] {
            let samples = (std::f32::consts::TAU * r / 3.0) as usize;
            for seed in 1..=3 {
                let pts = shaky((0..=samples).map(|i| {
                    let a = i as f32 / samples as f32 * std::f32::consts::TAU;
                    (200.0 + r * a.cos(), 200.0 + r * a.sin())
                }), 1.0, seed);
                let line = flatten(&pts);
                let inner = &line[4..line.len() - 4];
                let mean = inner.iter().map(|p| len(sub(*p, Point2::new(200.0, 200.0)))).sum::<f32>() / inner.len() as f32;
                assert!(mean > 0.88 * r, "r {r}, seed {seed}: shrank to {mean}");
                assert!(sharpest(inner) < 32.0, "r {r}, seed {seed}: a {} degree point", sharpest(inner));
            }
        }
    }

    #[test]
    fn an_ellipse_round_a_word_keeps_round_tips() {
        for (a, b) in [(40.0f32, 15.0f32), (100.0, 30.0)] {
            // Samples about 3 px apart along it.
            let around: Vec<Point2> = (0..=240).map(|i| {
                let t = i as f32 / 240.0 * std::f32::consts::TAU;
                Point2::new(200.0 + a * t.cos(), 200.0 + b * t.sin())
            }).collect();
            let even = resample(&around);
            let spaced = even.iter().step_by(3).map(|p| (p.x, p.y));
            for seed in 1..=3 {
                let line = flatten(&shaky(spaced.clone(), 1.0, seed));
                let inner = &line[3..line.len() - 3];
                assert!(sharpest(inner) < 32.0, "{a}x{b}, seed {seed}: a {} degree point", sharpest(inner));
            }
        }
    }

    #[test]
    fn a_small_v_and_a_zigzag_keep_their_points() {
        // A handwritten v, its legs 10 and 15 px.
        for leg in [10.0f32, 15.0] {
            let down = (0..=6).map(|i| (100.0 + i as f32 * 0.5 * leg / 6.0, 100.0 + i as f32 * 0.86 * leg / 6.0));
            let up = (1..=6).map(|i| (100.0 + 0.5 * leg + i as f32 * 0.5 * leg / 6.0, 100.0 + 0.86 * leg - i as f32 * 0.86 * leg / 6.0));
            let pts: Vec<Point2> = down.chain(up).map(|(x, y)| Point2::new(x.round(), y.round())).collect();
            let depth = flatten(&pts).iter().map(|p| p.y - 100.0).fold(0.0f32, f32::max);
            assert!(depth > 0.9 * 0.86 * leg, "a {leg} px v came out {depth} deep");
        }
        // A cross-out zigzag, legs 12 and 16 px: its tips all keep their height.
        for leg in [12.0f32, 16.0] {
            let mut path = Vec::new();
            for k in 0..8 {
                for i in 0..4 {
                    let t = i as f32 / 4.0;
                    let y = if k % 2 == 0 { t } else { 1.0 - t } * leg;
                    path.push((100.0 + (k as f32 + t) * leg * 0.5, 100.0 + y));
                }
            }
            path.push((100.0 + 4.0 * leg, 100.0));
            let line = flatten(&shaky(path.into_iter(), 0.6, 3));
            let tips: Vec<f32> = line.windows(3).filter(|w| w[1].y >= w[0].y && w[1].y > w[2].y).map(|w| w[1].y - 100.0).collect();
            assert!(tips.len() >= 3, "{tips:?}");
            for t in &tips { assert!(*t > 0.8 * leg, "a {leg} px zigzag's tips came out {tips:?}"); }
        }
    }

    #[test]
    fn a_quick_wobble_is_evened_out() {
        // A 95 px circle wobbling 2.6 px about every 20 px along it.
        let pts: Vec<Point2> = (0..=300).map(|i| {
            let a = i as f32 / 300.0 * std::f32::consts::TAU;
            let r = 95.0 + 2.6 * (30.0 * a).sin();
            Point2::new(200.0 + r * a.cos(), 200.0 + r * a.sin())
        }).collect();
        let line = flatten(&pts);
        let radii: Vec<f32> = line[30..line.len() - 30].iter().map(|p| len(sub(*p, Point2::new(200.0, 200.0)))).collect();
        let swing = (radii.iter().fold(0.0f32, |m, r| m.max(*r)) - radii.iter().fold(f32::MAX, |m, r| m.min(*r))) / 2.0;
        assert!(swing < 0.6, "the wobble still swings {swing} px");
    }

    #[test]
    fn a_shaky_straight_line_comes_out_straight_and_a_clean_one_exactly() {
        let pts: Vec<Point2> = (0..30).map(|i| Point2::new(10.0 + 7.0 * i as f32, 40.0 + 3.0 * i as f32)).collect();
        let (a, b) = (pts[0], pts[pts.len() - 1]);
        for p in flatten(&pts) { assert!(dist_to_segment(p, a, b) < 1e-3, "{p:?} left the line"); }
        let shook = shaky((0..60).map(|i| (10.0 + 4.0 * i as f32, 50.0)), 1.5, 3);
        let line = flatten(&shook);
        let worst = line[10..line.len() - 10].iter().map(|p| (p.y - 50.0).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1.0, "{worst} px off the line");
    }

    #[test]
    fn a_stroke_moved_by_whole_pixels_is_the_same_line_moved() {
        let pts = jittered_circle(140, 120.0, 2.0, 5);
        let line = flatten(&pts);
        for (dx, dy) in [(-10.0f32, -12.0f32), (37.0, -401.0), (1800.0, 3.0)] {
            let moved: Vec<Point2> = pts.iter().map(|p| Point2::new(p.x + dx, p.y + dy)).collect();
            let again = flatten(&moved);
            assert_eq!(again.len(), line.len());
            for (a, b) in line.iter().zip(&again) {
                assert!((a.x + dx - b.x).abs() < 1e-3 && (a.y + dy - b.y).abs() < 1e-3, "{a:?} moved to {b:?}");
            }
        }
    }

    #[test]
    fn a_two_sample_segment_draws_as_it_is() {
        let seg = [Point2::new(10.0, 10.0), Point2::new(60.0, 40.0)];
        assert_eq!(flatten(&seg), seg.to_vec());
    }

    #[test]
    fn a_sharp_turn_does_not_loop_or_overshoot() {
        // A V: down, then straight back up, as handwriting does.
        let pts = [Point2::new(0.0, 0.0), Point2::new(10.0, 40.0), Point2::new(20.0, 0.0)];
        let line = flatten(&pts);
        assert!(line.iter().all(|p| p.y <= 40.0 + 1e-3 && p.y >= -1e-3), "overshoots the turn");
        assert!(line.windows(2).all(|w| w[1].x >= w[0].x - 1e-3), "doubles back");
    }

    #[test]
    fn a_dot_and_repeats_stay_simple() {
        assert!(flatten(&[]).is_empty());
        assert_eq!(flatten(&[Point2::new(4.0, 5.0)]), vec![Point2::new(4.0, 5.0)]);
        let held = [Point2::new(4.0, 5.0), Point2::new(4.0, 5.0)];
        assert_eq!(flatten(&held), vec![Point2::new(4.0, 5.0)]);
        let two = flatten(&[Point2::new(0.0, 0.0), Point2::new(0.0, 0.0), Point2::new(9.0, 0.0)]);
        assert_eq!((two.first().copied(), two.last().copied()), (Some(Point2::new(0.0, 0.0)), Some(Point2::new(9.0, 0.0))));
    }
}
