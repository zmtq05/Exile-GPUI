use super::{Duration, FILE, Game, Instant, LogEvent, MapTracker, Names, TailState, parse_line};

fn read<'a>(chunks: impl IntoIterator<Item = &'a [u8]>) -> impl Iterator<Item = LogEvent> {
    let mut tail = TailState::at_end(FILE, 0);
    chunks.into_iter().flat_map(move |bytes| {
        let chunk = tail.on_bytes(bytes);
        assert_eq!(chunk.oversized, 0);
        chunk.lines.into_iter().filter_map(|line| parse_line(&line))
    })
}

pub(super) fn checked(bytes: &[u8]) -> impl Iterator<Item = LogEvent> {
    let events: Vec<_> = read([bytes]).collect();
    assert_eq!(read(bytes.chunks(1)).collect::<Vec<_>>(), events);
    for cut in 1..bytes.len() {
        let (left, right) = bytes.split_at(cut);
        assert_eq!(
            read([left, right]).collect::<Vec<_>>(),
            events,
            "cut at byte {cut}"
        );
    }
    // Pull the next line only when its turn arrives, including after a UI click.
    read(bytes.split_inclusive(|&byte| byte == b'\n'))
}

#[test]
fn notice_waits_for_newline_and_ignores_chat() {
    let mut tail = TailState::at_end(FILE, 0);
    let partial = "[INFO Client 1] : 절벽에 진입했습니다.\r";
    assert!(tail.on_bytes(partial.as_bytes()).lines.is_empty());
    let chunk = tail.on_bytes(
        "\n[INFO Client 1] #가짜: 점술에 진입했습니다.\n[INFO Client 1] : 해변에 진입했습니다\n"
            .as_bytes(),
    );
    assert_eq!(chunk.lines.len(), 3);
    assert_eq!(
        chunk
            .lines
            .iter()
            .filter_map(|s| parse_line(s))
            .collect::<Vec<_>>(),
        [LogEvent::AreaEntered {
            name: "절벽".into()
        }]
    );
}

fn reopens_after_finish(first: &LogEvent, next: &LogEvent) -> bool {
    let mut tracker = MapTracker::for_game(Game::Poe2);
    let now = Instant::now();
    let names = Names::default();
    let deliver = |t: &mut MapTracker, event| {
        t.on_log(event, &names, now, true, Some(Duration::ZERO), String::new)
    };
    assert!(deliver(&mut tracker, first));
    assert!(tracker.finish_active_generation(1, now, true, Some(Duration::ZERO)));
    deliver(&mut tracker, next);
    assert_eq!(tracker.take_run_changes().finished.len(), 1);
    tracker.has_active()
}

fn augury_visits(log: &str) -> [(LogEvent, LogEvent); 3] {
    read([log.as_bytes()])
        .collect::<Vec<_>>()
        .windows(2)
        .filter_map(|pair| match pair {
            [
                generation @ LogEvent::AreaGenerated { area, .. },
                notice @ LogEvent::AreaEntered { .. },
            ] if area.as_str() == "MapAugury" => Some((generation.clone(), notice.clone())),
            _ => None,
        })
        .collect::<Vec<_>>()
        .try_into()
        .expect("the demo visits MapAugury three times")
}

#[test]
fn same_notice_for_distinct_seeds_and_same_key_without_them() {
    let demo = include_str!("../../../../../tools/replay/poe2-maps.txt");
    let [first, revisit, next] = augury_visits(demo);
    assert_eq!(first, revisit);
    assert_ne!(first.0, next.0);
    assert_eq!(first.1, next.1);
    assert!(!reopens_after_finish(&first.0, &revisit.0));
    assert!(reopens_after_finish(&first.0, &next.0));

    for suffix in [
        "",
        " with seed unavailable",
        " with seed 42x",
        " with seed 18446744073709551616",
    ] {
        let masked: String = demo
            .lines()
            .map(|line| match line.split_once(" with seed ") {
                Some((prefix, _)) => format!("{prefix}{suffix}\r\n"),
                None => format!("{line}\r\n"),
            })
            .collect();
        let [first, revisit, next] = augury_visits(&masked);
        assert!(matches!(
            first.0,
            LogEvent::AreaGenerated { seed: None, .. }
        ));
        assert_eq!(first, revisit);
        assert_eq!(first, next);
        assert!(reopens_after_finish(&first.0, &revisit.0));
        assert!(reopens_after_finish(&first.0, &next.0));
    }
}
