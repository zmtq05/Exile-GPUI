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
