export const title = "클립보드 트랜잭션: 저장, 게시, 게임 키 송신, 조건부 복원";

export const colors = {
  idle: "teal",
  clipboard: "blue",
  keys: "orange",
  restore: "purple",
  ended: "tan",
  text: "yellow",
};

const tiChanged = (v) => v.tiRev !== v.tiRevAtStart || !v.tiFocus;

export const state = (v) => {
  if (v.scen === "text") {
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
    case "sending": return `${copy}게임에 키 보내는 중`;
    case "releasing": return `${copy}누른 키 떼는 중`;
    case "polling": return "복사: 게임의 클립보드 쓰기 기다림";
    case "reading": return "복사: 게임 복사 내용 읽기";
    case "restoring": return `${copy}복원 대기`;
    case "reclosing": return `${copy}복원함 (번호 확인 전)`;
    case "done":
      if (v.scen === "copy") return "복사 종료";
      return v.outcome === "Done" ? "붙여넣기 전달 완료" : "붙여넣기 전달 안 됨";
    default: return v.phase;
  }
};

export const group = (v) => {
  if (v.scen === "text") return "text";
  switch (v.phase) {
    case "idle": return "idle";
    case "saved":
    case "closing":
    case "polling":
    case "reading": return "clipboard";
    case "sending":
    case "releasing": return "keys";
    case "restoring":
    case "reclosing": return "restore";
    default: return "ended";
  }
};

export const step = (action, from, to) => {
  switch (action) {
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
      return "취소·대상 확인 실패·송신 실패";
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
      return to.tiJob === "applied"
        ? "결과 반영 [같은 리비전·포커스 유지]"
        : "결과 버림 [리비전 바뀜·포커스 없음·작업 실패]";
    default:
      return action;
  }
};
