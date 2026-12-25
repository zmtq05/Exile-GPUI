export const title = "숨김 창에서 오버레이 첫 표시까지";

export function state({ profile, s }) {
  switch (s.phase) {
    case "start": return "첫 표시 요청";
    case "hidden": return "숨김 창 생성";
    case "adoptFailed": return "초기화 실패로 중단";
    case "adopted": return "오버레이 초기화 완료";
    case "queued": return "창 배치 대기";
    case "firstMiss": return "첫 배치 불일치";
    case "measured": return "배치 시도 완료";
    case "skipped": return profile === "OneShot" ? "표시하지 않고 창 닫음" : "표시 보류";
    case "skippedAndSynced": return "숨김 상태에서 닫기 메뉴 표시";
    case "showReturned":
    case "shownAndSynced": {
      if (!s.live) return "게임이 뒤로 간 뒤 첫 표시 호출";
      if (s.measured !== "match") {
        return s.visible ? "배치 불일치 상태에서 표시" : "배치 불일치와 표시 실패를 기록하지 못함";
      }
      if (s.confirmed && !s.visible) return "표시 실패를 성공으로 기록";
      if (!s.visible) return profile === "OneShot" ? "표시하지 않고 창 닫음" : "표시 실패로 숨김";
      return s.trayOpen ? "창 표시 및 닫기 메뉴 갱신" : "창 표시 완료";
    }
    default: throw new Error(`Unknown phase: ${s.phase}`);
  }
}

export function step(action, from, to) {
  switch (action) {
    case "CreateHidden": return "숨긴 채 창 열기";
    case "Adopt": return to.s.adopted ? "오버레이 정책 적용" : "오버레이 정책 적용 실패";
    case "QueuePlacement": return "위치와 크기 예약 [패널의 전경 조건 충족]";
    case "FlushFirst": return to.s.phase === "firstMiss" ? "첫 배치가 요청과 다름" : "첫 배치가 요청과 일치";
    case "FlushRetry": return "위치와 크기를 한 번 더 적용";
    case "SkipShow":
      if (from.profile === "OneShot") return "표시 없이 창 닫기 [전경 또는 배치 조건 불충족]";
      return from.s.phase === "adopted" ? "배치 보류 [게임이 뒤로 감]" : "표시 보류 [전경 또는 배치 조건 불충족]";
    case "Show":
      if (to.profile === "OneShot" && !to.s.visible) return "첫 표시 실패로 창 닫기";
      return "첫 표시 호출 [패널의 표시 조건 충족]";
    case "ReconcileTray": return "열린 창의 닫기 메뉴 갱신";
    case "LoseForeground": return "게임이 뒤로 감";
    case "Done": return null;
    default: throw new Error(`Unknown action: ${action}`);
  }
}

