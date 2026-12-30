export const title = "클립보드 트랜잭션: 저장, 게시, 게임 키 송신, 조건부 복원";

export const colors = {
  idle: "teal",
  clipboard: "blue",
  keys: "orange",
  restore: "purple",
  ended: "tan",
  text: "yellow",
};

const tiChanged = (v) => v.tiRev !== v.tiRevAtStart || !v.tiFocus || v.tiNotify.composing;

export const state = (v) => {
  if (v.scen === "chat") {
    return {
      idle: "채팅 명령 게시 전",
      sending: "채팅 키 송신 중",
      releasing: "중단 후 키 해제",
      restoring: "V 전달 전 조건부 복원",
      chatSettle: "게임의 채팅 입력 대기",
      chatAbort: "열린 채팅 입력란에 다음 명령 전송 차단",
      chatReport: "송신 단계와 게임 연결 확인",
      done: v.outcome.kind === "Stranded" ? "채팅 입력란 확인 필요" : "채팅 작업 종료",
    }[v.phase];
  }
  if (v.scen === "rune") {
    return { idle: "룬 Ctrl 대기", holding: "Ctrl 누름 요청", held: "Ctrl 유지", retry: "Ctrl 해제 재시도", done: "룬 Ctrl 종료" }[v.phase];
  }
  if (v.scen === "field" || v.scen === "pob") {
    const name = v.scen === "field" ? "입력란 복사" : "PoB 복사";
    const label = {
      idle: "대기", checking: "요청 번호 확인", writing: "게시 직전",
      confirming: "게시 후 소유권 확인", done: v.public.success ? "복사 완료" : "복사 중단",
    };
    return name + " · " + label[v.phase];
  }
  if (v.scen === "text") {
    if (v.tiJob === "deferred") return "입력란: 제출 후 다음 입력 대기";
    if (v.tiJob === "none") return "입력란: 대기";
    if (v.tiJob === "applied") return "입력란: 클립보드 결과 반영";
    if (v.tiJob === "dropped") return "입력란: 클립보드 결과 버림";
    return tiChanged(v)
      ? "입력란: 작업 중 (편집·포커스 이탈 발생)"
      : "입력란: 작업 중 (내용 그대로)";
  }
  const copy = v.scen === "copy" ? "복사: " : "";
  switch (v.phase) {
    case "idle": return v.scen === "copy" ? "복사 요청 대기" : "붙여넣기 요청 대기";
    case "saved": return `${copy}사용자 클립보드 저장됨`;
    case "closing": return "우리 텍스트 게시됨 (번호 확인 전)";
    case "publishError": return "게시 실패 후 취소 여부 확인";
    case "pressing": return "합성 Ctrl 소유권 등록";
    case "sending": return `${copy}게임에 키 보내는 중`;
    case "releasing": return `${copy}누른 키 떼는 중`;
    case "polling": return "복사: 게임의 클립보드 쓰기 기다림";
    case "reading": return "복사: 게임 복사 내용 읽기";
    case "restoring": return `${copy}복원 대기`;
    case "reclosing": return `${copy}복원함 (번호 확인 전)`;
    case "done":
      if (v.scen === "copy") return "복사 종료";
      return v.outcome.kind === "Done" ? "붙여넣기 전달 완료" : "붙여넣기 전달 안 됨";
    default: return v.phase;
  }
};

export const group = (v) => {
  if (v.scen === "rune") return "keys";
  if (v.scen === "text") return "text";
  if (v.scen === "field" || v.scen === "pob") return "clipboard";
  switch (v.phase) {
    case "idle": return "idle";
    case "saved":
    case "closing":
    case "polling":
    case "reading": return "clipboard";
    case "chatSettle":
    case "pressing":
    case "sending":
    case "releasing": return "keys";
    case "restoring":
    case "reclosing": return "restore";
    default: return "ended";
  }
};

