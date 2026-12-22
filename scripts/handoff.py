"""Save one short local worktree note and detect changes since it was written."""
import argparse
import hashlib
import json
import os
import subprocess
import tempfile
from pathlib import Path


def git(*args):
    return subprocess.check_output(["git", *args])


def snapshot():
    digest = hashlib.sha256()
    for mode in ([], ["--cached"]):
        digest.update(git("diff", "--no-ext-diff", "--no-textconv", "--binary", *mode))
        digest.update(b"\0")
    for name in git("ls-files", "--others", "--exclude-standard", "-z").split(b"\0"):
        if not name:
            continue
        path = Path(os.fsdecode(name))
        digest.update(name + b"\0")
        if path.is_symlink():
            digest.update(b"link:" + os.readlink(name))
        elif path.is_file():
            with path.open("rb") as stream:
                for chunk in iter(lambda: stream.read(65536), b""):
                    digest.update(chunk)
        digest.update(b"\0")
    return dict(head=git("rev-parse", "HEAD").decode().strip(),
                branch=git("branch", "--show-current").decode().strip(),
                changes=digest.hexdigest())


def summary(text):
    if not 1 <= len(text.strip()) <= 500 or not text.isprintable():
        raise argparse.ArgumentTypeError("use one printable line of 1 to 500 characters")
    return text.strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    save = actions.add_parser("save")
    fields = ("task", "evidence", "next")
    for field in fields:
        save.add_argument("--" + field, required=True, type=summary)
    actions.add_parser("show")
    args = parser.parse_args()
    os.chdir(Path(__file__).resolve().parents[1])
    path = Path(os.fsdecode(git("rev-parse", "--git-path", "beecache-handoff.json").rstrip(b"\n")))
    if args.action == "save":
        note = {field: getattr(args, field) for field in fields}
        note["snapshot"] = snapshot()
        with tempfile.NamedTemporaryFile(dir=path.parent, mode="w", delete=False) as tmp:
            json.dump(note, tmp)
        os.replace(tmp.name, path)
    if not path.exists():
        print("No local handoff.")
        return
    try:
        note = json.loads(path.read_text())
        lines = [summary(note[field]) for field in fields]
        saved = note["snapshot"]
        if not isinstance(saved, dict):
            raise ValueError
    except (ValueError, KeyError, TypeError, AttributeError, argparse.ArgumentTypeError):
        print("Unreadable handoff. Inspect Git and confirm the current task.")
        return
    state = "matching" if saved == snapshot() else "STALE"
    print(f"Local handoff ({state}). Historical notes only.")
    for field, line in zip(fields, lines):
        print(f"{field}: {line}")


if __name__ == "__main__":
    main()
