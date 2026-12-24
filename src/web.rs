//! HTTPS with the operating system's TLS library and certificates.
use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// RetroAchievements refuses some default client names; this one carries nothing about the user.
pub const USER_AGENT: &str = "rom-identifier/1.0";

static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
        .user_agent(USER_AGENT)
        .timeout_global(Some(Duration::from_secs(600)))
        .timeout_connect(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into()
});

fn err(e: ureq::Error) -> crate::Error {
    crate::Error::Network(e.to_string())
}

pub struct Head {
    pub status: u16,
    pub content_type: String,
    pub last_modified: Option<String>,
}

pub fn head(url: &str) -> crate::Result<Head> {
    let r = AGENT.head(url).call().map_err(err)?;
    let h = |k: &str| r.headers().get(k).and_then(|v| v.to_str().ok()).map(String::from);
    Ok(Head { status: r.status().as_u16(), content_type: h("content-type").unwrap_or_default(), last_modified: h("last-modified") })
}

fn ok(status: u16, url: &str) -> crate::Result<()> {
    if (200..300).contains(&status) { Ok(()) } else { Err(crate::Error::Network(format!("{url}: HTTP {status}"))) }
}

/// The start of a document: (status, up to `limit` bytes).
pub fn get_prefix(url: &str, limit: u64) -> crate::Result<(u16, Vec<u8>)> {
    let r = AGENT.get(url).call().map_err(err)?;
    let status = r.status().as_u16();
    let mut out = Vec::new();
    r.into_body().into_reader().take(limit).read_to_end(&mut out)?;
    Ok((status, out))
}

pub fn get_text(url: &str) -> crate::Result<String> {
    let mut r = AGENT.get(url).call().map_err(err)?;
    ok(r.status().as_u16(), url)?;
    r.body_mut().with_config().limit(256 << 20).read_to_string().map_err(err)
}

/// GET with a RetroAchievements API key: (status, Retry-After seconds, body). The key goes in a
/// header, so that it stays out of logged addresses.
pub fn get_with_key(url: &str, key: &str) -> crate::Result<(u16, Option<u64>, String)> {
    let mut r = AGENT.get(url).header("X-API-Key", key).header("Accept", "application/vnd.api+json").call().map_err(err)?;
    let status = r.status().as_u16();
    let retry = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok());
    let body = r.body_mut().with_config().limit(64 << 20).read_to_string().map_err(err)?;
    Ok((status, retry, body))
}

/// Save a download to `path`; returns its Last-Modified header.
pub fn download(url: &str, path: &Path) -> crate::Result<Option<String>> {
    let r = AGENT.get(url).call().map_err(err)?;
    ok(r.status().as_u16(), url)?;
    let date = r.headers().get("last-modified").and_then(|v| v.to_str().ok()).map(String::from);
    let mut f = std::fs::File::create(path)?;
    std::io::copy(&mut r.into_body().into_reader(), &mut f)?;
    Ok(date)
}

/// RFC 7231 date ("Wed, 21 Oct 2015 07:28:00 GMT") -> seconds since 1970.
pub fn parse_http_date(s: &str) -> Option<i64> {
    let p: Vec<&str> = s.split_whitespace().collect();
    let [_, day, mon, year, time, _] = p.as_slice() else { return None };
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let m = months.iter().position(|x| x == mon)? as i64 + 1;
    let (d, y): (i64, i64) = (day.parse().ok()?, year.parse().ok()?);
    let t: Vec<i64> = time.split(':').map(|v| v.parse().ok()).collect::<Option<_>>()?;
    // days from civil (Howard Hinnant)
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    Some(days * 86400 + t.first()? * 3600 + t.get(1)? * 60 + t.get(2)?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn date() {
        assert_eq!(super::parse_http_date("Wed, 21 Oct 2015 07:28:00 GMT"), Some(1445412480));
    }
}
