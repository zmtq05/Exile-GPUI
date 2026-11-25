//! 팩의 트리 자료를 백그라운드에서 읽고 성공한 자료를 재사용한다.
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use exile_core::tree::{
    data::{TreeData, TreeDataError},
    version::TreeRef,
};
use gpui::{AsyncApp, Task};

pub(crate) struct TreeLoaded {
    token: u64,
    result: Result<Arc<TreeData>, TreeDataError>,
}

struct Pending {
    token: u64,
    path: PathBuf,
    _task: Task<()>,
}

pub(crate) struct TreeCache {
    trees: BTreeMap<PathBuf, Arc<TreeData>>,
    pending: Option<Pending>,
    last_token: u64,
    notify: Arc<dyn Fn(TreeLoaded) + Send + Sync>,
}

impl TreeCache {
    pub(crate) fn new(notify: impl Fn(TreeLoaded) + Send + Sync + 'static) -> Self {
        Self {
            trees: BTreeMap::new(),
            pending: None,
            last_token: 0,
            notify: Arc::new(notify),
        }
    }

    pub(crate) fn get_or_load(&mut self, tref: &TreeRef, cx: &AsyncApp) -> Option<Arc<TreeData>> {
        if let Some(data) = self.trees.get(&tref.path) {
            self.pending = None;
            return Some(Arc::clone(data));
        }
        if !self.pending.as_ref().is_some_and(|p| p.path == tref.path) {
            self.last_token = self.last_token.checked_add(1).expect("tree load token");
            let token = self.last_token;
            let path = tref.path.clone();
            let notify = Arc::clone(&self.notify);
            let task = cx.background_executor().spawn(async move {
                let result = TreeData::load(&path).map(Arc::new);
                notify(TreeLoaded { token, result });
            });
            self.pending = Some(Pending {
                token,
                path: tref.path.clone(),
                _task: task,
            });
        }
        None
    }

    pub(crate) fn finish(
        &mut self,
        message: TreeLoaded,
    ) -> Option<Result<Arc<TreeData>, TreeDataError>> {
        if self.pending.as_ref()?.token != message.token {
            return None;
        }
        let pending = self.pending.take().expect("waiting for tree data");
        if let Ok(data) = &message.result {
            self.trees.insert(pending.path, Arc::clone(data));
        }
        Some(message.result)
    }

    pub(crate) fn cancel(&mut self) {
        self.pending = None;
    }
}
