use super::{median, Alignment, Anchor, Cue};

// When cues are missing, filtering by the previous cue's end can select
// different subsets on each side. Vote with independent starts instead.
pub(super) fn shift(s: &[Cue], r: &[Cue], d: f64, cancel: &dyn Fn() -> bool) -> Option<Alignment> {
    let independent = |track: &[Cue]| {
        let mut last = f64::NEG_INFINITY;
        track
            .iter()
            .filter_map(|c| {
                if c.start - last < 0.6 {
                    return None;
                }
                last = c.start;
                Some(last)
            })
            .take(5001)
            .collect::<Vec<_>>()
    };
    let (a, b) = (independent(s), independent(r));
    let n = a.len().min(b.len());
    let m = a.len().max(b.len());
    if n < 40 || m > 5000 || n * 3 < m * 2 {
        return None;
    }
    // 50 ms bins with a 350 ms window. Each onset contributes at most
    // once to any window. Require a clear winner over recurring patterns.
    const BINS_PER_SECOND: f64 = 20.0;
    const CENTER: usize = 120 * 20;
    const WIDTH: usize = 7;
    let mut bins = vec![0usize; 2 * CENTER + WIDTH];
    for &x in &a {
        if cancel() {
            return None;
        }
        for &y in &b[b.partition_point(|t| *t < x - 120.15)..] {
            if y > x + 120.15 {
                break;
            }
            let bin = ((y - x) * BINS_PER_SECOND).round() as i32 + (CENTER + WIDTH / 2) as i32;
            if let Some(v) = bins.get_mut(bin as usize) {
                *v += 1;
            }
        }
    }
    let votes: Vec<usize> = bins.windows(WIDTH).map(|w| w.iter().sum()).collect();
    let (peak, &best) = votes.iter().enumerate().max_by_key(|(_, v)| *v)?;
    if best * 10 < n * 7
        || votes
            .iter()
            .enumerate()
            .any(|(i, &v)| i.abs_diff(peak) > 10 && v * 4 >= best * 3)
    {
        return None;
    }
    let guess = (peak as f64 - CENTER as f64) / BINS_PER_SECOND;
    let mut offsets = Vec::new();
    let mut quarters = [0; 4];
    let mut available = [0; 4];
    for &y in &b {
        let q = ((y / d * 4.) as usize).min(3);
        available[q] += 1;
        let i = a.partition_point(|x| *x + guess < y - 0.2);
        if let Some(&x) = a.get(i).filter(|&&x| x + guess <= y + 0.2) {
            offsets.push(y - x);
            quarters[q] += 1;
        }
    }
    // Some tracks only include opening and closing dialogue. Accept
    // those only with strong support at both ends and no missing section.
    if offsets.len() * 2 < m
        || (quarters.iter().filter(|&&n| n >= 3).count() < 3
            && (quarters[0] < 10 || quarters[3] < 10))
        || quarters
            .iter()
            .zip(available)
            .any(|(&hits, total)| total >= 5 && hits * 3 < total)
    {
        return None;
    }
    let delay = median(offsets)?;
    (delay.abs() <= 120.).then(|| Alignment::new(1., delay))
}

// Different editions may split dialogue at different words. Collapse crowded
// scenes to one vote each so lines of karaoke cannot dominate an episode.
pub(super) fn edition_shift(anchors: &[Anchor], d: f64) -> Option<Alignment> {
    if anchors.len() < 12 {
        return None;
    }
    let mut scene_offsets = Vec::new();
    let mut rest = anchors;
    while let Some(first) = rest.first() {
        let end = rest.partition_point(|a| a.x - first.x < 10.);
        let offset = median(rest[..end].iter().map(|a| a.y - a.x).collect())?;
        scene_offsets.push((first.x, offset));
        rest = &rest[end..];
    }
    if scene_offsets.len() < 12 {
        return None;
    }
    let delay = median(scene_offsets.iter().map(|a| a.1).collect())?;
    let f = Alignment::new(1., delay);
    if !f.valid() || f.conflicts(anchors) {
        return None;
    }
    let mut support = [0usize; 4];
    let mut total = [0usize; 4];
    for (x, offset) in scene_offsets {
        let q = (((x + delay) * 4. / d) as usize).min(3);
        total[q] += 1;
        if (offset - delay).abs() <= 0.5 {
            support[q] += 1;
        }
    }
    if support.iter().sum::<usize>() * 5 < total.iter().sum::<usize>() * 3
        || support.iter().zip(total).any(|(&n, t)| n < 1 || n * 3 < t)
    {
        return None;
    }
    Some(f)
}
