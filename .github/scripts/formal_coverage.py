"""Validate TLA+ formal model coverage and warn on PR source drift."""

from pathlib import Path
import os
import subprocess
import sys


# Authoritative map from each formal verification skill under .agents/skills/
# to the Rust source files its TLA+ model covers. Keep paths repo-relative (POSIX).
COVERAGE: dict[str, tuple[str, ...]] = {
    "clipboard-transactions": (
        "crates/platform/src/clipboard/mod.rs",
        "crates/platform/src/clipboard/snapshot.rs",
        "crates/platform/src/clipboard/transaction.rs",
        "crates/platform/src/clipboard/win32.rs",
        "crates/platform/src/send.rs",
        "crates/app/src/paste.rs",
        "crates/app/src/app/slots.rs",
        "crates/app/src/ui/text_input.rs",
    ),
    "lab-and-notices": (
        "crates/app/src/app/lab_import.rs",
        "crates/app/src/app/coordinator/lab.rs",
        "crates/core/src/lab.rs",
        "crates/app/src/ui/lab.rs",
        "crates/app/src/ui/toast.rs",
        "crates/app/src/app/coordinator/menu/mod.rs",
        "crates/app/src/app/coordinator/menu/search.rs",
        "crates/app/src/app/pumps.rs",
        "crates/app/src/watch.rs",
        "crates/app/src/omni/search.rs",
        "crates/app/src/app/coordinator/attachment.rs",
        "crates/app/src/app/coordinator/settings_apply.rs",
        "crates/app/src/app/coordinator/tray.rs",
        "crates/app/src/session/guide.rs",
    ),
    "log-campaign-map": (
        "crates/platform/src/log_reader.rs",
        "crates/core/src/log/tail.rs",
        "crates/core/src/map_tracker.rs",
        "crates/core/src/timer.rs",
        "crates/app/src/session/campaign.rs",
        "crates/app/src/app/mod.rs",
        "crates/app/src/app/coordinator/attachment.rs",
        "crates/app/src/app/coordinator/menu/logs.rs",
        "crates/app/src/app/coordinator/settings_apply.rs",
        "crates/app/src/app/coordinator/tray.rs",
        "crates/app/src/app/coordinator/map_tracker.rs",
        "crates/app/src/app/pumps.rs",
        "crates/app/src/session/follow.rs",
        "crates/app/src/session/guide.rs",
        "crates/app/src/app/coordinator/lifecycle.rs",
        "crates/app/src/app/coordinator/mod.rs",
        "crates/core/src/log/parse.rs",
        "crates/app/src/session/mod.rs",
        "crates/app/src/session/edits.rs",
    ),
    "overlay-pipeline": (
        "crates/platform/src/window.rs",
        "crates/app/src/overlay.rs",
        "crates/app/src/app/coordinator/mod.rs",
        "crates/app/src/app/coordinator/panels.rs",
        "crates/app/src/app/coordinator/lifecycle.rs",
        "crates/app/src/app/coordinator/overlays.rs",
        "crates/app/src/app/coordinator/tray.rs",
        "crates/app/src/app/coordinator/qol.rs",
        "crates/app/src/app/windows.rs",
        "crates/app/src/tray.rs",
        "crates/app/src/ui/anoints.rs",
        "crates/app/src/ui/cheatsheets.rs",
        "crates/app/src/ui/map_tracker.rs",
        "crates/app/src/ui/notepad.rs",
        "crates/app/src/ui/toast.rs",
        "crates/app/src/ui/essence_table.rs",
        "crates/app/src/ui/gem_cut.rs",
        "crates/app/src/ui/gem_links.rs",
        "crates/app/src/ui/guide_hint.rs",
        "crates/app/src/ui/lab.rs",
        "crates/app/src/ui/rune_ninja.rs",
        "crates/app/src/ui/stash_ninja.rs",
    ),
    "slot-persistence": (
        "crates/app/src/slots.rs",
        "crates/app/src/session/mod.rs",
        "crates/app/src/session/edits.rs",
        "crates/app/src/app/startup.rs",
        "crates/app/src/app/mod.rs",
        "crates/app/src/save_queue.rs",
        "crates/app/src/app/coordinator/map_tracker.rs",
        "crates/core/src/map_tracker.rs",
        "crates/core/src/state/store.rs",
        "crates/app/src/app/coordinator/lifecycle.rs",
        "crates/app/src/session/follow.rs",
    ),
    "startup-datapack": (
        "crates/app/src/restart.rs",
        "crates/app/src/app/mod.rs",
        "crates/app/src/app/startup.rs",
        "crates/app/src/app/pack_startup.rs",
        "crates/app/src/pack_loader.rs",
        "crates/app/src/datapack_update.rs",
        "crates/core/src/datapack/install.rs",
        "crates/platform/src/process.rs",
        "crates/platform/src/instance.rs",
        "crates/app/src/app_update.rs",
        "crates/app/src/download.rs",
        "crates/core/src/app_release.rs",
        "crates/app/src/dirs.rs",
    ),
    "verify-coordinator-lifecycle": (
        "crates/app/src/app/coordinator/lifecycle.rs",
        "crates/app/src/app/coordinator/attachment.rs",
        "crates/app/src/app/pumps.rs",
        "crates/app/src/app/coordinator/calibration.rs",
        "crates/app/src/app/coordinator/menu/calibration.rs",
        "crates/app/src/app/coordinator/overlays.rs",
        "crates/app/src/app/coordinator/qol.rs",
        "crates/app/src/app/coordinator/map_tracker.rs",
        "crates/app/src/app/coordinator/tray.rs",
        "crates/app/src/app/coordinator/menu/overlay_inputs.rs",
        "crates/app/src/app/coordinator/menu/mod.rs",
        "crates/app/src/app/settings_door.rs",
        "crates/app/src/app/slots.rs",
        "crates/app/src/app/coordinator/hold_view.rs",
        "crates/app/src/app/coordinator/panels.rs",
        "crates/app/src/app/coordinator/settings_apply.rs",
    ),
    "verify-omni-menu-paste": (
        "crates/app/src/app/mod.rs",
        "crates/app/src/omni/press.rs",
        "crates/app/src/omni/mod.rs",
        "crates/app/src/omni/search.rs",
        "crates/app/src/app/coordinator/menu/omni_input.rs",
        "crates/app/src/app/coordinator/menu/search.rs",
        "crates/app/src/app/coordinator/menu/calibration.rs",
        "crates/app/src/app/coordinator/menu/effects.rs",
        "crates/app/src/app/coordinator/menu/commands.rs",
        "crates/app/src/app/coordinator/menu/mod.rs",
        "crates/app/src/app/coordinator/menu/overlay_inputs.rs",
        "crates/app/src/app/coordinator/attachment.rs",
        "crates/app/src/app/coordinator/panels.rs",
        "crates/app/src/app/coordinator/lifecycle.rs",
        "crates/app/src/app/windows.rs",
        "crates/app/src/app/pumps.rs",
        "crates/app/src/app/item_menu.rs",
        "crates/app/src/ui/map_info.rs",
        "crates/app/src/app/menu_widget.rs",
        "crates/platform/src/hook/controls.rs",
        "crates/platform/src/hook/keyboard.rs",
        "crates/platform/src/hook/mouse.rs",
        "crates/app/src/app/coordinator/calibration.rs",
        "crates/app/src/app/coordinator/hold_view.rs",
        "crates/app/src/app/coordinator/overlays.rs",
        "crates/core/src/input/scene.rs",
    ),
    "verify-settings-persistence": (
        "crates/app/src/ui/settings_window/persistence.rs",
        "crates/app/src/ui/settings_window/sections.rs",
        "crates/app/src/ui/settings_edit/datapack_row.rs",
        "crates/app/src/ui/settings_window/mod.rs",
        "crates/app/src/ui/settings_window/frame.rs",
        "crates/app/src/ui/settings_window/finder.rs",
        "crates/app/src/ui/settings_window/finder_routes.rs",
        "crates/app/src/ui/settings_window/font_list.rs",
        "crates/app/src/ui/settings_window/home.rs",
        "crates/app/src/ui/settings_window/window_overrides.rs",
        "crates/app/src/ui/settings_edit/apply.rs",
        "crates/app/src/ui/settings_edit/focus.rs",
        "crates/app/src/ui/settings_edit/state.rs",
        "crates/app/src/ui/settings_edit/rows.rs",
        "crates/app/src/ui/settings_edit/chat_macro_rows.rs",
        "crates/app/src/ui/settings_edit/search/mod.rs",
        "crates/app/src/ui/settings_edit/search/actions.rs",
        "crates/app/src/ui/settings_edit/search/render.rs",
        "crates/app/src/app/settings_door.rs",
        "crates/app/src/app/coordinator/lifecycle.rs",
        "crates/app/src/app/coordinator/attachment.rs",
        "crates/app/src/app/coordinator/menu/commands.rs",
        "crates/app/src/ui/pending_settings.rs",
        "crates/core/src/settings/draft.rs",
        "crates/app/src/ui/settings_window/map_notes.rs",
        "crates/app/src/ui/settings_window/messages.rs",
        "crates/app/src/ui/settings_window/page_hold.rs",
        "crates/app/src/ui/widgets/hold_confirm.rs",
        "crates/app/src/ui/settings_window/qol.rs",
        "crates/app/src/ui/settings_window/timer_list.rs",
        "crates/app/src/ui/character_settings.rs",
        "crates/app/src/app/coordinator/tray.rs",
        "crates/app/src/app/coordinator/panels.rs",
    ),
    "verify-win32-hook-capture": (
        "crates/platform/src/hook/controls.rs",
        "crates/platform/src/hook/thread.rs",
        "crates/platform/src/hook/mouse.rs",
        "crates/platform/src/hook/mode.rs",
        "crates/platform/src/hook/foreground.rs",
        "crates/platform/src/hook/keyboard.rs",
        "crates/platform/src/hook/state.rs",
        "crates/platform/src/hook/dispatch.rs",
        "crates/platform/src/hook/wheel.rs",
        "crates/platform/src/capture/wgc.rs",
        "crates/app/src/app/coordinator/panels.rs",
        "crates/app/src/ui/gem_links.rs",
        "crates/core/src/input/machine.rs",
        "crates/core/src/input/scene.rs",
        "crates/app/src/app/coordinator/menu/omni_input.rs",
        "crates/app/src/ui/map_info.rs",
        "crates/app/src/app/coordinator/menu/mod.rs",
    ),
    "wheel-paste-acquire": (
        "crates/core/src/search_strings.rs",
        "crates/core/src/input/scene.rs",
        "crates/core/src/acquire.rs",
        "crates/app/src/paste.rs",
        "crates/app/src/omni/paste.rs",
        "crates/app/src/omni/mod.rs",
        "crates/app/src/app/pumps.rs",
        "crates/app/src/app/coordinator/menu/search.rs",
        "crates/app/src/app/coordinator/menu/omni_input.rs",
        "crates/app/src/app/coordinator/menu/overlay_inputs.rs",
        "crates/app/src/app/coordinator/panels.rs",
        "crates/app/src/ui/acquire_popup.rs",
        "crates/app/src/session/edits.rs",
        "crates/platform/src/hook/mode.rs",
        "crates/platform/src/hook/thread.rs",
        "crates/platform/src/hook/keyboard.rs",
        "crates/platform/src/hook/dispatch.rs",
        "crates/app/src/app/coordinator/menu/effects.rs",
        "crates/app/src/app/coordinator/menu/mod.rs",
        "crates/app/src/app/coordinator/overlays.rs",
        "crates/app/src/session/guide.rs",
        "crates/app/src/app/windows.rs",
        "crates/app/src/app/coordinator/mod.rs",
        "crates/app/src/app/mod.rs",
    ),
}


