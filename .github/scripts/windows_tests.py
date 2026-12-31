import json
import subprocess
import sys

INTEGRATION_SUITES = {
    "datapack-build": "checks",
    "exile-core": "checks",
    "exile-app": "app",
}


def test_groups(packages):
    groups = {"checks": ["--bins"], "unit": ["--lib"], "app": []}
    suite_by_test = {}
    # --workspace --test NAME selects matching targets across all workspace members.
    for package in sorted(packages, key=lambda p: p["name"]):
        suite = INTEGRATION_SUITES.get(package["name"], "unit")
        for target in package["targets"]:
            if "test" in target["kind"]:
                suite_by_test.setdefault(target["name"], suite)
    for name, suite in sorted(suite_by_test.items()):
        groups[suite].extend(["--test", name])
    if "ui" not in suite_by_test or not groups["app"]:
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
