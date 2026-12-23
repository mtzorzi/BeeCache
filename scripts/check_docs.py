"""Verify local links in harness docs and Rust file coverage in the source map."""
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MAP = ROOT / "docs/architecture/MAP.md"


def check(root, source_map):
    docs = [root / "SECURITY.md", root / "AGENTS.md", root / "README.md", root / "docs/adr/README.md",
            root / "docs/development/HARNESS.md", root / "docs/development/SECURITY.md",
            root / "docs/development/LOCAL_ENVIRONMENT.md"]
    for directory in ("architecture", "plans", "evaluations"):
        docs.extend((root / "docs" / directory).glob("*.md"))
    mapped = set()
    errors = []
    for doc in docs:
        for link in re.findall(r'\]\(([^)]+)\)', doc.read_text()):
            if "://" in link or link.startswith("#"):
                continue
            path = (doc.parent / link.split("#", 1)[0]).resolve()
            if not path.is_relative_to(root) or not path.exists():
                errors.append(f"{doc.relative_to(root)}: broken local link {link}")
            elif doc == source_map:
                mapped.add(path)
    for source in sorted((root / "src").rglob("*.rs")):
        if source not in mapped:
            errors.append(f"Missing from architecture map: {source.relative_to(root)}")
    return errors


if __name__ == "__main__":
    errors = check(ROOT, MAP)
    if errors:
        raise SystemExit("\n".join(errors))
    print("PASS: harness links and Rust source map coverage")
