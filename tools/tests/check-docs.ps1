#Requires -Version 7.0
# 실제 문서 검사부터 통과해야 한다.
. "$PSScriptRoot/../check-docs.ps1"
if ($errors.Count) { exit 1 }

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
