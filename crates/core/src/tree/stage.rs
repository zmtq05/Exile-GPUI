#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StagePair {
    pub prev: Option<usize>,
    pub cur: usize,
    pub position: usize,
    pub count: usize,
}

/// 문서 위치를 선택된 스펙에 맞추고, 선택 목록의 단계 정보를 구한다.
pub fn pair(tree_stage: u32, selection: &[bool]) -> Option<StagePair> {
    let cur = snap(tree_stage, selection)?;
    let mut prev = None;
    let mut position = 0;
    for (index, &selected) in selection[..cur].iter().enumerate() {
        if selected {
            prev = Some(index);
            position += 1;
        }
    }
    let remaining = selection[cur + 1..].iter().filter(|&&on| on).count();
    Some(StagePair {
        prev,
        cur,
        position,
        count: position + 1 + remaining,
    })
}

/// 맞춘 단계에서 다음 또는 이전 선택으로 이동한다. 끝에서는 이동하지 않는다.
pub fn step(tree_stage: u32, selection: &[bool], forward: bool) -> Option<u32> {
    let cur = snap(tree_stage, selection)?;
    let target = if forward {
        first_selected_from(cur + 1, selection)
    } else {
        selection[..cur].iter().rposition(|&on| on)
    }?;
    u32::try_from(target).ok()
}

fn snap(tree_stage: u32, selection: &[bool]) -> Option<usize> {
    let start = (tree_stage as usize).min(selection.len());
    first_selected_from(start, selection).or_else(|| selection[..start].iter().rposition(|&on| on))
}

fn first_selected_from(start: usize, selection: &[bool]) -> Option<usize> {
    selection[start..]
        .iter()
        .position(|&on| on)
        .map(|offset| start + offset)
}
