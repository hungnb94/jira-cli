use std::io::Read;
use std::time::Duration;

use serde_json::Value;

use crate::api::transport::{read_with_retry, read_within_attempt};
use crate::ctx::{Http, MAX_GET_BODY, Request, read_get};

/// Where scoped tokens go; the cloud id follows.
pub const GATEWAY: &str = "https://api.atlassian.com/ex/jira/";

/// The id of the cloud a site lives on, which needs no login.
pub fn cloud_id(http: &dyn Http, site: &str, sleep: &dyn Fn(Duration)) -> Result<String, String> {
    let url = format!("https://{site}/_edge/tenant_info");
    let response = read_with_retry(sleep, || {
        let mut response = http.send(Request::get(&url, None, "application/json"))?;
        // One byte over the limit is enough for `read_get` to refuse the body.
        response.body = Box::new(response.body.take(MAX_GET_BODY + 1));
        read_within_attempt("GET", &url, response)
    })
    .map_err(|error| error.message)?;
    let tenant = read_get(&url, response)?;
    if !(200..300).contains(&tenant.status) {
        return Err(format!(
            "Could not resolve cloudId for {site} (HTTP {})",
            tenant.status
        ));
    }
    let tenant: Value = serde_json::from_str(&tenant.body)
        .map_err(|error| format!("Could not resolve cloudId for {site}: {error}"))?;
    tenant["cloudId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("Could not resolve cloudId for {site}"))
}
