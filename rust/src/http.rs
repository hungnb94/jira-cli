use ureq::Agent;

use crate::ctx::{Http, HttpResponse};

const ALLOWED_DOMAINS: [&str; 2] = ["atlassian.net", "atlassian.com"];
const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

struct Origin<'a> {
    scheme: &'a str,
    host_and_port: &'a str,
    host: String,
}

fn origin(url: &str) -> Origin<'_> {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_and_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = host_and_port
        .rsplit_once(':')
        .filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit()))
        .map_or(host_and_port, |(host, _)| host)
        .to_ascii_lowercase();
    Origin {
        scheme,
        host_and_port,
        host,
    }
}

/// Same rule as `#assertAllowedUrl` in `src/jira-client.ts`, so the token only travels over HTTPS
/// to Atlassian.
pub fn check_url(url: &str) -> Result<(), String> {
    let origin = origin(url);
    if !origin.scheme.eq_ignore_ascii_case("https") {
        return Err(format!(
            "Refusing non-HTTPS URL: {}://{}",
            origin.scheme, origin.host_and_port
        ));
    }
    let allowed = ALLOWED_DOMAINS.iter().any(|domain| {
        origin.host == *domain
            || origin
                .host
                .strip_suffix(domain)
                .is_some_and(|sub| sub.ends_with('.'))
    });
    if !allowed {
        return Err(format!("Refusing host outside allowlist: {}", origin.host));
    }
    Ok(())
}

pub fn basic_authorization(email: &str, token: &str) -> String {
    let bytes = format!("{email}:{token}").into_bytes();
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let triple = chunk.iter().enumerate().fold(0u32, |acc, (i, byte)| {
            acc | u32::from(*byte) << (16 - 8 * i)
        });
        for i in 0..4 {
            if i <= chunk.len() {
                encoded.push(char::from(BASE64[(triple >> (18 - 6 * i)) as usize & 0x3f]));
            } else {
                encoded.push('=');
            }
        }
    }
    format!("Basic {encoded}")
}

pub struct UreqHttp {
    agent: Agent,
}

impl Default for UreqHttp {
    fn default() -> Self {
        let agent = Agent::config_builder()
            .https_only(true)
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .into();
        Self { agent }
    }
}

impl Http for UreqHttp {
    fn get(&self, url: &str, basic: Option<(&str, &str)>) -> Result<HttpResponse, String> {
        check_url(url)?;
        let mut request = self.agent.get(url).header("Accept", "application/json");
        if let Some((email, token)) = basic {
            request = request.header("Authorization", basic_authorization(email, token));
        }
        let mut response = request
            .call()
            .map_err(|error| format!("GET {url} failed: {error}"))?;
        let status = response.status().as_u16();
        if (300..400).contains(&status) {
            return Err(format!(
                "GET {url} redirected (HTTP {status}); redirects are not followed"
            ));
        }
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| format!("GET {url} failed: {error}"))?;
        Ok(HttpResponse { status, body })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_atlassian_hosts_are_allowed() {
        for url in [
            "https://acme.atlassian.net/rest/api/3/myself",
            "https://api.atlassian.com/ex/jira/abc/rest/api/3/myself",
            "https://atlassian.net/x",
            "https://acme.atlassian.net:443/x",
        ] {
            assert_eq!(check_url(url), Ok(()), "{url}");
        }
        assert_eq!(
            check_url("http://acme.atlassian.net/x"),
            Err("Refusing non-HTTPS URL: http://acme.atlassian.net".to_string())
        );
        for (url, host) in [
            ("https://evil.com/x", "evil.com"),
            (
                "https://acme.atlassian.net.evil.com/x",
                "acme.atlassian.net.evil.com",
            ),
            ("https://evilatlassian.net/x", "evilatlassian.net"),
            ("https://user@evil.com/x", "evil.com"),
        ] {
            assert_eq!(
                check_url(url),
                Err(format!("Refusing host outside allowlist: {host}")),
                "{url}"
            );
        }
    }

    #[test]
    fn basic_authorization_is_base64_of_email_and_token() {
        assert_eq!(
            basic_authorization("me@example.com", "tok"),
            "Basic bWVAZXhhbXBsZS5jb206dG9r"
        );
        assert_eq!(basic_authorization("a", "b"), "Basic YTpi");
        assert_eq!(basic_authorization("a", "bc"), "Basic YTpiYw==");
    }
}
