"""Allowlisted public catalogs and strict snapshot coverage verification."""

from catalog.artifacts import archive_for, read_json

REPOSITORIES = {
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
