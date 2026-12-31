#!/usr/bin/env python3
"""리눅스에서 Windows 빌드를 Wine으로 시험한다. 사용법은 docs/testing/manual.md의 `리눅스에서 Windows 테스트`.

  tools/wine-tests.py setup                  한 번만. 루트 권한과 네트워크가 필요하다
  tools/wine-tests.py rust [이름…]           cargo test --workspace와 같은 테스트
  tools/wine-tests.py manual [이름…]         CI에서 돌지 않는 #[ignore] 시험
  tools/wine-tests.py scripts                CI docs 작업의 PowerShell 검사
  tools/wine-tests.py all                    clippy와 위 세 가지

Wine에서 실패하는 것이 확인된 테스트는 tools/wine/gaps.toml에 이유와 함께 있다. 그 밖의 실패만 오류다.
"""

import argparse
import fcntl
import json
import os
import pwd
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
HERE = REPO / "tools/wine"
HOME = Path(os.environ.get("EXILE_WINE_HOME", "/var/cache/exile-wine"))
ROOT = HOME / "root"
DRIVE_Z = ROOT / "disk"
PREFIX = HOME / "wine"
PWSH = "/pwsh"
CHROOT = ["chroot", "--userspec=tester:tester", str(ROOT)]
STAMP = HOME / "ready"
TARGET = "x86_64-pc-windows-gnu"
EXE_BELOW_UPDATE_ZIP_LIMIT = {"CARGO_PROFILE_DEV_DEBUG": "0"}
# Wine 9·10은 Per-Monitor V2 DPI나 WinRT 오류 함수가 없어 캡처 테스트에서 프로세스가 멈춘다.
SUITE = "tenacious"
MIRROR = "http://archive.ubuntu.com/ubuntu"
NATIVE_SCRIPT = "tools/tests/publish-datapack.ps1"
SCRIPTS = [
    ["tools/tests/check-docs.ps1"],
    ["tools/tests/demo-reset.ps1"],
    ["tools/tests/owner-checks.ps1"],
    ["tools/tests/owner-game.ps1"],
    ["tools/owner-checks.ps1", "-SmokeTest"],
]
# Wine의 글꼴 조회는 여러 스레드가 함께 부르면 가끔 프로세스가 죽는다.
ONE_AT_A_TIME = "platform/lib::fonts::tests::"
SCREEN = ["-screen", "0", "1920x1080x24", "-nolisten", "tcp"]


def run(*args, **kwargs):
    print("+", *args, file=sys.stderr, flush=True)
    return subprocess.run([str(a) for a in args], check=True, **kwargs)


def as_caller(env):
    """sudo로 실행했으면 저장소의 코드를 루트가 아닌 원래 사용자로 돌린다."""
    if "SUDO_UID" not in env:
        return {"env": env}
    user = pwd.getpwuid(int(env["SUDO_UID"]))
    own = {"HOME": user.pw_dir, "USER": user.pw_name, "PATH": f"{user.pw_dir}/.cargo/bin:{env['PATH']}"}
    return {"env": env | own, "user": user.pw_uid, "group": user.pw_gid, "extra_groups": []}


def stamp():
    files = [Path(__file__), *sorted((HERE / "pwsh").glob("*.*")), HERE / "test-font.py"]
    return "".join(f.read_text(encoding="utf-8") for f in files)


