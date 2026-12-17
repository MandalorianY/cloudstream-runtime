//! Subtitle clocks in seconds. No player, VM, platform, or I/O dependencies.
mod consensus;
mod dense;
mod editions;
mod edits;
mod ffi;
mod parser;
mod pipeline;
mod timing;
pub use consensus::{consensus, evaluate, Evidence};
pub use parser::parse;
pub use pipeline::Request;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}
#[repr(C)]
#[derive(Default, Copy, Clone, Debug, PartialEq)]
pub struct Edit {
    pub from: f64,
    pub resume: f64,
    pub delay: f64,
}
#[repr(C)]
#[derive(Default, Copy, Clone, Debug, PartialEq)]
pub struct Alignment {
    pub rate: f64,
    pub delay: f64,
    count: usize,
    edits: [Edit; 15],
}
impl Alignment {
    pub fn new(rate: f64, delay: f64) -> Self {
        Self {
            rate,
            delay,
            ..Self::default()
        }
    }
    pub fn edits(&self) -> &[Edit] {
        &self.edits[..self.count.min(15)]
    }
    fn offset(&self, t: f64) -> f64 {
        self.edits()
            .iter()
            .rev()
            .find(|e| e.resume <= t)
            .map_or(self.delay, |e| e.delay)
    }
    pub fn video_time(&self, t: f64) -> f64 {
        t * self.rate + self.offset(t)
    }
    pub fn correct(&self, start: f64, end: f64) -> Option<(f64, f64)> {
        let limit = self
            .edits()
            .iter()
            .find(|e| e.resume > start)
            .map_or(end, |e| end.min(e.from));
        let a = self.video_time(start).max(0.0);
        let b = limit * self.rate + self.offset(start);
        (start.is_finite()
            && end.is_finite()
            && limit > start
            && a.is_finite()
            && b.is_finite()
            && b > a)
            .then_some((a, b))
    }
    pub fn agrees(&self, other: &Self, d: f64) -> bool {
        self.count == other.count
            && (self.delay - other.delay).abs() <= 0.25
            && (self.video_time(d) - other.video_time(d)).abs() <= 0.25
            && self.edits().iter().zip(other.edits()).all(|(a, b)| {
                (a.from - b.from).abs() <= 0.25
                    && (a.resume - b.resume).abs() <= 0.25
                    && (self.video_time(a.resume) - other.video_time(b.resume)).abs() <= 0.25
            })
    }
    // Do not infer identity from cue count or a handful of repeated signs.
    // Validate the entire ordered track, including cue ends and any clipping.
    fn verifies_pairs(&self, source: &[Cue], reference: &[Cue]) -> bool {
        if source.len() < 12 || source.len() != reference.len() {
            return false;
        }
        let mut distinct = std::collections::HashSet::new();
        let mut last = 0.0;
        for (a, b) in source.iter().zip(reference) {
            let Some((start, end)) = self.correct(a.start, a.end) else {
                return false;
            };
            if a.text != b.text
                || b.start < last
                || b.end <= b.start
                || (start - b.start).abs() > 0.1
                || (end - b.end).abs() > 0.1
            {
                return false;
            }
            if distinct.len() < 12 && b.text.chars().any(char::is_alphanumeric) {
                distinct.insert(b.text.as_str());
            }
            last = b.start;
        }
        distinct.len() >= 12
    }

