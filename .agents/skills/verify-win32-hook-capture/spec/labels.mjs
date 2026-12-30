export const title = "젬 링크 휠 훅과 보정 키 흐름";

export const links = (v) => {
  const open = v.sc_shown.sets !== "off";
  if (v.wh_last === "consumed" && v.wh_last_scene.sets === "off") return "닫는 중 휠을 삼킴";
  if (!open && v.sc_active) return "닫는 중: 화면은 비웠고 켜짐 표시는 남음";
  if (open && !v.sc_active) return "여는 중: 화면만 기록됨";
  return open ? "젬 링크 열림" : "젬 링크 닫힘";
};

export const BUG_SWALLOW = "보정이 꺼졌는데 게임 Enter를 삼킴";
export const BUG_MISS = "보정 중 Enter가 보정에 닿지 않음";

export const cal = (v) => {
  if (v.cal_last_fresh && v.cal_last === "consumed" && !v.cal_last_active) return BUG_SWALLOW;
  if (v.cal_last_fresh && v.cal_last_active && !(v.cal_last === "consumed" && v.cal_last_emitted)) return BUG_MISS;
  if (v.cal_phys) return "Enter 누르는 중";
  if (v.cal_pressed === "calibration") return `놓친 Enter가 보정 소유로 남음 (${v.cal_active ? "보정 켜짐" : "보정 꺼짐"})`;
  if (v.cal_pressed === "passed") return "놓친 Enter가 게임 소유로 남음";
  return v.cal_active ? "보정 켜짐" : "보정 꺼짐";
};

const other = {
  menu: "메뉴 바깥 클릭 감시",
  note: "고정 메모 휠 입력",
  key: "키 처리",
  wgc: "화면 캡처",
  stash: "보관함 휠 입력",
  retry: "Omni 이벤트 재전송",
  hold: "길게 누르기와 탭 복원",
  picture: "가이드 그림과 배치도 닫기 재전송",
  gate: "휠 간격과 전송 대기",
  worker: "캡처 중단과 합류",
};
export const state = (v) =>
  v.part === "wheel" ? ["젬 링크 휠", links(v)] : v.part === "cal" ? ["보정 키", cal(v)] : other[v.part];
export const group = (v) => (v.part === "wheel" || v.part === "cal" ? v.part : "other");
export const colors = { wheel: "blue", cal: "orange" };

const labels = {
  WgcResize: () => "크기가 달라진 프레임과 캐시를 버림",
  WgcInvalidate: () => "세션 무효화",
  WorkerStop: () => "캡처 접수와 전송을 닫음",
  WorkerJoin: () => "캡처 워커 합류",
  PictureDown: () => "그림 단축키 누름",
  PictureTick: () => "기한이 된 그림을 순서대로 열기",
  PictureEnd: () => "뗌 또는 취소에 따라 닫기",
  PictureOther: () => "다른 이벤트가 채널을 차지함",
  PictureRetry: () => "보류한 닫기를 순서대로 보냄",
  PictureConsume: () => "채널에서 그림 이벤트를 수신함",
  HoldCancel: () => "열린 안내만 닫음",
  KeyOverlap: () => "다른 출처의 누름 또는 뗌을 기록",
  WriteScene: (f, t) => (t.sc_shown.sets === "off" ? "창이 닫힌 화면을 게시" : "창이 열린 화면을 게시"),
  PublishSceneFlag: (f, t) => (t.sc_active ? "켜짐 표시를 켬" : "켜짐 표시를 끔"),
  SyncMode: (f, t) => (t.wh_hook ? "마우스 훅 설치" : "마우스 훅 해제"),
  WatchdogReinstall: (f, t) => (t.wh_hook ? "마우스 훅 설치" : "마우스 훅 해제"),
  WheelInput: (f, t) => (t.wh_last === "consumed" ? "휠을 굴림 [앱이 삼킴]" : "휠을 굴림"),
  CalToggle: (f, t) => (t.cal_active ? "보정을 시작" : "보정을 끝냄"),
  CalKeyDown: () => "Enter를 누름",
  CalKeyUp: () => "Enter를 놓음",
  CalKeyDownLost: () => "재진입 중 게임이 받은 Enter 누름을 복구",
  CalKeyUpLost: () => "재진입 중 Enter 해제를 기록",
  CalRecover: () => "놓친 뗌을 처리하고 누른 키의 소유자를 유지",
};

export const label = (action, from, to) => (labels[action] ? labels[action](from, to) : null);
