use super::*;
use dexvm::vm::native::http::{checked_request, HttpData};
use serde_json::{json, Value};
pub(super) fn search(q: &str, filter: &str) -> String {
    let mut url = format!("{BASE}/results?search_query=");
    for b in q.bytes() {
        if b.is_ascii_alphanumeric() {
            url.push(b as char)
        } else {
            url.push_str(&format!("%{b:02X}"))
        }
    }
    url.push_str(match filter.to_ascii_lowercase().as_str() {
        "videos" => "&sp=EgIQAQ%3D%3D",
        "channels" => "&sp=EgIQAg%3D%3D",
        "playlists" => "&sp=EgIQAw%3D%3D",
        "shorts" => "&sp=EgIQCQ%3D%3D",
        _ => "",
    });
    url
}
pub(super) fn kiosk_url(q: &str) -> Option<String> {
    if q.starts_with(BASE) {
        return Some(q.into());
    }
    Some(format!(
        "{BASE}/{}",
        match q.to_ascii_lowercase().as_str() {
            "live" => "live",
            "gaming" | "trending_gaming" => "gaming",
            "trending" => "feed/trending",
            "trending_music" | "music" => "music",
            "trending_movies_and_shows" => "feed/storefront",
            "trending_podcasts_episodes" => "podcasts",
            _ => return None,
        }
    ))
}
fn text(v: &Value) -> String {
    for t in [v, &v["simpleText"], &v["content"]] {
        if let Some(s) = t.as_str() {
            return s.into();
        }
    }
    v["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x["text"].as_str())
        .collect()
}
fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(o) => o.get(key).or_else(|| o.values().find_map(|x| find(x, key))),
        Value::Array(a) => a.iter().find_map(|x| find(x, key)),
        _ => None,
    }
}
fn first(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .filter_map(|k| v.pointer(k))
        .map(text)
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}
fn picture_urls(v: &Value, keys: &[&str]) -> Vec<String> {
    keys.iter()
        .filter_map(|key| v.pointer(key))
        .map(player::images)
        .find(|p| !p.is_empty())
        .unwrap_or_default()
}

fn pictures(vm: &mut Vm, v: &Value, keys: &[&str]) -> ResultValue {
    images(vm, &picture_urls(v, keys))
}

