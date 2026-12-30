export const title = "Exile-GPUI 시작, 재시작 인계, 앱 교체 및 데이터 팩 설치/롤백 흐름";

export const colors = {
  handoff: "teal",
  ensure: "blue",
  app: "blue",
  install: "purple",
  recovery: "orange",
  running: "teal",
  exit: "tan",
  broken: "pink",
};

const swapping = (v) => ["swapping", "displaced", "promoted", "done_ok"].includes(v.worker);

export const state = (v) => {
  if (v.reported_success && (v.cancel || v.install_failed)) {
    return "위반: 취소 후 설치 성공 보고";
  }
  if (v.progress === "closing" && v.phase !== "cancelled_exit") return "교체를 마친 뒤 종료 대기";
  switch (v.phase) {
    case "init":
      return "시작 준비";
    case "wait_parent":
      return "부모 종료 대기";
    case "acquire_lock":
      return "단일 실행 잠금 확인";
    case "check_app":
      return "받아 둔 앱 확인";
    case "app_update":
      if (v.app.partial === "incomplete") return "압축 일부만 풀림";
      if (v.app.partial === "failed") return "적용 표시 작성 실패";
      if (v.app.partial === "verified") return "앱 검증 완료";
      return v.app.staged ? "적용 표시 후 취소 확인" : "팩이 요구한 새 앱 받기";
    case "app_restart":
      return "새 앱으로 재시작 대기";
    case "check_staged":
    case "check_ensure":
    case "check_manifest":
      return "데이터 팩 확인";
    case "dl_install":
      if (v.worker === "done_failed" || v.worker === "done_cancelled") {
        return "설치 중단 (실패 롤백 / 취소)";
      }
      if (v.cancel && swapping(v)) {
        return "취소 후 교체 계속 진행";
      }
      if (swapping(v)) {
        return "폴더 교체 진행";
      }
      return "다운로드 및 검증";
    case "load_pack":
      return "팩 로드 및 복구";
    case "pack_failed":
      return "실패 화면 (다시 시도 / 종료)";
    case "launch_gpui":
      return "세션 준비";
    case "running":
      return "정상 실행";
    case "game_restart":
      return "게임 전환 재시작 대기";
    case "game_switched":
      return "다른 게임으로 재시작";
    case "handed_off":
      return "새 앱 프로세스로 전환";
    case "already_running":
    case "cancelled_exit":
    case "startup_error":
      return "시작 종료 (중복 / 취소 / 오류)";
    default:
      return v.phase;
  }
};

export const group = (v) => {
  if (v.reported_success && (v.cancel || v.install_failed)) {
    return "broken";
  }
  switch (v.phase) {
    case "init":
    case "wait_parent":
    case "acquire_lock":
      return "handoff";
    case "check_app":
    case "app_update":
    case "app_restart":
    case "game_restart":
    case "game_switched":
    case "handed_off":
      return "app";
    case "check_staged":
    case "check_ensure":
    case "check_manifest":
      return "ensure";
    case "dl_install":
      if (v.worker === "done_failed" || v.worker === "done_cancelled") {
        return "recovery";
      }
      if (v.cancel && swapping(v)) {
        return "recovery";
      }
      return "install";
    case "load_pack":
    case "pack_failed":
      return "recovery";
    case "launch_gpui":
    case "running":
      return "running";
    case "already_running":
    case "cancelled_exit":
    case "startup_error":
      return "exit";
    default:
      return "ensure";
  }
};

