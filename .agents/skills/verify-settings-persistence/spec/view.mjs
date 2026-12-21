export const title = "설정 저장과 종료";

export const colors = {
  "설정 창": "blue",
  "저장": "teal",
  "닫기 확인": "orange",
  "앱 종료": "purple",
};

export function state({ life, application, search_saving }) {
  if (life.phase === "off") {
    if (application === "restarting") return "다시 시작 요청됨";
    if (application === "saving") return "설정 적용 중";
    if (search_saving) return "검색 목록 저장 중";
    return "저장 요청 대기";
  }
  if (life.lostDraft) return "추가 전 입력을 버리는 닫기 요청";
  if (life.phase === "done") return "설정 저장 대기 완료";
  if (life.phase === "draining") return "설정 창을 닫고 남은 저장 대기";
  if (life.apply === "restarting") return "다시 시작 요청됨";
  if (life.apply === "saving") return "다시 시작할 설정 저장 중";
  if (!life.id || life.closeId === life.id) return "설정 창 닫힘";
  if (life.armed) return "변경을 버릴지 확인";
  if (life.edit === "listDraft") return "추가 전 입력 있음";
  if (life.edit === "fileError") return "기존 설정 파일 오류";
  if (life.edit !== "clean") return "저장 전 변경 있음";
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
    case "다시 시작 요청됨":
    case "다시 시작할 설정 저장 중":
    case "즉시 반영 설정 저장 중":
    case "다시 시작 적용 중":
    case "검색 목록 저장 중":
      return "저장";
    default:
      return "설정 창";
  }
}

const labels = {
  OpenSettings: "설정을 연다",
  FlowOpen: "설정을 연다",
  EditSettings: "설정을 편집한다",
  FlowEdit: "설정을 편집한다",
  LoadFileError: "기존 설정 파일 오류를 읽는다",
  WarnOnClose: "닫기를 누른다 [저장 전 변경 있음]",
  KeepEditing: "계속 편집한다",
  DiscardAndClose: "변경을 버리고 닫는다",
  DeliverClose: "요청한 설정 창이 닫힌다",
  ReapWindow: "사라진 창을 정리한다",
  ApplyEdit: "다시 시작해서 적용을 누른다 [유효한 변경 있음]",
  StartWindowSearchSave: "검색 목록 저장을 시작한다",
  FinishWindowSearchSave: "검색 목록 저장이 끝난다",
  RevertFailedApply: "저장하지 못한 설정 변경을 되돌린다",
  ExternalRestart: "재시작을 요청한다",
  ApplyWriteFailed: "설정 저장이 실패한다",
  ChangeLiveSetting: "즉시 반영 설정을 바꾼다",
  FlowChangeLive: "즉시 반영 설정을 바꾼다",
  StartLiveWrite: "저장을 시작한다",
  FinishLiveWrite: "저장 작업이 끝난다",
  QuitAndCloseSettings: "앱 종료를 요청하고 진행 중인 저장 작업을 회수한다",
  FinishDrain: "모든 설정 저장 대기가 끝난다",
  LifecycleDone: "설정 저장 대기 완료를 유지한다",
};

export function step(action, { life: from }, { life: to }) {
  if ((action === "FlowApplySaved" || action === "ApplySaved")) {
    return to.apply === "restarting" ? "저장 후 다시 시작을 요청한다" : "다시 시작 없이 저장을 마친다";
  }
  if (action === "RequestClose") {
    return to.lostDraft && !from.lostDraft
      ? "닫기를 누른다 [추가 전 입력이 있어도 경고 없음]"
      : "닫기를 누른다 [닫기 경고를 띄울 변경 없음]";
  }
  if (action === "EditSettings" && to.edit === "listDraft") {
    return "매크로 또는 실행 파일 이름만 입력한다";
  }
  return labels[action];
}

