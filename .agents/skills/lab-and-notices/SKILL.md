---
name: lab-and-notices
description: "TLC for staged Lab imports, room tracking, guide copy notices and hash checks, directory errors, search saves and template reloads."
---

# 미궁 가져오기, 가이드 사본, 검색어와 템플릿 검증

Source baseline `9cef00be2d15`. 기준 커밋을 바꾸기 전에 `.github/scripts/formal_coverage.toml`의 `[lab-and-notices]` 경로와 아래 전이를 대조한다.

## 코드와 모델의 대응

경로는 `crates/app/src/` 기준이다. 코어 경로는 `crates/core/src/`로 표시했다.

| 범위 | 코드 | 모델이 검사하는 동작 |
| --- | --- | --- |
| XB-15 클립보드 | `app/lab_import.rs`의 `ImportJob::watch`, `inspect_clipboard`, `read_compass` | `ObserveAway` 이후 새 그림을 메모리에 둔다. 게임 복귀 시 마지막 읽기와 재시도를 거친다. `FailCompass`는 링크만 복사한 경우와 잘못된 JSON을 구분한다. |
| XB-15 저장 | 같은 파일의 `save`, `LabFiles::lock_for_import`, `publish`, `read_snapshot` | `DecideImage`의 명시적 승인 또는 유효한 추적 자료가 있어야 저장한다. `LockForImport`가 토큰을 확인한 뒤 같은 잠금 안에서 파일을 교체하고 `Saved`를 보낸다. |
| XB-15 표시와 위치 | `app/coordinator/lab.rs`의 `import_update`, `decide_image`, `disconnect`, `reset_location`, `sync_lab`, `lab_loaded`, `on_log`와 `ui/lab.rs`의 `Snapshot::pending`, `LabWindow::sync` | `ApplyPending`은 기존 자료를 유지하고 방 표시가 없는 미리보기를 연다. `ApplyImport`가 저장 결과를 반영하고 `ApplyFinished`가 토큰을 해제한다. |
| C5 로그 공백 | `app/coordinator/settings_apply.rs`의 `apply_log_path`, `tray.rs`의 `sync_log_pause`, `attachment.rs`의 `start_log_reader`, `session/guide.rs`의 `area_for_layout`, `crates/core/src/lab.rs`의 `Tracker` | 연결 중 Client.txt 경로가 바뀌거나 로그를 재개하거나 가져오기 없이 연결이 끊기면 `ResetLocation`이 지역, 이름, 추적기를 비운다. 같은 경로를 다시 적용할 때 위치가 유지되는지는 Rust 테스트 `lab_location_follows_log_path`만 확인한다. `pathChanged`는 `view.mjs`의 표시용 값이며 두 값 모두 위치를 초기화한다. PoE1 접속 직후 `restore_guide_area`가 복원하는 가이드 표시 상태와 미궁 추적기의 위치는 별개다. |
| XB-16 알림 | `ui/toast.rs`의 `NoticeQueue::choose`, `reconcile_copies`, `app/coordinator/menu/mod.rs`의 `NoticeChoice`, `CopyNotices`, `app/pumps.rs`의 `copy_notice_pump` | `ChooseCopy` 이후 결과를 받을 때까지 선택지를 숨긴다. 성공과 실패 모두 대기를 끝낸다. |
| XB-16 파일 | `app/pumps.rs`의 `stale_notices`, `apply_notice_action`, `crates/core/src/guide/sources.rs`의 `stale_copies`, `reset_act_if_matches`, `reset_act_impl`, `resolve_all`, `collect_act_files`, `load_guide` | `CheckCopy`는 알림의 SHA-256과 잠금 안에서 다시 읽은 값을 비교한다. 일치하면 백업 후 메타데이터를 지운다. `ScanGuide`는 폴더와 항목의 `NotFound`만 건너뛴다. |
| 시세 알림 | `app/coordinator/prices.rs`의 `refresh_prices`, `handle_fetched_prices`, `cancel_unused_prices` | `PriceResultIsolation`은 취소한 요청의 늦은 응답이 현재 알림과 시세를 바꾸지 못하게 한다. |
| XB-18 검색 | `watch.rs`의 `reload`, `app/pumps.rs`의 `watch_pump`, `publish_search_reload`, `apply_search_reload`, `app/coordinator/menu/mod.rs`와 `menu/search.rs`의 `reload_search` | 읽기 직전에 찍은 `read_at`을 전달한다. `ui/settings_window/persistence.rs`에서 저장한 `saved_at`은 `app/coordinator/mod.rs`를 거쳐 `SearchSaved`로 전달된다. `ReceiveSearch`는 이미 처리한 저장보다 이른 읽기만 버린다. |
| XB-18 템플릿 | `watch.rs`의 `Debounce`, `omni/search.rs`의 `TemplateStore::save`, `reload_templates`, `read_locked`, `TemplateRevision::apply` | 성공한 검색 읽기를 먼저 보내고 템플릿을 읽는다. 교정 저장과 읽기는 잠금 순서로 버전을 받는다. 연결 시에도 같은 적용 규칙을 쓴다. |

