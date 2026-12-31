"""Exercise the actual CLI with a disposable executable and a local curl fixture."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def smoke(source, target, root):
    name, current = subprocess.check_output([source, "--version"], text=True).split()
    binary = root / name
    shutil.copy2(source, binary)
    env = dict(os.environ, PATH=f"{root}:{os.environ['PATH']}", FIXTURE=str(root))
    curl = root / "curl"
    curl.write_text("""#!/bin/sh
for url do :; done
case "$url" in
    https://api.github.com/repos/*/releases/latest) cat "$FIXTURE/response" ;;
    https://github.com/*/releases/download/v999.0.0/*) cat "$FIXTURE/payload" ;;
    *) exit 22 ;;
esac
""")
    curl.chmod(0o755)
    payload = f"#!/bin/sh\necho '{name} 999.0.0'\n".encode()
    asset = dict(name=f"{name}-v999.0.0-{target}", size=len(payload),
                 digest="sha256:" + hashlib.sha256(payload).hexdigest())
    response = dict(tag_name="v999.0.0", draft=False, prerelease=False, assets=[asset])
    (root / "response").write_text(json.dumps(response) + "\n200")

    def run(flag, expected=0):
        proc = subprocess.run([binary, flag], env=env, capture_output=True, timeout=15, text=True)
        if proc.returncode != expected:
            raise RuntimeError(f"{flag} failed: {proc.stdout} {proc.stderr}")
        return proc.stdout + proc.stderr

    assert "--upgrade" in run("--check-update")
    (root / "payload").write_bytes(payload[:-1])
    assert "Incomplete" in run("--upgrade", 1)
    (root / "payload").write_bytes(payload[:-1] + b"!")
    assert "SHA-256 mismatch" in run("--upgrade", 1)
    assert run("--version").strip() == f"{name} {current}"
    (root / "payload").write_bytes(payload)
    run("--upgrade")
    assert run("--version").strip() == f"{name} 999.0.0"
    assert set(root.iterdir()) == {binary, curl, root / "payload", root / "response"}


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        smoke(Path(sys.argv[1]).resolve(), sys.argv[2], Path(temp))
    print("Atomic upgrade and failure checks passed")
