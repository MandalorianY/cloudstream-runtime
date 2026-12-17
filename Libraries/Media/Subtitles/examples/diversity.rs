//! Offline subtitle diversity benchmark. See the crate README for the corpus layout.
use std::{
    collections::HashMap,
    env, fs, io,
    path::{Path, PathBuf},
};
use subtitle_sync::{consensus, estimate, evaluate, parse, Cue, Mode};

const SHIFT: f64 = 5.35;
struct Case {
    id: usize,
    format: String,
    primary: Option<Vec<Cue>>,
    alternate: Option<Option<Vec<Cue>>>,
}

fn read_case(root: &Path, line: &str) -> io::Result<Case> {
    let fields: Vec<_> = line.split_whitespace().collect();
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, format!("bad index row: {line}"));
    if !(2..=3).contains(&fields.len()) {
        return Err(invalid());
    }
    let load = |name: &str| -> io::Result<Option<Vec<Cue>>> {
        if Path::new(name).file_name().and_then(|n| n.to_str()) != Some(name) {
            return Err(invalid());
        }
        Ok(parse(&fs::read(root.join("data").join(name))?).filter(|v| !v.is_empty()))
    };
    Ok(Case {
        id: fields[0].parse().map_err(|_| invalid())?,
        format: fields[1]
            .rsplit_once('.')
            .ok_or_else(invalid)?
            .1
            .to_string(),
        primary: load(fields[1])?,
        alternate: fields.get(2).map(|name| load(name)).transpose()?,
    })
}

fn duration(track: &[Cue]) -> f64 {
    track.iter().map(|c| c.end).fold(0., f64::max) + 3.
}

fn transform(track: &[Cue], name: &str) -> (Vec<Cue>, Vec<f64>) {
    let midpoint = track[track.len() / 2].start;
    track
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let (rate, offset) = match name {
                "clean" => (1., 0.),
                "fps" => (25. / 24., SHIFT),
                "cut" if c.start >= midpoint => (1., 14.35),
                "rhythm" if i % 7 == 3 => return None,
                "rhythm" => (1., SHIFT + 0.12 * (i as f64 * 37.).sin()),
                "support" if i % 11 == 8 => return None,
                "support" => (1., 0.08 * (i as f64 * 19.).sin()),
                _ => (1., SHIFT),
            };
            let text = if name == "rhythm" {
                "…".to_owned()
            } else {
                c.text.clone()
            };
            Some((
                Cue {
                    start: c.start * rate + offset,
                    end: c.end * rate + offset,
                    text,
                },
                c.start,
            ))
        })
        .unzip()
}

fn median_ms(errors: &[f64]) -> String {
    let mut sorted = errors.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    if n == 0 {
        return String::new();
    }
    (((sorted[n / 2] + sorted[(n - 1) / 2]) * 500.) as u64).to_string()
}

fn label(c: &Cue) -> String {
    c.text
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}
fn unique(track: &[Cue]) -> HashMap<String, Option<f64>> {
    let mut times = HashMap::new();
    for cue in track {
        times
            .entry(label(cue))
            .and_modify(|v| *v = None)
            .or_insert(Some(cue.start));
    }
    times
}

impl Case {
    fn row(&self, name: &str, result: &str, n: usize, hits: usize, value: &str) {
        println!(
            "{},{},{name},{result},{n},{hits},{value}",
            self.id, self.format
        );
    }

    fn score(&self, name: &str, n: usize, errors: &[f64]) {
        let limit = if name == "release500" { 0.5 } else { 0.25 };
        let hits = errors.iter().filter(|&&e| e <= limit).count();
        let pass = hits * 100 >= 95 * n;
        let result = match name {
            "baseline" => "measured",
            "release" | "release500" => {
                if pass {
                    "within"
                } else {
                    "outside"
                }
            }
            _ => {
                if pass {
                    "pass"
                } else {
                    "incorrect"
                }
            }
        };
        self.row(name, result, n, hits, &median_ms(errors));
    }

