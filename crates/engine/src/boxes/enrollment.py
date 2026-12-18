import json
import os
from pathlib import Path
import sys
import tempfile


def refresh(root, identity):
    renewal = root / "renew"
    try:
        if identity.exists():
            return
        session = root / "session"
        values = json.loads(session.read_text())
        values["WAVEX_RUNNER_ENROLL"] = renewal.read_text()
        with tempfile.NamedTemporaryFile(mode="w", dir=root, delete=False) as update:
            json.dump(values, update)
        try:
            if not identity.exists():
                os.replace(update.name, session)
        finally:
            Path(update.name).unlink(missing_ok=True)
    finally:
        renewal.unlink(missing_ok=True)


def status(identity, failure):
    if identity.exists():
        return 0
    try:
        return {"11": 11, "12": 12, "13": 13}.get(failure.read_text(), 10)
    except FileNotFoundError:
        return 10


if __name__ == "__main__":
    identity = Path("/home/wavex/.wavex/runner.json")
    if sys.argv[1] in ("installed", "installed-status"):
        installed = identity.exists() or (Path("/root/box/session").is_file() and Path("/root/box/link").is_file())
        if sys.argv[1] == "installed-status":
            sys.exit(0 if installed else 14)
        print(installed)
    elif sys.argv[1] == "renew":
        refresh(Path("/root/box"), identity)
    else:
        result = status(identity, Path("/run/wavex-box-enrollment"))
        if sys.argv[1] == "print":
            print(result)
        else:
            sys.exit(result)