def setup():
    apt = ["apt-get", "install", "-y", "--no-install-recommends"]
    env = {k: v for k, v in os.environ.items() if k not in ("TMPDIR", "TMP", "TEMP")}
    env |= {"DEBIAN_FRONTEND": "noninteractive", "LC_ALL": "C.UTF-8", "DOTNET_CLI_TELEMETRY_OPTOUT": "1"}
    run("apt-get", "update", env=env)
    run(*apt, "debootstrap", "gcc-mingw-w64-x86-64", "dotnet-sdk-10.0", "python3-fonttools", env=env)
    run("rustup", "target", "add", TARGET, cwd=REPO, **as_caller(dict(os.environ)))

    STAMP.unlink(missing_ok=True)
    if str(HOME) in Path("/proc/self/mounts").read_text(encoding="utf-8"):
        sys.exit(f"{HOME} 아래에 마운트가 있어 지우면 다른 폴더까지 지울 수 있습니다. 먼저 해제하세요")
    for old in (ROOT, PREFIX):
        shutil.rmtree(old, ignore_errors=True)
    # 새 배포판 이름의 debootstrap 스크립트는 모두 gutsy를 가리킨다.
    run("debootstrap", "--variant=minbase", "--components=main,universe", SUITE, ROOT, MIRROR, "gutsy", env=env)
    run("chroot", ROOT, *apt, "wine", "wine64", "xvfb", "fonts-liberation", env=env)

    run("chroot", ROOT, "useradd", "tester")
    (ROOT / "wine").mkdir()
    run("chroot", ROOT, "chown", "tester:tester", "/wine")
    fonts = ROOT / "usr/share/fonts/exile"
    fonts.mkdir(parents=True)
    pwsh = Path(f"{DRIVE_Z}{PWSH}")
    with tempfile.TemporaryDirectory() as build:
        caller = as_caller(env)
        os.chown(build, caller.get("user", -1), caller.get("group", -1))
        font, published = f"{build}/malgun.otf", f"{build}/pwsh"
        run("/usr/bin/python3", "-I", HERE / "test-font.py",
            REPO / "crates/app/assets/fonts/Pretendard-Regular.otf", font, **caller)
        run("dotnet", "publish", HERE / "pwsh", "-o", published, "--artifacts-path", f"{build}/dotnet", **caller)
        shutil.copy(font, fonts)
        shutil.copytree(published, pwsh)
    run("dotnet", "tool", "update", "--tool-path", HOME / "tools", "PowerShell", "--version", "7.6.11", env=env)
    shutil.copytree(pwsh / "runtimes/win/lib/net10.0/Modules", pwsh / "Modules")

    rerun_in_mount_namespace("prepare")
    STAMP.write_text(stamp(), encoding="utf-8")


def rerun_in_mount_namespace(*args):
    return run("unshare", "--mount", "--propagation", "private", sys.executable, __file__, "--inside", *args)


def mount():
    for name in ("proc", "sys", "dev"):
        subprocess.run(["mount", "--rbind", f"/{name}", ROOT / name], check=True)
    subprocess.run(["mount", "-t", "tmpfs", "tmpfs", ROOT / "tmp"], check=True)


def copy_working_tree(built):
    copy = DRIVE_Z / str(REPO).lstrip("/")
    shutil.rmtree(copy, ignore_errors=True)
    copy.mkdir(parents=True)
    files = subprocess.run(["git", "ls-files", "-zco", "--exclude-standard", "--deduplicate"],
                           cwd=REPO, check=True, stdout=subprocess.PIPE).stdout.split(b"\0")
    files = b"\0".join(f for f in files if os.path.lexists(os.path.join(os.fsencode(REPO), f)) and f)
    pack = subprocess.run(["tar", "--null", "-T", "-", "-c"], cwd=REPO, input=files, check=True, stdout=subprocess.PIPE)
    subprocess.run(["tar", "-x"], cwd=copy, input=pack.stdout, check=True)
    target = copy / "target" / TARGET
    (target / "tmp").mkdir(parents=True)
    subprocess.run(["chroot", ROOT, "chown", "-R", "tester:tester", "/disk" + str(REPO)], check=True)
    if built:
        (target / "debug").mkdir()
        subprocess.run(["mount", "--bind", "-o", "ro", REPO / "target" / TARGET / "debug", target / "debug"], check=True)


def windows(path):
    return "Z:" + str(path).replace("/", "\\")


def fresh_prefix():
    # ext4는 지운 파일의 번호를 바로 다시 써서 로그 교체를 알아볼 수 없다. tmpfs는 NTFS처럼 새 번호를 준다.
    live = ROOT / "wine"
    subprocess.run(["mount", "-t", "tmpfs", "tmpfs", live], check=True)
    subprocess.run(["cp", "-a", f"{PREFIX}/.", live], check=True)


