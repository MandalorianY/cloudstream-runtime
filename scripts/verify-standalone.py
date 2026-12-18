#!/usr/bin/env python3
"""Copy only this runtime checkout and verify it without a consuming application."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--ios",
        action="store_true",
        help="Also type-check the standalone iOS host and helper exports with the installed SDK",
    )
    args = parser.parse_args()
    environment = os.environ.copy()
    # Leave CPU headroom for deadline-sensitive VM fixtures on busy build hosts.
    environment.setdefault("RUST_TEST_THREADS", str(min(4, os.cpu_count() or 1)))
    environment.setdefault("CARGO_TARGET_DIR", str(ROOT / "target"))
    with tempfile.TemporaryDirectory(
        prefix="extension-runtime-standalone-"
    ) as temporary:
        runtime = Path(temporary) / "Runtime"
        shutil.copytree(
            ROOT,
            runtime,
            ignore=shutil.ignore_patterns(
                "target", "build", ".git", "__pycache__", ".DS_Store"
            ),
        )
        subprocess.run(
            [sys.executable, str(runtime / "scripts/generate-native.py"), "--check"],
            check=True,
        )
        subprocess.run(
            [sys.executable, str(runtime / "scripts/generate-transport.py"), "--check"],
            check=True,
        )
        subprocess.run(
            [sys.executable, str(runtime / "scripts/check-boundaries.py")], check=True
        )
        subprocess.run(
            [
                sys.executable,
                "-m",
                "unittest",
                "discover",
                "-s",
                str(runtime / "Tests"),
                "-p",
                "test_*.py",
            ],
            check=True,
        )
        subprocess.run(
            [
                "cargo",
                "check",
                "--locked",
                "--manifest-path",
                str(runtime / "Cargo.toml"),
                "-p",
                "dexvm",
                "--no-default-features",
                "--lib",
            ],
            cwd=runtime,
            env=environment,
            check=True,
        )
        # Compile the core alone so feature unification cannot hide adapter dependencies.
        subprocess.run(
            [
                "cargo",
                "test",
                "--locked",
                "--manifest-path",
                str(runtime / "Cargo.toml"),
                "-p",
                "extension-runtime-core",
                "--lib",
            ],
            cwd=runtime,
            env=environment,
            check=True,
        )
        subprocess.run(
            [
                "cargo",
                "test",
                "--locked",
                "--manifest-path",
                str(runtime / "Cargo.toml"),
                "--workspace",
                "--lib",
            ],
            cwd=runtime,
            env=environment,
            check=True,
        )
        subprocess.run(
            [
                "cargo",
                "test",
                "--locked",
                "-p",
                "cloudstream-runtime",
                "--bin",
                "runtime-probe",
            ],
            cwd=runtime,
            env=environment,
            check=True,
        )
        subprocess.run(
            [
                "cargo",
                "check",
                "--locked",
                "--manifest-path",
                str(runtime / "Cargo.toml"),
                "--workspace",
                "--all-targets",
            ],
            cwd=runtime,
            env=environment,
            check=True,
        )
        subprocess.run(
            [
                "cargo",
                "test",
                "--locked",
                "-p",
                "cloudstream-adapter",
                "--test",
                "host_sdk",
            ],
            cwd=runtime,
            env=environment,
            check=True,
        )
        subprocess.run(
            [
                "cargo",
                "run",
                "--locked",
                "-p",
                "cloudstream-runtime",
                "--example",
                "headless",
            ],
            cwd=runtime,
            env=environment,
            check=True,
        )
        subprocess.run(
            [
                "cargo",
                "run",
                "--locked",
                "-p",
                "cloudstream-runtime",
                "--example",
                "reference",
            ],
            cwd=runtime,
            env=environment,
            check=True,
        )
        if sys.platform in ("darwin", "linux"):
            subprocess.run(
                [sys.executable, str(runtime / "scripts/test-c-host.py")],
                cwd=runtime,
                env=environment,
                check=True,
            )
        if args.ios:
            subprocess.run(
                [sys.executable, str(runtime / "scripts/test-swift.py")], check=True
            )
            client = Path(temporary) / "ConsumerClient"
            helper = Path(temporary) / "ConsumerHelper"
            subprocess.run(
                [
                    sys.executable,
                    str(runtime / "scripts/prepare-ios-host.py"),
                    "--client-output",
                    str(client),
                    "--helper-output",
                    str(helper),
                    "--host-bundle-id",
                    "org.example.runtime.consumer",
                    "--extension-point",
                    "extensionExecution",
                    "--adapter-manifest",
                    str(runtime / "Hosts/Apple/Cloudstream/host.json"),
                    "--in-process-condition",
                    "CONSUMER_IN_PROCESS_RUNTIME",
                    "--subtitles",
                ],
                check=True,
            )
            sdk = subprocess.check_output(
                ["xcrun", "--sdk", "iphonesimulator", "--show-sdk-path"], text=True
            ).strip()
            command = [
                "xcrun",
                "swiftc",
                "-swift-version",
                "6",
                "-strict-concurrency=complete",
                "-parse-as-library",
                "-typecheck",
                "-sdk",
                sdk,
                "-target",
                "arm64-apple-ios26.0-simulator",
                "-I",
                str(runtime / "Bridge/include"),
                "-I",
                str(runtime / "Libraries/Media/Subtitles/include"),
            ]
            subprocess.run(
                command + [str(path) for path in sorted(client.glob("*.swift"))],
                check=True,
            )
            subprocess.run(
                command
                + ["-D", "CONSUMER_IN_PROCESS_RUNTIME"]
                + [str(path) for path in sorted(client.glob("*.swift"))],
                check=True,
            )
            subprocess.run(
                command + [str(path) for path in sorted(helper.glob("*.swift"))],
                check=True,
            )
            # Export again with an unrelated handler and no SDK-specific client sources.
            # This also verifies that staging removes the previous adapter's files.
            fixture = runtime / "Adapters/FixtureHost"
            fixture.mkdir()
            (fixture / "FixtureExecution.swift").write_text("""import Foundation
struct FixtureExecution: RuntimeHelperExecuting {
    func perform(_ request: RuntimeHelperRequest, isCancelled: @escaping @Sendable () -> Bool) throws -> RuntimeExecutionResult {
        RuntimeExecutionResult(data: request.request)
    }
}
""")
            (fixture / "host.json").write_text(
                '{"clientSources": [], "helperSources": ["FixtureExecution.swift"], "executionFactory": "{ _ in FixtureExecution() }"}'
            )
            subprocess.run(
                [
                    sys.executable,
                    str(runtime / "scripts/prepare-ios-host.py"),
                    "--client-output",
                    str(client),
                    "--helper-output",
                    str(helper),
                    "--host-bundle-id",
                    "org.example.unrelated.consumer",
                    "--extension-point",
                    "headlessExecution",
                    "--adapter-manifest",
                    str(fixture / "host.json"),
                ],
                check=True,
            )
            assert not (client / "CS3Contracts.swift").exists()
            assert not (client / "MediaAlignment.swift").exists()
            assert not (client / "InProcessRuntimeClient.swift").exists()
            assert not (helper / "CloudstreamHelperExecution.swift").exists()
            subprocess.run(
                command + [str(path) for path in sorted(client.glob("*.swift"))],
                check=True,
            )
            subprocess.run(
                command + [str(path) for path in sorted(helper.glob("*.swift"))],
                check=True,
            )
        print(
            "Standalone runtime verification passed; no application sources or resources were present."
        )


if __name__ == "__main__":
    main()
