import fcntl
import grp
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import threading
import time

HOME = "/home/wavex"
IDENTITY = Path(HOME + "/.wavex/runner.json")
SESSION = Path("/root/box/session")
FAILURE = Path("/run/wavex-box-enrollment")


def failure(line):
    if b"runner: enrollment failed; retrying" in line:
        return 11
    if b"runner: enrollment REJECTED" in line:
        return 12
    if b"runner: edge unreachable during enrollment" in line:
        return 13


def observe(output):
    with output:
        for line in iter(lambda: output.readline(8192), b""):
            reason = failure(line)
            if reason and not IDENTITY.exists():
                FAILURE.write_text(str(reason))


def launch(env):
    return subprocess.Popen([HOME + "/.wavex/app/current/wavex", "headless"], user="wavex", group=1000,
                            extra_groups=[grp.getgrnam("docker").gr_gid], env=env, stdin=subprocess.DEVNULL,
                            stdout=subprocess.PIPE if "WAVEX_RUNNER_ENROLL" in env else subprocess.DEVNULL,
                            stderr=subprocess.STDOUT)


def run_engine():
    with SESSION.open() as source:
        env = json.load(source)
        generation = os.fstat(source.fileno()).st_ino
    env.pop("setup", None)
    if IDENTITY.exists():
        env.pop("WAVEX_RUNNER_ENROLL", None)
    env.update(HOME=HOME, USER="wavex", LOGNAME="wavex", PATH=HOME + "/.local/bin:" + HOME + "/.cursor/bin:/usr/local/bin:/usr/bin:/bin",
               npm_config_prefix=HOME + "/.local",
               WAVEX_BOX_LINK_SECRET_FILE="/run/wavex-box-link", WAVEX_DEVICE_PLATFORM="linux",
               WAVEX_DEVICE_NAME="Box")
    child = launch(env)
    if child.stdout is not None:
        threading.Thread(target=observe, args=(child.stdout,), daemon=True).start()
        # A resumed guest may still be retrying the previous enrollment.
        while child.poll() is None and not IDENTITY.exists():
            if SESSION.stat().st_ino != generation and not IDENTITY.exists():
                child.terminate()
                break
            time.sleep(1)
    child.wait()


def docker_running(name="dockerd"):
    rows = subprocess.check_output(["ps", "-eo", "stat=,comm="], text=True)
    for row in rows.splitlines():
        fields = row.split(maxsplit=1)
        if len(fields) == 2 and fields[1] == name and not fields[0].startswith("Z"):
            return True
    return False


def start_docker(run=Path("/run")):
    for _ in range(2):
        if docker_running():
            return
        (run / "docker.pid").unlink(missing_ok=True)
        (run / "docker.sock").unlink(missing_ok=True)
        # /run outlives a stop: dockerd would wait for the containerd of the last boot.
        if not docker_running("containerd"):
            shutil.rmtree(run / "docker", ignore_errors=True)
            shutil.rmtree(run / "containerd", ignore_errors=True)
        try:
            daemon = subprocess.Popen(["dockerd"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        except FileNotFoundError:
            return
        try:
            daemon.wait(timeout=10)
        except subprocess.TimeoutExpired:
            daemon.wait()
            return


def main():
    if "--quiesce" in sys.argv:
        processes = subprocess.check_output(["ps", "-eo", "pid=,ppid=,tty="], text=True)
        attached = {pid: (parent, tty) for pid, parent, tty in
                    (row.split() for row in processes.splitlines()) if tty != "?"}
        if any(parent in attached for parent, _ in attached.values()):
            raise SystemExit(75)
        os.execvp("runuser", ["runuser", "-u", "wavex", "--", HOME + "/.wavex/app/current/wavex", "quiesce"])

    if "--detach" in sys.argv:
        subprocess.Popen([sys.executable, __file__], start_new_session=True, stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return

    os.umask(0o077)
    lock = open("/run/wavex-box.lock", "w")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        return

    os.chdir(HOME)
    setup = json.loads(SESSION.read_text()).get("setup")
    if setup:
        with open("/run/wavex-box-setup", "w") as output:
            json.dump(setup, output)
            os.fchown(output.fileno(), 1000, -1)
    subprocess.run(["install", "-m", "600", "-o", "wavex", "/root/box/link", "/run/wavex-box-link"], check=True)
    threading.Thread(target=start_docker, daemon=True).start()
    FAILURE.unlink(missing_ok=True)
    while True:
        run_engine()
        time.sleep(2)


if __name__ == "__main__":
    main()
