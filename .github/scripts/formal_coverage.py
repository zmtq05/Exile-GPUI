"""Validate TLA+ formal model coverage and warn on PR source drift."""

from pathlib import Path
import os
import subprocess
import sys
import tomllib


with Path(__file__).with_suffix(".toml").open("rb") as source:
    sections = tomllib.load(source)
    CONFIGS = {skill: tuple(section.get("configs", ())) for skill, section in sections.items()}
    COVERAGE: dict[str, tuple[str, ...]] = {
        skill: tuple(
            f"crates/{crate}/src/{path}.rs"
            for crate, paths in section.items()
            if crate != "configs"
            for path in paths
        )
        for skill, section in sections.items()
    }


def discover_formal_skills(repo_root: Path) -> set[str]:
    skills_dir = repo_root / ".agents" / "skills"
    if not skills_dir.is_dir():
        return set()
    return {
        path.parent.parent.name
        for pattern in ("*/spec/*.tla", "*/spec/*.cfg")
        for path in skills_dir.glob(pattern)
    }


def validate(
    repo_root: Path,
    coverage: dict[str, tuple[str, ...]] = COVERAGE,
    configs: dict[str, tuple[str, ...]] = CONFIGS,
) -> list[str]:
    errors: list[str] = []
    discovered = discover_formal_skills(repo_root)
    registered = set(coverage.keys())

    for missing in sorted(discovered - registered):
        errors.append(
            f"formal skill '{missing}' has a TLA+ spec under .agents/skills/{missing}/spec/ "
            "but is missing from .github/scripts/formal_coverage.toml"
        )
    for skill, files in sorted(coverage.items()):
        root = repo_root / ".agents" / "skills" / skill
        if not (root / "SKILL.md").is_file():
            errors.append(f"{skill}: missing SKILL.md")
        spec = root / "spec"
        models = [path for path in spec.glob("*.tla") if path.is_file()]
        actual = {path.name for path in spec.glob("*.cfg") if path.is_file()}
        expected = set(configs.get(skill, ()))
        if len(models) != 1:
            errors.append(f"{skill}: expected one spec/*.tla, found {len(models)}")
        elif models[0].with_suffix(".cfg").name not in actual:
            errors.append(f"{skill}: missing primary config {models[0].stem}.cfg")
        if not expected:
            errors.append(f"{skill}: list at least one .cfg in formal_coverage.toml")
        elif len(expected) != len(configs[skill]):
            errors.append(f"{skill}: duplicate config in formal_coverage.toml")
        for name in sorted(expected - actual):
            errors.append(f"{skill}: missing spec/{name}")
        for name in sorted(actual - expected):
            errors.append(f"{skill}: spec/{name} is missing from formal_coverage.toml")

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
