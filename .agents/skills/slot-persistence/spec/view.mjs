export const title = "Slot saves and shutdown";

export const colors = {
  Slot: "blue",
  CSV: "teal",
  Shutdown: "purple",
  Crash: "orange",
};

export function group(v) {
  if (v.phase === "Crashed") return "Crash";
  if (v.phase !== "Live") return "Shutdown";
  return v.scenario === "Csv" ? "CSV" : "Slot";
}

export function state(v) {
  if (v.phase === "Crashed") return "App closed abruptly";
  const { slot, queue, csv } = v;
  const covers = (op) =>
    op.kind === "Write" && op.value === slot.value && op.epoch === slot.epoch;
  const completion = Object.values(queue.acks).some(
    ({ op }) => covers(op) && op.gen === queue.latest.gen
  );
  if (
    slot.value && !slot.dirty &&
    queue.failed.kind === "Write" &&
    queue.failed.epoch === slot.epoch &&
    (queue.disk !== slot.value || queue.diskEpoch !== slot.epoch) &&
    ![queue.pending, queue.running].some(covers) && !completion
  ) return "Save failed and the slot is clean";
  if (v.phase === "Joined") return "Save worker joined";
  if (v.phase === "Stopping") return "Finishing queued saves";
  if (v.scenario === "Csv") {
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
  Edit: "you change the slot",
  ReserveImport: "you start an import",
  FinishImport: "the import completes",
  RetireSlot: "you delete the slot",
  SnapshotSlots: "the app queues slot changes",
  RetryDue: "the retry deadline passes and the app queues slot changes",
  TakeOperation: "the worker takes the save",
  DeliverSaveDone: "the app handles the result",
  QueueCsv: "the app queues CSV rows",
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
  if (name === "FinishOperation") {
    const result = Object.values(to.queue.acks).at(-1);
    if (result.op.kind === "Remove") {
      return result.ok ? "the worker removes the old file" : "the file removal fails";
    }
    return result.ok ? "the snapshot reaches disk" : "the disk write fails";
  }
  return labels[name];
}
