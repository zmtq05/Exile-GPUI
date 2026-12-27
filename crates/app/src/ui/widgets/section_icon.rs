use gpui::{Bounds, Div, Pixels, Window, canvas, div, prelude::*};

use super::icons::IconGrid;
use crate::ui::settings_window::SettingsSection;

/// 설정과 빠른 메뉴, `모아 보기` 칩이 함께 쓰는 기능 아이콘. 색은 둘레 글자색을 따르므로 이름과 함께 바뀐다.
pub(crate) fn section_icon(section: SettingsSection, size: Pixels) -> Div {
    div().flex_shrink_0().size(size).child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| paint(section, bounds, window),
        )
        .size_full(),
    )
}

fn paint(section: SettingsSection, bounds: Bounds<Pixels>, window: &mut Window) {
    let Some(grid) = IconGrid::from_bounds(bounds) else {
        return;
    };
    let color = window.text_style().color;
    let mut stroke = grid.stroke();
    let path = &mut stroke;
    match section {
        SettingsSection::General | SettingsSection::Windows => {
            grid.line(path, (1.8, 4.6), (4.3, 4.6));
            grid.circle(path, 6.2, 4.6, 1.9);
            grid.line(path, (8.1, 4.6), (14.2, 4.6));
            grid.line(path, (1.8, 11.4), (7.9, 11.4));
            grid.circle(path, 9.8, 11.4, 1.9);
            grid.line(path, (11.7, 11.4), (14.2, 11.4));
        }
        SettingsSection::Hotkeys => {
            grid.round_rect(path, (1.5, 3.6), (13.0, 8.8), 1.3);
            grid.line(path, (4.0, 6.6), (5.2, 6.6));
            grid.line(path, (7.4, 6.6), (8.6, 6.6));
            grid.line(path, (10.8, 6.6), (12.0, 6.6));
            grid.line(path, (5.0, 9.5), (11.0, 9.5));
        }
        // 톱니바퀴
        SettingsSection::Advanced => {
            grid.circle(path, 8.0, 8.0, 2.0);
            grid.circle(path, 8.0, 8.0, 4.7);
            for (from, to) in [
                ((8.0, 1.3), (8.0, 3.3)),
                ((8.0, 12.7), (8.0, 14.7)),
                ((1.3, 8.0), (3.3, 8.0)),
                ((12.7, 8.0), (14.7, 8.0)),
                ((3.3, 3.3), (4.7, 4.7)),
                ((11.3, 11.3), (12.7, 12.7)),
                ((12.7, 3.3), (11.3, 4.7)),
                ((4.7, 11.3), (3.3, 12.7)),
            ] {
                grid.line(path, from, to);
            }
        }
        // 깃발
        SettingsSection::Guide => {
            grid.line(path, (3.6, 1.6), (3.6, 14.4));
            let flag = [
                (3.6, 2.6),
                (13.0, 2.6),
                (10.8, 5.7),
                (13.0, 8.8),
                (3.6, 8.8),
            ];
            grid.poly(path, &flag, false);
        }
        // `!`가 있는 지도
        SettingsSection::MapInfo => {
            let map = [
                (1.9, 4.0),
                (6.0, 2.3),
                (10.0, 4.0),
                (14.1, 2.3),
                (14.1, 12.0),
                (10.0, 13.7),
                (6.0, 12.0),
                (1.9, 13.7),
            ];
            grid.poly(path, &map, true);
            grid.line(path, (8.0, 5.4), (8.0, 8.9));
            grid.line(path, (8.0, 10.3), (8.0, 11.3));
        }
        // 초시계
        SettingsSection::MapTracker => {
            grid.circle(path, 8.0, 9.0, 5.2);
            grid.line(path, (5.9, 1.5), (10.1, 1.5));
            grid.line(path, (8.0, 1.5), (8.0, 3.8));
            grid.poly(path, &[(8.0, 6.2), (8.0, 9.0), (10.0, 10.5)], false);
        }
        // 느낌표가 있는 표지
        SettingsSection::MapEvents => {
            let sign = [(8.0, 1.6), (14.4, 8.0), (8.0, 14.4), (1.6, 8.0)];
            grid.poly(path, &sign, true);
            grid.line(path, (8.0, 4.9), (8.0, 8.7));
            grid.line(path, (8.0, 10.2), (8.0, 11.2));
        }
        // 표
        SettingsSection::CheatSheets => {
            grid.round_rect(path, (1.8, 2.6), (12.4, 10.8), 1.0);
            grid.line(path, (1.8, 6.0), (14.2, 6.0));
            grid.line(path, (6.0, 6.0), (6.0, 13.4));
            grid.line(path, (1.8, 9.7), (14.2, 9.7));
        }
        // 기름병
        SettingsSection::Anoints => {
            grid.line(path, (6.0, 1.7), (10.0, 1.7));
            path.move_to(grid.p(6.6, 1.7));
            path.line_to(grid.p(6.6, 5.2));
            path.line_to(grid.p(3.6, 9.2));
            grid.arc(path, 3.2, false, (6.0, 14.2));
            path.line_to(grid.p(10.0, 14.2));
            grid.arc(path, 3.2, false, (12.4, 9.2));
            path.line_to(grid.p(9.4, 5.2));
            path.line_to(grid.p(9.4, 1.7));
            grid.line(path, (3.4, 10.0), (12.6, 10.0));
        }
        // 룬이 새겨진 돌
        SettingsSection::RuneNinja => {
            let stone = [
                (5.0, 1.6),
                (11.0, 1.6),
                (13.4, 5.0),
                (13.4, 11.0),
                (11.0, 14.4),
                (5.0, 14.4),
                (2.6, 11.0),
                (2.6, 5.0),
            ];
            grid.poly(path, &stone, true);
            grid.line(path, (8.0, 4.2), (8.0, 11.8));
            grid.poly(path, &[(5.6, 5.4), (8.0, 8.0), (10.4, 5.4)], false);
        }
        // 상자
        SettingsSection::StashNinja => {
            path.move_to(grid.p(2.0, 7.2));
            path.line_to(grid.p(2.0, 5.6));
            grid.arc(path, 3.0, true, (5.0, 2.6));
            path.line_to(grid.p(11.0, 2.6));
            grid.arc(path, 3.0, true, (14.0, 5.6));
            path.line_to(grid.p(14.0, 7.2));
            let body = [(2.0, 7.2), (14.0, 7.2), (14.0, 13.4), (2.0, 13.4)];
            grid.poly(path, &body, true);
            let lock = [(6.6, 7.2), (6.6, 9.8), (9.4, 9.8), (9.4, 7.2)];
            grid.poly(path, &lock, false);
        }
        // 귀가 접힌 쪽지
        SettingsSection::Memo => {
            let sheet = [
                (2.8, 1.9),
                (10.0, 1.9),
                (13.2, 5.1),
                (13.2, 14.1),
                (2.8, 14.1),
            ];
            grid.poly(path, &sheet, true);
            grid.poly(path, &[(10.0, 1.9), (10.0, 5.1), (13.2, 5.1)], false);
            grid.line(path, (5.2, 8.0), (10.8, 8.0));
            grid.line(path, (5.2, 10.9), (9.0, 10.9));
        }
        // 종
        SettingsSection::Alarm => {
            path.move_to(grid.p(3.9, 11.6));
            path.line_to(grid.p(3.9, 7.2));
            grid.arc(path, 4.1, true, (12.1, 7.2));
            path.line_to(grid.p(12.1, 11.6));
            grid.line(path, (2.2, 11.6), (13.8, 11.6));
            grid.line(path, (8.0, 1.4), (8.0, 3.1));
            path.move_to(grid.p(6.6, 13.4));
            grid.arc(path, 1.5, false, (9.4, 13.4));
        }
        // `/`가 있는 말풍선
        SettingsSection::ChatMacros => {
            path.move_to(grid.p(3.2, 2.4));
            path.line_to(grid.p(12.8, 2.4));
            grid.arc(path, 1.4, true, (14.2, 3.8));
            path.line_to(grid.p(14.2, 9.6));
            grid.arc(path, 1.4, true, (12.8, 11.0));
            path.line_to(grid.p(7.0, 11.0));
            path.line_to(grid.p(3.8, 13.8));
            path.line_to(grid.p(3.8, 11.0));
            path.line_to(grid.p(3.2, 11.0));
            grid.arc(path, 1.4, true, (1.8, 9.6));
            path.line_to(grid.p(1.8, 3.8));
            grid.arc(path, 1.4, true, (3.2, 2.4));
            path.close();
            grid.line(path, (9.4, 4.4), (6.6, 9.0));
        }
        // `.*`
        SettingsSection::SearchStrings => {
            grid.line(path, (10.0, 2.6), (10.0, 10.6));
            grid.line(path, (6.5, 4.6), (13.5, 8.6));
            grid.line(path, (13.5, 4.6), (6.5, 8.6));
            grid.fill_circle(3.6, 11.8, 1.75, color, window);
        }
    }
    if let Ok(path) = stroke.build() {
        window.paint_path(path, color);
    }
}
