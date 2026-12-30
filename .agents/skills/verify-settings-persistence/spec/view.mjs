export const title = "설정 저장과 종료";

export const colors = {
  "설정 창": "blue",
  "저장": "teal",
  "닫기 확인": "orange",
  "앱 종료": "purple",
};

export function state({ life, search_unsaved, hold_target, hold_ripe }) {
  if (life.detail?.kind === "lists") {
    return {
      edit: "두 목록을 편집함",
      writing: "충돌한 목록을 제외하고 저장 중",
      choice: "먼저 충돌한 목록 선택 대기",
      pending: "남은 목록 편집 보관",
      done: "두 목록과 파일이 일치함",
    }[life.detail.stage];
  }
  if (life.detail?.kind === "batch") {
    return {
      writing: "정규식 후속 요청 대기",
      ready: "저장한 파일을 기준으로 후속 요청 준비",
      failed: "처음 기준과 최신 편집 보관",
      quit: "승인을 갱신하지 않고 종료 재시도",
    }[life.detail.stage];
  }
  if (life.detail?.kind === "memo") return `메모 ${life.detail.value}판 (버전 ${life.detail.rev})`;
  if (life.notes?.active) return `맵 메모 ${life.notes.count}개 (버전 ${life.notes.rev})`;
  if (life.phase === "off") {
    if (life.signal === "settings-save-error") return "창을 닫은 뒤 저장 실패 알림";
    if (life.signal === "ignored") return "저장 전에 읽은 정규식 무시";
    if (life.signal === "installed") return "저장한 정규식 반영";
    if (hold_target !== "none") return hold_ripe ? "버리기를 길게 누름" : "버리기를 누르는 중";
    return search_unsaved ? "저장하지 않은 정규식 편집 있음" : "정규식 편집 없음";
  }
  if (life.lostDraft) return "추가 전 입력을 버리는 닫기 요청";
  if (life.signal === "RestartFailed") return "재시작 실패 후 코디네이터 수신 대기";
  if (life.signal === "Applied") return "저장 완료 후 코디네이터 수신 대기";
  if (life.phase === "done") return "설정 저장 대기 완료";
  if (life.phase === "draining") return "설정 창을 닫고 남은 저장 대기";
  if (life.apply === "restarting") return "다시 시작 요청됨";
  if (life.apply === "saving" && life.restart) return "다시 시작할 설정 저장 중";
  if (!life.id || life.closeId === life.id) return "설정 창 닫힘";
  if (life.armed) return "변경을 버릴지 확인";
  if (life.edit === "listDraft") return "추가 전 입력 있음";
  if (life.edit === "finderInput") return "찾기에서 조합 또는 붙여넣기 중";
  if (life.edit === "quickNote") return "빠른 메모 작성 중";
  if (life.edit === "offDraft") return "끈 기능의 칸에 남은 글 있음";
  if (life.edit === "fileError") return "기존 설정 파일 오류";
  if (life.edit === "searchDirty" || life.searchFailMode !== "none") return "저장하지 못한 정규식 있음";
  if (life.edit !== "clean") return "재시작 또는 수정이 필요한 변경 있음";
  if (life.apply === "failed") return "설정을 저장하지 못함";
  if (life.apply === "typing" || life.search === "typing") return "입력이 멈추기를 기다림";
  if (life.apply === "saving") return "바꾼 설정 저장 중";
  if (life.search !== "none") return "정규식 저장 중";
  if (life.live === "failed") return "즉시 반영 설정 저장 실패";
  if (life.live !== "idle") return "즉시 반영 설정 저장 중";
  return "설정 창 열림";
}

export function group(vars) {
  switch (state(vars)) {
    case "설정 저장 대기 완료":
    case "설정 창을 닫고 남은 저장 대기":
      return "앱 종료";
    case "변경을 버릴지 확인":
    case "추가 전 입력을 버리는 닫기 요청":
      return "닫기 확인";
    case "재시작 실패 후 코디네이터 수신 대기":
    case "저장 완료 후 코디네이터 수신 대기":
    case "다시 시작 요청됨":
    case "다시 시작할 설정 저장 중":
    case "즉시 반영 설정 저장 실패":
    case "즉시 반영 설정 저장 중":
    case "입력이 멈추기를 기다림":
    case "충돌한 목록을 제외하고 저장 중":
    case "먼저 충돌한 목록 선택 대기":
    case "바꾼 설정 저장 중":
    case "정규식 저장 중":
      return "저장";
    default:
      return "설정 창";
  }
}

