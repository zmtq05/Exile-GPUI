export const title = "Log reading, campaign timing, and map recording";

export const colors = {
  reader: "blue", map: "orange",
  campaign: "purple", replay: "tan", finding: "pink",
};

export function group(v) {
  if (v.lane === "start") return "map";
  if (v.lane === "blocks") return "reader";
  if (v.lane === "reader" && v.reader.gen === 1) return "reader";
  if (v.lane === "replay" || v.lane === "inbox") return "replay";
  if (v.lane === "campaign" || v.lane === "core" || v.lane === "login") return "campaign";
  return "map";
}

export function state(v) {
  switch (v.lane) {
    case "start": return "Following the log";
    case "reader": return v.reader.gen === 1 ? "Log reader paused" : "Following the log";
    case "blocks":
      switch (v.reader.scan) {
        case "idle": return "초기 로그 읽기 대기";
        case "suffix": return "끝 블록 읽음";
        case "partial": return "앞 블록 일부 읽음";
        case "cancelled": return "블록 사이에 취소됨";
        case "short": return "요청한 길이 전에 파일 끝";
        case "failed": return "부분 읽기 뒤 오류";
        case "ready": return "이어 읽을 위치 확정";
        case "resumed": return v.reader.emitted ? "기존 꼬리 이어 읽음" : v.reader.rotated ? "새 파일로 교체" : "기존 파일 축소";
        case "rechecked": return v.reader.rotated ? "원래 파일 처음부터 읽기" : "같은 파일의 읽기 위치 유지";
        default: throw new Error(`Unknown block state: ${v.reader.scan}`);
      }
    case "core":
      return v.campaign.running ? "Campaign timer running" : "Campaign timer stopped";
    case "campaign":
      if (v.campaign.tickWithLogPaused) return "Campaign credited during log pause";
      if (v.campaign.logPaused) return "Campaign timing suspended";
      return v.campaign.running ? "Campaign timer running" : "Campaign timer stopped";
    case "login":
      if (v.login.over) return "캐릭터 확인 또는 종료";
      if (v.login.held) return "끝난 캠페인 기록 보류";
      return v.login.copy ? "접속 후 이름 대기" : "슬롯의 캐릭터 확인됨";
    case "fifo": return v.map.key ? "Map run open" : "수동 종료한 시드 확인";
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
    case "ReadSuffix": return "끝 블록부터 역순으로 읽기";
    case "ReadFragment": return "앞 블록의 첫 3바이트 수신";
    case "FinishBlocks": return "취소 확인 또는 남은 바이트 읽기";
    case "ResumeSuffix": return "로그 교체와 길이 확인";
    case "RevisitSource": return "처음 읽은 파일의 위치 다시 확인";
    case "ToggleReader": return to.reader.gen === 1 ? "pause log reading" : "resume log reading";
    case "CacheVisit": return to.map.key ? "지역을 새 판으로 연다" : "수동 종료한 지역을 건너뛴다";
    case "CacheFinish": return "수동 종료한 시드를 순서대로 보관한다";
    case "EndTracking": return "로그를 닫고 현재 판을 정산한다";
    case "Generate":
      if (!from.map.key && to.map.reopenedSeed) return null;
      return "read the generated area";
    case "EnterName": return "read the area name";
    case "DieInMap": return "die in the map";
    case "ConnectLogin": return "suspend map recording";
    case "LeaveMap": return "suspend map recording";
    case "PauseMap": return "suspend map recording";
    case "ResumeMap": return "resume log reading";
    case "FinishRequest":
    case "FinishMap": return "finish the current map";
    case "SampleMap": return "sample the map clock";
    case "StartCampaign": return "start or resume the timer";
    case "StopCampaign": return "stop the timer";
    case "CampaignArea": return "stop the timer";
    case "CampaignLogPause": return to.campaign.logPaused ? "pause log reading" : "resume log reading";
    case "CampaignForeground": return "credit foreground time";
    case "CoreElapse": return "credit time directly";
    case "TakeLoginCopy": return "접속 줄을 읽고 진행 사본을 뜬다";
    case "FinishRun": return "캠페인을 끝낸다";
    case "SettleByHand": return "직접 슬롯이나 진행을 고친다";
    case "ReadOwnName": return "이 슬롯의 캐릭터 이름을 읽는다";
    case "ReadOtherName": return "다른 슬롯의 캐릭터 이름을 읽고 바꾼다";
    case "QuitWithHeldRun": return "앱을 끝낸다";
    case "BeginInbox": return "대기 중인 명령 수 기록";
    case "PublishSwitch": return "게임 전환 요청 도착";
    case "InspectNext": return "로그를 처리하고 다른 명령은 보관";
    case "QueueInput": return "queue an input";
    case "ReplayCutoff": return "drain the departing attachment";
    default: return null;
  }
}