    // Hide the words of unique common lines, not their timing. This measures
    // agreement between two editions, not ground truth against spoken audio.
    fn release(&self, track: &[Cue], other: &[Cue]) {
        let source = unique(track);
        let target = unique(other);
        let mut pairs = Vec::new();
        let (mut masked, _) = transform(track, "shift");
        let mut next = f64::NEG_INFINITY;
        for c in &mut masked {
            let key = label(c);
            if c.start < next || key.chars().count() < 6 || source[&key].is_none() {
                continue;
            }
            if let Some(&Some(time)) = target.get(&key) {
                pairs.push((c.start, time));
                next = c.start + 30.;
                c.text = "…".into();
            }
        }
        let n = pairs.len();
        if n < 10 || pairs[n - 1].0 - pairs[0].0 <= duration(track) * 0.5 {
            self.row("release", "unscorable", n, 0, "");
            return;
        }
        let baseline: Vec<_> = pairs.iter().map(|(a, b)| (a - b).abs()).collect();
        self.score("baseline", n, &baseline);
        if let Some(fit) = estimate(&masked, other, duration(other), Mode::Automatic, &|| false) {
            let errors: Vec<_> = pairs
                .iter()
                .map(|&(a, b)| (fit.video_time(a) - b).abs())
                .collect();
            self.score("release500", n, &errors);
            self.score("release", n, &errors);
        } else {
            self.row("release", "deferred", n, 0, "")
        }
    }

    fn audit(&self, wrong: &[Cue]) {
        let Some(track) = &self.primary else {
            self.row("parse", "failed", 0, 0, "");
            return;
        };
        let d = duration(track);
        self.row("parse", "ok", track.len(), 0, &(d as u64).to_string());
        for name in [
            "clean",
            "shift",
            "fps",
            "cut",
            "rhythm",
            "wrong",
            "mixed",
            "corroborated",
        ] {
            let (src, expected) = transform(track, name);
            let mut list = Vec::new();
            if name != "wrong" {
                list.push(evaluate(&src, track, d, &|| false))
            }
            if matches!(name, "wrong" | "mixed" | "corroborated") {
                list.push(evaluate(&src, wrong, d, &|| false))
            }
            if name == "corroborated" {
                let (support, _) = transform(track, "support");
                list.push(evaluate(&src, &support, d, &|| false));
            }
            let fit = consensus(&list, d, false);
            if name == "wrong" {
                self.row(
                    name,
                    if fit.is_some() {
                        "incorrect"
                    } else {
                        "rejected"
                    },
                    0,
                    0,
                    "",
                );
            } else if let Some(fit) = fit {
                // Retain original cue IDs: dropping an interval must not shift later comparisons.
                let errors: Vec<_> = src
                    .iter()
                    .zip(&expected)
                    .filter_map(|(c, t)| {
                        fit.correct(c.start, c.end)
                            .map(|(start, _)| (start - t).abs())
                    })
                    .collect();
                self.score(name, expected.len(), &errors);
            } else {
                self.row(name, "deferred", expected.len(), 0, "")
            }
        }
        match &self.alternate {
            Some(Some(other)) => self.release(track, other),
            Some(None) => self.row("release", "parseFailed", 0, 0, ""),
            None => (),
        }
    }
}

fn main() -> io::Result<()> {
    let root = PathBuf::from(
        env::args_os()
            .nth(1)
            .ok_or_else(|| io::Error::other("expected corpus directory"))?,
    );
    let index = fs::read_to_string(root.join("index.txt"))?;
    let cases = index
        .lines()
        .map(|s| read_case(&root, s))
        .collect::<io::Result<Vec<_>>>()?;
    if cases.iter().filter(|c| c.primary.is_some()).count() < 2 {
        return Err(io::Error::other("need two readable titles"));
    }
    println!(
        "id,format,scenario,result,cueCount,hitsAtThreshold,medianErrorMs_or_parseDurationSec"
    );
    for (i, case) in cases.iter().enumerate() {
        let wrong = cases[i + 1..]
            .iter()
            .chain(&cases[..i])
            .find_map(|c| c.primary.as_deref())
            .ok_or_else(|| io::Error::other("missing distractor"))?;
        case.audit(wrong);
    }
    Ok(())
}
