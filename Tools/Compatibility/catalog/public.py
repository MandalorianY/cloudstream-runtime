"""Allowlisted public catalogs and strict snapshot coverage verification."""

from catalog.artifacts import archive_for, read_json

REPOSITORIES = {
    "fstream": "https://codeberg.org/Hannibal/cloudstream-fstream/raw/branch/builds/repo.json",
    "german-providers": "https://raw.githubusercontent.com/Bnyro/GermanProviders/refs/heads/master/repo.json",
    "dogior": "https://raw.githubusercontent.com/doGior/doGiorsHadEnough/refs/heads/builds/repo.json",
    "recloudstream": "https://raw.githubusercontent.com/recloudstream/extensions/master/repo.json",
    "streamcraftlabs": "https://raw.githubusercontent.com/streamcraftlabs/cloudstream-plugin/builds/repo.json",
    "cs-karma": "https://raw.githubusercontent.com/Kraptor123/Cs-Karma/master/repo.json",
    "phisher98": "https://raw.githubusercontent.com/phisher98/cloudstream-extensions-phisher/builds/repo.json",
}


def verified(folder):
    catalog = read_json(folder / "catalog-index.json")
    rows = read_json(folder / "download-index.json")
    if (
        not rows
        or len(rows) != len(catalog)
        or {r["url"] for r in rows} != set(catalog)
    ):
        raise ValueError("Incomplete catalog")
    for row in rows:
        entries = catalog[row["url"]]
        if (
            row["status"] != "downloaded"
            or not entries
            or any(
                item.get("fileHash") != "sha256-" + row["sha256"] for item in entries
            )
        ):
            raise ValueError("Missing or unverified download")
        if archive_for(row, folder, catalog).name != row["file"]:
            raise ValueError("Unexpected package filename")
    return {r["sha256"] for r in rows}
