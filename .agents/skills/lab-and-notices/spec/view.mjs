export const title = "Lab layouts, guide copies, price notices, search and templates";

export const colors = {
  lab: "teal",
  copy: "blue",
  template: "purple",
  search: "orange",
  error: "pink",
};

export const group = ({ lab, copy, tpl }) => {
  if (copy.work === "lost") return "error";
  if (lab.run || lab.route.phase !== "off" || lab.recovery !== "off") return "lab";
  if (tpl.search) return "search";
  if (tpl.run) return "template";
  return "copy";
};

export const state = ({ lab, copy, tpl }) => {
  if (lab.recovery !== "off") return `중단된 미궁 자료 복구 (${lab.recovery})`;
  if (lab.route.phase !== "off") return `시험 구간 ${lab.route.phase}, 선택한 방 ${lab.route.selected}`;
  if (copy.batch.phase !== "off") {
    return {
      start: "두 막의 사용자 사본 확인",
      choice: "사본 복원 선택 대기",
      reset: "오류가 남은 막 복원",
      recheck: "기본 막과 함께 다시 검사",
      refused: "사용자 사본끼리 충돌",
      dismissed: "남은 사본 보존",
      done: "가이드 복원 완료",
    }[copy.batch.phase];
  }
  if (copy.price) {
    if (copy.fetching) return "시세 수신 알림";
    if (copy.error) return "현재 묶음의 시세 오류";
    return copy.current ? "시세 응답 대기" : "시세 요청 없음";
  }
  if (!copy.enabled) return "가이드 선택지 숨김";
  if (copy.guide) {
    if (copy.kept !== "none") return copy.kept === "saved" ? "가이드 사본 유지" : "원본 확인 실패";
    if (copy.scan !== "idle") return copy.resolution === "ReadBlocked" ? "Guide read blocked" : "Missing path skipped";
    if (copy.resetError !== "none") return `Reset failed (${copy.resetError})`;
    if (copy.metadataRemoved) return "Guide copy reset";
    if (copy.backup) return "Copy backed up";
    if (copy.digest === "match") return "Copy matches notice";
    return copy.digest === "unchecked" ? "Check guide source" : "Reset refused";
  }
  if (tpl.search) {
    if (tpl.failed) return "Search reload failed";
    if (tpl.recovered) return "Search reload recovered";
    if (tpl.result !== "none") return "Watcher result queued";
    return `Search list: ${tpl.strings}`;
  }
  if (tpl.run) {
    if (tpl.readArrived) return "Template reload received";
    if (["search sent", "templates read"].includes(tpl.stage)) return "Search list reload sent";
    return "Watching search file";
  }
  if (lab.run) {
    if (!lab.loaded) return "Waiting to reload layout";
    if (lab.preview) return "Confirm or discard preview";
    if (lab.phase === "away") return lab.hasImage ? "PNG in memory" : "Checking clipboard";
    if (lab.phase === "browser") return "PoELab open";
    if (lab.uiCurrent) return "Room marked on layout";
    if (["pair", "old pair"].includes(lab.assets)) return "Layout and compass available";
    if (lab.assets === "image") return "Layout available";
    return "No layout";
  }
  if (copy.work === "lost") return "Guide-copy choice stuck";
  if (copy.awaiting) return "Waiting for guide-copy result";
  if (copy.visible) return "Guide-copy choice offered";
  return copy.stale ? "Checking guide files" : "Guide-copy choice resolved";
};

export const step = (action, from, to) => {
  switch (action) {
    case "FailPublish": return "미궁 자료 저장 실패";
    case "ApplySaveFailure": return "이전 자료 다시 읽기 준비";
    case "RecoverPair": return "교체가 끝나지 않은 자료 복구";
    case "DisableGuide": return "가이드 끄기";
    case "EnableGuide": return "가이드 다시 켜기";
    case "StartPrice": return "시세 요청 시작";
    case "CancelPrice": return "시세 요청 취소";
    case "FinishPrice": return "시세 응답 처리";
    case "StartTrial": return "시험 입장";
    case "LostRoom": return "현재 방 위치 미상";
    case "FindRoom": return "다음 시험 전의 후보 확인";
    case "PlaceRoom": return "사용자가 방 지정";
    case "Backtrack": return "같은 시드로 복귀";
    case "EnterPlaza": return "광장에서 방문 기록 초기화";
    case "KeepCopy": return "가이드 사본 유지";
    case "OpenBrowser": return "Open PoELab";
    case "ReadImage": return "Copy a new layout image";
    case "ApplyPending": return "Preview image without saving";
    case "DecideImage": return to.lab.confirmed ? "Confirm image only" : "Discard image";
    case "ReadCompass": return "Validate compass";
    case "ReturnToGame": return "Return to game";
    case "ApplyImport":
      return to.lab.assets === "image" ? "Accept the imported layout" : "Apply the copied compass";
    case "CancelImport": return "Cancel import and clear the view";
    case "ApplyReturn": return "Return to the game without an image";
    case "FinishWatch": return "Stop polling after ten minutes";
    case "Reload":
      return to.lab.assets !== "pair" ? null : "Read the last published files";
    case "ResetLocation": return to.lab.pathChanged ? "Change log path and forget room" : "Forget room after log gap";
    case "RefreshSnapshot":
      return to.lab.uiCurrent ? "Show the matched room on the layout" : "Show the layout without a room";
    case "RecheckFiles": return "Find an older guide copy";
    case "ChooseCopy": return "Choose Keep or Restore";
    case "CompleteCopy":
      return to.copy.stale ? "File result leaves the copy outdated" : "File result resolves the copy";
    case "InspectBroken": return "충돌과 오류 사본 구별";
    case "ReviewBroken": return "선택 후 오류가 남은 막만 확인";
    case "FixPending": return "진단 뒤 대기 중인 사본 직접 수정";
    case "ResetAct": return "한 막 복원 시도";
    case "RecheckBatch": return "복원 뒤 가이드 재검사";
    case "DismissBroken": return "되돌리기 알림 닫기";
    case "CheckCopy": return "Compare user file with notice digest";
    case "RetryCopy": return "Read a new notice after an edit";
    case "BackupConflict": return "Keep the existing backup";
    case "RollbackCopy": return "Recover after a metadata error";
    case "IgnoreName": return "Ignore name without a pending room";
    case "BackupCopy": return "Move verified copy to backup";
    case "RemoveMetadata": return "Remove copy metadata";
    case "ScanGuide": return to.copy.scan;
    case "ReadSearch": return "Read search file";
    case "ReceiveSave": return "Apply saved search list";
    case "ReceiveSearch": return from.tpl.readAt < from.tpl.savedAt ? "Ignore older read" : "Process watcher result";
    case "RecoverSearch": return "Report recovery with unchanged content";
    case "PublishSearchReload": return "Publish search list after files settle";
    case "ReceiveWatchTemplates": return "Receive the matching template read";
    case "LoseCopyResult": return "The file result never arrives";
    case "LoseCopyWork": return "File worker cannot accept the choice";
    default: return null;
  }
};