## 검사 항목

- `StagedFilesStayLive`와 `ImportTransitions`는 기존 파일과 미리보기, 실패 사유, 복귀 시 재시도, 만료 후 전이, 저장 결과를 확인한다. 10분은 폴링에만 적용한다. 그림이 있으면 만료 시 `Pending`으로 간다. 확인은 시간 제한 없이 기다린다.
- `PublishWasAuthorized`와 `OnlyCurrentImportApplies`는 잠금 획득 시점과 결과·버튼 처리 시점의 토큰을 각각 확인한다. 잠금 획득 후 취소해도 쓰기는 끝날 수 있다. `FinishedImportReleasesToken`, `CompassResultHasPublishedPair`, `ReloadInstallsDiskSnapshot`은 종료 시 토큰, 성공한 파일 쌍, 다시 읽은 자료를 확인한다.
- `LocationResetKeepsImport`는 위치를 지울 때 자료와 진행 중인 가져오기를 유지하는지 검사한다. `TrackerMatchesCompass`, `TrackerAwaitsNameForGeneratedRoom`, `TrackedRoomMatchesEntry`, `NoRoomBeforeGeneratedArea`는 방 생성과 이름 수신 순서, 방문 기록을 검사한다. `CurrentStampMatchesSnapshot`은 버전과 UTC 날짜가 같을 때 그림, 미리보기, 현재 방 표시를 비교한다.
- `CopyWaitHasWork`, `ChoiceHiddenWhileWaiting`, `PendingCopyRequiresAwaitingResult`, `StableFileNoticePublishedOnce`는 대기와 작업의 대응, 선택지 숨김, 같은 일반 알림의 중복 방지를 검사한다. `CopyRequiresMatchingDigest`는 해시 불일치와 읽기 실패 시 백업 및 메타데이터 삭제를 금지한다. `ScanReportsIoErrors`는 다른 탐색 오류가 `ReadBlocked`로 전달되는지 검사한다.
- `SearchDelivery`는 오래된 성공과 실패를 무시하고 같은 시각의 결과는 처리하는지 확인한다. 정상 상태에서 같은 내용은 알림을 생략한다. 실패 후 같은 내용이 복원되면 실패 표시를 지우고 갱신 알림을 낸다.
- `SearchReloadWaitsForQuiet`, `CompletedWatcherReadHasRevision`, `TemplateSnapshotMatchesReadOrder`, `NewestDeliveredTemplatesStayApplied`는 마지막 변경 후 대기 시간, 읽기 버전과 내용, 전달된 최고 버전의 적용을 검사한다.

- `RetryRechecksDigest`는 편집 후 새 알림을 검사하는지 확인한다. `FailedResetProtectsCopy`는 기존 백업 충돌, 메타데이터 저장 실패와 복원·정리 실패 때 메타데이터와 백업 상태를 비교한다. 복원 실패 때도 백업을 지우는 변이로 위반을 확인했다.

