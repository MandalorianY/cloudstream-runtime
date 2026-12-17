use super::*;

fn is_step(source_gap: f64, reference_gap: f64) -> bool {
    (reference_gap - source_gap).abs() > 1.5 + source_gap * 0.06
}

// Identically segmented editions can include short or repeated lines that
// the unique phrase index deliberately skips. Use their order only when the
// complete text sequence agrees, then verify every corrected interval.
pub(super) fn paired(s: &[Cue], r: &[Cue], d: f64, cancel: &dyn Fn() -> bool) -> Option<Alignment> {
    if s.len() < 12 || s.len() != r.len() || !s.iter().zip(r).all(|(a, b)| a.text == b.text) {
        return None;
    }
    // Avoid allocating a second index on ordinary constant-delay tracks.
    if !s.windows(2).zip(r.windows(2)).any(|(a, b)| {
        let gap = a[1].start - a[0].start;
        is_step(gap, b[1].start - b[0].start)
    }) || cancel()
    {
        return None;
    }
    let anchors: Vec<_> = s
        .iter()
        .zip(r)
        .map(|(a, b)| Anchor {
            x: a.start,
            end: a.end,
            y: b.start,
        })
        .collect();
    let fit = runs_fit(&anchors, d, s, r, cancel, true)?;
    fit.verifies_pairs(s, r).then_some(fit)
}

// Fit independent runs with one shared playback speed. An edit changes only delay.
pub(super) fn estimate(
    a: &[Anchor],
    d: f64,
    s: &[Cue],
    r: &[Cue],
    cancel: &dyn Fn() -> bool,
) -> Option<Alignment> {
    runs_fit(a, d, s, r, cancel, false)
}

fn runs_fit(
    a: &[Anchor],
    d: f64,
    s: &[Cue],
    r: &[Cue],
    cancel: &dyn Fn() -> bool,
    paired: bool,
) -> Option<Alignment> {
    if a.len() < 12 || !spans(a, d) {
        return None;
    }
    let mut boundaries = vec![0];
    for (i, p) in a.windows(2).enumerate() {
        let gap = p[1].x - p[0].x;
        if is_step(gap, p[1].y - p[0].y) {
            if boundaries.len() >= 16 {
                return None;
            }
            boundaries.push(i + 1);
        }
    }
    if boundaries.len() < 2 {
        return None;
    }
    boundaries.push(a.len());
    let runs: Vec<_> = boundaries.windows(2).map(|p| &a[p[0]..p[1]]).collect();
    let rate = median(
        runs.iter()
            .map(|run| Some(fit(run)?.rate))
            .collect::<Option<_>>()?,
    )?;
    if !(0.94..=1.06).contains(&rate) {
        return None;
    }
    let delay = |run: &[Anchor]| {
        if run.last()?.x - run.first()?.x < 30.0 {
            return None;
        }
        for axis in [false, true] {
            let mut values: Vec<_> = run.iter().map(|v| if axis { v.x } else { v.y }).collect();
            values.sort_by(f64::total_cmp);
            values.dedup();
            if values.len() < 6 {
                return None;
            }
        }
        let offset = median(run.iter().map(|v| v.y - v.x * rate).collect())?;
        (offset.abs() <= 120.0 && run.iter().all(|v| (v.y - rate * v.x - offset).abs() <= 0.6))
            .then_some(offset)
    };
    let mut previous = delay(runs[0])?;
    let mut result = Alignment::new(rate, previous);
    for p in runs.windows(2) {
        let next = delay(p[1])?;
        if cancel() || (previous - next).abs() < 1.5 {
            return None;
        }
        let (l, h) = (p[0].last()?, p[1].first()?);
        let removed = ((previous - next) / rate).max(0.0);
        let remaining = h.x - l.x - removed;
        if remaining <= 0.0 || remaining > 45.0 || h.y <= l.y {
            return None;
        }
        // A sign can legitimately continue past the next dialogue start. For
        // fully paired tracks there is no missing cue in the gap: preserve all
        // preceding layers, then verify every mapped interval in paired().
        if paired {
            let end = p[0].iter().map(|a| a.end).max_by(f64::total_cmp)?;
            result.edits[result.count] = Edit {
                from: (h.x - removed).max(end).min(h.x),
                resume: h.x,
                delay: next,
            };
            result.count += 1;
            previous = next;
            continue;
        }
        let mut lines: HashMap<String, Vec<f64>> = HashMap::new();
        for c in r
            .iter()
            .filter(|c| c.start >= l.y - 0.6 && c.start <= h.y + 0.6)
        {
            lines
                .entry(c.text.to_lowercase())
                .or_default()
                .push(c.start);
        }
        // Include even short layers that did not produce a phrase anchor.
        let mut lower = s
            .iter()
            .filter(|c| c.start == l.x)
            .map(|c| c.end)
            .fold(l.end, f64::max);
        let mut upper = h.x;
        for c in s.iter().filter(|c| c.start > l.x && c.start < h.x) {
            let Some(times) = lines.get(&c.text.to_lowercase()) else {
                continue;
            };
            let plausible = |offset: f64| {
                let expected = c.start * rate + offset;
                times
                    .get(times.partition_point(|t| *t < expected - 0.6))
                    .is_some_and(|t| *t <= expected + 0.6)
            };
            match (plausible(previous), plausible(next)) {
                (true, false) => lower = lower.max(c.end),
                (false, true) => upper = upper.min(c.start),
                _ => {}
            }
        }
        if lower > upper - removed + 0.001 {
            return None;
        }
        let from = (upper - removed).min(lower.max(l.x + remaining / 2.0));
        result.edits[result.count] = Edit {
            from,
            resume: upper.min(from + removed),
            delay: next,
        };
        result.count += 1;
        previous = next;
    }
    Some(result)
}
