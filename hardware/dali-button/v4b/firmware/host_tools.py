import shutil
import subprocess
from functools import lru_cache
from pathlib import Path

HERE = Path(__file__).resolve().parent


@lru_cache
def built():
    host = subprocess.check_output(["rustc", "-vV"], text=True, cwd=HERE).split("host: ")[1].split()[0]
    subprocess.run(["cargo", "build", "--quiet", "--locked", "--release", "--examples", "--target", host,
                    "--target-dir", "target"], cwd=HERE, check=True)
    return HERE / "target" / host / "release/examples"


def place(name, target):
    shutil.copy2(built() / name, target)


def library(suffix):
    return next(built() / f"libports.{end}" for end in suffix if (built() / f"libports.{end}").exists())
