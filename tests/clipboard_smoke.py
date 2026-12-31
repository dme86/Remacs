"""Drive the installed editor through a PTY. Desktop mode is for disposable CI only."""

import base64
import fcntl
import os
from pathlib import Path
import pty
import select
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time


def wait_for(fd, marker):
    output = bytearray()
    deadline = time.monotonic() + 10
    while marker not in output:
        timeout = deadline - time.monotonic()
        if timeout <= 0 or not select.select([fd], [], [], timeout)[0]:
            raise TimeoutError(f"Remacs did not emit {marker!r}")
        data = os.read(fd, 16384)
        if not data:
            raise RuntimeError("Remacs exited early")
        output.extend(data)


def check_desktop(expected):
    if sys.platform == "darwin":
        command = ["pbpaste"]
    elif os.getenv("WAYLAND_DISPLAY"):
        command = ["wl-paste", "--no-newline"]
    else:
        command = ["xclip", "-selection", "clipboard", "-out"]
    for _ in range(20):
        result = subprocess.run(command, capture_output=True, timeout=3)
        if result.returncode == 0 and result.stdout == expected:
            return
        time.sleep(0.05)
    raise AssertionError("Another process could not read the expected clipboard text")


def smoke(binary, root, desktop, keys, expected):
    print(f"Testing {keys!r}", flush=True)
    pid, fd = pty.fork()
    if pid == 0:
        fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 110, 0, 0))
        os.chdir(root)
        os.environ.update(REMACS_UPDATE_CHECK="0", HOME=str(root), REMACS_CONFIG_DIR=str(root / "config"),
                          REMACS_CLIPBOARD="desktop" if desktop else "osc52",
                          TERM="xterm-256color")
        os.environ.pop("REMACS_RUNTIME_PATH", None)
        os.execl(binary, binary, "sample.txt")
    try:
        wait_for(fd, b"NORMAL")
        os.write(fd, keys)
        if desktop:
            wait_for(fd, b"system clipboard")
        else:
            wait_for(fd, b"\x1b]52;c;" + base64.b64encode(expected) + b"\x07")
        os.write(fd, b":q!\r")
        wait_for(fd, b"\x1b[?1049l")
        for _ in range(100):
            done, status = os.waitpid(pid, os.WNOHANG)
            if done:
                break
            time.sleep(0.02)
        else:
            raise TimeoutError("Remacs did not exit")
    except BaseException:
        os.kill(pid, signal.SIGKILL)
        # Close the PTY before waiting, so a pending terminal drain can finish.
        os.close(fd)
        fd = None
        os.waitpid(pid, 0)
        raise
    finally:
        if fd is not None:
            os.close(fd)
    if status != 0:
        raise RuntimeError(f"Editor failed with status {status}")
    if desktop:
        print("Checking clipboard after editor exit", flush=True)
        check_desktop(expected)


if __name__ == "__main__":
    desktop = sys.argv[2:] == ["--ci-desktop"]
    if desktop and os.getenv("GITHUB_ACTIONS") != "true":
        sys.exit("Desktop tests overwrite the clipboard. Run only on disposable CI runners.")
    binary = str(Path(sys.argv[1]).resolve())
    sample = "Grüße\n\n世界\n"
    for keys, text in [(b"yy", "Grüße\n"), (b"vly", "Gr"), (b"V2jy", sample)]:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "sample.txt").write_text(sample, encoding="utf-8")
            smoke(binary, root, desktop, keys, text.encode("utf-8"))
    print("Clipboard smoke test passed")
