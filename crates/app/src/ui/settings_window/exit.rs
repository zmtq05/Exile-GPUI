#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitKind {
    AutoClose,
    AutoRestart,
    GameSwitch,
    ManualRestart,
    Quit,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Unsettled {
    Draft,
    TextDraft,
    OffGameDraft,
    SettingsPending,
    SettingsFailed,
    LivePending,
    LiveFailed,
    SearchPending,
    SearchFailed,
    Notes,
    QuickNote,
    Slots,
    Calibration,
    RestartInput,
    EditorOpen,
    ActiveSession,
}

impl ExitKind {
    /// 직접 종료는 맡긴 쓰기를 회수한다. 창에 남은 편집은 먼저 확인한다.
    pub(crate) fn blocks(self, reason: Unsettled) -> bool {
        use Unsettled::*;
        match reason {
            Draft | TextDraft | LiveFailed | SearchFailed => true,
            SettingsPending | SettingsFailed | LivePending | SearchPending | Notes => {
                self != Self::Quit
            }
            OffGameDraft => self == Self::GameSwitch,
            QuickNote => matches!(self, Self::AutoRestart | Self::GameSwitch),
            Slots => matches!(self, Self::AutoClose | Self::AutoRestart | Self::GameSwitch),
            Calibration | ActiveSession => self == Self::AutoRestart,
            RestartInput => matches!(self, Self::ManualRestart | Self::GameSwitch),
            EditorOpen => matches!(self, Self::AutoClose | Self::AutoRestart),
        }
    }
}

#[cfg(test)]
#[test]
fn unsettled_exit_policy_matrix() {
    use ExitKind::*;
    use Unsettled::*;
    let exits = [AutoClose, AutoRestart, GameSwitch, ManualRestart, Quit];
    for (reason, expected) in [
        (Draft, [true; 5]),
        (TextDraft, [true; 5]),
        (OffGameDraft, [false, false, true, false, false]),
        (SettingsPending, [true, true, true, true, false]),
        (SettingsFailed, [true, true, true, true, false]),
        (LivePending, [true, true, true, true, false]),
        (LiveFailed, [true; 5]),
        (SearchPending, [true, true, true, true, false]),
        (SearchFailed, [true; 5]),
        (Notes, [true, true, true, true, false]),
        (QuickNote, [false, true, true, false, false]),
        (Slots, [true, true, true, false, false]),
        (Calibration, [false, true, false, false, false]),
        (RestartInput, [false, false, true, true, false]),
        (EditorOpen, [true, true, false, false, false]),
        (ActiveSession, [false, true, false, false, false]),
    ] {
        assert_eq!(
            exits.map(|exit| exit.blocks(reason)),
            expected,
            "{reason:?}"
        );
    }
}