def discover_formal_skills(repo_root: Path) -> set[str]:
    skills_dir = repo_root / ".agents" / "skills"
    if not skills_dir.is_dir():
        return set()
    return {
        tla.parent.parent.name
        for tla in skills_dir.glob("*/spec/*.tla")
    }


def validate(repo_root: Path, coverage: dict[str, tuple[str, ...]] = COVERAGE) -> list[str]:
    errors: list[str] = []
    discovered = discover_formal_skills(repo_root)
    registered = set(coverage.keys())

    for missing in sorted(discovered - registered):
        errors.append(
            f"formal skill '{missing}' has a TLA+ spec under .agents/skills/{missing}/spec/ "
            "but is missing from COVERAGE in .github/scripts/formal_coverage.py"
        )
    for stale in sorted(registered - discovered):
        errors.append(
            f"COVERAGE lists '{stale}' but no .agents/skills/{stale}/spec/*.tla exists"
        )

    for skill, files in sorted(coverage.items()):
        if not files:
            errors.append(f"COVERAGE['{skill}'] must list at least one covered source file")
        seen: set[str] = set()
        for rel in files:
            if rel in seen:
                errors.append(f"COVERAGE['{skill}'] lists duplicate path '{rel}'")
            seen.add(rel)
            if not (repo_root / rel).is_file():
                errors.append(f"COVERAGE['{skill}'] references missing file '{rel}'")
    return errors