- `FailPublish`와 `ApplySaveFailure`는 저장 실패 후 캐시를 무효화한다. 별도 중단 시나리오에서 `RecoveryNeverMixesGenerations`는 복구에 실패했을 때 옛 그림과 새 추적 자료가 함께 표시되는 것을 막는다.
- `TrialRecoveryIsUnique`와 `ManualPlacementAndSeed`는 같은 이름의 후보가 여러 개인 경로에서 수동 선택, 같은 시드로 복귀, 광장 재진입을 검사한다. `KeepRetainsUserCopy`와 `DisabledHidesChoices`는 사본 유지와 가이드 재시작 중 결과 처리를 검사한다.
- `BatchKeepsOtherActs`와 `BatchFollowsReview`는 `app/pumps.rs`의 `reset_broken_guide`가 다시 읽은 두 막 중 오류가 남은 사용자 사본만 순서대로 옮기는지 검사한다. `guide/sources.rs`의 `review_broken_guide`는 진단에 쓴 바이트의 해시를 보관한다. 진단 뒤 사본을 고치면(`FixPending`) `reset_act_if_matches`가 잠금 안에서 변경을 확인하고 사본과 기록을 유지한다. `BatchReturns`는 진행 중인 복원과 재검사가 끝나거나 다시 선택할 수 있게 되는지 검사한다.
- `ResultProgress`는 `Next`가 계속 실행 가능하면 언젠가 상태가 바뀐다는 약한 공정성 아래 대기 중인 결과가 소비되는지 검사한다. 클립보드 복사나 승인 버튼 입력은 강제하지 않는다.

## 실행

Java 21에서 `bash tools/formal-traces/run.sh --negative lab-and-notices`로 [Rust 시험](../../../crates/core/tests/formal_traces/lab_and_notices.rs)의 관측값를 재생한다.

저장소 루트에서 Java 25와 Git Bash로 실행한다. 스크립트가 TLC 2.19의 해시를 확인하고 임시 복사본에서 검사한다. 로컬 JAR은 `TLA2TOOLS`로 지정할 수 있다.

```powershell
$env:PATH = "C:\Program Files\Git\usr\bin;C:\Program Files\Git\bin;" + $env:PATH
& "C:\Program Files\Git\bin\bash.exe" tools/check-formal-models.sh lab-and-notices
python -B .github/scripts/formal_coverage.py check
pwsh -NoProfile -File tools/tests/check-docs.ps1
node --check .agents/skills/lab-and-notices/spec/view.mjs
```

반례가 나오면 해당 전이를 Rust 호출 순서와 대조한다. 코드가 달라지면 `/maintain-formal-verification-skill`로 다시 확인한다.

## 변이 검증

`spec/LabAndNotices.tla`와 `spec/LabAndNotices.cfg`를 임시 폴더에 복사한다. 행마다 원본에서 변이 하나만 적용한다. 복사본 폴더에서 다음 명령을 실행하고 검사 이름을 확인한 뒤 임시 복사본을 정리한다.

```powershell
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config LabAndNotices.cfg LabAndNotices.tla
```

| 변이 | 검출한 검사 |
| --- | --- |
| 그림을 읽자마자 디스크 교체, 실패 사유 누락, 확인 중 폴링 만료 허용 | `StagedFilesStayLive` |
| 복귀 재시도 1회 축소, 만료 시 캡처한 그림 폐기 | `ImportTransitions` |
| 오래된 버튼 허용, 저장 결과의 토큰 검사 제거 | `OnlyCurrentImportApplies` |
| 잠금 시 토큰 검사 제거 | `PublishWasAuthorized` |
| 경로 변경 때 생성 지역 유지 | `LocationResetKeepsImport` |
| 변경되거나 읽지 못한 사본 백업 허용 | `CopyRequiresMatchingDigest` |
| 폴더 오류 또는 항목 오류 무시 | `ScanReportsIoErrors` |
| 시각 비교 제거, `<`를 `<=`로 변경, 오류 후 같은 내용의 복구 알림 생략 | `SearchDelivery` |
| 다른 막 기록 삭제, 진단 뒤 고친 막 백업 허용, 둘째 막부터 처리, 복원 후 재검사 정지 | `BatchKeepsOtherActs`, `BatchFollowsReview`, `BatchReturns` |
| 템플릿 버전 검사 우회 | `NewestDeliveredTemplatesStayApplied` |
| `AllowCopyLoss = TRUE`로 작업 또는 결과 유실 허용 | `CopyWaitHasWork` |

작업 유실은 주입한 장애다. 실제 두 채널은 무제한이며 정상 동작에서 수신자가 사라지는 경로는 확인하지 못했다.

## 검증 한계

### 트레이스가 가정하는 것