    fn valid(&self) -> bool {
        // A 24/30 conversion is only accepted after independent dialogue
        // runs establish the same speed. Never widen timing-only searches.
        self.delay.abs() <= 120.0
            && ((0.94..=1.06).contains(&self.rate)
                || (self.count > 0 && (self.rate - 0.8).abs() <= 0.002))
    }
    fn conflicts(&self, anchors: &[Anchor]) -> bool {
        let (mut n, mut previous) = (0, 0.0);
        for a in anchors {
            let delta = a.y - self.video_time(a.x);
            n = if delta.abs() < 1.5 {
                0
            } else if (delta - previous).abs() <= 0.6 {
                n + 1
            } else {
                1
            };
            if n >= 3 {
                return true;
            }
            previous = delta;
        }
        false
    }
}
#[derive(Clone, Copy)]
struct Anchor {
    x: f64,
    y: f64,
    end: f64,
}
fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_unstable_by(f64::total_cmp);
    Some((v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2.0)
}
fn fit(a: &[Anchor]) -> Option<Alignment> {
    if a.len() < 5 {
        return None;
    }
    let span = a.last()?.x - a[0].x;
    if span <= 0.0 {
        return None;
    }
    let sample: Vec<_> = a.iter().step_by((a.len() / 24).max(1)).collect();
    let mut rates = vec![];
    for (i, left) in sample.iter().enumerate() {
        for right in &sample[i + 1..] {
            let gap = right.x - left.x;
            if gap >= span / 4.0 {
                rates.push((right.y - left.y) / gap);
            }
        }
    }
    let mut rate = median(rates)?;
    if (rate - 1.0).abs() * span < 0.12 {
        rate = 1.0
    }
    Some(Alignment::new(
        rate,
        median(a.iter().map(|p| p.y - rate * p.x).collect())?,
    ))
}

