use std::time::{Duration, Instant};

#[derive(Default)]
pub struct GuideFade {
    timeout: Option<Duration>,
    deadline: Option<Instant>,
}

impl GuideFade {
    /// `timeout`이 없으면 자동 숨김을 끈다. `hold` 중에는 만료를 세지 않는다.
    /// 나머지 경우에는 표시 여부와, 있다면 표시가 끝나는 시각을 돌려준다.
    pub fn update(
        &mut self,
        now: Instant,
        timeout: Option<Duration>,
        hold: bool,
        reveal: bool,
    ) -> (bool, Option<Instant>) {
        let timeout = timeout.filter(|duration| !duration.is_zero());
        let timeout_changed = self.timeout != timeout;
        self.timeout = timeout;
        let Some(timeout) = timeout.filter(|_| !hold) else {
            self.deadline = None;
            return (true, None);
        };
        if timeout_changed || reveal || self.deadline.is_none() {
            self.deadline = Some(now + timeout);
        }
        let next_check = self.deadline.filter(|&deadline| now < deadline);
        (next_check.is_some(), next_check)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIVE_SECONDS: Option<Duration> = Some(Duration::from_secs(5));

    #[test]
    fn zero_cancels_an_expired_timeout() {
        let mut fade = GuideFade::default();
        let now = Instant::now();
        fade.update(now, FIVE_SECONDS, false, false);
        assert_eq!(
            fade.update(
                now + Duration::from_secs(6),
                Some(Duration::ZERO),
                false,
                false
            ),
            (true, None)
        );
    }

    #[test]
    fn hides_at_the_deadline() {
        let mut fade = GuideFade::default();
        let start = Instant::now();
        let deadline = start + Duration::from_secs(5);
        assert_eq!(
            fade.update(start, FIVE_SECONDS, false, false),
            (true, Some(deadline))
        );
        let before_deadline = deadline - Duration::from_millis(1);
        assert!(fade.update(before_deadline, FIVE_SECONDS, false, false).0);
        assert_eq!(
            fade.update(deadline, FIVE_SECONDS, false, false),
            (false, None)
        );
    }

    #[test]
    fn a_reveal_event_restarts_the_timer_even_while_hidden() {
        let mut fade = GuideFade::default();
        let start = Instant::now();
        fade.update(start, FIVE_SECONDS, false, false);
        let event = start + Duration::from_secs(7);
        assert!(!fade.update(event, FIVE_SECONDS, false, false).0);
        assert_eq!(
            fade.update(event, FIVE_SECONDS, false, true),
            (true, Some(start + Duration::from_secs(12)))
        );
    }

    #[test]
    fn staying_visible_suspends_the_timer_and_releasing_starts_a_full_countdown() {
        let mut fade = GuideFade::default();
        let start = Instant::now();
        fade.update(start, FIVE_SECONDS, false, false);
        assert_eq!(
            fade.update(start + Duration::from_secs(1), FIVE_SECONDS, true, false),
            (true, None)
        );
        let exit = start + Duration::from_secs(15);
        assert_eq!(fade.update(exit, FIVE_SECONDS, true, false), (true, None));
        let deadline = start + Duration::from_secs(20);
        assert_eq!(
            fade.update(exit, FIVE_SECONDS, false, false),
            (true, Some(deadline))
        );
        assert!(!fade.update(deadline, FIVE_SECONDS, false, false).0);
    }

    #[test]
    fn a_hold_condition_immediately_shows_a_hidden_guide() {
        let mut fade = GuideFade::default();
        let start = Instant::now();
        fade.update(start, FIVE_SECONDS, false, false);
        let later = start + Duration::from_secs(5);
        assert!(!fade.update(later, FIVE_SECONDS, false, false).0);
        assert_eq!(fade.update(later, FIVE_SECONDS, true, false), (true, None));
    }

    #[test]
    fn disabling_fade_shows_the_guide_and_cancels_the_timer() {
        let mut fade = GuideFade::default();
        let start = Instant::now();
        fade.update(start, FIVE_SECONDS, false, false);
        let later = start + Duration::from_secs(5);
        assert!(!fade.update(later, FIVE_SECONDS, false, false).0);
        assert_eq!(fade.update(later, None, false, false), (true, None));
        assert_eq!(
            fade.update(later + Duration::from_secs(60), None, false, false),
            (true, None)
        );
    }

    #[test]
    fn enabling_and_changing_the_timeout_start_a_full_countdown() {
        let mut fade = GuideFade::default();
        let start = Instant::now();
        fade.update(start, None, false, false);
        let enable = start + Duration::from_secs(10);
        assert_eq!(
            fade.update(enable, FIVE_SECONDS, false, false),
            (true, Some(start + Duration::from_secs(15)))
        );
        let change = start + Duration::from_secs(14);
        assert_eq!(
            fade.update(change, Some(Duration::from_secs(2)), false, false),
            (true, Some(start + Duration::from_secs(16)))
        );
    }
}