def find_drift(
    changed_paths: list[str],
    coverage: dict[str, tuple[str, ...]] = COVERAGE,
) -> list[tuple[str, list[str]]]:
    changed_set = set(changed_paths)
    drifted: list[tuple[str, list[str]]] = []
    for skill, covered in sorted(coverage.items()):
        touched = sorted(path for path in covered if path in changed_set)
        if not touched:
            continue
        root = f".agents/skills/{skill}"
        spec_dir = f"{root}/spec"
        if f"{root}/SKILL.md" in changed_set or any(
            path.endswith((".tla", ".cfg")) and path.rpartition("/")[0] == spec_dir
            for path in changed_paths
        ):
            continue
        drifted.append((skill, touched))
    return drifted


def changed_files_from_git(repo_root: Path, base: str) -> list[str] | None:
    diff = subprocess.run(
        ["git", "diff", "--no-renames", "--name-status", "-z", base, "HEAD", "--"],
        cwd=repo_root,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    if diff.returncode != 0:
        return None
    fields = iter(diff.stdout.split(b"\0")[:-1])
    return [
        path.decode("utf-8", errors="replace")
        for status, path in zip(fields, fields, strict=True)
        if status != b"D" or not path.startswith(b".agents/skills/")
    ]


def write_drift_summary(summary_path: str, drifted: list[tuple[str, list[str]]]) -> None:
    lines = [
        "### Formal model drift notice",
        "",
        "Covered Rust files changed without updating the matching skill's "
        "`SKILL.md`, `spec/*.tla`, or `spec/*.cfg`. "
        "Review with `/maintain-formal-verification-skill` if modeled transitions changed.",
        "",
        "| Formal skill | Changed covered files |",
        "| --- | --- |",
    ]
    for skill, files in drifted:
        formatted = ", ".join(f"`{path}`" for path in files)
        lines.append(f"| `{skill}` | {formatted} |")
    with open(summary_path, "a", encoding="utf-8") as summary:
        summary.write("\n".join(lines) + "\n")


def main(argv: list[str]) -> int:
    if argv != ["check"]:
        print("usage: formal_coverage.py check", file=sys.stderr)
        return 2

    repo_root = Path(__file__).resolve().parents[2]
    errors = validate(repo_root)
    if errors:
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        return 1

    if os.getenv("GITHUB_EVENT_NAME") == "pull_request" and (base := os.getenv("BASE_SHA")):
        changed = changed_files_from_git(repo_root, base)
        if changed is None:
            print(
                f"::warning title=Formal model drift check skipped::"
                f"git diff failed against base {base}; could not inspect changed files for model drift"
            )
            return 0
        drifted = find_drift(changed)
        if drifted:
            for skill, files in drifted:
                file_list = ", ".join(files)
                print(
                    f"::warning title=Formal model drift ({skill})::"
                    "Covered files changed without updating SKILL.md, spec/*.tla, or "
                    f"spec/*.cfg under .agents/skills/{skill}/: {file_list}"
                )
            if summary_path := os.getenv("GITHUB_STEP_SUMMARY"):
                write_drift_summary(summary_path, drifted)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
