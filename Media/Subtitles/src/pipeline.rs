//! Pull-based synchronization: hosts perform only the I/O requested by Rust.
//! No request owns pointers, futures, player state, or an executor.
use crate::{consensus, estimate, evaluate, Alignment, Cue, Evidence, Mode};
use std::ops::ControlFlow::{self, Break, Continue};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Request {
    File = 1,
    Embedded,
    Providers,
    Speech,
    Bridges,
    Pauses,
}

impl Request {
    pub fn start(explicit_file: bool) -> Self {
        if explicit_file {
            Self::File
        } else {
            Self::Embedded
        }
    }

    /// Analyze one input. Run independently for each member of a batch.
    /// For Bridges, input is the full reference and transcript is the same
    /// sparse speech track supplied to Speech. Failed bridges cast no vote.
    pub fn analyze(
        self,
        source: &[Cue],
        input: &[Cue],
        transcript: Option<&[Cue]>,
        duration: f64,
        cancel: &dyn Fn() -> bool,
    ) -> Option<Evidence> {
        if cancel() || !duration.is_finite() || duration <= 0.0 {
            return None;
        }
        let result = match self {
            Self::Embedded | Self::Providers | Self::File => {
                evaluate(source, input, duration, cancel)
            }
            Self::Speech | Self::Pauses => {
                let mode = if self == Self::Speech {
                    Mode::Speech
                } else {
                    Mode::Pauses
                };
                Evidence {
                    fit: estimate(source, input, duration, mode, cancel).unwrap_or_default(),
                    ..Evidence::default()
                }
            }
            Self::Bridges => {
                let clock = estimate(input, transcript?, duration, Mode::Speech, cancel)?;
                // First put this full reference on the audio clock. Only then
                // match the translation, preserving edits and rate changes.
                let mut corrected = Vec::with_capacity(input.len());
                for cue in input {
                    if cancel() {
                        return None;
                    }
                    if let Some((start, end)) = clock.correct(cue.start, cue.end) {
                        corrected.push(Cue {
                            start,
                            end,
                            text: cue.text.clone(),
                        });
                    }
                }
                evaluate(source, &corrected, duration, cancel)
            }
        };
        (!cancel()).then_some(result)
    }

    pub fn retain(self, item: &Evidence) -> bool {
        matches!(self, Self::Embedded | Self::Providers)
            && (item.fit.valid() || item.provisional.valid())
    }

    /// Complete one batch. Continue only on a new request. An empty
    /// Speech batch means no transcript; a zero fit means try translation.
    pub fn complete(
        self,
        items: &[Evidence],
        duration: f64,
    ) -> ControlFlow<Option<Alignment>, Self> {
        if !duration.is_finite() || duration <= 0.0 || items.len() > 512 {
            return Break(None);
        }
        let single = || match items {
            [item] if item.fit.valid() => Some(item.fit),
            _ => None,
        };
        let (embedded, next) = match self {
            Self::File | Self::Pauses => return Break(single()),
            Self::Speech => {
                return match items {
                    [_] if single().is_none() => Continue(Self::Bridges),
                    _ => Break(single()),
                }
            }
            Self::Embedded => (true, Self::Providers),
            Self::Providers => (false, Self::Speech),
            Self::Bridges => (true, Self::Pauses),
        };
        match consensus(items, duration, embedded) {
            Some(fit) => Break(Some(fit)),
            None => Continue(next),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Request::*;

    fn track(delay: f64, translated: bool) -> Vec<Cue> {
        (0..22)
            .map(|i| {
                let start = (6 + i * 5) as f64 + ((i * i * 13 + i * 7) % 97) as f64 / 32.0 + delay;
                Cue {
                    start,
                    end: start + 1.,
                    text: if translated {
                        "Autre phrase".into()
                    } else {
                        format!("Room {i} was locked again")
                    },
                }
            })
            .collect()
    }

    #[test]
    fn exclusive_file_and_lazy_fallbacks() {
        let fit = Alignment::new(1., -2.);
        let vote = Evidence {
            fit,
            ..Evidence::default()
        };
        assert_eq!(Request::start(true), File);
        assert_eq!(File.complete(&[], 120.), Break(None));
        assert_eq!(File.complete(&[vote], 120.), Break(Some(fit)));
        assert_eq!(Request::start(false), Embedded);
        assert_eq!(Embedded.complete(&[vote], 120.), Break(Some(fit)));
        assert_eq!(Embedded.complete(&[], 120.), Continue(Providers));
        assert_eq!(Providers.complete(&[vote], 120.), Break(Some(fit)));
        assert_eq!(Providers.complete(&[], 120.), Continue(Speech));
        assert_eq!(Speech.complete(&[], 120.), Break(None));
        assert_eq!(Speech.complete(&[vote], 120.), Break(Some(fit)));
        assert_eq!(
            Speech.complete(&[Evidence::default()], 120.),
            Continue(Bridges)
        );
        assert_eq!(Bridges.complete(&[], 120.), Continue(Pauses));
        assert_eq!(Pauses.complete(&[vote], 120.), Break(Some(fit)));
        assert_eq!(Pauses.complete(&[], 120.), Break(None));
        assert_eq!(Embedded.complete(&[], f64::NAN), Break(None));
    }

    #[test]
    fn transcript_resolves_conflicting_clocks_before_pause_matching() {
        let s = track(5., true);
        let speech = track(0., false);
        let refs = [track(-2., false), track(3., false)];
        let analyze = |stage: Request, input: &[Cue]| {
            stage
                .analyze(&s, input, Some(&speech), 120., &|| false)
                .unwrap()
        };
        let candidates = refs.each_ref().map(|r| analyze(Providers, r));
        assert!(candidates.iter().all(|e| Providers.retain(e)));
        assert!(!Embedded.retain(&Evidence::default()));
        assert_eq!(Providers.complete(&candidates, 120.), Continue(Speech));
        assert_eq!(
            Speech.complete(&[analyze(Speech, &speech)], 120.),
            Continue(Bridges)
        );
        let votes = refs.each_ref().map(|r| analyze(Bridges, r));
        assert_eq!(
            Bridges.complete(&votes, 120.),
            Break(Some(Alignment::new(1., -5.)))
        );
        assert!(Bridges
            .analyze(&s, &refs[0], None, 120., &|| false)
            .is_none());
        assert!(Bridges
            .analyze(&s, &refs[0], Some(&speech), 120., &|| true)
            .is_none());
    }
}
