"""Writes licenses/rust-crates.txt: the licence of every crate in the exe. Run after changing Cargo.toml:
sh build.sh metadata --format-version 1 --filter-platform x86_64-pc-windows-gnu --locked | python native/licences.py"""
import json, pathlib, sys

sys.stdin.reconfigure(encoding="utf-8")
meta = json.load(sys.stdin)
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
# Only what ends up in the exe: no build or test dependencies, and no macros.
seen, todo = set(), [meta["resolve"]["root"]]
packages = {p["id"]: p for p in meta["packages"]}
while todo:
    i = todo.pop()
    if i in seen or any("proc-macro" in t["kind"] for t in packages[i]["targets"]): continue
    seen.add(i)
    todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
seen.remove(meta["resolve"]["root"])

texts, missing = {}, []
for p in sorted((packages[i] for i in seen), key=lambda p: p["name"]):
    name = f'{p["name"]} {p["version"]} ({p["license"]})'
    files = [f for f in sorted(pathlib.Path(p["manifest_path"]).parent.iterdir())
             if f.is_file() and f.name.lower().startswith(("license", "licence", "copying", "notice", "unlicense"))]
    if not files: missing.append(name + "  " + (p["repository"] or ""))
    for f in files:
        text = "\n".join(l.rstrip() for l in f.read_text("utf-8", "replace").strip().splitlines())
        texts.setdefault(text, []).append(name)
out = "".join(f"===== {', '.join(dict.fromkeys(n))} =====\n\n{t}\n\n" for t, n in texts.items())
if missing: out += "===== Without a licence file of their own =====\n\n" + "\n".join(missing) + "\n"
pathlib.Path("licenses/rust-crates.txt").write_text(out, "utf-8", newline="\n")
print(len(seen), "crates,", len(texts), "texts,", len(missing), "without a file:", *missing, sep="\n")
