from pathlib import Path
import shutil
import subprocess


def copy_datapack_rules(work):
    scripts = work / ".github/scripts"
    scripts.mkdir(parents=True)
    shutil.copyfile(Path(__file__).with_name("datapack.jq"), scripts / "datapack.jq")


def init_repo(root):
    def git(*args):
        return subprocess.check_output(
            ["git", "-c", "user.name=CI", "-c", "user.email=ci@example.invalid",
             "-c", "commit.gpgsign=false", *args], cwd=root, text=True,
        ).strip()

    git("init", "-q")
    return git
