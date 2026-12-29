use std::cell::OnceCell;
use std::io;
use std::time::Duration;

use ureq::{Agent, SendBody};

use crate::ctx::{Http, RawResponse, Request, SendError, SendErrorKind};
use crate::update::release::check_github_url;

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

const JSON: &str = "application/json";
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// The agent is built on first use, so a command without a request never sets up TLS.
#[derive(Default)]
pub struct UreqHttp {
    agent: OnceCell<Agent>,
}

/// No timeout covers a whole exchange or body, so a large file is only cut when it stalls.
fn new_agent() -> Agent {
    Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_resolve(Some(RESOLVE_TIMEOUT))
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_recv_response(Some(RESPONSE_TIMEOUT))
        .timeout_per_read(Some(IDLE_TIMEOUT))
        .timeout_per_write(Some(IDLE_TIMEOUT))
        .build()
        .into()
}

/// `None` lets ureq ask for gzip and unpack it. Files are asked for as they are, so the bytes on
/// disk and the size limit apply to the same thing.
fn accept_encoding(accept: &str) -> Option<&'static str> {
    (accept != JSON).then_some("identity")
}

/// Signed media URLs carry credentials in the query, so messages only show origin and path.
pub fn without_query(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or_default()
}

fn kind_of(error: &ureq::Error) -> SendErrorKind {
    match error {
        ureq::Error::BadUri(_) | ureq::Error::Http(_) | ureq::Error::RequireHttpsOnly(_) => {
            SendErrorKind::Refused
        }
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => SendErrorKind::NotSent,
        ureq::Error::Io(source) if source.kind() == io::ErrorKind::ConnectionRefused => {
            SendErrorKind::NotSent
        }
        ureq::Error::Timeout(_) => SendErrorKind::TimedOut,
        _ => SendErrorKind::Interrupted,
    }
}

impl Http for UreqHttp {
    fn send(&self, request: Request) -> Result<RawResponse, SendError> {
        check_url(request.url)
            .or_else(|_| check_github_url(request.url))
            .map_err(|message| SendError {
                kind: SendErrorKind::Refused,
                message,
            })?;
        let failed = |error: ureq::Error| SendError {
            kind: kind_of(&error),
            message: format!(
                "{} {} failed: {error}",
                request.method,
                without_query(request.url)
            ),
        };
        let mut builder = ureq::http::Request::builder()
            .method(request.method)
            .uri(request.url)
            .header("Accept", request.accept);
        if let Some(encoding) = accept_encoding(request.accept) {
            builder = builder.header("Accept-Encoding", encoding);
        }
        if let Some((email, token)) = request.basic {
            builder = builder.header("Authorization", basic_authorization(email, token));
        }
        for (name, value) in request.headers {
            builder = builder.header(*name, *value);
        }
        let agent = self.agent.get_or_init(new_agent);
        let response = match request.body {
            None => {
                let built = builder.body(()).map_err(|error| failed(error.into()))?;
                agent.run(built)
            }
            Some(body) => {
                // An explicit Content-Length keeps ureq from switching to chunked encoding.
                let built = builder
                    .header("Content-Length", body.len.to_string())
                    .body(SendBody::from_owned_reader(body.reader))
                    .map_err(|error| failed(error.into()))?;
                agent.run(built)
            }
        }
        .map_err(failed)?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_string(),
                    String::from_utf8_lossy(value.as_bytes()).into_owned(),
                )
            })
            .collect();
        Ok(RawResponse {
            status,
            headers,
            body: Box::new(response.into_body().into_reader()),
        })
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
    fn errors_are_classified_by_how_far_the_request_got() {
        let io_error = |kind| ureq::Error::Io(io::Error::from(kind));
        for (error, kind) in [
            (ureq::Error::BadUri("x".to_string()), SendErrorKind::Refused),
            (ureq::Error::HostNotFound, SendErrorKind::NotSent),
            (ureq::Error::ConnectionFailed, SendErrorKind::NotSent),
            (
                io_error(io::ErrorKind::ConnectionRefused),
                SendErrorKind::NotSent,
            ),
            (
                ureq::Error::Timeout(ureq::Timeout::RecvResponse),
                SendErrorKind::TimedOut,
            ),
            (
                io_error(io::ErrorKind::ConnectionReset),
                SendErrorKind::Interrupted,
            ),
        ] {
            assert_eq!(kind_of(&error), kind, "{error}");
        }
    }

    #[test]
    fn only_json_requests_may_be_compressed() {
        assert_eq!(accept_encoding("application/json"), None);
        assert_eq!(accept_encoding("*/*"), Some("identity"));
    }

    #[test]
    fn the_agent_limits_each_phase_but_not_the_whole_exchange() {
        let agent = new_agent();
        let config = agent.config();
        let timeouts = config.timeouts();
        assert_eq!(timeouts.resolve, Some(RESOLVE_TIMEOUT));
        assert_eq!(timeouts.connect, Some(CONNECT_TIMEOUT));
        assert_eq!(timeouts.recv_response, Some(RESPONSE_TIMEOUT));
        assert_eq!(config.timeout_per_read(), Some(IDLE_TIMEOUT));
        assert_eq!(config.timeout_per_write(), Some(IDLE_TIMEOUT));
        assert_eq!(
            (timeouts.global, timeouts.per_call),
            (None, None),
            "a large download must not be cut off"
        );
        assert_eq!((timeouts.send_body, timeouts.recv_body), (None, None));
    }

    #[test]
    fn a_client_that_sends_nothing_builds_no_agent() {
        assert!(UreqHttp::default().agent.get().is_none());
    }

    #[test]
    fn without_query_drops_query_and_fragment() {
        assert_eq!(
            without_query("https://media.atlassian.com/f?token=abc#x"),
            "https://media.atlassian.com/f"
        );
        assert_eq!(
            without_query("https://a.atlassian.net/x"),
            "https://a.atlassian.net/x"
        );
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
