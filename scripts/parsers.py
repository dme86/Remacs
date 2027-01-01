"""Build only requested grammars from Cargo's checksum-verified sources."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

languages = "rust python go javascript typescript tsx c cpp java bash lua ruby php c_sharp swift".split()
config = Path(os.getenv("VIMACS_CONFIG_DIR") or Path(os.getenv("XDG_CONFIG_HOME") or Path.home()/".config")/"vimacs")
cli = argparse.ArgumentParser(description=__doc__)
cli.add_argument("--output", type=Path, default=config/"parsers")
cli.add_argument("languages", nargs="*")
args = cli.parse_args()
unknown = set(args.languages) - set(languages)
if unknown:
    cli.error(f"Choose from {languages}")
metadata = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--format-version", "1",
    "--filter-platform", subprocess.check_output(["rustc", "-vV"], text=True).split("host: ")[1].splitlines()[0]]))
sources = {p["name"]: Path(p["manifest_path"]).parent for p in metadata["packages"]}
args.output.mkdir(parents=True, exist_ok=True)
for lang in args.languages or languages:
    name = "typescript" if lang == "tsx" else lang.replace("_", "-")
    root = sources["tree-sitter-" + name]
    src = root / (lang if lang in ("typescript", "tsx", "php") else "") / "src"
    with tempfile.TemporaryDirectory(dir=args.output) as tmp:
        binary = Path(tmp)/(lang+".so")
        subprocess.run([os.environ.get("CC", "cc"), "-O2", "-fPIC",
                        "-dynamiclib" if sys.platform == "darwin" else "-shared",
                        "-I", src, src/"parser.c", *src.glob("scanner.c"), "-o", binary], check=True)
        binary.replace(args.output/binary.name)
        print("Installed", args.output/binary.name)
