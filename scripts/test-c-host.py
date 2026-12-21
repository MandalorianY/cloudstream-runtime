"""Build and run a native C consumer using the link requirements reported by Cargo."""

import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[1]
output = subprocess.check_output(
    [
        "cargo",
        "rustc",
        "--locked",
        "-p",
        "cloudstream-runtime",
        "--lib",
        "--message-format=json",
        "--",
        "--print",
        "native-static-libs",
    ],
    cwd=root,
    text=True,
)
library = flags = None
search_paths = {}
for line in output.splitlines():
    event = json.loads(line)
    if event["reason"] == "build-script-executed":
        for path in event["linked_paths"]:
            kind, _, directory = path.partition("=")
            if kind in ("native", "all") and directory:
                search_paths[directory] = None
    if event.get("target", {}).get("name") != "cloudstream_runtime":
        continue
    if event["reason"] == "compiler-artifact":
        library = next(path for path in event["filenames"] if path.endswith(".a"))
    if event["reason"] == "compiler-message":
        message = event["message"]["message"]
        if message.startswith("native-static-libs:"):
            flags = shlex.split(message.split(":", 1)[1])
if library is None or flags is None:
    raise SystemExit("Missing native static library or link requirements")
if sys.platform == "darwin":
    # The Apple compiler driver already links libSystem. Keep other flags in Cargo order.
    flags = [flag for flag in flags if flag != "-lSystem"]
with tempfile.TemporaryDirectory() as work:
    executable = Path(work) / ("contract.exe" if os.name == "nt" else "contract")
    subprocess.run(
        [
            *shlex.split(os.environ.get("CC", "cc")),
            "-I",
            "Bridge/include",
            "Bridge/examples/contract.c",
            library,
            *("-L" + path for path in search_paths),
            *flags,
            "-o",
            executable,
        ],
        cwd=root,
        check=True,
    )
    document = json.loads(subprocess.check_output([executable]))
    native = json.loads((root / "Contracts/v1/native.json").read_text())
    if (
        document.get("abiVersion") != native["abi"]
        or document.get("native") != native
        or not document.get("adapters")
    ):
        raise SystemExit("Invalid native contract")
    for adapter in document["adapters"]:
        for kind in ("request", "response", "playback"):
            schema = root / "Adapters/Cloudstream/Contracts/v1" / f"{kind}.schema.json"
            if adapter["identifier"] == "cloudstream" and adapter[kind] != json.loads(
                schema.read_text()
            ):
                raise SystemExit("Contract differs from " + str(schema))
    print(f"C host linked and read ABI {native['abi']}")

# Compare actual binding output on identical bytes, not test names or success flags.
import hashlib
import zipfile

cases = json.loads((root / "Tests/Conformance/Scenarios/invocations.json").read_text())
for case in cases:
    path = Path("Tests/Fixtures") / (case["fixture"] + ".cs3")
    with zipfile.ZipFile(root / path) as archive:
        manifest = json.loads(archive.read("manifest.json"))
    case["archive"] = str(path)
    request = dict(
        schemaVersion=1,
        operation=case["operation"],
        provider=0,
        preferences={},
        useBundledSDK=True,
        page=1,
        query=case.get(
            "query", "fixture" if case["fixture"] == "concurrent-lookup" else None
        ),
        pluginClass="L" + manifest["pluginClassName"].replace(".", "/") + ";",
        expectedFingerprint=hashlib.sha256((root / path).read_bytes()).hexdigest(),
    )
    if case["operation"] == "discover":
        request["discoveryManifest"] = manifest
    if "providerIdentity" in case:
        request["providerIdentity"] = case["providerIdentity"]
    case["request"] = request


captures = json.loads((root / "Tests/Conformance/Fixtures/media.json").read_text())
for capture in captures:
    want = capture.pop("expected")
    cases.append(dict(operation=capture["operation"], capture=capture, want=want))

response_defs = next(
    adapter["response"]["$defs"]
    for adapter in document["adapters"]
    if adapter["identifier"] == "cloudstream"
)


def check_details_shape(operation, value):
    """Check declared object requirements separately from fixture parity."""
    spec = response_defs[operation]
    if "$ref" in spec:
        spec = response_defs[spec["$ref"].removeprefix("#/$defs/")]
    expected = (
        "null" if value is None else "object" if isinstance(value, dict) else None
    )
    for shape in spec["anyOf"]:
        if shape.get("type") == expected:
            missing = set(shape.get("required", ())).difference(value or {})
            if not missing:
                return
            raise SystemExit(
                f"{operation} is missing declared fields: {sorted(missing)}"
            )
    raise SystemExit(f"{operation} has a result shape absent from its schema")


def probe(command):
    output = subprocess.check_output(
        command, cwd=root, input=json.dumps(cases), text=True, timeout=120
    )
    observations = json.loads(output)
    if len(observations) != len(cases):
        raise SystemExit("Missing binding result")
    for case, reply in zip(cases, observations):
        if "capture" in case and reply.get("value") != case["want"]:
            raise SystemExit(
                "Incorrect normalized media: " + case["operation"] + ": " + repr(reply)
            )
        if reply.get("issue", {}).get("code") != case.get("error") or (
            "value" in reply
        ) != ("error" not in case):
            raise SystemExit("Unexpected result: " + case["operation"])
        if "failure" in case and (
            reply.get("failure") != case["failure"]
            or reply["issue"].get("retryable") is not False
        ):
            raise SystemExit(
                "Missing non-retryable failure reason: " + case["operation"]
            )
        if case["operation"] in ("details", "seasonDetails") and "value" in reply:
            check_details_shape(case["operation"], reply["value"])
    return observations


expected = probe(
    [
        "cargo",
        "run",
        "--locked",
        "-p",
        "cloudstream-runtime",
        "--example",
        "reference",
        "--",
        "--probe",
    ]
)
print(
    f"Rust host: {len(expected) - len(captures)} VM invocations and {len(captures)} media replays passed"
)
if sys.platform == "darwin":
    with tempfile.TemporaryDirectory() as work:
        executable = Path(work) / "probe"
        from sdk_inventory import verify

        for resource in verify():
            if resource.suffix == ".dex":
                shutil.copyfile(resource, Path(work) / resource.name)
        apple = root / "Hosts/Apple"
        sources = [
            str(file)
            for folder in (
                "Contracts",
                "Cloudstream/Contracts",
                "Cloudstream/Execution",
            )
            for file in sorted((apple / folder).glob("*.swift"))
        ]
        subprocess.run(
            [
                "xcrun",
                "swiftc",
                "-swift-version",
                "6",
                "-parse-as-library",
                "-I",
                "Bridge/include",
                *sources,
                str(apple / "Execution/RuntimeHostExecuting.swift"),
                str(apple / "Execution/RuntimeRequestAdmission.swift"),
                "Tests/Conformance/Runner/AppleProbe.swift",
                library,
                *flags,
                "-o",
                executable,
            ],
            cwd=root,
            check=True,
        )
        for case, actual, want in zip(cases, probe([executable]), expected):
            if actual != want:
                raise SystemExit("Swift/Rust mismatch: " + case["operation"])
        print(f"Apple host: {len(expected)} fixture envelopes match Rust")
