use super::*;

fn track(delay: f64, rate: f64) -> Vec<Cue> {
    (0..22)
        .map(|i| {
            let start =
                (i as f64 * 5.0 + 6.0 + ((i * i * 13 + i * 7) % 97) as f64 / 32.0) * rate + delay;
            Cue {
                start,
                end: start + rate,
                text: format!("Room {i} was locked again"),
            }
        })
        .collect()
}

#[test]
fn recovers_timing_and_rejects_cancelled_calls() {
    let cues = track(5.0, 1.0);
    let spoken = track(0.0, 0.96);
    for mode in [Mode::Automatic, Mode::Text, Mode::Speech] {
        let fit = estimate(&cues, &spoken, 120.0, mode, &|| false).unwrap();
        assert!((fit.rate - 0.96).abs() < 1e-6);
        assert!((fit.delay + 4.8).abs() < 1e-6);
        assert!(estimate(&cues, &spoken, 120.0, mode, &|| true).is_none());
    }
    let fit = estimate(&cues, &track(0.1, 1.0), 120.0, Mode::Pauses, &|| false).unwrap();
    assert!((fit.delay + 5.0).abs() < 0.01);
}

#[test]
fn repeated_clocks_cannot_outvote_an_independent_clock() {
    let captions = track(3.0, 1.0);
    let a = evaluate(&captions, &track(0.0, 1.0), 120.0, &|| false);
    let b = evaluate(&captions, &track(1.0, 1.0), 120.0, &|| false);
    assert!(consensus(&[a, a, b], 120.0, true).is_none());
    assert_eq!(consensus(&[a], 120.0, true).unwrap().delay, -3.0);
}

#[test]
fn cuts_clip_partial_cues_and_drop_removed_dialogue() {
    let mut cues = track(0.0, 1.0);
    let mut reference = cues.clone();
    for cue in &mut reference[11..] {
        cue.start += 7.0;
        cue.end += 7.0;
    }
    let fit = estimate(&cues, &reference, 130.0, Mode::Text, &|| false).unwrap();
    assert_eq!(fit.edits().len(), 1);
    let inverse = estimate(&reference, &cues, 120.0, Mode::Text, &|| false).unwrap();
    let edit = inverse.edits()[0];
    assert!(inverse
        .correct(edit.from + 1.0, edit.resume - 1.0)
        .is_none());
    assert_eq!(
        inverse.correct(edit.from - 1.0, edit.resume).unwrap().1,
        edit.from
    );
    cues[0].start = f64::NAN;
    assert!(estimate(&cues, &reference, 120.0, Mode::Text, &|| false).is_none());
}

