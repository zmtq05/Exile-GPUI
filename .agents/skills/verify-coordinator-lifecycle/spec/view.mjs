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
    starting: "Installing the game hook",
    fallback: "Game connected without the hook",
    reported: "Unexpected hook exit reported",
    taken: "Checking recent hook restarts",
    locked: "Reconnect blocked after three recent restarts",
};

export function state(v) {
    if (v.quit) return labels.closed;
    if (["starting", "fallback", "reported", "taken", "locked"].includes(v.health.phase)) {
        return labels[v.health.phase];
    }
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
    OpenSettings: "Settings opens",
    CloseSettings: "Settings closes",
    ChangeUnsettled: "pending or failed saves change",
    DisabledTick: "auto-close is disabled",
    OpenSlotSelection: "you open slot selection",
    CloseSlotSelection: "slot selection closes",
    RequestSettingsCalibration: "you start calibration from Settings",
    AdvanceCalibration: "calibration progresses",
    CompleteCalibrationTest: "detection test ends without opening the editor",
    EndHandoff: "Settings handoff ends",
    QueueOverlayOpen: "you request an overlay [game out of focus]",
    OpenOverlayNow: "you open an overlay [game in focus]",
    AutoCloseTick: "auto-close timer expires [game process absent and no blocker remains]",
    HookFind: "game window found",
    HookSignal: "input channel closed unexpectedly",
    HookTake: "poll takes the current hook report",
    HookDetach: "detach without charging a restart",
    HookTimer: "check process while detached",
    Done: "app stays closed",
};

export function step(action, from, to) {
    if (action === "HookInstall") {
        if (!to.attached) return "game exited during startup";
        return to.health.phase === "fallback" ? "install failed" : "hook installed";
    }
    if (action === "HookRecord") {
        return to.reconnect_blocked ? "block reconnect" : "remember exit and allow a new search";
    }
    if (action === "ConsumeOverlayOpen") {
        return to.overlay_slot === "open" ? "queued overlay opens" : "queued open fails and clears";
    }
    if (action === "CloseOrCancelOverlay") {
        return from.overlay_slot === "queued" ? "queued request is canceled" : "overlay closes";
    }
    return steps[action];
}
