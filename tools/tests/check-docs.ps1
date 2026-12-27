#Requires -Version 7.0
# 실제 문서 검사부터 통과해야 한다.
. "$PSScriptRoot/../check-docs.ps1"
if ($errors.Count) { exit 1 }

$examples = @(
    '```bash'
    'rg 검색어 dir/{a,b}.rs'
    '```'
    '~~~PowerShell'
    'rg 검색어 dir/a.rs dir/b.rs'
    'Get-Content ''<파일 경로>'''
    '~~~'
)
Test-Markdown '예시.md' $examples
if ($errors.Count) { throw "정상 명령 또는 bash 예시를 오류로 처리했습니다: $errors" }

Test-Markdown '예시.md' @('~~~PowerShell', 'Get-Content <경로>', '~~~')
if (-not ($errors -match '^예시\.md:2:.*RedirectionNotSupported')) {
    throw "인용되지 않은 자리표시자 검사 실패: $errors"
}

foreach ($language in 'powershell', 'pwsh', 'ps1') {
    $errors.Clear()
    $block = @('```' + $language; '# 검색'; 'rg 검색어 dir/{a,b}.rs'; '```')
    Test-Markdown '예시.md' ($examples + $block) -FencesOnly
    if (-not ($errors -match '^예시\.md:10:.*PowerShell.*MissingArgument')) {
        throw "$language 블록의 Bash식 경로 오류 위치나 원인이 잘못됐습니다: $errors"
    }
}

$labels = @(
    '설정', '설정 폴더 열기', '맵 기록 폴더 열기', '치트시트', '성유 조합', '감정 조합',
    '스티커 메모', '알람', '맵 기록', '화면 보정', '디버그', '로그 멈춤', '재시작', '종료'
)
foreach ($label in $labels) {
    $errors.Clear()
    # '설정'을 뺄 때 '설정 폴더 열기'는 그대로 둔다.
    Test-TrayMenu $trayText (($labels -cne $label) -join ' · ')
    if ($errors.Count -ne 1 -or -not $errors[0].Contains("'$label'")) {
        throw "누락된 메뉴 '$label' 검사 실패: $errors"
    }
}
$errors.Clear()
Test-TrayMenu ($trayText.Replace('action::RESTART', 'unknown_label()')) $trayRow
if ($errors.Count -ne 1 -or -not $errors[0].Contains('unknown_label()')) {
    throw '해석하지 못한 메뉴를 건너뛰었습니다.'
}

$errors.Clear()
$other = @'
impl Default for Other {
    fn default() -> Self {
        Self {
            unrelated: None,
        }
    }
}
'@
Test-OptionalHotkeys ($hotkeyText + "`n" + $other) ($optionalRow + ' `guide_hint`와 `zone_layout`은 서로 다른 키로 지정합니다.')
if ($errors.Count) { throw "다른 구조체나 뒤 문장의 예시를 선택 단축키 목록으로 셌습니다: $errors" }

Test-OptionalHotkeys $other $optionalRow
if ($errors.Count -ne 1 -or -not $errors[0].Contains($hotkeyRel)) {
    throw "Hotkeys 기본값을 찾지 못한 경우 검사 실패: $errors"
}

$missing = $optionalRow -creplace '`zone_layout`,\s*|,\s*`zone_layout`', ''
foreach ($case in @(
    @{ Name = '누락'; Key = 'zone_layout'; Row = $missing }
    @{ Name = '설명에만 있는 키'; Key = 'zone_layout'; Row = $missing + ' 예: `zone_layout`.' }
    @{ Name = '기본 지정 키 추가'; Key = 'guide_hint'; Row = $optionalRow.Replace('`zone_layout`', '`zone_layout`, `guide_hint`') }
    @{ Name = '중복'; Key = 'zone_layout'; Row = $optionalRow.Replace('`zone_layout`', '`zone_layout`, `zone_layout`') }
)) {
    $errors.Clear()
    Test-OptionalHotkeys $hotkeyText $case.Row
    if ($errors.Count -ne 1 -or -not $errors[0].Contains($case.Key)) {
        throw "선택 단축키 '$($case.Key)' $($case.Name) 검사 실패: $errors"
    }
}
