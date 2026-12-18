"""Interpret probe receipts without promoting links into playback evidence."""


def output_count(check):
    count = check.get("output_count")
    return count if type(count) is int and count > 0 else 0


def external_input(check):
    if check.get("browser_content_attempts"):
        return "browser"
    if check.get("http_attempts") or check.get("stopped_at_external_input") is True:
        return "transport"
    return None


def partial_output(check):
    return bool(check.get("partial")) or (
        output_count(check) > 0 and external_input(check) is not None
    )


def stream_status(check):
    if not output_count(check):
        return "empty"
    return (
        "links_only"
        if check.get("input") in ("standalone", "episode")
        else "unverified"
    )


def output_status(check):
    if check.get("phase") == "streams":
        return stream_status(check)
    return "output_observed" if output_count(check) else "empty"


def episode_matches(details, target):
    return (
        type(details.get("season")) is int
        and details["season"] == target["season"]
        and type(details.get("episode")) is int
        and details["episode"] == target["number"]
        and (
            target.get("variant") is None or details.get("variant") == target["variant"]
        )
    )


def source_resolution(phases, *, from_home, target_episode=None):
    entry = "home" if from_home else "search"
    name = entry
    if phases[name]["status"] == "output_observed":
        name = (
            "details" if phases["details"]["status"] != "output_observed" else "streams"
        )
    stage_result = phases[name]
    status = stage_result["status"]
    if status == "resolved":
        status = "unverified"
    count = output_count(phases["streams"])
    if name == "streams" and status == "links_only":
        status = stream_status(stage_result)
        if status == "links_only":
            status = "resolved"
    if target_episode is not None and name == "streams":
        if (
            not episode_matches(phases["details"], target_episode)
            or stage_result.get("input") != "episode"
        ):
            name, status, count = "details", "episode_not_found", 0
    if status == "resolved":
        for phase in (entry, "details", "streams"):
            if partial_output(phases[phase]):
                name, status = phase, "partial"
                break
    result = {
        "phase": name,
        "status": status,
        "input": "home" if from_home else "title",
        "source_count": count,
        "media_prefix": "not_sampled",
        "decoded": "not_tested",
    }
    if target_episode is not None:
        result["target_episode"] = target_episode
    return result
