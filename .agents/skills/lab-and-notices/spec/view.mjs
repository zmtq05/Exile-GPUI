export const title = "Lab layouts, notices, and template reloads";

export const colors = {
  lab: "teal",
  alarm: "orange",
  copy: "blue",
  template: "purple",
  error: "pink",
};

export const group = ({ lab, alarm, copy, tpl }) => {
  if (alarm.disk !== alarm.memory || copy.work === "lost") return "error";
  if (lab.run) return "lab";
  if (tpl.run) return "template";
  return alarm.run ? "alarm" : "copy";
};

export const state = ({ lab, alarm, copy, tpl }) => {
  if (tpl.run) {
    if (tpl.readArrived) return "Template reload received";
    if (["search sent", "templates read"].includes(tpl.stage)) return "Search list reload sent";
    return "Watching search file";
  }
  if (lab.run) {
    if (!lab.loaded) return "Waiting to reload layout";
    if (lab.uiCurrent) return "Room marked on layout";
    if (lab.assets === "pair") return "Layout and compass available";
    if (lab.assets === "image") return "Layout available";
    if (["image staged", "image locked", "image result"].includes(lab.phase)) {
      return "Importing layout";
    }
    if (["browser", "away"].includes(lab.phase)) return "PoELab open";
    return "No layout";
  }
  if (alarm.run) {
    if (alarm.disk !== alarm.memory) return "Alarm change was not saved";
    if (alarm.pending) return "Alarm notice held in background";
    return alarm.memory ? "Alarm running" : "No active alarm";
  }
  if (copy.work === "lost") return "Guide-copy choice stuck";
  if (copy.awaiting) return "Waiting for guide-copy result";
  if (copy.visible) return "Guide-copy choice offered";
  return copy.stale ? "Checking guide files" : "Guide-copy choice resolved";
};

export const step = (action, from, to) => {
  if (to.alarm.disk !== to.alarm.memory) {
    return from.alarm.phase === "idle" ? "Alarm change fails to save" : null;
  }

  switch (action) {
    case "OpenBrowser": return "Open PoELab";
    case "ReadImage": return "Copy a new layout image";
    case "ApplyImport":
      return to.lab.assets === "image" ? "Accept the imported layout" : "Apply the copied compass";
    case "CancelImport": return "Cancel import and clear the view";
    case "Reload":
      return to.lab.assets !== "pair" ? null : "Read the last published files";
    case "RefreshSnapshot": return "Show the matched room on the layout";
    case "SetAlarm": return "Set and save an alarm";
    case "CancelAlarm": return "Cancel and save the alarm";
    case "ExpireAlarm":
      if (from.alarm.disk !== from.alarm.memory && to.alarm.pending) return null;
      return to.alarm.pending ? "Alarm expires [game in background]" : "Alarm expires in game";
    case "ReturnToGame": return "Return to see the queued alarm";
    case "RecheckFiles": return "Find an older guide copy";
    case "ChooseCopy": return "Choose Keep or Restore";
    case "CompleteCopy":
      return to.copy.stale ? "File result leaves the copy outdated" : "File result resolves the copy";
    case "PublishSearchReload": return "Publish search list after files settle";
    case "ReceiveWatchTemplates": return "Receive the matching template read";
    case "LoseCopyResult": return "The file result never arrives";
    case "LoseCopyWork": return "File worker cannot accept the choice";
    default: return null;
  }
};
