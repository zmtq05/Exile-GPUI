# Dot 리뷰 게시 자동화

Dot 리뷰 자동화 전용 문서입니다. 일반 개발 에이전트의 기본 작업 지침이 아닙니다.

리뷰 작성자는 `review-outbox` 브랜치의 `review-request.json`을 갱신한다. 기본 브랜치의 GitHub Actions만 이 요청을 읽고 게시한다. 두 브랜치의 수신 워크플로 파일은 같아야 한다. 게시 작업은 수신 브랜치나 PR 코드를 체크아웃하지 않는다.

## 활성화

1. 저장소 변수 `EXILE_REVIEW_PRODUCER_ID`에 요청을 푸시하는 GitHub 계정의 숫자 ID를 넣는다. 커밋 작성자가 아니라 Actions에 기록되는 실행 주체다.
2. `codex-review-publisher` 환경은 배포 브랜치를 `main`으로만 제한한다. 해당 환경에 `EXILE_REVIEW_APP_ID`, `EXILE_REVIEW_APP_INSTALLATION_ID`, `EXILE_REVIEW_APP_BOT_LOGIN`을 설정한다. 봇 로그인에는 `[bot]`을 포함한다. 관리자는 키를 이 환경의 `EXILE_REVIEW_APP_PRIVATE_KEY` 시크릿에만 등록한다. App 권한은 이 저장소의 Pull requests 읽기 및 쓰기만 사용한다.
3. `review-outbox` 브랜치에는 기본 브랜치의 `.github/workflows/codex-review-outbox.yml`을 그대로 복사한다. 수신 워크플로가 바뀌면 해당 브랜치의 사본도 갱신한다.
4. `EXILE_REVIEW_PUBLISH_ENABLED`를 설정하지 않은 상태에서 `validate` 요청을 확인한다. 게시 워크플로에 `validated`가 표시되고 App 작업은 실행되지 않아야 한다. 같은 상태에서 `verify-app` 요청을 한 번 보내 `app-verified`를 확인한다.
5. 실제 게시 점검을 승인받은 대상이나 이미 게시할 예정인 리뷰 하나를 고른다. 그 요청은 직접 게시하지 않는다. 저장소 변수 `EXILE_REVIEW_PUBLISH_ENABLED`를 `true`로 설정한 뒤 그 요청만 `publish`로 보낸다.
6. GitHub에서 App이 게시한 리뷰를 확인한 뒤 각 자동화를 새 경로로 전환한다. 한 요청을 두 경로로 보내지 않는다. 게시를 중단하려면 변수를 해제하고 이미 시작한 게시 작업은 취소한다.

## 요청 형식

`review-outbox`는 공개 브랜치다. `validate` 요청에도 공개할 수 없는 정보는 넣지 않는다. PR 번호와 SHA는 대상 PR의 현재 값으로 바꾼다.

```json
{
  "version": 1,
  "mode": "validate",
  "request_id": "00000000000000000000000000000001",
  "pr_number": 123,
  "head_sha": "0123456789abcdef0123456789abcdef01234567",
  "body": "리뷰 본문",
  "comments": [
    {"path": "crates/app/src/main.rs", "line": 17, "side": "RIGHT", "body": "인라인 의견"}
  ]
}
```

`version: 1`은 기존대로 `main` 대상 PR에 사용한다. 같은 저장소의 스택 PR은 `version: 2`로 바꾸고 `base_ref`와 `base_sha`를 추가한다. `base_ref`는 `refs/heads/`를 뺀 브랜치 이름이며, `base_sha`는 검토한 브랜치의 40자리 소문자 SHA다. `main`과 `review-outbox`는 스택 base로 사용하지 않는다. 두 브랜치가 같은 저장소에 있어야 한다.

- `validate`는 요청과 대상 PR을 확인한다. App 토큰을 발급하거나 리뷰를 게시하지 않는다.
- `verify-app`은 읽기 권한만 있는 App 토큰으로 봇 로그인, 설치 ID, 저장소 범위를 확인한다. 리뷰를 게시하지 않는다.
- `publish`와 게시 허용 변수가 모두 설정된 경우에만 쓰기 권한을 요청하고 `COMMENT` 리뷰를 게시한다.
- 전체 요청은 64 KiB 이하로 작성한다. 본문은 16 KiB 이하로 작성한다. 인라인 의견은 오른쪽 줄 번호를 사용한다. 의견당 4 KiB 이하, 최대 20개다. 없으면 빈 배열을 보낸다. HTML 주석과 별도 필드를 넣지 않는다.
- `request_id`는 시도마다 다른 소문자 16진수 32자리로 지정한다. 같은 내용을 재시도해도 파일이 바뀌어야 수신 작업이 다시 실행된다. 게시 중복은 시도 ID가 아니라 PR과 HEAD로 판단한다. 스택 PR은 검토한 base 이름과 SHA까지 같아야 중복이다.

## 게시 결과 확인

게시 워크플로 실행 이름에 수신 실행 ID와 outbox 커밋 SHA가 표시된다. 로그에서 요청 ID, PR 번호, PR HEAD, 게시된 리뷰 ID를 확인한다. `duplicate`는 같은 검토 대상에 완료 표식이 붙은 기존 Dot 또는 App 리뷰가 있다는 뜻이다. GitHub에서 작성자와 다음 표식을 확인한 뒤 게시 완료로 처리한다.

- 버전 1: `<!-- dot-pr-review-complete:{head_sha} -->`
- 버전 2: `<!-- dot-pr-review-stack-complete:{head_sha}:{base_sha}:{encoded_base_ref} -->`. 브랜치 이름은 URL 인코딩한다. 예를 들어 `ux/parent`는 `ux%2Fparent`다. 같은 HEAD를 유지한 채 `main`으로 옮긴 PR에는 버전 1 리뷰를 다시 게시할 수 있다.

30분이 지난 수신 실행은 처리하지 않는다. 대상 PR은 초안이 아닌 열린 PR이어야 한다. 게시 직전에도 PR 상태와 HEAD를 다시 확인한다. 버전 2는 PR의 base 이름과 SHA가 요청과 일치하는지 확인하고, 실제 base 브랜치 ref의 SHA도 다시 조회한다. GitHub API는 지정된 커밋에 리뷰를 고정하지만 확인과 게시 사이의 HEAD 또는 base 변경까지 원자적으로 막지는 못한다.
