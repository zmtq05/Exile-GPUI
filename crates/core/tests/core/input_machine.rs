use exile_core::input::*;

fn m() -> KeyMachine {
    KeyMachine::new(ActionKey::GuideNext, 1000)
}
fn short() -> Option<Action> {
    Some(Action {
        key: ActionKey::GuideNext,
        phase: ActionPhase::Short,
    })
}
fn long() -> Option<Action> {
    Some(Action {
        key: ActionKey::GuideNext,
        phase: ActionPhase::Long,
    })
}

#[test]
fn fifty_short_presses() {
    let mut k = m();
    let mut n = 0;
    for i in 0..50u32 {
        let t = i * 200;
        k.on_event(RawKey::Down, t);
        if k.on_event(RawKey::Up, t + 80) == short() {
            n += 1
        }
    }
    assert_eq!(n, 50);
}

#[test]
fn autorepeat_ignored() {
    let mut k = m();
    assert_eq!(k.on_event(RawKey::Down, 0), None);
    assert_eq!(k.on_event(RawKey::Down, 30), None);
    assert_eq!(k.on_event(RawKey::Up, 60), short());
}

#[test]
fn long_fires_once_at_deadline() {
    let mut k = m();
    k.on_event(RawKey::Down, 0);
    assert_eq!(k.deadline(), Some(1000));
    assert_eq!(k.on_deadline(999), None);
    assert_eq!(k.on_deadline(1000), long());
    assert_eq!(k.on_event(RawKey::Down, 1030), None);
    assert_eq!(k.on_event(RawKey::Up, 1200), None);
}

#[test]
fn release_after_deadline_without_timer_is_long() {
    let mut k = m();
    k.on_event(RawKey::Down, 0);
    assert_eq!(k.on_event(RawKey::Up, 1001), long());
}

#[test]
fn wraparound_long() {
    let mut k = m();
    let t0 = u32::MAX - 100;
    k.on_event(RawKey::Down, t0);
    assert_eq!(k.deadline(), Some(899));
    assert_eq!(k.on_deadline(898), None);
    assert_eq!(k.on_deadline(899), long());
}

#[test]
fn reset_then_normal() {
    let mut k = m();
    k.on_event(RawKey::Down, 0);
    k.reset();
    assert_eq!(k.on_event(RawKey::Up, 50), None);
    k.on_event(RawKey::Down, 100);
    assert_eq!(k.on_event(RawKey::Up, 150), short());
}

fn compare_press_sequence(
    seed: u64,
    case: usize,
    hold: bool,
    symbols: impl IntoIterator<Item = u8>,
) {
    const LIMIT: u64 = 1000;
    let key = if hold {
        ActionKey::GuideHint
    } else {
        ActionKey::GuideNext
    };
    let mut machine = KeyMachine::new(key, LIMIT as u32);
    // Use an unbounded logical clock in the model and project it to wrapping ticks for the machine.
    let mut wall = u64::from(u32::MAX) - 100;
    let mut down: Option<u64> = None;
    let mut opened = false;
    for (step, symbol) in symbols.into_iter().enumerate() {
        let context = format!("seed={seed:#x} case={case} step={step} hold={hold} symbol={symbol}");
        wall += 15;
        let time = match symbol {
            1..=3 => down.unwrap_or(wall) + LIMIT + u64::from(symbol) - 2,
            4..=6 => down.unwrap_or(wall) + LIMIT + u64::from(symbol) - 5,
            _ => wall,
        };
        let due = down.is_some_and(|start| time >= start + LIMIT);
        let phase = match symbol {
            0 => {
                down.get_or_insert(time);
                None
            }
            1..=3 => {
                let released = down.take().is_some();
                let was_open = std::mem::take(&mut opened);
                if !released || was_open && !hold {
                    None
                } else if !due {
                    Some(ActionPhase::Short)
                } else if was_open {
                    Some(ActionPhase::Release)
                } else {
                    Some(ActionPhase::Long)
                }
            }
            4..=6 if due && !opened => {
                opened = true;
                Some(ActionPhase::Long)
            }
            7 => {
                down = None;
                let was_open = std::mem::take(&mut opened);
                (hold && was_open).then_some(ActionPhase::Release)
            }
            _ => None,
        };
        let at = time as u32;
        let actual = match symbol {
            0..=3 => {
                let event = if symbol == 0 {
                    RawKey::Down
                } else {
                    RawKey::Up
                };
                if hold {
                    machine.on_hold_event(event, at)
                } else {
                    machine.on_event(event, at)
                }
            }
            4..=6 => machine.on_deadline(at),
            _ if hold => machine.cancel_hold(),
            _ => {
                machine.reset();
                None
            }
        };
        assert_eq!(
            actual,
            phase.map(|phase| Action { key, phase }),
            "{context}"
        );
        assert_eq!(
            machine.deadline(),
            down.filter(|_| !opened).map(|t| (t + LIMIT) as u32),
            "{context}"
        );
        assert_eq!(machine.is_hold_open(), opened, "{context}");
    }
}

#[test]
fn key_machine_matches_reference_for_all_short_sequences_and_seeded_long_sequences() {
    for hold in [false, true] {
        for case in 0..8usize.pow(5) {
            let symbols = (0..5).map(|position| ((case >> (3 * position)) & 7) as u8);
            compare_press_sequence(0x5EED_2026, case, hold, symbols);
        }
        for seed in [0x5EED_2026, 0xC0DE_0001] {
            let mut rng = seed;
            let symbols = (0..4096).map(|_| (super::xorshift64(&mut rng) & 7) as u8);
            compare_press_sequence(seed, 0, hold, symbols);
        }
    }
}