export const step = (action, from, to) => {
  const f = state(from);
  const t = state(to);

  // 보조 종료 경로를 생략한다. 생략한 전이도 TLC에서 검사한다.
  if (f === "부모 종료 대기" && t === "시작 종료 (중복 / 취소 / 오류)") return null;
  if (f === "데이터 팩 확인" && t === "시작 종료 (중복 / 취소 / 오류)") return null;
  if (f === "정상 실행" && t === "시작 종료 (중복 / 취소 / 오류)") return null;
  if (f === "취소 후 교체 계속 진행" && t === "설치 중단 (실패 롤백 / 취소)") return null;
  if (f === "폴더 교체 진행" && t === "정상 실행") return null;
  if (f === "팩 로드 및 복구" && t === "시작 종료 (중복 / 취소 / 오류)") return null;

  switch (action) {
    case "StartCold":
      return "일반 실행";
    case "StartRestartSettings":
    case "StartRestartSwitch":
      return "재시작 토큰 감지";
    case "ParentReused":
      return "다른 생성 시각, 부모 종료로 판정";
    case "CancelBeforeStaged":
      return "예약 팩 적용 전에 닫기";
    case "CloseDuringCommit":
      return "교체 중 닫기 기억";
    case "JoinAfterClose":
      return "작업을 마치고 종료";
    case "BackupUnavailable":
      return "복원할 백업 없음";
    case "DiscardOldApp":
      return "같거나 이전 버전 정리";
    case "RestartForGame":
      return "게임 변경으로 재시작 시도";
    case "ParentExited":
      return "부모 종료 확인";
    case "ParentWaitTimeout":
      return "부모 대기 시간 초과";
    case "ParentWaitError":
      return "부모 종료 확인 오류";
    case "AcquireLockOk":
      return "단일 실행 잠금 획득";
    case "AcquireLockBusy":
    case "AcquireLockError":
      return "중복 실행 / 잠금 오류";
    case "SkipApp":
      return "받아 둔 앱 없음";
    case "SwapAppOk":
      return "exe를 바꾸고 새 앱 실행";
    case "SwapAppFails":
      return "교체 실패, 지금 앱으로 계속";
    case "StartAppUpdate":
      return "팩이 새 앱을 요구";
    case "AppUnpackFailed":
      return "고지 파일 누락";
    case "AppBytesVerified":
      return "압축 풀기와 검증 완료";
    case "AppMarkerFailed":
      return "임시 표시 생성 실패";
    case "MarkAppStaged":
      return "받은 앱 확인, 적용 표시";
    case "AppUpdateReady":
      return "새 앱 준비 완료";
    case "CancelAppUpdate":
      return "진행 창 취소 클릭";
    case "AppUpdateCancelled":
      return "받은 앱을 지우고 종료";
    case "AppUpdateFails":
      return "새 앱을 받지 못함";
    case "RestartIntoNewApp":
      return t === "새 앱 프로세스로 전환" ? "재시작" : "재시작 실패";
    case "SkipStaged":
      return "예약 팩 없음, 검증 실패 또는 경로 차단";
    case "ApplyStaged":
      return "예약 팩 적용";
    case "FinishStaged":
      return "예약 팩 적용 결과 확인";
    case "EnsureBackupRestoreOk":
      return "백업(.prev) 자동 복원";
    case "EnsureBackupRestoreFail":
      return "팩 확인 실패";
    case "EnsureKeepExistingNoDownload":
      return "기존 팩 유지";
    case "EnsureManifestFailNoPack":
      return "팩 확인 실패";
    case "EnsureStartDownload":
      return "다운로드 및 설치 시작";
    case "UserCancelProgress":
      if (t === "취소 후 교체 계속 진행") return "진행 창 취소 클릭 [취소 검사 통과 후]";
      return "진행 창 취소 클릭";
    case "ProgressWindowClosesOnDone":
      return "완료 감지로 진행 창 닫힘";
    case "DownloadSucceeds":
      return "ZIP 다운로드 완료, 검증 시작";
    case "DownloadAborted":
    case "StageCancelled":
    case "DownloadFails":
    case "StageFails":
    case "DisplaceLiveFails":
    case "CommitSwapFailsRollbackOk":
    case "CommitSwapFailsRollbackFails":
      return "취소 / 실패 롤백";
    case "BeginCommit":
      return "검증 완료, 교체 시작";
    case "ParkDamagedBackup":
      return "손상된 백업을 임시 폴더로 이동";
    case "DisplaceLiveOk":
      return "기존 팩을 백업으로 이동";
    case "CommitSwapOk":
      return "새 팩을 라이브 폴더로 교체 완료";
    case "JoinWorkerFromEnsure":
    case "JoinWorkerFromRepair":
      if (t === "위반: 취소 후 설치 성공 보고") return "취소된 설치를 성공으로 보고";
      if (t === "시작 종료 (중복 / 취소 / 오류)") return "초기 취소 / 복구 실패 종료";
      if (t === "세션 준비") return "복구 설치 성공";
      return "설치 결과 반영";
    case "InstalledPackChanged":
      return "설치 직후 팩 재읽기 실패";
    case "LoadPackOk":
    case "RepairFromBackupOk":
      return "팩 로드 / 백업 복원 성공";
    case "RepairStartDownload":
      return "손상 팩 1회 재다운로드";
    case "RepairFromBackupFail":
    case "RepairManifestFails":
    case "RepairBudgetExhausted":
      return "복구 실패 / 예산 소진";
    case "RetryPack":
      return "다시 시도";
    case "QueueClose":
      return "닫기 입력 대기";
    case "QuitStartup":
      return "종료";
    case "LaunchGpuiOk":
      return "런타임 게시 완료";
    case "LaunchGpuiError":
      return "런타임 시작 오류";
    case "StartupDone":
      return "시작 흐름 종료";
    default:
      return action;
  }
};
