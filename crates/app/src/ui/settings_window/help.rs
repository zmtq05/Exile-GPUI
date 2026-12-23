use super::SettingsSection;

pub(super) fn section_help(
    section: SettingsSection,
    poe1: bool,
) -> Option<&'static [&'static str]> {
    Some(match section {
        SettingsSection::Guide => &[
            "가이드는 게임 로그의 구역 이동 기록과 진행 규칙에 따라 단계를 진행합니다.",
            "이전 단계 키를 설정된 시간만큼 누르면 가이드 처음으로 돌아갑니다.",
            "다음 단계 키를 설정된 시간만큼 누르면 현재 페이지 뒤에서 현재 구역과 일치하는 첫 단계로 이동합니다.",
            "길게 눌러 보기 키를 누르는 동안 배치도와 힌트가 표시됩니다. 크기는 1080p 기준 원본 대비 비율이며 공간이 좁으면 더 작아집니다.",
        ],
        SettingsSection::MapInfo if poe1 => &[
            "지도 아이템 위에서 Omni 키를 누르면 위험 모드를 표시합니다.",
            "결과 창의 모드 줄에서 1~4 키로 현재 선택한 프리셋의 위험도를 바꿉니다.",
            "모드 줄을 우클릭하면 내장 기본값으로 돌아갑니다.",
        ],
        SettingsSection::MapInfo => &[
            "경로석 위에서 Omni 키를 누르면 위험 모드를 표시합니다.",
            "결과 창의 모드 줄에서 1~4 키로 현재 선택한 프리셋의 위험도를 바꿉니다.",
            "모드 줄을 우클릭하면 내장 기본값으로 돌아갑니다.",
        ],
        SettingsSection::MapTracker => &[
            "게임 로그로 맵 입장 시간과 완료 기록을 남깁니다.",
            "진행 중인 맵 아래에 같은 맵의 최근 최고 시간을 보여 줍니다.",
            "맵 메모는 끝나는 맵마다 기록 파일의 메모 칸에 붙습니다. 지난 기록 메모를 고치면 파일도 고칩니다.",
            "맵 기록 폴더 열기로 기록 파일을 확인합니다.",
        ],
        SettingsSection::CheatSheets => &[
            "치트시트 단축키로 게임 위에 참고표를 엽니다.",
            "추천만 토글과 필터 칩으로 표시할 항목을 고릅니다.",
            "이미지 폴더에서 PNG와 JPEG 파일만 사용자 탭으로 추가됩니다.",
        ],
        SettingsSection::Anoints if poe1 => &[
            "태그를 좌클릭하면 그 태그가 있는 조합만 보입니다. 우클릭하면 그 태그를 뺍니다.",
            "성유 위에서 Omni 키를 누르면 창이 열립니다. 창이 열려 있으면 복사한 성유의 묶음 수량으로 재고를 바꿉니다.",
            "클립보드 반영을 누르면 클립보드에서 인식한 성유의 재고를 복사한 수량으로 대체합니다.",
            "업그레이드를 켜면 하위 성유 3개를 상위 성유 1개로 셉니다.",
        ],
        SettingsSection::Anoints => &[
            "태그를 좌클릭하면 그 태그가 있는 조합만 보입니다. 우클릭하면 그 태그를 뺍니다.",
            "감정 위에서 Omni 키를 누르면 창이 열립니다. 창이 열려 있으면 복사한 감정의 묶음 수량으로 재고를 바꿉니다.",
            "클립보드 반영을 누르면 클립보드에서 인식한 감정의 재고를 복사한 수량으로 대체합니다.",
        ],
        SettingsSection::RuneNinja => &[
            "PoE2 룬형성 화면을 열고 사용하는 입력 방식에 맞춰 화면을 보정합니다.",
            "Omni 키를 길게 누르면 누르는 동안 룬 시세가 표시됩니다.",
            "문제 해결 모드를 켜고 Alt + Omni 키를 누르면 인식 결과를 확인할 수 있습니다.",
        ],
        SettingsSection::StashNinja if poe1 => &[
            "창고의 화폐, 조각 같은 고정 칸 탭에서 아이템 위에 Omni 키를 길게 누르면 그 탭의 시세가 칸 위에 표시됩니다.",
            "숫자키 1~5로 표시 조건(프로필)을 바꾸고, 하위 탭 버튼을 누르면 그 탭으로 바뀝니다. Esc로 닫습니다.",
            "창고 시세를 연 채로 설정을 열면 그 탭의 칸 간격, 폴더, 프로필, 북마크를 바로 고칠 수 있습니다.",
            "에센스 시세가 떠 있을 때 에센스 위에서 Omni 키를 다시 길게 누르면 효과 표가 열립니다. 바로 열려면 Alt와 함께 누르고 Alt만 뗍니다.",
        ],
        SettingsSection::StashNinja => &[
            "창고의 화폐, 조각 같은 고정 칸 탭에서 아이템 위에 Omni 키를 길게 누르면 그 탭의 시세가 칸 위에 표시됩니다.",
            "숫자키 1~5로 표시 조건(프로필)을 바꾸고, 하위 탭 버튼을 누르면 그 탭으로 바뀝니다. Esc로 닫습니다.",
            "칸 위에 커서를 올리면 카오스, 엑잘, 디바인 환산과 7일 시세 흐름이 보입니다.",
            "창고 시세를 연 채로 설정을 열면 그 탭의 칸 간격, 폴더, 프로필, 북마크를 바로 고칠 수 있습니다.",
        ],
        SettingsSection::SearchStrings => &[
            "목록마다 게임 검색창에 붙여넣을 문자열을 적습니다.",
            "붙여넣는 동안 새로 복사한 내용이 없으면 이전 클립보드를 복원합니다.",
            "바꾼 내용은 바로 저장됩니다. 직접 쓴 주석이 있는 파일은 처음 한 번만 저장 버튼을 눌러야 합니다.",
            "파일이 외부에서 바뀌었다면 다시 읽거나 덮어쓰기를 두 번 눌러 저장합니다.",
        ],
        SettingsSection::ChatMacros => &[
            "빠른 이동 키를 짧게 누르면 /hideout으로 이동합니다. 선택할 목적지가 있으면 길게 눌러 메뉴를 엽니다.",
            "PoE2에서 빠른 이동 메뉴에 추가할 수 있는 목적지는 길드 은신처뿐입니다.",
            "사용자 매크로 키를 짧게 누르면 첫 명령을 보냅니다. 명령이 2개 이상이면 길게 눌러 나머지 명령을 고릅니다.",
        ],
        SettingsSection::Qol => &[
            "고정 메모 단축키로 메모를 게임 위에 띄우거나 숨깁니다.",
            "빠른 메모 단축키를 누르면 게임 안에서 한 줄을 바로 적습니다. 적는 동안 글쇠는 게임에 가지 않습니다.",
            "알람 열기 키로 게임 위의 알람 창을 열고 닫습니다.",
            "알람 시간은 숫자만 쓰면 분이고, 1시간 30분처럼 쓸 수도 있습니다.",
        ],
        SettingsSection::General | SettingsSection::Hotkeys | SettingsSection::Advanced => {
            return None;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_feature_page_has_short_help() {
        let (_, features) = SettingsSection::GROUPS[1];
        for poe1 in [true, false] {
            for &section in features {
                let lines = section_help(section, poe1).expect("기능 페이지 도움말");
                assert!((2..=4).contains(&lines.len()), "{section:?}");
                for line in lines {
                    assert!(!line.contains(['—', '–', ':']), "{line}");
                    assert!(!line.contains("옴니 키"), "{line}");
                }
            }
        }
        assert!(section_help(SettingsSection::General, true).is_none());
    }
}
