use super::*;

fn starts(cues: &[Cue], dense: bool) -> Vec<f64> {
    let mut times = vec![];
    for (i, c) in cues.iter().enumerate() {
        if !dense
            && i > 0
            && c.start - cues[i - 1].end <= 0.45
            && c.start - cues[i - 1].start <= 3.2
        {
            continue;
        }
        if times
            .last()
            .is_some_and(|last: &f64| c.start - *last < if dense { 1.0 } else { 1.9 })
        {
            continue;
        }
        times.push(c.start);
    }
    times
}
fn matches(s: &[f64], r: &[f64], f: &Alignment) -> Vec<Anchor> {
    let mut i = 0;
    let mut hits = vec![];
    for &x in s {
        let expected = f.video_time(x);
        while i < r.len() && r[i] < expected - 0.875 {
            i += 1
        }
        if i < r.len() && r[i] <= expected + 0.875 {
            hits.push(Anchor { x, y: r[i], end: x });
            i += 1;
        }
    }
    hits
}
pub(super) fn constant(
    source: &[Cue],
    reference: &[Cue],
    d: f64,
    rough: bool,
) -> Option<Alignment> {
    if d > 300.0 || source.len().max(reference.len()) > 120 {
        return None;
    }
    let (s, r) = (starts(source, true), starts(reference, true));
    let n = s.len().min(r.len());
    if n < if rough { 14 } else { 16 } {
        return None;
    }
    let mut offsets: Vec<_> = s
        .iter()
        .flat_map(|x| r.iter().map(move |y| ((y - x) * 1000.0).round()))
        .filter(|v| v.abs() <= 120000.0)
        .collect();
    offsets.sort_unstable_by(f64::total_cmp);
    let mut peaks = vec![];
    let mut lo = 0;
    for hi in 0..offsets.len() {
        while offsets[hi] - offsets[lo] > if rough { 800.0 } else { 40.0 } {
            lo += 1
        }
        let count = hi - lo + 1;
        if count >= 4 {
            peaks.push((count, offsets[(hi + lo) / 2] / 1000.0));
        }
    }
    let &(best, delay) = peaks.iter().rev().max_by_key(|v| v.0)?;
    let (width, num, den) = if rough { (0.9, 3, 4) } else { (0.25, 2, 3) };
    if best < 6.max(n / if rough { 2 } else { 4 })
        || peaks
            .iter()
            .any(|(count, t)| (t - delay).abs() > width && count * den >= best * num)
    {
        return None;
    }
    let f = Alignment::new(1.0, delay);
    let hits = matches(&s, &r, &f);
    if hits.len() * 3 < s.len().max(r.len()) * 2 {
        return None;
    }
    let precise: Vec<_> = hits
        .iter()
        .filter(|a| (a.y - a.x - delay).abs() <= if rough { 0.5 } else { 0.05 })
        .collect();
    (precise.last()?.y - precise.first()?.y >= d * 0.6).then_some(f)
}

// Search ±120 seconds in quarter-second bins. Reject periodic competing peaks.
fn peak(s: &[f64], r: &[f64], d: f64, cancel: &dyn Fn() -> bool) -> Option<Alignment> {
    let steps = (d * 0.06 / 1.4).ceil() as i32;
    let mut peaks = vec![];
    for i in -steps..=steps {
        if cancel() {
            return None;
        }
        let rate = 1.0 + 0.06 * i as f64 / steps as f64;
        let mut bins = [0usize; 967];
        for &x in s {
            let t = x * rate;
            let lower = r.partition_point(|y| *y < t - 120.875);
            for &y in &r[lower..] {
                if y >= t + 120.875 {
                    break;
                }
                let delta = (y - t) * 4.0;
                if delta.abs() < 483.5 {
                    bins[(delta.round() as i32 + 483) as usize] += 1;
                }
            }
        }
        let mut count: usize = bins[..6].iter().sum();
        for end in 6..bins.len() {
            count += bins[end];
            if count >= 20.max(s.len() / 3) {
                if peaks.len() >= 4096 {
                    return None;
                }
                peaks.push((count, rate, (end as f64 - 486.0) / 4.0));
            }
            count -= bins[end - 6];
        }
    }
    let &(best, rate, delay) = peaks.iter().rev().max_by_key(|v| v.0)?;
    if peaks.iter().any(|(n, r, t)| {
        n * 13 >= best * 10
            && ((t - delay).abs() >= 4.0 || ((r - rate) * d + t - delay).abs() >= 4.0)
    }) {
        return None;
    }
    Some(Alignment::new(rate, delay))
}
pub(super) fn estimate(
    source: &[Cue],
    reference: &[Cue],
    d: f64,
    cancel: &dyn Fn() -> bool,
) -> Option<Alignment> {
    if !(60.0..=14400.0).contains(&d) {
        return None;
    }
    sparse_estimate(source, reference, d, cancel).or_else(|| {
        if d < 120.0 || cancel() {
            return None;
        }
        dense::shift(source, reference, d, cancel)
    })
}