#[test]
fn parses_unicode_captions_and_excludes_drawings() {
    let s = "1\r\n00:00:01,100 --> 00:00:02,200\r\n<i>Été &amp; 夏</i>";
    let bytes: Vec<_> = std::iter::once(0xfeff)
        .chain(s.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let cues = parse(&bytes).unwrap();
    assert_eq!(cues[0].text, "Été & 夏");
    let ass="[Events]\nFormat: Start, End, Text\nDialogue: 0:00:01.00,0:00:03.00,{\\p1}m 1 2{\\p0}Hello, world";
    assert_eq!(parse(ass.as_bytes()).unwrap()[0].text, "Hello, world");
    assert!(parse(b"00:02 --> 00:01\nBad").is_none());
    assert!(parse(&[0xff, 0xfe, 1]).is_none());
}

#[test]
fn parses_legacy_western_captions_without_overriding_unicode() {
    let legacy = b"1\r\n00:00:01,000 --> 00:00:03,000\r\nCaf\xe9 d\x92\xe9t\xe9 : 2\x80.";
    let unicode = "1\r\n00:00:01,000 --> 00:00:03,000\r\nCafé d’été : 2€.";
    let expected = vec![Cue {
        start: 1.0,
        end: 3.0,
        text: "Café d’été : 2€.".into(),
    }];
    assert_eq!(parse(unicode.as_bytes()), Some(expected.clone()));
    assert_eq!(parse(legacy), Some(expected));
    assert!(parse(&[b"\xef\xbb\xbf".as_slice(), legacy].concat()).is_none());
}

#[test]
fn dense_cues_observe_cancellation_and_the_token_budget() {
    let calls = std::cell::Cell::new(0);
    let cue = Cue {
        start: 0.0,
        end: 1.0,
        text: "a ".repeat(250_001),
    };
    assert!(phrases(std::slice::from_ref(&cue), false, &|| {
        calls.set(calls.get() + 1);
        calls.get() > 1
    })
    .is_none());
    assert_eq!(calls.get(), 2);
    assert!(phrases(&[cue], false, &|| false).is_none());
}

#[test]
fn unrelated_track_does_not_veto_a_verified_shift() {
    let source = track(4.0, 1.0);
    let reference = track(0.0, 1.0);
    let mut unrelated = track(0.0, 1.0);
    for (i, c) in unrelated.iter_mut().enumerate() {
        c.text = format!("Different dialogue number {i}");
        c.start = 2.0 + i as f64 * 2.0;
        c.end = c.start + 1.0;
    }
    let evidence = |r: &[Cue]| evaluate(&source, r, 120.0, &|| false);
    let good = evidence(&reference);
    let bad = evidence(&unrelated);
    for group in [[good, bad], [bad, good]] {
        assert_eq!(consensus(&group, 120.0, false).map(|f| f.delay), Some(-4.0));
    }
    for other in [good, evidence(&[]), evidence(&track(1.0, 1.0))] {
        assert!(consensus(&[good, other], 120.0, false).is_none());
    }
    let mut translated = reference.clone();
    for cue in &mut translated {
        cue.text = "Traduction".into();
    }
    assert!(consensus(&[evidence(&translated), bad], 120.0, false).is_none());
}

#[test]
fn short_lines_locate_a_cut_without_long_phrase_anchors() {
    let mut reference = track(0.0, 1.0);
    for (i, c) in reference.iter_mut().enumerate() {
        c.text = format!("第{i}話");
    }
    let mut source = reference.clone();
    for c in &mut source[11..] {
        c.start += 8.0;
        c.end += 8.0;
    }
    let fit = estimate(&source, &reference, 120.0, Mode::Automatic, &|| false).unwrap();
    assert_eq!(fit.edits().len(), 1);
    for (s, r) in source.iter().zip(&reference) {
        let (start, end) = fit.correct(s.start, s.end).unwrap();
        assert!((start - r.start).abs() < 0.001 && (end - r.end).abs() < 0.001);
    }
}

#[test]
fn partial_or_uncertain_evidence_cannot_authorize_a_lone_shift() {
    let source = track(4.0, 1.0);
    let mut reference = track(0.0, 1.0);
    let good = evaluate(&source, &reference, 120.0, &|| false);
    let uncertain = Evidence {
        end: 100.0,
        provisional: Alignment::new(1.0, 2.0),
        ..Evidence::default()
    };
    assert!(consensus(&[good, uncertain], 120.0, false).is_none());
    reference[7].end += 0.6;
    let partial = evaluate(&source, &reference, 120.0, &|| false);
    assert!(consensus(&[partial], 120.0, false).is_some());
    let distractor = Evidence {
        end: 100.0,
        ..Evidence::default()
    };
    assert!(consensus(&[partial, distractor], 120.0, false).is_none());
}

#[test]
fn simultaneous_layers_protect_the_longest_cue_at_a_splice() {
    let mut source = track(0.0, 1.0);
    for c in &mut source[11..] {
        c.start += 8.0;
        c.end += 8.0;
    }
    let mut reference = track(0.0, 1.0);
    let mut layer = source[10].clone();
    layer.text = "A sign across the scene".into();
    layer.end = reference[11].start + 1.0;
    source.insert(11, layer.clone());
    reference.insert(11, layer);
    let fit = estimate(&source, &reference, 120.0, Mode::Text, &|| false).unwrap();
    assert!(fit.verifies_pairs(&source, &reference));
    // When the second layer is absent from the reference, its end is
    // unverified and the splice must still be rejected in either order.
    reference.remove(11);
    for _ in 0..16 {
        assert!(estimate(&source, &reference, 120.0, Mode::Text, &|| false).is_none());
        source.swap(10, 11);
    }
}

#[test]
fn masked_dialogue_survives_omissions_but_periodic_clocks_and_excerpts_do_not() {
    let mut reference: Vec<_> = (0..180)
        .map(|i| {
            let start = 3.0 * i as f64 + (i as f64 * 1.73).sin() + 2.0;
            Cue {
                start,
                end: start + 1.5,
                text: "Dialogue".into(),
            }
        })
        .collect();
    let source: Vec<_> = reference
        .iter()
        .enumerate()
        .filter(|(i, _)| i % 6 != 1)
        .map(|(i, c)| {
            let start = c.start + 12.42 + 0.13 * (i as f64 * 1.4).sin();
            Cue {
                start,
                end: start + 1.0,
                text: "訳".into(),
            }
        })
        .collect();
    let shift = dense::shift(&source, &reference, 550., &|| false).unwrap();
    assert!((shift.delay + 12.42).abs() < 0.05);
    assert!(dense::shift(&source[..80], &reference, 550., &|| false).is_none());
    assert!(dense::shift(&source, &reference, 550., &|| true).is_none());
    for (i, c) in reference.iter_mut().enumerate() {
        c.start = i as f64 * 3.;
        c.end = c.start + 1.;
    }
    assert!(dense::shift(&reference, &reference, 550., &|| false).is_none());
}

#[test]
fn scene_votes_resist_isolated_outliers_but_not_sustained_cuts() {
    let mut anchors: Vec<_> = (0..40)
        .map(|i| {
            let x = i as f64 * 15.0 + 5.;
            Anchor {
                x,
                y: x + 2. + if i % 4 == 0 { 1.8 } else { 0.0 },
                end: x + 1.,
            }
        })
        .collect();
    let fit = dense::edition_shift(&anchors, 600.).unwrap();
    assert_eq!(fit.delay, 2.);
    for a in &mut anchors[13..18] {
        a.y = a.x + 12.;
    }
    assert!(dense::edition_shift(&anchors, 600.).is_none());
}

#[test]
fn oversized_ass_accepts_drawing_overhead_only_within_the_styled_budget() {
    let mut data =
        b"[Events]\nFormat: Start, End, Text\nDialogue: 0:00:01.00,0:00:03.00,{\\p1}".to_vec();
    data.resize(2 * 1024 * 1024 + 1, b' ');
    assert!(parse(&data).is_none());
    data.extend_from_slice(b"{\\p0}Hello");
    let cues = parse(&data).unwrap();
    assert_eq!(cues[0].text, "Hello");
    data.resize(parser::MAX_STYLED_BYTES + 1, b' ');
    assert!(parse(&data).is_none());
}

#[test]
fn short_insertions_follow_sustained_offsets_across_different_releases() {
    for base in [-2.0, 0.6] {
        let source: Vec<_> = (0..90)
            .map(|i| {
                let start = 5. + i as f64 * 4.;
                Cue {
                    start,
                    end: start + 2.,
                    text: format!("Scene {i} has started now"),
                }
            })
            .collect();
        let mut reference: Vec<_> = source
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let shift = base + (i / 30) as f64 * 1.3 + if i % 13 == 0 { 0.17 } else { 0. };
                Cue {
                    start: c.start + shift,
                    end: c.end + shift,
                    text: c.text.clone(),
                }
            })
            .collect();
        reference.remove(12);
        let fit = estimate(&source, &reference, 370., Mode::Automatic, &|| false).unwrap();
        assert_eq!(fit.edits().len(), 2);
        for (i, c) in source.iter().enumerate() {
            let expected = c.start + base + (i / 30) as f64 * 1.3;
            let (start, end) = fit.correct(c.start, c.end).unwrap();
            assert!((start - expected).abs() < 0.01 && (end - expected - 2.).abs() < 0.01);
        }
        // Three contradictory lines must not be hidden by timing-only recovery.
        for c in &mut reference[15..18] {
            c.start += 2.8;
            c.end += 2.8;
        }
        assert!(estimate(&source, &reference, 370., Mode::Automatic, &|| false).is_none());
    }
}