- 로그 경로 변경, 창 동작, 템플릿, 가져오기 큐와 알림 화면은 실행하지 않는다. 늦게 시작한 추적기의 지역과 이름은 환경 단계로 먼저 재생한다.
- `ResetCopy` 한 번 안에서 잠금 안의 해시 검사와 백업 이동은 밖에서 나눠 볼 수 없다. 이 순서만 환경 전이로 허용한다.
- 메타데이터 저장을 거부당한 뒤의 복원 성공은 실행한다. 복원 자체의 실패와 복원 뒤 백업 삭제 실패는 모델에서만 검사한다.
- `copy.backup`은 이번 호출이 만든 백업을 가리킨다. 이름이 충돌하면 기존 백업이 남는다.

### 모델의 범위

- 게임 밖의 복사 안내는 `ui/lab_import_banner.rs`에서 표시한다. `ImageCopied`부터 저장 후 닫기까지의 안내 상태는 `app/coordinator/lab.rs` 단위 테스트로, 단계별 배치와 버튼 입력은 GPUI 테스트로 확인한다. TLC는 배너 창과 전경 전환에 따른 표시 여부를 검사하지 않는다.

- `ReceiveSave`는 저장 시각보다 나중에 읽은 외부 검색어 목록을 먼저 반영했더라도 저장한 목록으로 덮어쓴다. `SearchDelivery`는 이 순서를 허용한다. 현재 `crates/app/src/app/coordinator/menu/mod.rs:253-256`도 `SearchSaved`를 받으면 시각을 비교하지 않고 저장한 목록을 적용한다.
- `crates/app/tests/race_stress/lab.rs`는 `watch_copied_image`로 게임 이탈과 복귀를 재현한다. 가져오기 토큰이 바뀐 뒤 이전 저장 실패와 가이드 갱신이 도착할 때 알림별 만료 시각은 GPUI의 가상 시계로 확인한다. TLC에서는 실제 타이머를 돌리지 않는다.
- 열한 개의 초기 상태가 빈 미궁, 기존 자료 교체, 중단 복구, 방 탐색, 사본 알림, 가이드 전환, 가이드 파일, 두 막 복원, 시세, 검색, 템플릿을 분리한다. `view.mjs`는 일부 내부 전이를 생략한다.
- 미궁은 가져오기 1회, 그림 1장, 추적 자료 실패 최대 1회와 이후 성공, 복귀 시 최초 시도와 재시도 4회, 연결 해제와 경합 없는 재로드를 다룬다. 변경 없는 읽기와 `TooLarge`는 새 자료가 없는 경우로 합친다. 250ms 간격과 10분은 만료 사건으로 추상화한다. 실제 시간에 대한 응답 상한은 없다.
- 저장 성공 경로에서 잠금 내부의 파일 교체를 한 단계로 본다. 동시 가져오기 교체, 임의 시점의 반복 중단, HTTP 및 PNG 처리, 실제 알림 문구는 제외한다. 가져오기에서는 방 하나와 일치하는 이름, 로그 공백 1회, 고정 UTC 날짜를 쓴다. 공백 뒤 새 지역까지 `area_for_layout`이 비어 있다고 가정한다. 별도 방 탐색에서는 네 방과 같은 이름의 후보 두 개까지 확인한다. 서로 다른 방의 시드 충돌과 창 생성 실패는 제외한다.
- 가이드는 활성 상태에서 막 하나와 일반 알림 키 하나를 다룬다. 사본 검증과 알림 대기는 별도 시나리오다. 잠금에 참여하지 않는 외부 편집기의 검사 후 쓰기, 여러 폴더의 우선순위는 제외한다. 별도 복원 시나리오가 두 막의 `reset_act_if_matches`와 재진입을 다룬다. 두 사본 모두 오류가 있으면 버튼을 누르기 전이나 진단 뒤 잠금을 얻기 전에 각 사본을 한 번씩 고칠 수 있다. 백업 이름 충돌, 처음에는 드러나지 않은 중복과 두 사용자 사본의 충돌도 포함한다. 가이드 끄기와 켜기는 일반 파일 알림과 분리해 한 번씩만 허용한다.
- 검색은 저장 1회, 감시 읽기 1회와 동일 내용 복구 1회로 한정한다. 템플릿은 150ms 단위로 파일 변경 최대 2회, 성공한 읽기와 교정 저장 각 1회를 다룬다. 실제 파일 알림 전달, 여러 감시 세대, 외부 템플릿 쓰기, 검색과 템플릿의 교차 경합은 제외한다. 위반 플래그와 알림 횟수 기록 자체의 누락은 검출하지 못한다.
