//! 플레이하는 동안 안전 장치가 움직인 횟수와 사람이 연 창. 이름, 글, 키 종류는 담지 않는다.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{STATE_FORMAT, Versioned, deserialize_state_format};

pub const FILE: &str = "safety.json";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SafetyCounts {
    /// 숨어 있던 오버레이 창이 보인 횟수. 알림과 게임으로 돌아올 때 되살아난 창도 센다.
    pub overlay_shows: u64,
    /// 포커스를 받으면 안 되는 오버레이가 다른 프로세스에서 전경을 가져간 횟수.
    pub focus_taken: u64,
    /// 앱이 일부러 게임에 넘기지 않은 키 누름. 자동 반복과, 게임에 다시 보내기로 한 짧은 누름은
    /// 보내지 못했더라도 세지 않는다.
    pub keys_consumed: u64,
    /// 훅이 놓쳤다가 뒤늦게 찾아낸 키 뗌.
    pub releases_recovered: u64,
    /// 되돌려 놓을 생각으로 클립보드를 쓴 횟수. 글을 남겨 두는 채팅 명령과, 복사한 글을
    /// 확인하지 못해 복원을 시도하지 않은 경우는 세지 않는다.
    pub clipboard_borrowed: u64,
    /// 그 가운데 원래 내용이 돌아오지 않은 횟수. 개인정보를 비운 것은 세고, 다른 프로그램의 새 글을 남긴 것은 세지 않는다.
    pub clipboard_not_restored: u64,
    /// 붙여넣기, 채팅 명령, 아이템 복사 키를 보내기 시작한 횟수.
    pub sends: u64,
    /// 그 가운데 보내기가 끝났을 때 게임이 전경이 아니던 횟수. 도중에 전경을 잃으면 보내기를 바로 멈춘다.
    pub sends_focus_changed: u64,
    /// 사람이 연 횟수. 다른 버전이 적은 창 이름도 잃지 않도록 문자열로 둔다.
    pub opened: BTreeMap<String, u64>,
}

impl SafetyCounts {
    pub fn add(&mut self, more: Self) {
        self.overlay_shows += more.overlay_shows;
        self.focus_taken += more.focus_taken;
        self.keys_consumed += more.keys_consumed;
        self.releases_recovered += more.releases_recovered;
        self.clipboard_borrowed += more.clipboard_borrowed;
        self.clipboard_not_restored += more.clipboard_not_restored;
        self.sends += more.sends;
        self.sends_focus_changed += more.sends_focus_changed;
        for (kind, count) in more.opened {
            *self.opened.entry(kind).or_default() += count;
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Entry {
    commit: String,
    #[serde(flatten)]
    counts: SafetyCounts,
}

/// 앱 커밋별 누계. 마지막에 실행한 커밋이 맨 앞이다.
#[derive(Serialize, Deserialize)]
pub struct SafetyHistory {
    #[serde(deserialize_with = "deserialize_state_format")]
    format_version: u32,
    commits: Vec<Entry>,
}

impl Versioned for SafetyHistory {}

impl Default for SafetyHistory {
    fn default() -> Self {
        Self {
            format_version: STATE_FORMAT,
            commits: Vec::new(),
        }
    }
}

impl SafetyHistory {
    pub fn current(&mut self, commit: &str) -> &mut SafetyCounts {
        let known = self.commits.iter().position(|e| e.commit == commit);
        let counts = known.map(|i| self.commits.remove(i).counts);
        let entry = Entry {
            commit: commit.to_owned(),
            counts: counts.unwrap_or_default(),
        };
        self.commits.insert(0, entry);
        self.commits.truncate(20);
        &mut self.commits[0].counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{load_or_default, save_atomic};

    /// 모든 칸이 다른 값이라, 더하다가 빠뜨린 칸이 드러난다.
    fn counts(n: u64) -> SafetyCounts {
        SafetyCounts {
            overlay_shows: n,
            focus_taken: 2 * n,
            keys_consumed: 3 * n,
            releases_recovered: 4 * n,
            clipboard_borrowed: 5 * n,
            clipboard_not_restored: 6 * n,
            sends: 7 * n,
            sends_focus_changed: 8 * n,
            opened: BTreeMap::from([("Search".into(), 9 * n)]),
        }
    }

    #[test]
    fn sessions_accumulate_per_commit_and_keep_the_last_twenty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("safety.json");
        let mut first = load_or_default::<SafetyHistory>(&path);
        assert!(first.writable);
        first.value.current("aa").add(counts(1));
        save_atomic(&path, &first.value).unwrap();

        let mut second = load_or_default::<SafetyHistory>(&path).value;
        second.current("bb").add(counts(4));
        second.current("aa").add(counts(2));
        assert_eq!(*second.current("bb"), counts(4));
        assert_eq!(*second.current("aa"), counts(3));
        assert_eq!(second.commits.len(), 2);
        for i in 0..19 {
            second.current(&format!("{i:02x}"));
        }
        let kept: Vec<_> = second.commits.iter().map(|e| e.commit.as_str()).collect();
        assert_eq!(kept.len(), 20);
        assert_eq!((kept[0], kept[19]), ("12", "aa"));
    }

    #[test]
    fn counters_and_windows_of_other_versions_keep_the_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("safety.json");
        let json = br#"{"format_version":1,"commits":[
            {"commit":"aa","sends":3,"later_counter":7,"opened":{"Search":3,"LaterWindow":5}}
        ]}"#;
        std::fs::write(&path, json).unwrap();
        let mut loaded = load_or_default::<SafetyHistory>(&path);
        assert!(loaded.writable && loaded.notices.is_empty());
        let expected = SafetyCounts {
            sends: 3,
            opened: BTreeMap::from([("Search".into(), 3), ("LaterWindow".into(), 5)]),
            ..Default::default()
        };
        assert_eq!(*loaded.value.current("aa"), expected);
        save_atomic(&path, &loaded.value).unwrap();
        let mut again = load_or_default::<SafetyHistory>(&path).value;
        assert_eq!(*again.current("aa"), expected);
    }
}
