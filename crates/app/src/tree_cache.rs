use std::sync::Arc;

use exile_core::tree::data::{TreeData, TreeDataError};

pub(crate) struct TreeLoaded {
    pub identity: Arc<()>,
    pub result: Result<Arc<TreeData>, TreeDataError>,
}
