use super::{AreaKind, Event, Observation};
use serde::Serialize;

// These are positions in the redacted stream, never source line numbers.
// A matching shape cannot establish the origin of an untagged notice.
#[derive(Serialize)]
#[serde(tag = "rule")]
pub(super) enum OrderMatch {
    NameOriginAfterTown {
        events: [usize; 4],
        name: NameComparison,
    },
    NameOriginAfterThirdGeneration {
        events: [usize; 5],
        first_name: NameComparison,
        second_name: NameComparison,
    },
    FinishedUnseededInstanceNeverReopens {
        events: [usize; 2],
    },
}

#[derive(Serialize)]
pub(super) struct NameComparison {
    earlier: Option<bool>,
    current: Option<bool>,
}

impl Observation {
    fn fresh_map(&self) -> bool {
        matches!(
            self.event,
            Event::Generated {
                zone: AreaKind::Map,
                fresh: true,
                ..
            }
        )
    }

    fn expected(&self) -> Option<usize> {
        match self.event {
            Event::Generated {
                expected_name_id, ..
            } => expected_name_id,
            Event::Entered { .. } | Event::Login => None,
        }
    }
}

fn compare(name: usize, earlier: &Observation, current: &Observation) -> NameComparison {
    NameComparison {
        earlier: earlier.expected().map(|id| name == id),
        current: current.expected().map(|id| name == id),
    }
}

fn departure(prefix: &[Observation]) -> Option<(&Observation, &Observation)> {
    let index = prefix.iter().rposition(|o| o.event.is_map())?;
    let a = &prefix[index];
    let away = &prefix[index + 1..];
    if !a.fresh_map() {
        return None;
    }
    let exit = away.first()?;
    let mut town_name = None;
    for o in away {
        match o.event {
            Event::Login => town_name = None,
            Event::Generated {
                zone: AreaKind::Town,
                expected_name_id,
                ..
            } => {
                town_name = expected_name_id;
            }
            // Skip a town's own notice at most once. Without two distinct
            // pack labels it could have been the outstanding notice for A.
            Event::Entered {
                name_id: Some(label),
                ..
            } if town_name == Some(label) && a.expected().is_some_and(|id| id != label) => {
                town_name = None;
            }
            Event::Generated { .. } | Event::Entered { .. } => return None,
        }
    }
    Some((a, exit))
}

pub(super) fn order_matches(events: &[Observation]) -> Vec<OrderMatch> {
    let mut found = Vec::new();
    let mut previous_unseeded = None;
    for (i, observation) in events.iter().enumerate() {
        let n = observation.n;
        let name = match observation.event {
            Event::Generated {
                zone: AreaKind::Map,
                area_id,
                level_id,
                seed_id,
                ..
            } => {
                let key = (area_id, level_id);
                if seed_id.is_none()
                    && let Some((old, first)) = previous_unseeded
                    && old == key
                {
                    found.push(OrderMatch::FinishedUnseededInstanceNeverReopens {
                        events: [first, n],
                    });
                }
                previous_unseeded = seed_id.is_none().then_some((key, n));
                continue;
            }
            Event::Entered {
                name_id: Some(name),
                ..
            } => name,
            Event::Entered { name_id: None, .. } | Event::Generated { .. } | Event::Login => {
                continue;
            }
        };
        let [prefix @ .., current] = &events[..i] else {
            continue;
        };
        if !current.fresh_map() {
            continue;
        }
        if let Some((a, exit)) = departure(prefix) {
            found.push(OrderMatch::NameOriginAfterTown {
                events: [a.n, exit.n, current.n, n],
                name: compare(name, a, current),
            });
        }
        if let [.., a, b, notice] = prefix
            && a.fresh_map()
            && b.fresh_map()
            && let Event::Entered {
                name_id: Some(first),
                renamed: false,
            } = notice.event
        {
            found.push(OrderMatch::NameOriginAfterThirdGeneration {
                events: [a.n, b.n, notice.n, current.n, n],
                first_name: compare(first, a, b),
                second_name: compare(name, b, current),
            });
        }
    }
    found
}
