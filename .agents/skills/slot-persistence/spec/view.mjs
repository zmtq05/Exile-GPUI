export const title = "Slot saves and shutdown";

export const colors = {
  Slot: "blue",
  CSV: "teal",
  Shutdown: "purple",
  Crash: "orange",
};

export function group(v) {
  if (v.scenario === "Load") return "Slot";
  if (v.scenario === "Swap") return "CSV";
  if (v.phase === "Crashed") return "Crash";
  if (v.phase !== "Live") return "Shutdown";
  return v.scenario === "Csv" ? "CSV" : "Slot";
}

export function state(v) {
  if (v.scenario === "Swap") {
    if (v.phase === "Returned") {
      return { saved: "저장 완료", stale: "원본 불일치", error: "교체 오류" }[v.csv.outcome];
    }
    return {
      Fixture: "원본과 백업 준비",
      Ready: "비교 대기",
      Compared: "예상 원본 확인",
      Moved: "백업으로 이동",
      Verified: "옮긴 파일 확인",
      Interrupted: "게시 직전 중단",
    }[v.phase];
  }
  if (v.scenario === "Load") {
    if (v.phase === "Reading") return "슬롯 읽기";
    if (v.phase === "Replaced") return "외부에서 바꾼 슬롯";
    if (v.phase === "Retry") return "직렬화 실패 후 재시도";
    if (v.phase === "Checked") return v.slot.file.called ? "변경한 슬롯 저장" : "기존 파일 보존";
    return v.slot.file.writable ? "쓰기 가능" : "읽기 전용";
  }
  if (v.phase === "Crashed") return "App closed abruptly";
  const { slot, queue, csv } = v;
  const covers = (op) =>
    op.kind === "Write" && op.value === slot.value && op.epoch === slot.epoch;
  const completion = Object.values(queue.acks).some(
    ({ op }) => covers(op) && op.gen === queue.latest.gen
  );
  if (
    slot.value && !slot.dirty &&
    (queue.disk !== slot.value || queue.diskEpoch !== slot.epoch) &&
    ![queue.pending, queue.running].some(covers) && !completion
  ) return "Save failed and the slot is clean";
  if (v.phase === "Joined") return "Save worker joined";
  if (v.phase === "Stopping") return "Finishing queued saves";
  if (v.scenario === "Csv") {
    if (csv.work === "Interrupted") return "교체 도중 중단된 파일";
    if (csv.work === "Recovered") return "백업 복원 결과 확인";
    if (csv.work === "Editing") return csv.external ? "외부 행 추가 후 메모 확인" : "메모 대상 확인";
    if (Object.keys(csv.edits).length) {
      return csv.work === "Parked" ? "남은 메모 재시도 대기" : "메모 수정 대기";
    }
    return csv.work === "Parked" ? "CSV bytes left to write" : "Recording CSV rows";
  }
  if (slot.retry === "Waiting") return "Slot changes await a scheduled retry";
  if (slot.dirty && slot.retry !== "InFlight") return "Slot changes await a snapshot";
  if (queue.acks[1] && !queue.acks[1].ok && queue.acks[1].op.kind === "Write") {
    return "Save failed and the result awaits delivery";
  }
  if (queue.pending.kind === "Write" || queue.running.kind === "Write") {
    return "Slot snapshot awaits disk";
  }
  return "Slot ready";
}

const labels = {
  ReadSlotFile: "슬롯 파일의 형식과 쓰기 가능 여부를 확인한다",
  ReplaceSlotFile: "외부에서 더 새 형식으로 바꾼다",
  UpdateSlotFile: "갱신 전에 다시 읽는다",
  Edit: "you change the slot",
  ReserveImport: "you start an import",
  FinishImport: "the import completes",
  DropImport: "가져오기를 취소하거나 거부한다",
  StageSwap: "원본과 백업을 준비한다",
  CompareSource: "필요하면 복원한 뒤 원본을 비교한다",
  Displace: "원본을 백업으로 옮긴다",
  VerifyDisplaced: "옮긴 바이트를 다시 확인한다",
  InstallSwap: "대상이 비어 있어야 게시한다",
  RetrySwap: "다시 읽어 교체를 시도한다",
  ExternalDuplicate: "같은 판의 행이 추가된다",
  StageBackup: "중단 시점의 파일을 준비한다",
  RecoverDisplaced: "기존 파일을 보존하며 백업을 복원한다",
  CreateIfAbsent: "경로가 비었을 때만 파일을 만든다",
  RetireSlot: "you delete the slot",
  SnapshotSlots: "the app queues slot changes",
  RetryDue: "the retry deadline passes and the app queues slot changes",
  TakeOperation: "the worker takes the save",
  DeliverSaveDone: "the app handles the result",
  QueueCsv: "the app queues CSV rows",
  QueueCsvNotes: "메모 두 건을 수정한다",
  ReadCsvNotes: "대상 행을 확인한다",
  ExternalAppend: "다른 프로그램이 기록을 추가한다",
  FirstCsvAttempt: "the CSV write leaves bytes behind",
  ObserveCsvFile: "the CSV file changes or cannot be read",
  AddCsvRow: "another row queues a retry",
  RetryCsvAttempt: "the worker attempts the CSV batch again",
  BeginQuit: "you quit and the app queues final saves",
  RetryOnShutdown: "shutdown retries failed work",
  JoinWorker: "the worker exits and the app joins it",
  Crash: "the app stops abruptly",
  Terminal: "the app stays closed",
};

export function step(action, from, to) {
  const name = action.replace(/^Flow/, "");
  if (name === "BeginQuit" && state(from) === "Save failed and the result awaits delivery") {
    return null;
  }
  if (name === "PublishCsvNotes") {
    return to.csv.work === "Done" ? "메모 저장 완료" : "원본 변경 또는 저장 실패";
  }
  if (name === "FinishOperation") {
    const result = Object.values(to.queue.acks).at(-1);
    if (result.op.kind === "Remove") {
      return result.ok ? "the worker removes the old file" : "the file removal fails";
    }
    return result.ok ? "the snapshot reaches disk" : "the disk write fails";
  }
  return labels[name];
}