fn phrases(
    cues: &[Cue],
    starts_only: bool,
    cancel: &dyn Fn() -> bool,
) -> Option<HashMap<String, (f64, f64, bool)>> {
    let mut words = vec![];
    for c in cues {
        if cancel() {
            return None;
        }
        for (i, w) in c
            .text
            .split(|x: char| !x.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .enumerate()
        {
            // Bound token allocations even for a single dense, untrusted cue.
            if words.len() >= 250_000 || (i % 1024 == 1023 && cancel()) {
                return None;
            }
            words.push((w.to_lowercase(), c, i == 0));
        }
    }
    let mut found = HashMap::new();
    for (i, (word, c, first)) in words.iter().enumerate() {
        if i % 1024 == 0 && cancel() {
            return None;
        }
        if starts_only && !first {
            continue;
        }
        let key = if *first && word.chars().count() >= 8 && words.get(i + 1).is_none_or(|v| v.2) {
            word.clone()
        } else {
            let Some(p) = words.get(i..i + 4) else {
                continue;
            };
            if p.windows(2).any(|v| v[1].1.start - v[0].1.end > 1.0) {
                continue;
            }
            let key = format!("{} {} {} {}", word, p[1].0, p[2].0, p[3].0);
            if key.chars().count() < 13 {
                continue;
            }
            key
        };
        found
            .entry(key)
            .and_modify(|v| *v = None)
            .or_insert(Some((c.start, c.end, *first)));
    }
    Some(
        found
            .into_iter()
            .filter_map(|(k, v)| Some((k, v?)))
            .collect(),
    )
}

#[derive(Copy, Clone, PartialEq)]
pub enum Mode {
    Text,
    Automatic,
    Timing,
    Speech,
    Pauses,
}
fn spans(a: &[Anchor], d: f64) -> bool {
    a.first().zip(a.last()).is_some_and(|(first, last)| {
        first.y < d * 0.4 && last.y > d * 0.6 && last.y - first.y >= d * 0.45
    })
}
fn text_fit(a: &[Anchor], d: f64, speech: bool) -> Option<Alignment> {
    if a.len() < 5 {
        return None;
    }
    let supported = |f: Alignment, tolerance: f64| {
        let hits: Vec<_> = a
            .iter()
            .copied()
            .filter(|v| (f.video_time(v.x) - v.y).abs() <= tolerance)
            .collect();
        let needed = if speech {
            (a.len() * 2).div_ceil(3)
        } else {
            (a.len() * 4).div_ceil(5)
        };
        (hits.len() >= needed.max(5) && spans(&hits, d)).then_some(hits)
    };
    if speech {
        let fixed = Alignment::new(1.0, median(a.iter().map(|v| v.y - v.x).collect())?);
        if fixed.valid() && supported(fixed, 0.35).is_some() {
            return Some(fixed);
        }
    }
    let mut f = fit(a)?;
    if !f.valid() {
        return None;
    }
    let hits = supported(f, if speech { 0.18 } else { 0.6 })?;
    if !speech {
        f = fit(&hits)?
    }
    (f.valid() && !f.conflicts(a)).then_some(f)
}
fn ordered(cues: &[Cue]) -> std::borrow::Cow<'_, [Cue]> {
    if cues.is_sorted_by(|a, b| a.start <= b.start) {
        return std::borrow::Cow::Borrowed(cues);
    }
    let mut copy = cues.to_vec();
    copy.sort_by(|a, b| a.start.total_cmp(&b.start));
    std::borrow::Cow::Owned(copy)
}
pub fn estimate(
    source: &[Cue],
    reference: &[Cue],
    duration: f64,
    mode: Mode,
    cancel: &dyn Fn() -> bool,
) -> Option<Alignment> {
    solve(source, reference, duration, mode, false, cancel).0
}
fn solve(
    source: &[Cue],
    reference: &[Cue],
    d: f64,
    mode: Mode,
    rough: bool,
    cancel: &dyn Fn() -> bool,
) -> (Option<Alignment>, Option<Alignment>) {
    if !d.is_finite()
        || d <= 0.0
        || cancel()
        || source
            .iter()
            .chain(reference)
            .any(|c| !c.start.is_finite() || !c.end.is_finite())
    {
        return (None, None);
    }
    let (s, r) = (ordered(source), ordered(reference));
    let result = match mode {
        Mode::Timing => timing::estimate(&s, &r, d, cancel),
        Mode::Pauses => timing::pauses(&s, &r, d, cancel),
        _ => {
            if mode != Mode::Speech {
                if let Some(alignment) = edits::paired(&s, &r, d, cancel) {
                    return (Some(alignment), None);
                }
            }
            let Some(left) = phrases(&s, true, cancel) else {
                return (None, None);
            };
            let Some(right) = phrases(&r, false, cancel) else {
                return (None, None);
            };
            let mut aligned_starts = Vec::new();
            let mut anchors: Vec<_> = left
                .into_iter()
                .filter_map(|(key, (x, end, _))| {
                    let &(y, _, at_start) = right.get(&key)?;
                    let a = Anchor { x, y, end };
                    if at_start && mode != Mode::Speech {
                        aligned_starts.push(a);
                    }
                    Some(a)
                })
                .collect();
            // ASS layers can share both timestamps but end at different times.
            // At a splice the last left anchor must protect the longest cue,
            // independent of the randomized phrase map iteration order.
            anchors.sort_by(|a, b| {
                a.x.total_cmp(&b.x)
                    .then(a.y.total_cmp(&b.y))
                    .then(a.end.total_cmp(&b.end))
            });
            if cancel() {
                return (None, None);
            }
            if mode == Mode::Automatic && anchors.len() < 5 {
                let aligned = timing::estimate(&s, &r, d, cancel);
                let provisional = if aligned.is_none() && rough && !cancel() {
                    timing::constant(&s, &r, d, true)
                } else {
                    None
                };
                return (aligned, provisional);
            }
            if mode == Mode::Speech {
                text_fit(&anchors, d, true)
            } else {
                edits::estimate(&anchors, d, &s, &r, cancel)
                    .or_else(|| {
                        if cancel() {
                            return None;
                        }
                        aligned_starts
                            .sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
                        editions::short_insertions(&aligned_starts, d, cancel)
                    })
                    .or_else(|| text_fit(&anchors, d, false))
                    .or_else(|| {
                        // A phrase inside a longer reference cue can start
                        // well after that cue's timestamp. Prefer matching
                        // starts when the two editions split dialogue differently.
                        if aligned_starts.len() < 24 {
                            return None;
                        }
                        text_fit(&aligned_starts, d, false).filter(|f| !f.conflicts(&anchors))
                    })
                    .or_else(|| editions::ending(&aligned_starts, &s, d, cancel))
                    .or_else(|| dense::edition_shift(&aligned_starts, d))
                    .or_else(|| {
                        // Rhythm alone must not overrule conflicting dialogue.
                        if mode != Mode::Automatic
                            || aligned_starts.len() < 12
                            || !spans(&aligned_starts, d)
                            || cancel()
                        {
                            return None;
                        }
                        let f = timing::estimate(&s, &r, d, cancel)?;
                        let hits = aligned_starts
                            .iter()
                            .filter(|p| (p.y - f.video_time(p.x)).abs() <= 0.6)
                            .count();
                        (hits * 5 >= aligned_starts.len() * 4 && !f.conflicts(&anchors))
                            .then_some(f)
                    })
            }
        }
    };
    (result, None)
}

#[cfg(test)]
mod tests;
