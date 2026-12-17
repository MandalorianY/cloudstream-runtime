"""Read-only declaration lookup. Never add cache artifacts to the guest classpath."""

import os
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from functools import lru_cache
from hashlib import file_digest
from io import BytesIO
from pathlib import Path
from struct import error as StructError
from zipfile import BadZipFile, ZipFile

from extension_dependency_references import class_info


def installed_android():
    home = Path.home()
    for root in (
        os.environ.get("ANDROID_HOME"),
        os.environ.get("ANDROID_SDK_ROOT"),
        home / "Android/Sdk",
        home / "Library/Android/sdk",
    ):
        if not root:
            continue
        jars = []
        for path in (Path(root) / "platforms").glob("android-*/android.jar"):
            version = path.parent.name.removeprefix("android-").split(".")
            if all(part.isdecimal() for part in version) and path.is_file():
                jars.append((tuple(map(int, version)), path))
        if jars:
            return max(jars)[1]
    return None


def local_archives(cache):
    for path in sorted(cache.glob("*/*/*/*/*")):
        group, artifact, version, _, name = path.relative_to(cache).parts
        if name in (f"{artifact}-{version}.jar", f"{artifact}-{version}.aar"):
            yield f"{group}:{artifact}:{version}", path


@contextmanager
def classes(path):
    with ZipFile(path) as archive:
        if path.suffix != ".aar":
            yield archive
            return
        if "classes.jar" not in archive.namelist():
            yield None
            return
        if archive.getinfo("classes.jar").file_size > 64 * 1024 * 1024:
            raise ValueError("oversized classes.jar")
        with ZipFile(BytesIO(archive.read("classes.jar"))) as jar:
            yield jar


INVALID = (
    OSError,
    ValueError,
    BadZipFile,
    KeyError,
    IndexError,
    StructError,
    RuntimeError,
    EOFError,
)


def entry(owner):
    return owner[1:-1] + ".class"


class LocalDeclarations:
    """Index only relevant entries. Preserve conflicting versions as separate candidates."""

    def __init__(self, rows, coordinates, android=None, cache=None, workers=4):
        self.owners = defaultdict(list)
        self.skipped = set()
        self.used = {}
        wanted = set()
        for row in rows:
            probes = (
                row["phases"]
                + row.get("playback_probes", [])
                + [row.get("settings", {})]
            )
            hints = [gap for phase in probes for gap in phase.get("linkage_hints", [])]
            for gap in (
                row["dependency_preflight"].get("gaps", []) + row["gaps"] + hints
            ):
                wanted.add(entry(gap["symbol"].partition("->")[0]))
                wanted.update(
                    entry(owner) for owner in gap.get("package_ancestors", ())
                )

        archives = list(coordinates)
        if android:
            archives.append(
                ("android:sdk:" + android.parent.name.removeprefix("android-"), android)
            )
        if cache:
            explicit = {path.resolve() for _, path in archives}
            archives.extend(
                (key, path)
                for key, path in local_archives(cache)
                if path.resolve() not in explicit
            )

        def index(item):
            key, path = item
            try:
                with classes(path) as jar:
                    if jar is None:
                        return ()
                    pending = wanted.intersection(jar.namelist())
                    found = {}
                    while pending:
                        name = pending.pop()
                        if jar.getinfo(name).file_size > 4 * 1024 * 1024:
                            raise ValueError("oversized class")
                        parent, declared, inherited = class_info(jar.read(name))
                        found[name] = (parent, declared, inherited)
                        if (
                            parent
                            and entry(parent) not in found
                            and entry(parent) in jar.NameToInfo
                        ):
                            pending.add(entry(parent))
                    return found.items()
            except INVALID:
                return None

        with ThreadPoolExecutor(max_workers=workers) as pool:
            for item, classes_found in zip(archives, pool.map(index, archives)):
                if classes_found is None:
                    self.skipped.add(item[0])
                    continue
                for name, info in classes_found:
                    self.owners[name].append((*item, info))

    @lru_cache(maxsize=None)
    def identify(self, key, path):
        with path.open("rb") as stream:
            digest = file_digest(stream, "sha256").hexdigest()
        self.used.setdefault(key, set()).add(digest)
        return key

    @lru_cache(maxsize=None)
    def lookup(self, symbol, ancestors):
        owner, _, member = symbol.partition("->")
        # A package-defined subclass cannot be supplied by a different archive.
        # Follow the DEX chain up to its first external parent.
        inherited = bool(ancestors)
        if inherited and member.startswith("<"):
            return ()
        if inherited:
            owner = ancestors[-1]
        pending = {owner}
        seen = set()
        while pending and len(seen) < 128:
            matches = set()
            parents = set()
            for current in sorted(pending):
                seen.add(current)
                name = entry(current)
                for key, path, (parent, declared, inheritable) in self.owners.get(
                    name, ()
                ):
                    if not member or member in (inheritable if inherited else declared):
                        matches.add((current, self.identify(key, path)))
                    if parent and member and not member.startswith("<"):
                        parents.add(parent)
            if matches:
                return tuple(sorted(matches))
            pending = parents - seen
            inherited = True
        return ()
