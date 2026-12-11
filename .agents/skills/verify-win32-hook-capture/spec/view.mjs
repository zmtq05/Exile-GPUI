import { title, state, group, colors, label, cal, links, BUG_SWALLOW, BUG_MISS } from "./labels.mjs";
export { title, state, group, colors };

const calName = (v) => cal(v);
// Flow chart only: hides off-path steps to stay within 20 arrows.
export const step = (action, from, to) => {
  if (from.part === "cal") {
    const a = calName(from);
    const b = calName(to);
    // From a bug state only the release that clears it is drawn.
    if ((a === BUG_SWALLOW || a === BUG_MISS) && action !== "CalKeyUp") return null;
    // Re-presses and toggles that lead back into the pressing state add nothing new.
    if (b === "Enter 누르는 중" && a !== "보정 꺼짐" && a !== "보정 켜짐") return null;
    // Hidden steps are listed in SKILL.md.
    if (a === "놓친 Enter가 게임 소유로 남음" && b !== BUG_MISS) return null;
    if (a === "보정 켜짐" && action === "CalToggle") return null;
    if (a === "Enter 누르는 중" && action === "CalKeyUp" && to.cal_active) return null;
    if (action === "CalToggle" && a.startsWith("놓친 Enter가 보정 소유") && to.cal_active) return null;
  }
  if (from.part === "wheel" && links(from) === "닫는 중 휠을 삼킴" && (action === "SyncMode" || action === "WatchdogReinstall")) return null;
  return label(action, from, to);
};
