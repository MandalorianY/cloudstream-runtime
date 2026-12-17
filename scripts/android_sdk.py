"""Locate one SDK for pinned Android build tools without changing an override."""

import os
import sys
from pathlib import Path


def sdk_root(*required: str) -> Path:
    configured = os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT")
    if configured:
        return Path(configured)
    home = Path.home()
    defaults = (home / "Android/Sdk", home / "Library/Android/sdk")
    if sys.platform == "darwin":
        defaults = defaults[::-1]
    for root in defaults:
        if all((root / file).is_file() for file in required):
            return root
    return defaults[0]


if __name__ == "__main__":
    print(sdk_root(*sys.argv[1:]))