class Wine:
    def __init__(self, persistent=True):
        self.persistent = persistent
        self.env = {
            "HOME": "/wine",  # Wine이 사용자 폴더를 홈에 잇지 않게 한다
            "PATH": "/usr/sbin:/usr/bin:/sbin:/bin",
            "LC_ALL": "C.UTF-8",  # Wine은 이 로캘로 표현되지 않는 파일 이름을 열지 못한다
            "WINEPREFIX": "/wine",
            "WINEDEBUG": os.environ.get("WINEDEBUG", "-all"),
            "WINEDLLOVERRIDES": "mshtml=;winemenubuilder.exe=d",
            "CI": "1",  # 격리된 윈도우 스테이션을 못 만들면 클립보드 테스트가 건너뛰지 않고 실패한다
            "RUST_BACKTRACE": os.environ.get("RUST_BACKTRACE", "0"),
        }

    def __enter__(self):
        read, write = os.pipe()
        self.screen = subprocess.Popen(
            [*CHROOT, "Xvfb", "-displayfd", str(write), *SCREEN],
            pass_fds=[write], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=self.env,
        )
        os.close(write)
        with os.fdopen(read) as pipe:
            self.env["DISPLAY"] = f":{pipe.readline().strip()}"
        if self.persistent:
            self.wine(["wineserver", "-p"], "/", 60)
        return self

    def __exit__(self, *_):
        self.wine(["wineserver", "-k"], "/", 60)
        self.screen.terminate()
        self.screen.wait()

    def wine(self, args, cwd, timeout, env=()):
        command = [*CHROOT, "sh", "-c", 'cd "/disk$0" && exec "$@"', str(cwd), *map(str, args)]
        # Wine이 뒤에 남기는 프로세스가 파이프를 물고 있으면 끝을 알 수 없다.
        with tempfile.TemporaryFile() as log:
            try:
                code = subprocess.run(command, env=self.env | dict(env), timeout=timeout,
                                      stdin=subprocess.DEVNULL, stdout=log, stderr=log).returncode
            except subprocess.TimeoutExpired:
                code = "시간 초과"
                self.wine(["wineserver", "-k"], "/", 60)
                self.wine(["wineserver", "-p"], "/", 60)
            log.seek(0)
            return code, log.read().decode(errors="replace").replace("\r", "")


def prepare():
    with Wine(persistent=False) as wine:
        for command in (
            ["wineboot", "--init"],
            ["reg", "add", r"HKCU\Software\Wine\Fonts\Replacements", "/v", "Arial", "/d", "Liberation Sans", "/f"],
        ):
            code, output = wine.wine(["wine", *command], "/", 300)
            if code != 0:
                sys.exit(f"Wine 준비 실패 ({code}): {command}\n{output}")
        # 뒤에서 도는 서비스까지 끝나야 레지스트리가 모두 저장된다.
        wine.wine(["wineserver", "-w"], "/", 120)
    # Wine은 `/`를 재분석 지점으로 알려 주고, 데이터 팩 코드는 재분석 지점 아래의 폴더를 거부한다.
    drive = ROOT / "wine/dosdevices/z:"
    drive.unlink()
    drive.symlink_to("/disk")
    subprocess.run(["cp", "-a", ROOT / "wine", PREFIX], check=True)


def cargo(command, *args, **kwargs):
    env = os.environ | EXE_BELOW_UPDATE_ZIP_LIMIT
    return run("cargo", command, "--target", TARGET, *args, cwd=REPO, **as_caller(env), **kwargs)


def executables():
    built = cargo("test", "--workspace", "--no-run", "--message-format=json-render-diagnostics",
                  stdout=subprocess.PIPE)
    for line in built.stdout.splitlines():
        message = json.loads(line)
        if message.get("executable") and message.get("profile", {}).get("test"):
            package = Path(message["manifest_path"]).parent
            target = message["target"]
            kind = "lib" if "lib" in target["kind"] else target["name"]
            yield f"{package.name}/{kind}", package, message["executable"]


def gaps():
    entries = tomllib.loads((HERE / "gaps.toml").read_text(encoding="utf-8"))["gap"]
    return {name: gap for gap in entries for name in gap["tests"]}


def invariants():
    # Wine은 리눅스 프로세스의 종료 코드를 받지 못해 cargo를 부르는 테스트를 돌릴 수 없다.
    command = ["cargo", "test", "-p", "exile-app", "--test", "invariants"]
    return subprocess.run(command, cwd=REPO, **as_caller(dict(os.environ))).returncode == 0


