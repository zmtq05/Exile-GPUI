use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::{ClassId, GemId, NpcId, OfferId, QuestId};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestRewards {
    pub offers: BTreeMap<OfferId, Offer>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub quest: QuestId,
    pub npcs: Vec<NpcId>,
    pub choices: Vec<Choice>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub gem: GemId,
    pub classes: Vec<ClassId>,
}
