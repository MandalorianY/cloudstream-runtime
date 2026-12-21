"""Build a deterministic, declaration-only index of one Android SDK jar."""

import argparse
import json
from hashlib import file_digest
from pathlib import Path
from zipfile import ZipFile

from .dependency_references import ClassInfo, class_info


def digest(path):
    with path.open("rb") as stream:
        return file_digest(stream, "sha256").hexdigest()


def generate(jar, output):
    if jar.resolve() == output.resolve():
        raise ValueError("index output must not overwrite android.jar")
    classes = {}
    with ZipFile(jar) as archive:
        for name in sorted(archive.namelist()):
            if not name.endswith(".class") or name.startswith("META-INF/"):
                continue
            if name in classes or archive.getinfo(name).file_size > 4 * 1024 * 1024:
                raise ValueError("invalid or oversized SDK class")
            info = class_info(archive.read(name))
            classes[name] = [
                info.parent,
                info.interfaces,
                sorted(info.declared - info.inheritable),
                sorted(info.inheritable),
            ]
    if not any(name.startswith("android/") for name in classes):
        raise ValueError("no Android classes")
    payload = {"version": 1, "jar_sha256": digest(jar), "classes": classes}
    output.write_text(
        json.dumps(payload, separators=(",", ":")) + "\n", encoding="utf-8"
    )
    return len(classes)


def read_index(jar, path):
    data = json.loads(path.read_text(encoding="utf-8"))
    if data["version"] != 1 or data["jar_sha256"] != digest(jar):
        raise ValueError(
            "Android index version or SDK hash mismatch; regenerate the index"
        )
    result = {}
    for name, (parent, interfaces, direct, inherited) in data["classes"].items():
        result[name] = ClassInfo(
            parent, tuple(interfaces), set(direct).union(inherited), set(inherited)
        )
    if not result:
        raise ValueError("empty Android index")
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("jar", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    print(f"{generate(args.jar, args.output)} SDK classes")
