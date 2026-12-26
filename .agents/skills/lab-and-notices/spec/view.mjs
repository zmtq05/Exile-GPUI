export const title = "Lab layouts, notices, and template reloads";

export const colors = {
  lab: "teal",
  copy: "blue",
  template: "purple",
  error: "pink",
};

export const group = ({ lab, copy, tpl }) => {
  if (copy.work === "lost") return "error";
  if (lab.run) return "lab";
  if (tpl.run) return "template";
  return "copy";
};

export const state = ({ lab, copy, tpl }) => {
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
    if (["browser", "away", "return result"].includes(lab.phase)) return "PoELab open";
    return "No layout";
  }
  if (copy.work === "lost") return "Guide-copy choice stuck";
  if (copy.awaiting) return "Waiting for guide-copy result";
  if (copy.visible) return "Guide-copy choice offered";
  return copy.stale ? "Checking guide files" : "Guide-copy choice resolved";
};

export const step = (action, from, to) => {
  switch (action) {
    case "OpenBrowser": return "Open PoELab";
    case "ReadImage": return "Copy a new layout image";
    case "ApplyImport":
      return to.lab.assets === "image" ? "Accept the imported layout" : "Apply the copied compass";
    case "CancelImport": return "Cancel import and clear the view";
    case "ApplyReturn": return "Return to the game without an image";
    case "FinishWatch": return "Reach the import time limit";
    case "Reload":
      return to.lab.assets !== "pair" ? null : "Read the last published files";
    case "ResetLocation": return "Resume the log and forget the room";
    case "RefreshSnapshot":
      return to.lab.uiCurrent ? "Show the matched room on the layout" : "Show the layout without a room";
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