const labels = {
  StartLists: "두 목록과 시간 설정을 제출한다",
  SkipConflict: "먼저 충돌한 목록을 이번 쓰기에서 뺀다",
  SettleLists: "저장한 키를 반영하고 충돌한 편집을 남긴다",
  ChooseList: "취소하거나 파일 목록을 다시 확인한다",
  RetryLists: "남은 편집만 다시 제출한다",
  BatchResult: "정규식 쓰기 결과를 후속 요청에 반영한다",
  RetryBatch: "덮어쓰기 승인을 버리고 재시도한다",
  AddMemo: "메모의 남은 판 수를 바꾼다",
  RemoveMemo: "메모를 지운다",
  UndoMemo: "지운 메모를 복원한다",
  ClearMemo: "버전과 내용이 같으면 메모를 지운다",
  RebaseDraft: "파일 변경을 편집 중인 값과 병합한다",
  InsertNote: "중복과 남은 자리를 확인하고 메모를 삽입한다",
  ClearNotes: "버전과 목록이 같을 때 메모를 비운다",
  ApplySavedSettings: "실행 중인 앱에 저장한 설정을 반영한다",
  EmitResult: "저장 결과를 보낸다",
  DeliverResult: "저장 결과를 받는다",
  WatchResult: "정규식 파일을 읽은 시각과 저장 시각을 비교한다",
  SearchEditBlocked: "바로 저장할 수 없는 정규식 편집을 한다",
  SearchEditSettled: "정규식 편집을 고쳐 저장한다",
  PressHold: "다시 읽기나 되돌리기를 누른다",
  HoldLongEnough: "0.5초 이상 누른다",
  ReleaseHold: "손을 뗀다",
  CancelHold: "누른 채 벗어난다",
  ClickDiscard: "버릴 편집이 없을 때 한 번 누른다",
  OpenSettings: "설정을 연다",
  FlowOpen: "설정을 연다",
  EditSettings: "바로 저장할 수 없는 값을 편집한다",
  FlowEdit: "재시작이 필요한 폴더를 바꾼다",
  ResolveEdit: "편집을 직접 고치거나 비운다",
  EditFailedRestartValue: "저장하지 못한 폴더를 고친다",
  LoadFileError: "기존 설정 파일 오류를 읽는다",
  CommitSetting: "설정을 바꾼다",
  FlowCommit: "설정을 바꾼다",
  TypingPause: "입력을 멈춘다",
  WithdrawTyping: "치던 글이 잘못되어 저장을 거둔다",
  ApplySavedExceptList: "바깥에서 바뀐 목록만 남기고 저장한다",
  UseFileList: "파일의 목록을 쓴다",
  NoteWrite: "메모나 알람을 바꾼다",
  NoteDone: "메모나 알람 저장이 끝난다",
  InputDuringRestartSave: "재시작을 위한 저장 도중 새 입력이 들어온다",
  RetrySave: "다시 저장을 누른다",
  RevertEdits: "되돌리기를 누른다",
  CommitSearch: "정규식을 바꾼다",
  SearchTypingPause: "정규식 입력을 멈춘다",
  SearchSaved: "정규식 저장이 끝난다",
  SearchSaveFailed: "정규식을 저장하지 못한다",
  DiscardSearchEdits: "저장하지 못한 정규식을 버린다",
  WarnOnClose: "닫기를 누른다 [저장하지 않은 변경 있음]",
  KeepEditing: "계속 편집한다",
  DiscardAndClose: "변경을 버리고 닫는다",
  DeliverClose: "요청한 설정 창이 닫힌다",
  ReapWindow: "사라진 창을 정리한다",
  ApplyEdit: "다시 시작해서 적용을 누른다",
  FlowApplyEdit: "다시 시작해서 적용을 누른다",
  ExternalRestart: "재시작을 요청한다",
  GameSwitch: "다른 게임이 켜져 재시작한다",
  RestartToUpdate: "업데이트의 지금 재시작을 누른다",
  ApplyWriteFailed: "설정 저장이 실패한다",
  ChangeLiveSetting: "즉시 반영 설정을 바꾼다",
  FlowChangeLive: "즉시 반영 설정을 바꾼다",
  StartLiveWrite: "저장을 시작한다",
  FailLiveWrite: "즉시 반영 설정 저장에 실패한다",
  FinishLiveWrite: "저장 작업이 끝난다",
  QuitAndCloseSettings: "앱 종료를 요청하고 진행 중인 저장 작업을 회수한다",
  FinishDrain: "모든 설정 저장 대기가 끝난다",
  LifecycleDone: "설정 저장 대기 완료를 유지한다",
};

export function step(action, { life: from }, { life: to }) {
  if (action === "AutomaticExit") return to.externalRestart ? "업데이트를 위해 자동으로 재시작한다" : "자동으로 종료한다";
  if (action === "FlowApplySaved" || action === "ApplySaved") {
    if (to.apply === "restarting") return "저장 후 다시 시작을 요청한다";
    if (to.signal === "RestartFailed") return "저장했지만 다시 시작하지 못한다";
    return "다시 시작 없이 저장을 마친다";
  }
  if (action === "RequestClose") {
    return to.lostDraft && !from.lostDraft
      ? "닫기를 누른다 [추가 전 입력이 있어도 경고 없음]"
      : "닫기를 누른다 [닫기 경고를 띄울 변경 없음]";
  }
  if (action === "EditSettings" && to.edit === "listDraft") {
    return "추가 전 입력만 적는다";
  }
  if (action === "EditSettings" && to.edit === "offDraft") {
    return "입력한 뒤 기능을 끈다";
  }
  return labels[action];
}
