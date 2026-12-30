use std::{path::Path, sync::Arc};

use super::{
    Hotkey, SettingKey, Settings, SettingsSaveError, fields::changed_values, save_settings,
};
use crate::input::bindings::ResolvedKey;

/// 목록은 통째로 쓰므로 처음 고칠 때 본 값과 비교해야 한다.
#[derive(Clone)]
pub struct Draft {
    pub seen: Arc<Settings>,
    pub to: Arc<Settings>,
}

/// 고치는 동안 바깥에서 바뀐 목록과 그때 파일에 있던 설정.
#[derive(Debug, Clone)]
pub struct ListConflict {
    pub key: SettingKey,
    pub file: Arc<Settings>,
}

pub struct SavedDraft {
    pub settings: Settings,
    /// 실제로 쓴 편집. 충돌한 목록은 들어 있지 않다.
    pub written: Draft,
    pub conflict: Option<ListConflict>,
}

impl Draft {
    /// 바깥에서 바뀐 목록은 쓰지 않고 나머지 편집을 저장한다. 나머지도 쓰지 못하면 충돌을 먼저 알린다.
    pub fn save(
        &self,
        path: &Path,
        resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
    ) -> Result<SavedDraft, SettingsSaveError> {
        let mut written = self.clone();
        let mut conflict = None;
        loop {
            match save_settings(path, &written.seen, &written.to, &resolve) {
                Ok(settings) => {
                    // 그사이 파일이 또 바뀌었을 수 있으므로, 쓰지 않은 편집을 방금 쓴 파일과 견준다.
                    let conflict = changed_values(&written.to, &self.to)
                        .map(|(key, _)| key)
                        .find(|key| !matches_edit(*key, &self.seen, &self.to, &settings))
                        .map(|key| ListConflict {
                            key,
                            file: Arc::new(settings.clone()),
                        });
                    return Ok(SavedDraft {
                        settings,
                        written,
                        conflict,
                    });
                }
                Err(SettingsSaveError::ListChanged(found)) => {
                    written.discard(found.key);
                    conflict.get_or_insert(found);
                }
                Err(error) => {
                    return Err(conflict.map_or(error, SettingsSaveError::ListChanged));
                }
            }
            if written.seen == written.to
                && let Some(conflict) = conflict
            {
                return Err(SettingsSaveError::ListChanged(conflict));
            }
        }
    }

    pub fn clean(saved: Arc<Settings>) -> Self {
        Self {
            seen: saved.clone(),
            to: saved,
        }
    }

    pub fn edit(&mut self, from: &Settings, to: &Settings) {
        for (key, _) in changed_values(from, to) {
            if key.same(&self.seen, &self.to) {
                key.copy(from, Arc::make_mut(&mut self.seen));
            }
            key.copy(to, Arc::make_mut(&mut self.to));
        }
    }

    /// 저장한 키를 다시 고쳤으면 방금 쓴 값이 새 기준이다.
    pub fn settle(&mut self, submitted: &Self, saved: Arc<Settings>) {
        let mut next = Self::clean(saved);
        for (key, _) in changed_values(&submitted.to, &self.to) {
            if matches_edit(key, &self.seen, &self.to, &next.to) {
                continue;
            }
            if key.same(&submitted.seen, &submitted.to) {
                if key.same(&self.seen, &self.to) {
                    continue;
                }
                key.copy(&self.seen, Arc::make_mut(&mut next.seen));
            }
            key.copy(&self.to, Arc::make_mut(&mut next.to));
        }
        *self = next;
    }

    /// 아직 저장을 맡기지 못한 목록은 파일을 다시 읽어도 비교 기준을 지킨다.
    pub fn rebase(&mut self, base: Arc<Settings>) {
        let mut next = Self::clean(base);
        for (key, _) in changed_values(&self.seen, &self.to) {
            if key.same(&self.to, &next.to) {
                continue;
            }
            if key.is_list(&self.to) {
                key.copy(&self.seen, Arc::make_mut(&mut next.seen));
            }
            key.copy(&self.to, Arc::make_mut(&mut next.to));
        }
        *self = next;
    }

    pub fn discard(&mut self, key: SettingKey) {
        key.copy(&self.seen, Arc::make_mut(&mut self.to));
    }
}

fn matches_edit(key: SettingKey, seen: &Settings, to: &Settings, file: &Settings) -> bool {
    // 서로 다른 중복 그룹을 지워도 화면에 남은 값은 같을 수 있다.
    key.same(to, file)
        && !(key == SettingKey::ChatMacroGroups && seen.chat_macros.duplicate_list().is_some())
}

pub(super) fn conflict(seen: &Settings, to: &Settings, file: &Settings) -> Option<SettingKey> {
    changed_values(seen, to).map(|(key, _)| key).find(|key| {
        key.is_list(to) && !key.same_list_source(seen, file) && !matches_edit(*key, seen, to, file)
    })
}
