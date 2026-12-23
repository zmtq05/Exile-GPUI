use std::ops::Range;

use gpui::{
    App, Bounds, Pixels, Point, SharedString, TextAlign, TextRun, Window, WrappedLine, point, px,
    size,
};

/// 줄바꿈까지 고른 구간은 줄 끝보다 이만큼 더 칠해 빈 줄도 보이게 한다.
const NEWLINE_SELECTION_WIDTH: Pixels = px(4.);

/// 화면에 그린 한 줄. 긴 줄은 접혀 여러 `Row`가 된다. 위치는 모두 전체 글의 바이트 위치다.
struct Row {
    line: usize,
    start: usize,
    end: usize,
    /// 이 줄에 커서를 둘 수 있는 마지막 위치. 접힌 자리는 다음 줄의 시작이므로 그 앞 글자다.
    last: usize,
    /// 접기 전 줄에서 이 줄이 시작하는 가로 위치.
    x: Pixels,
}

/// 줄바꿈과 자동 접기를 적용한 글과 그 안의 위치 계산.
pub(super) struct TextRows {
    lines: Vec<(usize, WrappedLine)>,
    rows: Vec<Row>,
    line_height: Pixels,
}

impl TextRows {
    pub(super) fn shape(
        text: SharedString,
        font_size: Pixels,
        runs: &[TextRun],
        wrap_width: Option<Pixels>,
        line_height: Pixels,
        window: &Window,
    ) -> Self {
        let shaped = window
            .text_system()
            .shape_text(text, font_size, runs, wrap_width, None)
            .unwrap_or_else(|error| {
                log::warn!("입력 칸 글자를 배치하지 못했습니다: {error}");
                Default::default()
            });
        let mut lines = Vec::with_capacity(shaped.len());
        let mut rows = Vec::with_capacity(shaped.len());
        let mut line_start = 0;
        for (index, line) in shaped.into_iter().enumerate() {
            let mut start = 0;
            let mut x = Pixels::ZERO;
            for boundary in line.wrap_boundaries() {
                let glyph = &line.runs()[boundary.run_ix].glyphs[boundary.glyph_ix];
                let last = line.text[..glyph.index]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(index, _)| index);
                rows.push(Row {
                    line: index,
                    start: line_start + start,
                    end: line_start + glyph.index,
                    last: line_start + last.max(start),
                    x,
                });
                start = glyph.index;
                x = glyph.position.x;
            }
            let end = line_start + line.len();
            rows.push(Row {
                line: index,
                start: line_start + start,
                end,
                last: end,
                x,
            });
            lines.push((line_start, line));
            line_start = end + 1;
        }
        Self {
            lines,
            rows,
            line_height,
        }
    }

    pub(super) fn line_height(&self) -> Pixels {
        self.line_height
    }

    pub(super) fn height(&self) -> Pixels {
        self.line_height * self.rows.len()
    }

    pub(super) fn width(&self) -> Pixels {
        self.lines
            .iter()
            .map(|(_, line)| line.width())
            .fold(Pixels::ZERO, Pixels::max)
    }

    fn x_in_row(&self, row: &Row, index: usize) -> Pixels {
        let (line_start, line) = &self.lines[row.line];
        line.unwrapped_layout.x_for_index(index - line_start) - row.x
    }

    /// `index` 앞에 놓는 커서의 왼쪽 위. 접힌 자리는 다음 줄 처음으로 본다.
    pub(super) fn position(&self, index: usize) -> Point<Pixels> {
        let row = self
            .rows
            .partition_point(|row| row.start <= index)
            .saturating_sub(1);
        self.rows.get(row).map_or(Point::default(), |found| {
            point(
                self.x_in_row(found, index.min(found.end)),
                self.line_height * row,
            )
        })
    }

    fn row_at(&self, y: Pixels) -> Option<&Row> {
        let row = (y / self.line_height).max(0.) as usize;
        self.rows.get(row.min(self.rows.len().saturating_sub(1)))
    }

    /// `position`에 가장 가까운 글자 경계. 글 밖이면 가장 가까운 줄에서 찾는다.
    pub(super) fn closest_index(&self, position: Point<Pixels>) -> usize {
        let Some(row) = self.row_at(position.y) else {
            return 0;
        };
        let (line_start, line) = &self.lines[row.line];
        let index = line
            .unwrapped_layout
            .closest_index_for_x(position.x.max(Pixels::ZERO) + row.x);
        (line_start + index).clamp(row.start, row.last)
    }

    /// `position` 아래에 있는 글자. 글자가 없으면 `None`이다.
    pub(super) fn index_at(&self, position: Point<Pixels>) -> Option<usize> {
        let row = self.row_at(position.y)?;
        let (line_start, line) = &self.lines[row.line];
        let index = line_start + line.unwrapped_layout.index_for_x(position.x + row.x)?;
        (index < row.end).then_some(index.max(row.start))
    }

    /// `range`를 칠할 줄마다의 사각형. 글의 왼쪽 위가 원점이다.
    pub(super) fn selection(
        &self,
        range: &Range<usize>,
    ) -> impl Iterator<Item = Bounds<Pixels>> + '_ {
        let range = range.clone();
        self.rows
            .iter()
            .enumerate()
            .filter(move |(_, row)| row.start < range.end && range.start <= row.end)
            .map(move |(index, row)| {
                let left = self.x_in_row(row, range.start.max(row.start));
                let mut right = self.x_in_row(row, range.end.min(row.end));
                if range.end > row.end && row.last == row.end {
                    right += NEWLINE_SELECTION_WIDTH;
                }
                Bounds::new(
                    point(left, self.line_height * index),
                    size(right - left, self.line_height),
                )
            })
    }

    pub(super) fn paint(
        &self,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        let mut origin = origin;
        for (_, line) in &self.lines {
            line.paint(origin, self.line_height, TextAlign::Left, None, window, cx)?;
            origin.y += line.size(self.line_height).height;
        }
        Ok(())
    }
}
