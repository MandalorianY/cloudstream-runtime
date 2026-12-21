"""Match DEX gap symbols to exact declarations in locally supplied JVM JARs."""

from functools import lru_cache
from io import BytesIO
from pathlib import Path
from struct import unpack
from typing import NamedTuple
from zipfile import ZipFile


class DependencyReferences:
    def __init__(self, coordinates):
        self.jars = {}
        self.owners = {}
        for coordinate, path in coordinates:
            self.jars[coordinate] = path
            with ZipFile(path) as jar:
                for entry in jar.namelist():
                    if entry.endswith(".class") and not entry.startswith("META-INF/"):
                        self.owners.setdefault(entry, []).append(coordinate)

    @lru_cache(maxsize=None)
    def declarations(self, coordinate, entry):
        with ZipFile(self.jars[coordinate]) as jar:
            return members(jar.read(entry))

    @lru_cache(maxsize=None)
    def candidates(self, symbol):
        owner, _, member = symbol.partition("->")
        entry = owner[1:-1] + ".class"
        return [
            coordinate
            for coordinate in self.owners.get(entry, ())
            if not member or member in self.declarations(coordinate, entry)
        ]


def reference_argument(value):
    coordinate, separator, path = value.partition("=")
    if (
        not separator
        or len(coordinate.split(":")) != 3
        or not all(coordinate.split(":"))
    ):
        raise ValueError("expected group:artifact:version=/path/to/reference.jar")
    if not Path(path).is_file():
        raise ValueError(f"reference JAR is missing: {path}")
    return coordinate, Path(path)


def members(data):
    return class_info(data).declared


class ClassInfo(NamedTuple):
    parent: str | None
    interfaces: tuple[str, ...]
    declared: set[str]
    inheritable: set[str]


def class_info(data):
    source = BytesIO(data)

    def u2():
        return unpack(">H", source.read(2))[0]

    if source.read(4) != b"\xca\xfe\xba\xbe":
        raise ValueError("invalid JVM classfile")
    source.seek(4, 1)
    size = u2()
    strings = {}
    classes = {}
    index = 1
    while index < size:
        tag = source.read(1)[0]
        if tag == 1:
            length = u2()
            strings[index] = source.read(length).decode("utf-8", errors="replace")
        elif tag == 7:
            classes[index] = u2()
        else:
            widths = {
                3: 4,
                4: 4,
                5: 8,
                6: 8,
                7: 2,
                8: 2,
                9: 4,
                10: 4,
                11: 4,
                12: 4,
                15: 3,
                16: 2,
                17: 4,
                18: 4,
                19: 2,
                20: 2,
            }
            if tag not in widths:
                raise ValueError(f"unknown JVM constant-pool tag {tag}")
            source.seek(widths[tag], 1)
            if tag in (5, 6):
                index += 1
        index += 1
    is_interface = bool(u2() & 0x0200)
    u2()  # this_class
    superclass = u2()
    parent = "L" + strings[classes[superclass]] + ";" if superclass else None
    interfaces = tuple("L" + strings[classes[u2()]] + ";" for _ in range(u2()))
    declarations = set()
    inheritable = set()
    for separator in (":", ""):
        for _ in range(u2()):
            flags = u2()
            name, signature = strings[u2()], strings[u2()]
            member = name + separator + signature
            declarations.add(member)
            # Static interface methods are not inherited; interface constants are.
            static_interface_method = is_interface and not separator and flags & 0x0008
            if (
                flags & 0x0005
                and not name.startswith("<")
                and not static_interface_method
            ):
                inheritable.add(member)
            for _ in range(u2()):
                source.seek(2, 1)
                length = unpack(">I", source.read(4))[0]
                source.seek(length, 1)
    return ClassInfo(
        None if is_interface else parent, interfaces, declarations, inheritable
    )
