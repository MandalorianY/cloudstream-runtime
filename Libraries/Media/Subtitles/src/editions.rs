use super::*;

// Some editions combine frame-rate drift with small breaks between acts.
// Detect a sustained change on both sides of each gap, then fit a shared
// speed within acts. A whole-episode slope would absorb the insertions.
pub(super) fn short_insertions(
    a: &[Anchor],
    d: f64,
    cancel: &dyn Fn() -> bool,
) -> Option<Alignment> {
    if a.len() < 24 || !spans(a, d) || cancel() {
        return None;
    }
    let local = median(
        a.windows(10)
            .filter_map(|w| {
                let span = w[9].x - w[0].x;
                (span >= 10.).then(|| (w[9].y - w[0].y) / span)
            })
            .collect(),
    )
    .unwrap_or(1.)
    .clamp(0.79, 1.06);
    let offset = |run: &[Anchor], rate: f64| median(run.iter().map(|p| p.y - rate * p.x).collect());
    let mut runs = Vec::new();
    let mut start = 0;
    for i in 12..=a.len() - 12 {
        if i - start < 12 {
            continue;
        }
        if cancel() {
            return None;
        }
        // An isolated backwards phrase may refer to a different scene.
        // Keep it in the final evidence, but don't place a cut against it.
        let prior = if a[i - 1].y < a[i - 2].y {
            a[i - 2]
        } else {
            a[i - 1]
        };
        let gap = a[i].x - prior.x;
        let step = a[i].y - prior.y - local * gap;
        if gap <= 0. || gap > 60. || step < 0.55 {
            continue;
        }
        let left = offset(&a[i - 9..i], local)?;
        let right = offset(&a[i..i + 9], local)?;
        if !(0.75..=3.5).contains(&(right - left))
            || a[i..i + 4]
                .iter()
                .filter(|p| (p.y - local * p.x - right).abs() <= 0.6)
                .count()
                < 3
            || (a[i].y - local * a[i].x - right).abs() > 0.9
            || (prior.y - local * prior.x - left).abs() > 0.9
        {
            continue;
        }
        if runs.len() >= 15 {
            return None;
        }
        runs.push(&a[start..i]);
        start = i;
    }
    if runs.is_empty() {
        return None;
    }
    runs.push(&a[start..]);
    let rate = median(
        runs.iter()
            .map(|run| Some(fit(run)?.rate))
            .collect::<Option<_>>()?,
    )?;
    let mut result = Alignment::new(rate, offset(runs[0], rate)?);
    let mut support = 0;
    for (index, run) in runs.iter().enumerate() {
        let at = run[0].x;
        let delay = offset(run, rate)?;
        let hits = run
            .iter()
            .filter(|p| (p.y - p.x * rate - delay).abs() <= 0.6)
            .count();
        if delay.abs() > 120. || run.last()?.x - at < 30. || hits * 4 < run.len() * 3 {
            return None;
        }
        support += hits;
        if index > 0 {
            if !(0.75..=3.5).contains(&(delay - result.offset(at))) {
                return None;
            }
            result.edits[result.count] = Edit {
                from: at,
                resume: at,
                delay,
            };
            result.count += 1;
        }
    }
    (support * 5 >= a.len() * 4 && result.valid() && !result.conflicts(a)).then_some(result)
}

// A recut ending can contain short scenes, too short to estimate their own
// speed. Only borrow the speed from a strongly matched main program.
pub(super) fn ending(
    a: &[Anchor],
    source: &[Cue],
    d: f64,
    cancel: &dyn Fn() -> bool,
) -> Option<Alignment> {
    if a.len() < 60 || !spans(a, d) || cancel() {
        return None;
    }
    let main = &a[..a.len() * 4 / 5];
    let initial = fit(main)?;
    let hits: Vec<_> = main
        .iter()
        .copied()
        .filter(|p| (p.y - initial.video_time(p.x)).abs() <= 0.6)
        .collect();
    if hits.len() * 10 < main.len() * 9 || hits.last()?.y - hits.first()?.y < d * 0.55 {
        return None;
    }
    let mut result = fit(&hits)?;
    if result.conflicts(main) {
        return None;
    }
    let residual = |p: &Anchor| p.y - result.rate * p.x;
    let mut i = main.len();
    while i < a.len() {
        if cancel() {
            return None;
        }
        let previous = result.offset(a[i].x);
        let delay = residual(&a[i]);
        if (delay - previous).abs() < 2.
            || i + 4 > a.len()
            || a[i..i + 4].iter().any(|p| (residual(p) - delay).abs() > 1.)
        {
            i += 1;
            continue;
        }
        let delay = median(a[i..i + 4].iter().map(residual).collect())?;
        let (left, right) = (a[i - 1], a[i]);
        if delay.abs() > 120.
            || right.x - left.x > 45.
            || right.y <= left.y
            || a[i + 3].x - right.x < 5.
            || a[i..i + 4]
                .windows(2)
                .any(|p| p[0].x >= p[1].x || p[0].y >= p[1].y)
        {
            return None;
        }
        // Removing time is safe only in a genuine gap, not over dialogue.
        let removed = ((previous - delay) / result.rate).max(0.);
        let mut resume = right.x;
        if removed > 0. {
            let mut end = left.end;
            let mut gap = 0.;
            for cue in source.iter().filter(|c| c.start <= right.x) {
                if cue.start - end > gap {
                    gap = cue.start - end;
                    resume = cue.start;
                }
                end = end.max(cue.end);
            }
            if gap < removed {
                return None;
            }
        }
        *result.edits.get_mut(result.count)? = Edit {
            from: resume - removed,
            resume,
            delay,
        };
        result.count += 1;
        i += 4;
    }
    let supported = a
        .iter()
        .filter(|p| (result.video_time(p.x) - p.y).abs() <= 0.6)
        .count();
    (result.count > 0 && result.valid() && supported * 10 >= a.len() * 9 && !result.conflicts(a))
        .then_some(result)
}
