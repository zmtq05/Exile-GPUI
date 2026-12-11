export const title = "Exile-GPUI 시작, 재시작 인계 및 데이터 팩 설치/롤백 흐름";

export const colors = {
  handoff: "teal",
  ensure: "blue",
  install: "purple",
  recovery: "orange",
  running: "teal",
  exit: "tan",
  broken: "pink",
};

export const state = (v) => {
  if (v.reported_success && (v.cancelled_before_commit || v.install_failed)) {
    return "위반: 취소 후 설치 성공 보고";
  }
  switch (v.phase) {
    case "init":
      return "시작 준비";
    case "wait_parent":
      return "부모 종료 대기";
    case "acquire_lock":
      return "단일 실행 잠금 확인";
    case "check_ensure":
      return "데이터 팩 확인";
    case "dl_install":
      if (v.worker === "done_failed" || v.worker === "done_cancelled") {
        return "설치 중단 (실패 롤백 / 취소)";
      }
      if (
        v.cancelled_before_commit &&
        (v.worker === "swapping" || v.worker === "displaced" || v.worker === "done_ok")
      ) {
        return "취소 후 교체 계속 진행";
      }
      if (v.worker === "swapping" || v.worker === "displaced" || v.worker === "done_ok") {
        return "폴더 교체 진행";
      }
      return "다운로드 및 검증";
    case "load_pack":
      return "팩 로드 및 복구";
    case "launch_gpui":
    case "running":
      return "정상 실행";
    case "already_running":
    case "cancelled_exit":
    case "startup_error":
      return "시작 종료 (중복 / 취소 / 오류)";
    default:
      return v.phase;
  }
};

export const group = (v) => {
  if (v.reported_success && (v.cancelled_before_commit || v.install_failed)) {
    return "broken";
  }
  switch (v.phase) {
    case "init":
    case "wait_parent":
    case "acquire_lock":
      return "handoff";
    case "check_ensure":
      return "ensure";
    case "dl_install":
      if (v.worker === "done_failed" || v.worker === "done_cancelled") {
        return "recovery";
      }
      if (
        v.cancelled_before_commit &&
        (v.worker === "swapping" || v.worker === "displaced" || v.worker === "done_ok")
      ) {
        return "recovery";
      }
      return "install";
    case "load_pack":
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

  // Hide secondary error/exit shortcuts to keep the diagram <= 20 arrows
  // (every hidden transition hides ALL actions behind its arrow; every state remains reachable)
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
    case "EnsureBackupRestoreOk":
      return "백업(.prev) 자동 복원";
    case "EnsureBackupRestoreFail":
      return "백업 복원 실패";
    case "EnsureSkipSettingsRestart":
    case "EnsureKeepExistingNoDownload":
      return "기존 팩 유지";
    case "EnsureManifestFailNoPack":
      return "초기 목록 확인 실패";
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
    case "StagePassesCancelCheck":
      return "검증 및 마지막 취소 검사 통과";
    case "DisplaceLiveOk":
      return "기존 팩을 백업으로 이동";
    case "CommitSwapOk":
      return "새 팩을 라이브 폴더로 교체 완료";
    case "JoinWorkerFromEnsure":
    case "JoinWorkerFromRepair":
      if (t === "위반: 취소 후 설치 성공 보고") return "취소된 설치를 성공으로 보고";
      if (t === "시작 종료 (중복 / 취소 / 오류)") return "초기 취소 / 복구 실패 종료";
      if (t === "정상 실행") return "복구 설치 성공";
      return "설치 결과 반영";
    case "LoadPackOk":
    case "RepairFromBackupOk":
      return "팩 로드 / 백업 복원 성공";
    case "RepairStartDownload":
      return "손상 팩 1회 재다운로드";
    case "RepairFromBackupFail":
    case "RepairManifestFails":
    case "RepairBudgetExhausted":
      return "복구 실패 / 예산 소진";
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