def libtest(wine, known, built, names, manual):
    passed, failed, expected, fixed = 0, [], [], []
    gone = set() if names or manual else {name for name in known if not name.startswith("scripts::")}
    for label, package, exe in built:
        if label == "app/invariants":
            continue
        flags = ["--ignored"] if manual else []
        code, listed = wine.wine(["wine", windows(exe), "--list", *flags], package, 60)
        if code != 0:
            failed.append(f"{label} (목록 조회 {code})")
            print(f"{label}: 테스트 목록을 읽지 못함\n{listed[-20000:]}")
            continue
        every = re.findall(r"^(.+): test$", listed, re.M)
        gone -= {f"{label}::{test}" for test in every}
        tests = [f"{label}::{test}" for test in every if not names or any(name in test for name in names)]
        if manual:
            skipped = [test for test in tests if known.get(test, {}).get("skip")]
            expected += skipped
            tests = [test for test in tests if test not in skipped]
            flags.append("--test-threads=1")
            for test in skipped:
                flags += ["--skip", test.removeprefix(f"{label}::")]
        if not tests:
            continue
        alone = [test.removeprefix(f"{label}::") for test in tests if test.startswith(ONE_AT_A_TIME)]
        flags += names
        if alone:
            flags += ["--skip", ONE_AT_A_TIME.removeprefix(f"{label}::")]
        code, output = wine.wine(["wine", windows(exe), *flags], package, 300)
        if alone:
            alone_code, more = wine.wine(["wine", windows(exe), "--test-threads=1", "--exact", *alone], package, 60)
            code, output = code or alone_code, output + more
        results = dict(re.findall(r"^test (.+?)(?: - should panic)? \.\.\. .*?(ok|FAILED|ignored)\b.*$", output, re.M))
        bad, good = [], 0
        for name in tests:
            result = results.get(name.removeprefix(f"{label}::"))
            gap = known.get(name, {})
            if result == "ignored":
                continue
            if result == "ok" and not gap.get("vacuous"):
                good += 1
                if gap:
                    fixed.append(name)
            elif gap:
                expected.append(name)
            else:
                bad.append(name)
        if code != 0 and "FAILED" not in results.values() and not bad:
            bad = [f"{label} (종료 {code})"]
        passed += good
        failed += bad
        print(f"{label}: 통과 {good}, 실패 {len(bad)}", flush=True)
        if bad:
            print(output[-20000:])
    kind = "수동 시험" if manual else "테스트"
    print(f"\n{kind}: 통과 {passed} · 실패 {len(failed)} · Windows 필요 {len(expected)}")
    for name in failed:
        print("  실패:", name)
    for name in expected:
        print(f"  Windows 필요: {name} ({known[name]['reason']})")
    for name in fixed:
        print("  이제 통과하므로 gaps.toml에서 지울 것:", name)
    for name in sorted(gone):
        print("  없는 테스트이므로 gaps.toml에서 지울 것:", name)
    return passed + len(expected) > 0 and not failed


def scripts(wine, known):
    command = [HOME / "tools/pwsh", "-NoProfile", "-File", NATIVE_SCRIPT]
    good = subprocess.run(command, cwd=REPO, **as_caller(dict(os.environ))).returncode == 0
    print(f"{NATIVE_SCRIPT}: {'통과' if good else '실패'}")
    for script in SCRIPTS:
        name = "scripts::" + " ".join(script)
        code, output = wine.wine(["wine", windows(f"{PWSH}/pwsh.exe"), *script], REPO, 180)
        if code == 0:
            print(f"{name}: 통과" + (" (gaps.toml에서 지울 것)" if name in known else ""))
        elif name in known:
            print(f"{name}: Wine에서 안 되는 것으로 알려짐")
        else:
            good = False
            print(f"{name}: 실패 ({code})\n{output}")
    return good


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--inside", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("command", choices=["setup", "rust", "manual", "scripts", "all", "prepare"])
    parser.add_argument("names", nargs="*")
    options = parser.parse_args()
    os.umask(0o022)  # 빌드 결과를 chroot의 tester도 읽어야 한다
    if os.geteuid() != 0:
        sys.exit("chroot와 마운트를 쓰므로 루트로 실행하세요")
    if not options.inside:
        HOME.mkdir(parents=True, exist_ok=True)
        lock = open(HOME / "lock", "w")
        fcntl.flock(lock, fcntl.LOCK_EX)
        if options.command == "setup":
            return setup()
        if not STAMP.exists() or STAMP.read_text(encoding="utf-8") != stamp():
            sys.exit("먼저 tools/wine-tests.py setup을 실행하세요")
        return rerun_in_mount_namespace(options.command, *options.names)
    mount()
    if options.command == "prepare":
        return prepare()

    built = [] if options.command == "scripts" else list(executables())
    fresh_prefix()
    copy_working_tree(built)
    known, good = gaps(), True
    if options.command == "all":
        cargo("clippy", "--workspace", "--all-targets", "--", "-D", "warnings")
    with Wine() as wine:
        if options.command in ("rust", "all"):
            good &= libtest(wine, known, built, options.names, manual=False)
            good &= bool(options.names) or invariants()
        if options.command in ("manual", "all"):
            good &= libtest(wine, known, built, options.names, manual=True)
        if options.command in ("scripts", "all"):
            good &= scripts(wine, known)
    sys.exit(not good)


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(f"실패 ({error.returncode}): {' '.join(map(str, error.cmd))}")