#[test]
fn separates_speed_from_breaks_with_missing_lines_and_jitter() {
    for rate in [1.0, 25.0 / 23.976, 24.0 / 25.0, 0.8] {
        let source: Vec<_> = (0..240)
            .map(|i| {
                let start = 10. + i as f64 * 5.;
                Cue {
                    start,
                    end: start + 2.,
                    text: format!("Dialogue {i} begins right here"),
                }
            })
            .collect();
        let clock = |i: usize, t: f64| t * rate - 1.7 + [0., 1.78, 3.43][i / 80];
        let reference: Vec<_> = source
            .iter()
            .enumerate()
            .filter(|(i, _)| i % 13 != 5)
            .map(|(i, c)| {
                let jitter = if i % 31 == 1 {
                    0.95
                } else {
                    (i % 5) as f64 * 0.03 - 0.06
                };
                Cue {
                    start: clock(i, c.start) + jitter,
                    end: clock(i, c.end) + jitter,
                    text: c.text.clone(),
                }
            })
            .collect();
        let fit = estimate(&source, &reference, 1280., Mode::Automatic, &|| false)
            .unwrap_or_else(|| panic!("no fit at {rate}"));
        assert_eq!(fit.edits().len(), 2);
        for (i, c) in source.iter().enumerate() {
            assert!((fit.video_time(c.start) - clock(i, c.start)).abs() < 0.12);
        }
    }
}

#[test]
fn short_ending_edits_preserve_dialogue_and_require_a_real_gap() {
    let source: Vec<_> = (0..100)
        .map(|i| {
            let start = 10. + i as f64 * 5. + if i >= 92 { 8. } else { 0. };
            Cue {
                start,
                end: start + 2.,
                text: format!("Dialogue {i} begins right here"),
            }
        })
        .collect();
    let mut reference = source.clone();
    for (i, cue) in reference.iter_mut().enumerate() {
        let shift = if i < 92 {
            0.
        } else if i < 96 {
            -5.
        } else {
            15.
        };
        cue.start += shift;
        cue.end += shift;
    }
    let fit = estimate(&source, &reference, 530., Mode::Automatic, &|| false).unwrap();
    assert_eq!(fit.edits().len(), 2);
    for (a, b) in source.iter().zip(&reference) {
        assert_eq!(fit.correct(a.start, a.end), Some((b.start, b.end)));
    }
    let mut overlapping = source;
    overlapping[91].end = overlapping[92].start - 1.;
    assert!(estimate(&overlapping, &reference, 530., Mode::Automatic, &|| false).is_none());
}
