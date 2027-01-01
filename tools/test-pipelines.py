import subprocess
import sys


if __name__ == "__main__":
    for suite in ("essences", "map-mods", "extract", "datapack"):
        print(f"Testing tools/{suite}", flush=True)
        result = subprocess.run([sys.executable, "-m", "unittest", "discover", "-s", f"tools/{suite}"])
        if result.returncode:
            sys.exit(result.returncode)
