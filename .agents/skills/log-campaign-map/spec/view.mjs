export const title = "Log reading, campaign timing, and map recording";

export const colors = {
  reader: "blue", map: "orange",
  campaign: "purple", replay: "tan", finding: "pink",
};

export function group(v) {
  if (v.lane === "start") return "map";
  if (v.lane === "reader" && v.reader.gen === 1) return "reader";
  if (v.lane === "replay" || v.lane === "inbox") return "replay";
  if (v.lane === "campaign" || v.lane === "core") return "campaign";
  return "map";
}

export function state(v) {
  switch (v.lane) {
    case "start": return "Following the log";
    case "reader": return v.reader.gen === 1 ? "Log reader paused" : "Following the log";
    case "core":
      if (v.campaign.coreInactiveElapsed) return "Inactive timer credited";
      return v.campaign.running ? "Campaign timer running" : "Campaign timer stopped";
    case "campaign":
      if (v.campaign.tickWithLogPaused) return "Campaign credited during log pause";
      if (v.campaign.logPaused) return "Campaign timing suspended";
      return v.campaign.running ? "Campaign timer running" : "Campaign timer stopped";
    case "inbox": return v.replay.left ? "대기 중인 로그 확인" : "기존 명령 순서 유지";
    case "replay":
      if (v.replay.phase === "drained" &&
          (v.replay.input === "late" || v.replay.input === "late foreground")) {
        return v.replay.campaignSampled ? "Campaign sampled past cutoff" : "Late campaign sample skipped";
      }
      return "Attachment closing";
    default:
      if (v.map.reopenedSeed) return "Finished seeded instance reopened";
      if (v.map.reopenedUnseeded) return "Finished seedless instance reopened";
      if (v.map.nameFrom && v.map.nameFrom !== v.map.run) return "Earlier name applied to current map";
      if (v.map.key) return "Map run open";
      return "Following the log";
  }
}

export function step(action, from, to) {
  switch (action) {
    case "Choose": return "follow this part of tracking";
    case "ToggleReader": return to.reader.gen === 1 ? "pause log reading" : "resume log reading";
    case "Generate":
      if (!from.map.key && to.map.reopenedSeed) return null;
      return "read the generated area";
    case "EnterName": return "read the area name";
    case "LeaveMap": return "suspend map recording";
    case "PauseMap": return "suspend map recording";
    case "ResumeMap": return "resume log reading";
    case "FinishMap": return "finish the current map";
    case "StartCampaign": return "start or resume the timer";
    case "StopCampaign": return "stop the timer";
    case "CampaignArea": return "stop the timer";
    case "CampaignLogPause": return to.campaign.logPaused ? "pause log reading" : "resume log reading";
    case "CampaignForeground": return "credit foreground time";
    case "CoreElapse": return "credit time directly";
    case "BeginInbox": return "대기 중인 명령 수 기록";
    case "PublishSwitch": return "게임 전환 요청 도착";
    case "InspectNext": return "로그를 처리하고 다른 명령은 보관";
    case "QueueInput": return "queue an input";
    case "ReplayCutoff": return "drain the departing attachment";
    default: return null;
  }
}
