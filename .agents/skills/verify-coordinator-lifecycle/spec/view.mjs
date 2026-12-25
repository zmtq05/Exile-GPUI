export const title = "Game connection, overlays, and auto-close";

const labels = {
    waiting: "Waiting for the first game",
    attached: "Game connected",
    queued: "Overlay waiting for game focus",
    open: "Overlay open",
    calibrating: "Calibrating from Settings",
    interrupted: "Game disconnected during Settings handoff",
    disconnected: "Waiting to reconnect or auto-close",
    closed: "App closed",
};

export function state(v) {
    if (v.quit) return labels.closed;
    if (v.cal_stage !== "idle") {
        return v.attached ? labels.calibrating : labels.interrupted;
    }
    if (v.attached) {
        if (v.overlay_slot === "queued") return labels.queued;
        if (v.overlay_slot === "open") return labels.open;
        return labels.attached;
    }
    return v.ever_attached ? labels.disconnected : labels.waiting;
}

export function group(v) {
    if (v.quit) return "Closed";
    if (v.cal_stage !== "idle") return "Settings handoff";
    return v.attached ? "Connected" : "Waiting";
}

export const colors = {
    Closed: "tan",
    "Settings handoff": "purple",
    Connected: "teal",
    Waiting: "orange",
};

const steps = {
    AttachGame: "app connects to the game",
    DetachWindow: "game connection is lost",
    DetachWindowProcessAlive: "game connection is lost",
    HookReconnectBlocked: "game connection is lost",
    GameSwitchRestartFailed: "app could not restart for the other game",
    GameProcessStarts: "game process starts",
    ProbeIntervalElapsed: "app can check the game process again",
    GameExits: "game connection is lost",
    OpenSettings: "Settings or a slot import blocks auto-close",
    CloseSettings: "Settings and slot imports no longer block auto-close",
    OpenSlotSelection: "you open slot selection",
    CloseSlotSelection: "slot selection closes",
    RequestSettingsCalibration: "you start calibration from Settings",
    AdvanceCalibration: "calibration progresses",
    CompleteCalibrationTest: "detection test ends without opening the editor",
    EndHandoff: "Settings handoff ends",
    QueueOverlayOpen: "you request an overlay [game out of focus]",
    ConsumeOverlayOpen: "game gains focus and the overlay opens",
    OpenOverlayNow: "you open an overlay [game in focus]",
    AutoCloseTick: "auto-close timer expires [game process absent and no Settings, slot selection or import blocks closing]",
    Done: "app stays closed",
};

export function step(action, from) {
    if (action === "CloseOrCancelOverlay") {
        return from.overlay_slot === "queued" ? "queued request is canceled" : "overlay closes";
    }
    return steps[action];
}
