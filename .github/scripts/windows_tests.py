"""Group Windows tests by the libraries each runner already builds."""

import json
import subprocess
import sys


def test_groups(packages):
    groups = {"checks": ["--bins"], "unit": ["--lib"], "app": []}
    owners = {}
    # --workspace --test NAME builds every target with that name. Assign it once,
    # even if Cargo lists packages in different orders on different runners.
    for package in sorted(packages, key=lambda p: p["name"]):
        suite = {
            "datapack-build": "checks",
            "exile-app": "app",
            "exile-core": "checks",
        }.get(package["name"], "unit")
        for target in package["targets"]:
            if "test" in target["kind"]:
                owners.setdefault(target["name"], suite)
    for name, suite in sorted(owners.items()):
        groups[suite].extend(["--test", name])
    if "ui" not in owners or not groups["app"]:
        raise ValueError("Missing UI test target or empty app test group")
    return groups


def main(suite):
    metadata = subprocess.check_output(["cargo", "metadata", "--no-deps", "--format-version", "1"])
    flags = test_groups(json.loads(metadata)["packages"])[suite]
    command = ["cargo", "test", "--workspace", *flags]
    print(" ".join(command), flush=True)
    return subprocess.run(command).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
