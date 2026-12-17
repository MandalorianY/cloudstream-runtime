use super::*;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Evidence {
    pub(super) timeline: u64,
    pub(super) wording: u64,
    pub(super) end: f64,
    pub(super) spans: u8,
    pub fit: Alignment,
    pub provisional: Alignment,
}

pub fn evaluate(s: &[Cue], r: &[Cue], d: f64, cancel: &dyn Fn() -> bool) -> Evidence {
    let (fit, provisional) = solve(s, r, d, Mode::Automatic, true, cancel);
    if cancel() {
        return Evidence::default();
    }
    let (mut timeline, mut wording) = (DefaultHasher::new(), DefaultHasher::new());
    let (mut start, mut end) = (d, 0.0_f64);
    for c in r {
        c.text
            .to_lowercase()
            .chars()
            .filter(|ch| ch.is_alphanumeric())
            .collect::<String>()
            .hash(&mut wording);
        start = start.min(c.start);
        end = end.max(c.end);
        for t in [c.start, c.end] {
            ((t * 1000.0).round() as i64).hash(&mut timeline)
        }
    }
    if let Some(f) = fit.filter(|f| f.count == 0) {
        if let Some(last) = s.iter().map(|c| c.end).max_by(f64::total_cmp) {
            end = end.max(f.video_time(last))
        }
    }
    // Full cue correspondence can establish coverage without opening or closing credits.
    let spans =
        (start >= 0.0 && start <= 3.0_f64.min(d * 0.025) && end >= d - 5.0_f64.min(d * 0.05))
            || fit.as_ref().is_some_and(|f| {
                f.rate == 1.0
                    && f.count == 0
                    && f.verifies_pairs(s, r)
                    && r[r.len() - 1].start - r[0].start >= d * 0.6
            });
    Evidence {
        timeline: timeline.finish(),
        wording: wording.finish(),
        end,
        spans: spans as u8,
        fit: fit.unwrap_or_default(),
        provisional: provisional.unwrap_or_default(),
    }
}

fn center(fits: &[Alignment], d: f64) -> Option<Alignment> {
    if fits.len() < 2 {
        return fits.first().copied();
    }
    let mut counts = [0usize; 16];
    for f in fits {
        *counts.get_mut(f.count)? += 1
    }
    let count = counts.iter().position(|n| n * 2 > fits.len())?;
    let mut group: Vec<_> = fits.iter().filter(|f| f.count == count).copied().collect();
    let rate = median(group.iter().map(|f| f.rate).collect())?;
    let delay = median(group.iter().map(|f| f.delay).collect())?;
    let mid = Alignment::new(rate, delay);
    let supported = |f: &Alignment, group: &[Alignment]| {
        group.iter().filter(|v| f.agrees(v, d)).count() * 2 > fits.len()
    };
    if count == 0 {
        let bracket = group.len() >= 3
            && group.len() == fits.len()
            && group
                .iter()
                .any(|f| (f.delay - delay).abs() < 0.05 && (f.rate - rate).abs() * d < 0.05)
            && group.iter().all(|f| {
                (f.delay - delay).abs() <= 0.5 && (f.video_time(d) - mid.video_time(d)).abs() <= 0.5
            });
        return (supported(&mid, &group) || bracket).then_some(mid);
    }
    // Never synthesize a splice by averaging edit boundaries.
    let distance = |f: &Alignment| (f.delay - delay).abs() + (f.rate - rate).abs() * d;
    let key = |f: Alignment| {
        [f.rate, f.delay].into_iter().chain(
            f.edits
                .into_iter()
                .flat_map(|e| [e.from, e.resume, e.delay]),
        )
    };
    group.sort_by(|a, b| {
        distance(a).total_cmp(&distance(b)).then_with(|| {
            key(*a)
                .partial_cmp(key(*b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    group.iter().find(|f| supported(f, &group)).copied()
}

pub fn consensus(evidence: &[Evidence], d: f64, embedded: bool) -> Option<Alignment> {
    if !d.is_finite() || d <= 0.0 || evidence.len() > 512 {
        return None;
    }
    let n = evidence.iter().filter(|e| e.fit.valid()).count();
    let mut eligible = vec![];
    let mut clocks = HashMap::<u64, Vec<Alignment>>::new();
    for e in evidence {
        let f = if n == 0 { e.provisional } else { e.fit };
        if f.valid() && (e.end <= d + 0.5 || n == 1) {
            clocks.entry(e.timeline).or_default().push(f);
            eligible.push(e);
        }
    }
    let votes: Vec<_> = clocks.values().filter_map(|g| center(g, d)).collect();
    if n == 0 && votes.len() < 2 {
        return None;
    }
    let result = center(&votes, d)?;
    if !embedded
        && evidence.len() > 1
        && votes.len() == 1
        && (result.delay != 0.0 || result.rate != 1.0 || result.count > 0)
    {
        let supporters: Vec<_> = eligible
            .iter()
            .filter(|e| e.fit.agrees(&result, d))
            .collect();
        let translations = supporters
            .iter()
            .map(|e| e.wording)
            .collect::<HashSet<_>>()
            .len()
            > 1;
        let bounded = eligible.iter().filter(|e| e.end <= d + 0.5).count();
        let covers = n == 1
            && supporters.first()?.spans != 0
            && result.rate == 1.0
            && result.count == 0
            && evidence
                .iter()
                .all(|e| e.end > 0.0 && !e.provisional.valid());
        if bounded == 0 || !(translations || bounded < n || covers) {
            return None;
        }
    }
    Some(result)
}