fn sparse_estimate(
    source: &[Cue],
    reference: &[Cue],
    d: f64,
    cancel: &dyn Fn() -> bool,
) -> Option<Alignment> {
    let (s, r) = (starts(source, false), starts(reference, false));
    let (min, max) = (s.len().min(r.len()), s.len().max(r.len()));
    if d < 120.0 || min < 32 {
        return constant(source, reference, d, false);
    }
    if max > 2400 {
        return None;
    }
    let sample: Vec<_> = s.iter().step_by(s.len().div_ceil(320)).copied().collect();
    let guess = peak(&sample, &r, d, cancel)?;
    let f = fit(&matches(&s, &r, &guess))?;
    if !f.valid() {
        return None;
    }
    let hits = matches(&s, &r, &f);
    if hits.len() * 100 < min * 55 || hits.len() * 100 < max * 35 {
        return None;
    }
    let mut covered = 0;
    for q in 0..4 {
        let range = q as f64 * d / 4.0..(q + 1) as f64 * d / 4.0;
        let n = hits.iter().filter(|a| range.contains(&a.y)).count();
        let available = r.iter().filter(|y| range.contains(*y)).count();
        if n < 4.min(available) || n * 4 < available {
            return None;
        }
        if n > 0 {
            covered += 1
        }
    }
    (covered >= 3).then_some(f)
}

pub(super) fn pauses(s: &[Cue], r: &[Cue], d: f64, cancel: &dyn Fn() -> bool) -> Option<Alignment> {
    let mut starts: Vec<_> = s.iter().map(|c| c.start).collect();
    starts.dedup();
    let onsets: Vec<_> = r
        .windows(2)
        .filter(|p| (0.33..15.0).contains(&(p[1].start - p[0].end)) && p[1].start <= d)
        .map(|p| p[1].start)
        .collect();
    if starts.len() < 9 || onsets.len() < 9 {
        return None;
    }
    let bounds = (-1.0 - starts[0])..=(d + 1.0 - s.iter().map(|c| c.end).max_by(f64::total_cmp)?);
    let mut votes = vec![0.0; 4801];
    let mut budget = 4_000_000usize;
    for &y in &onsets {
        if cancel() {
            return None;
        }
        for &x in &starts[starts.partition_point(|x| *x < y - 120.0)..] {
            if x > y + 120.0 {
                break;
            }
            budget = budget.checked_sub(1)?;
            let bin = ((y - x) * 20.0).round() as i32 + 2400;
            for i in (bin - 9).max(0)..=(bin + 9).min(4800) {
                votes[i as usize] += 1.0 - ((i - bin) as f64 / 10.0).powi(2);
            }
        }
    }
    let (index, &best) = votes
        .iter()
        .enumerate()
        .rev()
        .max_by(|a, b| f64::total_cmp(a.1, b.1))?;
    let offset = |i: usize| (i as f64 - 2400.0) / 20.0;
    let delay = offset(index);
    if best < 8.0
        || !bounds.contains(&delay)
        || votes.iter().enumerate().any(|(i, &n)| {
            i.abs_diff(index) > 16
                && n > best - 2.5_f64.max(best * 0.25)
                && (n > best * 0.85 || bounds.contains(&offset(i)))
        })
    {
        return None;
    }
    let mut i = 0;
    let mut hits = vec![];
    for y in onsets {
        while i < starts.len() && starts[i] + delay < y - 0.45 {
            i += 1
        }
        if i < starts.len() && starts[i] + delay <= y + 0.45 {
            hits.push((y, y - starts[i]));
            i += 1
        }
    }
    if hits.len() < 9 || hits.last()?.0 - hits[0].0 < d * 0.45 {
        return None;
    }
    let exact = median(hits.iter().map(|v| v.1).collect())?;
    ((exact - delay).abs() <= 0.2 && bounds.contains(&(exact - 0.1)))
        .then_some(Alignment::new(1.0, exact - 0.1))
}
