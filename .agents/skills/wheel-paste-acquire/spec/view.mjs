export const title = "검색 문자열 휠 붙여넣기와 상인 획득함";

export const colors = { 검색: "blue", 획득함: "teal", 오류: "pink" };

export function state(v) {
  const p = v.popup;
  if (v.violations.includes("purchase")) {
    return p.digits ? "숨은 창이 구매를 기록하고 숫자키를 잡음" : "숨은 창의 구매 기록이 남음";
  }
  if (!p.native && p.digits) {
    return "숨은 창이 숫자키를 잡음";
  }
  if (p.native) {
    if (!p.marked) return "획득함 표시됨";
    return p.checked ? "획득함 표시됨 · 체크됨" : "획득함 표시됨 · 체크 해제";
  }
  if (p.phase !== "closed") return "획득함 표시 준비";
  if (v.paste.wheel.epoch) return "휠 사용 가능";
  return Object.keys(v.jobs).length ? "첫 붙여넣기 대기" : "검색이나 구매 선택";
}

export function group(v) {
  if (v.violations.includes("purchase") || (!v.popup.native && v.popup.digits)) return "오류";
  return v.popup.phase === "closed" ? "검색" : "획득함";
}

export function step(action, from, to) {
  switch (action.replace(/Step$/, "")) {
    case "Pick": return "검색 항목 또는 구매 선택";
    case "Scroll": return "휠을 굴림 [끝을 지나면 처음으로 돎]";
    case "SkipLongString": return "250자를 넘는 항목을 건너뜀";
    case "WorkerAccept": return "붙여넣기 시작";
    case "WorkerReject": return "붙여넣기 실패 또는 취소";
    case "WorkerSend": return "게임에 붙여넣음";
    case "HandleResult":
      if (to.popup.phase === "hidden") return "상인 검색어를 붙여넣어 획득함 준비";
      if (!to.paste.wheel.epoch) return "붙여넣기 실패";
      return from.paste.wheel.epoch ? "붙여넣기 결과를 받음" : "첫 붙여넣기로 휠 사용 가능";
    case "HookEnds": return "휠 모드 종료 신호";
    case "HandleWheelEnd": return "휠 모드 종료";
    case "ChangeView": return "검색 목록이나 가이드 전환";
    case "RecallMap": return "맵 정보를 다시 엶";
    case "RevokeTicket": return "붙여넣기 모드 번호가 바뀜";
    case "SearchAreaChanged":
    case "ChangeArea": return "다른 지역에 진입";
    case "LoseFocus": return "게임이 뒤로 감";
    case "NoticeFocusLoss": return "대기 중이던 붙여넣기 취소";
    case "GainFocus": return "게임으로 돌아옴";
    case "PlacePopup": return to.popup.measured ? "획득함 실측" : "실측 실패 후 닫음";
    case "PlaceAgain": return "실측한 획득함 재배치";
    case "GrantDigits": return "숫자키 등록";
    case "SkipShow": return "표시 보류 [게임이 뒤로 감]";
    case "ShowPopup": return to.popup.native ? "획득함 표시" : "획득함 표시 실패";
    case "RecheckFront": return to.popup.native ? "표시 뒤에도 게임이 앞에 있음" : "표시 취소 [게임이 뒤로 감]";
    case "ConfirmPopup":
      if (!to.popup.marked) return "자동 획득 실패 후 닫기 준비";
      return from.popup.marked ? "기존 획득 확인 유지" : "획득함 표시 확인";
    case "BeginHide": return "숫자키 해제";
    case "FinishHide":
    case "CloseHidden": return "획득함 닫기";
    case "RequestClose": return "닫기 버튼 클릭";
    case "QueueAcquireInput": return to.input.source === "digit" ? "숫자키를 누름" : "획득함 행 클릭";
    case "HandleAcquireInput": return to.popup.checked !== from.popup.checked
      ? "획득함 체크 전환" : "획득 입력 폐기";
    case "ReserveGem":
    case "ReserveOffer": return "퀘스트 보상 자리를 배정함";
    case "Done": return "입력 대기";
    default: return undefined;
  }
}