fn banner_urls(header: &Value) -> Vec<String> {
    let stills = picture_urls(
        header,
        &[
            "/c4TabbedHeaderRenderer/banner",
            "/pageHeaderRenderer/content/pageHeaderViewModel/banner/imageBannerViewModel/image",
        ],
    );
    if !stills.is_empty() {
        return stills;
    }
    // A cinematic banner can expose only a playback command. Never use its stream URL.
    header.pointer(concat!(
        "/pageHeaderRenderer/content/pageHeaderViewModel/background/cinematicContainerViewModel",
        "/videoBannerViewModel/videoBannerViewModel/playbackCommand/innertubeCommand/watchEndpoint/videoId"
    )).and_then(Value::as_str)
        .and_then(client::checked_video_id)
        .map(|id| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"))
        .into_iter().collect()
}

fn header_artwork(vm: &mut Vm, data: &Value, kind: Kind) -> Result<(JValue, JValue), NatErr> {
    let avatars = picture_urls(
        data,
        &[
            "/metadata/channelMetadataRenderer/avatar",
            "/header/c4TabbedHeaderRenderer/avatar",
            concat!(
                "/header/pageHeaderRenderer/content/pageHeaderViewModel/image/",
                "decoratedAvatarViewModel/avatar/avatarViewModel/image"
            ),
        ],
    );
    let banners = banner_urls(&data["header"]);
    let cover = if kind == Kind::Channel && banners.is_empty() {
        &avatars
    } else {
        &banners
    };
    Ok((images(vm, &avatars)?, images(vm, cover)?))
}

/// A video renderer explicitly carries a regular VOD time badge. No title,
/// duration, URL shape or absence of a live badge makes a card a VOD by itself.
fn has_vod_badge(v: &Value) -> bool {
    if v["isLive"] == true
        || !v["upcomingEventData"].is_null()
        || v["badges"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|b| b["metadataBadgeRenderer"]["style"] == "BADGE_STYLE_TYPE_LIVE_NOW")
    {
        return false;
    }
    let mut time = v["thumbnailOverlays"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| o.get("thumbnailOverlayTimeStatusRenderer"));
    time.next().is_some_and(|badge| badge["style"] == "DEFAULT") && time.next().is_none()
}

#[derive(Default)]
struct Listing {
    items: Vec<JValue>,
    tabs: Vec<JValue>,
    token: Option<String>,
}
impl Listing {
    fn item(&mut self, vm: &mut Vm, v: &Value) -> Result<(), NatErr> {
        let ty = match v["contentType"].as_str() {
            Some("LOCKUP_CONTENT_TYPE_VIDEO") => 0,
            Some("LOCKUP_CONTENT_TYPE_PLAYLIST") => 1,
            Some("LOCKUP_CONTENT_TYPE_CHANNEL") => 2,
            _ if v["videoId"].is_string()
                || v["onTap"]["innertubeCommand"]["reelWatchEndpoint"]["videoId"].is_string() =>
            {
                0
            }
            _ if v["playlistId"].is_string() => 1,
            _ if v["channelId"].is_string() => 2,
            _ => return Ok(()),
        };
        let id = first(
            v,
            &[
                "/contentId",
                "/videoId",
                "/playlistId",
                "/channelId",
                "/onTap/innertubeCommand/reelWatchEndpoint/videoId",
            ],
        );
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Ok(());
        }
        let name = first(
            v,
            &[
                "/title",
                "/metadata/lockupMetadataViewModel/title",
                "/overlayMetadata/primaryText",
                "/headline",
            ],
        );
        if name.is_empty() {
            return Ok(());
        }
        let kind = singleton(vm, TYPE, TYPES[ty], TYPE)?;
        let title = vm.alloc_string(&name);
        let thumbs = pictures(
            vm,
            v,
            &[
                "/thumbnail",
                "/contentImage/thumbnailViewModel/image",
                "/contentImage/collectionThumbnailViewModel/primaryThumbnail/thumbnailViewModel/image",
                "/thumbnailViewModel/image",
                "/thumbnailViewModel/thumbnailViewModel/image",
            ],
        )?;
        let path = ["watch?v=", "playlist?list=", "channel/"][ty];
        let url = vm.alloc_string(&format!("{BASE}/{path}{id}"));
        let length=first(v,&["/lengthSeconds","/lengthText","/contentImage/thumbnailViewModel/overlays/0/thumbnailBottomOverlayViewModel/badges/0/thumbnailBadgeViewModel/text"]);
        let duration = length
            .split(':')
            .try_fold(0i64, |acc, n| {
                acc.checked_mul(60)?.checked_add(n.parse().ok()?)
            })
            .unwrap_or(-1);
        let short = find(v, "reelWatchEndpoint").is_some()
            || find(v, "style").and_then(Value::as_str) == Some("SHORTS");
        let k = [Kind::Stream, Kind::Playlist, Kind::Channel][ty];
        self.items.push(object(
            vm,
            &k.class("InfoItem"),
            vec![
                kind,
                title,
                thumbs,
                url,
                JValue::Long(duration),
                JValue::Int(short as i32),
                JValue::Int(i32::from(k == Kind::Stream && !short && has_vod_badge(v))),
            ],
        )?);
        Ok(())
    }
    fn walk(&mut self, vm: &mut Vm, v: &Value) -> Result<(), NatErr> {
        if let Some(a) = v.as_array() {
            for x in a {
                self.walk(vm, x)?
            }
        }
        if let Some(o) = v.as_object() {
            for (key, x) in o {
                match key.as_str() {
                    "videoRenderer"
                    | "gridVideoRenderer"
                    | "playlistVideoRenderer"
                    | "playlistRenderer"
                    | "gridPlaylistRenderer"
                    | "channelRenderer"
                    | "gridChannelRenderer"
                    | "lockupViewModel"
                    | "shortsLockupViewModel"
                    | "reelItemRenderer" => {
                        if self.items.len() < 128 {
                            self.item(vm, x)?
                        }
                    }
                    "tabRenderer" => {
                        if let Some(path) = x
                            .pointer("/endpoint/commandMetadata/webCommandMetadata/url")
                            .and_then(Value::as_str)
                            .filter(|s| s.starts_with('/'))
                        {
                            let url = vm.alloc_string(&format!("{BASE}{path}"));
                            self.tabs.push(object(vm, HANDLER, vec![url])?);
                        }
                        self.walk(vm, &x["content"])?;
                    }
                    "continuationItemRenderer" => {
                        if let Some(t) = find(x, "continuationCommand")
                            .and_then(|c| c["token"].as_str())
                            .filter(|s| s.len() <= 32768)
                        {
                            self.token = Some(t.into())
                        }
                    }
                    "secondaryContents"
                    | "trackingParams"
                    | "adSlotRenderer"
                    | "promotedVideoRenderer" => (),
                    _ => self.walk(vm, x)?,
                }
            }
        }
        Ok(())
    }
}
fn parse(body: &str, next: bool) -> Option<Value> {
    let data = if next {
        body
    } else {
        body.split_once("ytInitialData = ")?.1
    };
    serde_json::Deserializer::from_str(data)
        .into_iter::<Value>()
        .next()?
        .ok()
}
fn region(vm: &Vm, e: JValue, i: usize, default: &str) -> String {
    vm.str_of_jvalue(slot(vm, e, i))
        .filter(|s| {
            (2..=10).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-')
        })
        .unwrap_or_else(|| default.into())
}
pub(super) fn request(vm: &mut Vm, e: JValue, k: Kind, next: bool) -> ResultValue {
    const LIMIT: usize = 3 * 1024 * 1024;
    vm.execution
        .check_allocation(LIMIT)
        .map_err(NatErr::Fatal)?;
    let mut url = vm.str_of_jvalue(slot(vm, e, 0)).unwrap_or_default();
    let hl = region(vm, e, 1, "en");
    let gl = region(vm, e, 2, "US");
    let mut version = vm.str_of_jvalue(slot(vm, e, 3)).unwrap_or_default();
    let mut headers = vec![("Accept-Language".into(), hl.clone())];
    headers.push(("User-Agent".into(),"Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15".into()));
    let body = if next {
        let api = if k == Kind::Search {
            "search"
        } else {
            "browse"
        };
        let payload = json!({"context":{"client":{"clientName":"WEB","clientVersion":version,"hl":hl,"gl":gl}},"continuation":url});
        url = format!("{BASE}/youtubei/v1/{api}?prettyPrint=false");
        headers.push(("Content-Type".into(), "application/json".into()));
        Some(payload.to_string().into_bytes())
    } else {
        let path = [
            "https://www.youtube.com/",
            "https://youtube.com/",
            "https://m.youtube.com/",
        ]
        .iter()
        .find_map(|p| url.strip_prefix(p))
        .ok_or_else(|| unavailable(vm, "invalid catalog URL"))?;
        let sep = if path.contains('?') { '&' } else { '?' };
        url = format!("{BASE}/{path}{sep}hl={hl}&gl={gl}");
        None
    };
    let resp = checked_request(
        vm,
        HttpData {
            url,
            method: if next { "POST" } else { "GET" }.into(),
            headers,
            body,
            connect_timeout_ms: None,
            read_timeout_ms: None,
            proxy: None,
            follow_redirects: Some(true),
            use_caches: Some(false),
            pool_epoch: 0,
            client_identity: Vec::new(),
        },
    )?;
    let bytes = resp.body.unwrap_or_default();
    if resp.code != 200 || bytes.len() > LIMIT {
        return Err(unavailable(vm, "catalog request failed"));
    }
    let raw =
        std::str::from_utf8(&bytes).map_err(|_| unavailable(vm, "invalid catalog encoding"))?;
    if !next {
        version = raw
            .split_once("\"INNERTUBE_CLIENT_VERSION\":\"")
            .and_then(|(_, s)| s.split('"').next())
            .filter(|s| s.len() < 64)
            .unwrap_or_default()
            .into();
    }
    let data = parse(raw, next).ok_or_else(|| unavailable(vm, "invalid catalog data"))?;
    drop(bytes);
    if data.get("error").is_some()
        || data["alerts"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x["alertRenderer"]["type"] == "ERROR"))
    {
        return Err(unavailable(vm, "catalog unavailable"));
    }
    let mut list = Listing::default();
    for key in [
        "contents",
        "onResponseReceivedActions",
        "onResponseReceivedCommands",
        "continuationContents",
    ] {
        list.walk(vm, &data[key])?
    }
    let items = object(vm, LIST, list.items)?;
    let cursor = if let Some(t) = list.token {
        let tok = vm.alloc_string(&t);
        let ver = vm.alloc_string(&version);
        object(
            vm,
            PAGE,
            vec![
                tok,
                slot(vm, e, 1),
                slot(vm, e, 2),
                ver,
                JValue::Int(k as i32),
            ],
        )?
    } else {
        JValue::Null
    };
    if next {
        return object(vm, ITEMS, vec![items, cursor]);
    }
    let header = &data["header"];
    let title = first(
        &data,
        &[
            "/metadata/channelMetadataRenderer/title",
            "/metadata/playlistMetadataRenderer/title",
            "/header/playlistHeaderRenderer/title",
            "/header/pageHeaderRenderer/pageTitle",
            "/header/c4TabbedHeaderRenderer/title",
            "/header/feedTabbedHeaderRenderer/title",
        ],
    );
    let name = vm.alloc_string(&title);
    let desc = first(
        &data,
        &[
            "/metadata/channelMetadataRenderer/description",
            "/metadata/playlistMetadataRenderer/description",
            "/header/playlistHeaderRenderer/descriptionText",
        ],
    );
    let desc = if k == Kind::Playlist {
        description(vm, &desc)?
    } else {
        vm.alloc_string(&desc)
    };
    let (avatars, banners) = header_artwork(vm, &data, k)?;
    let mut thumbnails = pictures(
        vm,
        header,
        &[
            "/playlistHeaderRenderer/playlistHeaderBanner/heroPlaylistThumbnailRenderer/thumbnail",
            "/pageHeaderRenderer/content/pageHeaderViewModel/image/heroImageViewModel/image",
        ],
    )?;
    if slot(vm, thumbnails, 0).is_null() && k == Kind::Playlist {
        let first = slot(vm, items, 0);
        if !first.is_null() {
            thumbnails = slot(vm, first, 2)
        }
    }
    let tabs = object(vm, LIST, list.tabs)?;
    let count = find(header, "subscriberCountText")
        .map(text)
        .and_then(|s| {
            s.split_whitespace()
                .next()?
                .replace(',', "")
                .parse::<i64>()
                .ok()
        })
        .unwrap_or(-1);
    let owner = vm.alloc_string(&first(
        header,
        &[
            "/playlistHeaderRenderer/ownerText",
            "/playlistHeaderRenderer/ownerName",
        ],
    ));
    let icons=pictures(vm,&data,&["/sidebar/playlistSidebarRenderer/items/1/playlistSidebarSecondaryInfoRenderer/videoOwner/videoOwnerRenderer/thumbnail"])?;
    object(
        vm,
        &k.class("Info"),
        vec![
            items,
            cursor,
            name,
            desc,
            avatars,
            banners,
            thumbnails,
            tabs,
            JValue::Long(count),
            owner,
            icons,
        ],
    )
}

