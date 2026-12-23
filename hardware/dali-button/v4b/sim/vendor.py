import hashlib
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import urllib.request
import zipfile

HERE = Path(__file__).resolve().parent
STORE = HERE / "out" / "vendor"
TIMEOUT_S = 120
MODELS = {
    "ipd95r1k2p7": dict(
        url="https://www.infineon.com/assets/row/public/documents/24/50/infineon-power-coolmos-p7-mosfet-950v-spice-simulationmodels-en.zip",
        sha256="3a68440351d639bab11017a6336ec94abcd2e9d20a2478a2e6e94dc199d007a9",
        member="Infineon-SimulationModel_CoolMOS_P7_MOSFET_950V_Spice-web/SimulationModel_CoolMOS_P7_MOSFET_950V_Spice.lib",
        subckt="IPD95R1K2P7_L1",
    ),
}
PS_INIT = "set ngbehavior=ps\n"


def library(name):
    return STORE / f"{name}.lib"


def available(name):
    return library(name).exists()


def fetch(name):
    item = MODELS[name]
    STORE.mkdir(parents=True, exist_ok=True)
    request = urllib.request.Request(item["url"], headers={"User-Agent": "Mozilla/5.0"})
    with urllib.request.urlopen(request, timeout=TIMEOUT_S) as reply:
        blob = reply.read()
    digest = hashlib.sha256(blob).hexdigest()
    if digest != item["sha256"]:
        raise SystemExit(f"{name}: sha256 {digest} does not match the manifest")
    archive = STORE / f"{name}.zip"
    archive.write_bytes(blob)
    with zipfile.ZipFile(archive) as z:
        library(name).write_bytes(z.read(item["member"]))
    return library(name)


def run_ps(deck, raw_name="run.raw", timeout=600):
    with TemporaryDirectory(prefix="db4b-vendor-") as folder:
        root = Path(folder)
        (root / ".spiceinit").write_text(PS_INIT)
        (root / "run.cir").write_text(deck)
        result = subprocess.run(["ngspice", "-b", "-r", raw_name, "run.cir"], cwd=root, capture_output=True, text=True,
                                timeout=timeout)
        raw = root / raw_name
        if result.returncode or "aborted" in result.stderr + result.stdout or not raw.exists():
            raise RuntimeError(result.stderr[-1500:] + result.stdout[-500:])
        return result.stdout, raw.read_bytes()


if __name__ == "__main__":
    for model in sys.argv[1:] or MODELS:
        print(fetch(model))
