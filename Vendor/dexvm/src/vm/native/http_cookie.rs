use crate::vm::object::{CookieScope, Native};

pub(crate) const MAX_DATE: i64 = 253_402_300_799_999;

pub(crate) fn parse(url: &str, header: &str, now: i64) -> Option<Native> {
    let (_, host, request_path) = url_scope(url)?;
    let mut parts = header.split(';');
    let (name, value) = parts.next()?.split_once('=')?;
    let name = name.trim();
    let value = value.trim();
    if name.is_empty()
        || [name, value]
            .iter()
            .any(|text| text.bytes().any(|byte| !(b' '..=b'~').contains(&byte)))
    {
        return None;
    }

    let mut scope = CookieScope {
        declared_domain: None,
        host,
        path: request_path
            .rsplit_once('/')
            .map_or("/", |(path, _)| if path.is_empty() { "/" } else { path })
            .into(),
        secure: false,
    };
    let mut expires_at = MAX_DATE;
    let mut max_age = None;
    for attribute in parts {
        let (key, value) = attribute.split_once('=').unwrap_or((attribute, ""));
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "secure" => scope.secure = true,
            "path" if value.starts_with('/') => scope.path = value.into(),
            "domain" => {
                let domain = value.trim_start_matches('.').to_ascii_lowercase();
                if scope.host != domain
                    && !scope
                        .host
                        .strip_suffix(&domain)
                        .is_some_and(|prefix| prefix.ends_with('.'))
                {
                    return None;
                }
                scope.declared_domain = Some(domain);
                // Keep guest-parsed cookies on their issuing host. The native
                // cookie store owns domain matching and public-suffix policy.
            }
            "expires" => {
                if let Some(date) = expires_date(value) {
                    expires_at = date;
                }
            }
            "max-age" => {
                if let Some(seconds) = max_age_seconds(value) {
                    max_age = Some(seconds);
                }
            }
            _ => {}
        }
    }
    if let Some(seconds) = max_age {
        expires_at = if seconds <= 0 {
            i64::MIN
        } else {
            now.saturating_add(seconds.saturating_mul(1000))
                .min(MAX_DATE)
        };
    }
    Some(Native::Cookie {
        name: name.into(),
        value: value.into(),
        expires_at,
        scope: Some(Box::new(scope)),
    })
}

pub(crate) fn matches(scope: &CookieScope, url: &str) -> bool {
    eligible(url, &scope.host, &scope.path, scope.secure, false)
}

/// Only narrow candidates already accepted by the owning jar (including its
/// public-suffix and partition rules). Never infer a domain grant from a host.
pub fn eligible(url: &str, domain: &str, path: &str, secure: bool, subdomains: bool) -> bool {
    let Some((scheme, host, target)) = url_scope(url) else {
        return false;
    };
    if !matches!(scheme.as_str(), "http" | "https")
        || (secure && scheme != "https")
        || !path.starts_with('/')
    {
        return false;
    }
    let domain = domain.trim_start_matches('.').to_ascii_lowercase();
    let exact = host == domain;
    let child = subdomains
        && !domain.is_empty()
        && domain.contains('.')
        && host.parse::<std::net::IpAddr>().is_err()
        && host
            .strip_suffix(&domain)
            .is_some_and(|prefix| prefix.ends_with('.'));
    (exact || child)
        && target
            .strip_prefix(path)
            .is_some_and(|rest| rest.is_empty() || path.ends_with('/') || rest.starts_with('/'))
}

fn url_scope(url: &str) -> Option<(String, String, String)> {
    let origin = super::http::origin(url)?;
    let (_, _, path, _) = http_url_parts(url)?;
    Some((
        origin.scheme,
        origin.host,
        if path.is_empty() { "/".into() } else { path },
    ))
}

#[test]
fn domain_permission_does_not_expand_host_only_cookies() {
    let url = "https://child.example.org/media/one";
    assert!(!eligible(url, "example.org", "/media", true, false));
    assert!(eligible(url, ".example.org", "/media", true, true));
    assert!(!eligible(url, ".org", "/", false, true));
    assert!(!eligible(url, "other.example.org", "/", false, true));
    assert!(!eligible(url, ".example.org", "/med", true, true));
}

fn max_age_seconds(value: &str) -> Option<i64> {
    if let Ok(seconds) = value.parse() {
        return Some(seconds);
    }
    let digits = value.strip_prefix('-').unwrap_or(value);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(if value.starts_with('-') {
        i64::MIN
    } else {
        i64::MAX
    })
}

pub(super) fn expires_date(value: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let (mut day, mut month, mut year, mut time) = (None, None, None, None);
    for token in value.split(|c: char| !c.is_ascii_alphanumeric() && c != ':') {
        if time.is_none() && token.contains(':') {
            let mut fields = token.split(':').map(str::parse::<u8>);
            if let (Some(Ok(hour)), Some(Ok(minute)), Some(Ok(second)), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            {
                time = Some((hour, minute, second));
            }
        } else if let Ok(number) = token.parse::<i32>() {
            if day.is_none() && token.len() <= 2 {
                day = Some(number);
            } else if year.is_none() && (2..=4).contains(&token.len()) {
                year = Some(number);
            }
        } else if month.is_none() {
            month = MONTHS
                .iter()
                .position(|name| {
                    token
                        .get(..3)
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(name))
                })
                .map(|index| index as u8 + 1);
        }
    }
    let (hour, minute, second) = time?;
    let (day, month, raw_year) = (day?, month?, year?);
    let year = match raw_year {
        0..=69 => 2000 + raw_year,
        70..=99 => 1900 + raw_year,
        _ => raw_year,
    };
    if year < 1601 {
        return None;
    }
    let date =
        time::Date::from_calendar_date(year, month.try_into().ok()?, day.try_into().ok()?).ok()?;
    let utc = date.with_hms(hour, minute, second).ok()?.assume_utc();
    Some(utc.unix_timestamp() * 1_000)
}

#[test]
fn cookie_dates_validate_leap_days_and_legacy_years() {
    assert_eq!(expires_date("01-Jan-70 00:00:00 GMT"), Some(0));
    assert_eq!(expires_date("31 Dec 1969 23:59:59 GMT"), Some(-1000));
    assert_eq!(
        expires_date("29 Feb 00 00:00:00 GMT"),
        Some(951_782_400_000)
    );
    assert_eq!(expires_date("29 Feb 1900 00:00:00 GMT"), None);
    assert_eq!(expires_date("01 Jan 2000 24:00:00 GMT"), None);
    assert_eq!(expires_date("31 Dec 1600 23:59:59 GMT"), None);
}

pub(crate) fn http_url_parts(url: &str) -> Option<(String, String, String, String)> {
    let scheme_end = url.find("://")? + 3;
    let scheme = url[..scheme_end - 3].to_string();
    let rest = &url[scheme_end..];
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = rest[..auth_end].to_string();
    let rest = &rest[auth_end..];
    let suffix_at = rest.find(['?', '#']).unwrap_or(rest.len());
    let path = rest[..suffix_at].to_string();
    let suffix = rest[suffix_at..].to_string();
    Some((scheme, authority, path, suffix))
}