export const step = (action, from, to) => {
  switch (action) {
    case "ChatBegin": return "채팅 명령을 게시하고 번호 확인";
    case "ChatFocusLost": return "게임 전경 이탈로 게임 작업 취소";
    case "ChatViewChanged": return "화면이 바뀌어 대기 중인 검색만 취소";
    case "ChatFocusBack": return "전경 복귀 후 기존 취소 유지";
    case "ChatExternal": return "다른 프로그램이 클립보드 변경";
    case "ChatStep": return "채팅 키 한 단계 송신 또는 중단";
    case "ChatRelease": return "남은 합성 키 해제";
    case "ChatSettle": return "V를 전달한 후 기다림";
    case "ChatRestore": return "조건부 복원 및 잠금 재시도";
    case "ChatAbort": return "이미 대기 중인 게임 요청 취소";
    case "ChatReenter": return "취소 후 새 명령 접수";
    case "ChatReport": return "채팅 입력 단계에 따라 경고 처리";
    case "RuneReserve": return "룬 Ctrl 소유권 등록";
    case "RunePress": return to.runeCtrl ? "Ctrl 누름" : "누름 실패로 소유권 해제";
    case "RuneRelease": return to.runeCtrl ? "해제 실패, 소유권 유지" : "사용자 인계 또는 해제 성공";
    case "PublicInterfere": return "외부 쓰기";
    case "PublicError": return "클립보드를 비우기 전 실패";
    case "PublicStart": return "요청 시점 번호 저장";
    case "PublicCheck": return "확인된 자체 쓰기만 추적";
    case "PublicPublish": return to.phase === "confirming" ? "공개 텍스트 게시" : "번호 불일치 또는 게시 실패";
    case "PublicConfirm": return to.public.result === "known" ? "쓰기 번호 기록" : "복사 성공, 번호 미확인";
    case "ClassifyPublish": return to.outcome.warning ? "취소 후 복원 실패 경고" : "게시 실패 분류";
    case "ReserveCtrl": return "Ctrl 송신 전 소유권 등록";
    case "TiResume":
      if (to.tiJob === "paste") return "제출 처리 후 다음 읽기 시작";
      return to.tiJob === "dropped" ? "후속 입력 중단" : "다음 제출 처리";
    case "Save":
      return to.phase === "saved" ? "사용자 클립보드 저장" : "수정키 눌림·취소·저장 실패로 중단";
    case "Publish":
      return to.phase === "closing"
        ? "우리 텍스트 게시 [저장 후 번호 그대로]"
        : "게시 안 함 [번호 바뀜·취소·쓰기 실패]";
    case "FinishWrite":
      return to.phase === "sending"
        ? "재잠금 확인, 게시 번호 기록"
        : "재잠금 실패 또는 다른 쓰기 감지";
    case "CopyGate":
      return to.phase === "sending" ? "Ctrl+C 송신 시작 [번호 그대로]" : "복사 취소 [번호 바뀜·취소]";
    case "SendStep":
      return to.phase === "sending" ? "키 송신" : "취소·대상 확인 실패·송신 실패";
    case "SendDone":
      return "모든 키 송신";
    case "Release":
      return "누른 키 모두 뗌";
    case "PasteRestore":
    case "CopyRestore":
      return to.phase === "reclosing" ? "복원 [우리 내용·번호 그대로]" : "복원 건너뜀 [다른 쓰기·잠금 실패]";
    case "FinishRestore":
      return "재잠금 확인, 결과 보고";
    case "LoseForeground":
      return "게임이 뒤로 감";
    case "RequestCancel":
      return "요청 취소";
    case "ClickWrite":
      return "복사 단추 누름 [번호 읽음]";
    case "QueueWrite":
      return "독립 쓰기를 대기열에 넣음";
    case "WriteSave":
      return to.wPhase === "saved" ? "독립 쓰기 시작 [번호 그대로]" : "독립 쓰기 건너뜀 [번호 바뀜]";
    case "WritePublish":
      return to.clip === "write" ? "독립 쓰기 게시" : "독립 쓰기 건너뜀 [번호 바뀜]";
    case "CopyPoll":
      return to.phase === "reading" ? "클립보드 번호 바뀜" : "대기 시간 초과";
    case "CopyRead":
      return to.phase === "restoring" ? "게임이 쓴 내용 읽음" : "다른 쓰기·잠금 실패로 포기";
    case "TiStart":
      return "잘라내기·붙여넣기 요청";
    case "TiUserEdit":
    case "TiBlur":
      return "사용자가 편집하거나 포커스를 옮김";
    case "TiApply":
      if (to.tiJob === "deferred") return "붙여넣고 제출";
      if (to.tiJob === "paste") return "다음 읽기 시작";
      return to.tiJob === "applied"
        ? "결과 반영 [같은 리비전·포커스 유지]"
        : "결과 버림 [리비전 바뀜·포커스 없음·작업 실패]";
    default:
      return action;
  }
};