#[test]
fn catalog_uses_the_nested_short_thumbnail_without_affecting_regular_videos() {
    let mut runtime = crate::Runtime::prepare(
        include_bytes!("../../../../../Tests/Fixtures/custom-settings.cs3"),
        crate::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let mut listing = Listing::default();
    let contents = json!([
        {"videoRenderer": {
            "videoId": "regular_123",
            "title": {"simpleText": "Regular video"},
            "thumbnail": {"thumbnails": [{"url": "https://i.ytimg.com/vi/regular_123/poster.jpg"}]}
        }},
        {"shortsLockupViewModel": {
            "onTap": {"innertubeCommand": {"reelWatchEndpoint": {"videoId": "shorts_1234"}}},
            "overlayMetadata": {"primaryText": {"content": "Short video"}},
            "thumbnailViewModel": {"thumbnailViewModel": {"image": {"sources": [
                {"url": "https://i.ytimg.com/vi/shorts_1234/poster.jpg"}
            ]}}}
        }}
    ]);
    listing.walk(vm, &contents).unwrap();
    assert_eq!(listing.items.len(), 2);
    for (item, expected) in listing.items.into_iter().zip([
        "https://i.ytimg.com/vi/regular_123/poster.jpg",
        "https://i.ytimg.com/vi/shorts_1234/poster.jpg",
    ]) {
        let artwork = slot(vm, slot(vm, slot(vm, item, 2), 0), 0);
        assert_eq!(vm.str_of_jvalue(artwork).as_deref(), Some(expected));
    }
}

#[test]
fn channel_video_banner_uses_only_the_banner_watch_id() {
    let mut header = json!({"pageHeaderRenderer":{"content":{"pageHeaderViewModel":{
        "background":{"cinematicContainerViewModel":{"videoBannerViewModel":{"videoBannerViewModel":{
            "playbackCommand":{"innertubeCommand":{"watchEndpoint":{"videoId":"video_12345"}}}
        }}}}
    }}}});
    assert_eq!(
        banner_urls(&header),
        ["https://i.ytimg.com/vi/video_12345/hqdefault.jpg"]
    );
    let model = &mut header["pageHeaderRenderer"]["content"]["pageHeaderViewModel"];
    model["banner"] =
        json!({"imageBannerViewModel":{"image":{"sources":[{"url":"//cdn.example/header"}]}}});
    assert_eq!(banner_urls(&header), ["https://cdn.example/header"]);
    let model = &mut header["pageHeaderRenderer"]["content"]["pageHeaderViewModel"];
    model["banner"] = Value::Null;
    model["background"]["cinematicContainerViewModel"]["videoBannerViewModel"]
        ["videoBannerViewModel"]["playbackCommand"]["innertubeCommand"]["watchEndpoint"]
        ["videoId"] = json!("invalid/123");
    assert!(banner_urls(&header).is_empty());
    assert!(banner_urls(&json!({"watchEndpoint":{"videoId":"other_12345"}})).is_empty());
}

#[test]
fn missing_banner_uses_the_channel_avatar_but_not_for_playlists() {
    let mut runtime = crate::Runtime::prepare(
        include_bytes!("../../../../../Tests/Fixtures/custom-settings.cs3"),
        crate::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let image = json!({"sources":[{"url":"//cdn.example/avatar"}]});
    let avatar = json!({"decoratedAvatarViewModel":{"avatar":{"avatarViewModel":{"image":image}}}});
    let mut data = json!({"header":{"pageHeaderRenderer":{"content":{"pageHeaderViewModel":{"image":avatar}}}}});
    let (avatars, banners) = header_artwork(vm, &data, Kind::Channel).unwrap();
    for list in [avatars, banners] {
        let url = slot(vm, slot(vm, list, 0), 0);
        assert_eq!(
            vm.str_of_jvalue(url).as_deref(),
            Some("https://cdn.example/avatar")
        );
    }
    let (_, banners) = header_artwork(vm, &data, Kind::Playlist).unwrap();
    assert!(slot(vm, banners, 0).is_null());
    data["header"]["c4TabbedHeaderRenderer"] =
        json!({"banner":{"thumbnails":[{"url":"https://cdn.example/legacy"}]}});
    let (_, banners) = header_artwork(vm, &data, Kind::Channel).unwrap();
    let url = slot(vm, slot(vm, banners, 0), 0);
    assert_eq!(
        vm.str_of_jvalue(url).as_deref(),
        Some("https://cdn.example/legacy")
    );
}
