use super::input::operand;
use super::shared::connect;
use crate::api::keys::issue_key_or_id;
use crate::api::request::ApiRequest;
use crate::args::ParsedArgs;
use crate::cli_error::CliError;
use crate::ctx::Ctx;
use crate::render;

pub fn list(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let issue = issue_key_or_id(operand(args, 0, "<KEY>")?)?;
    let mut request = ApiRequest::get(format!("/rest/api/3/issue/{issue}/transitions"));
    for (option, parameter) in [("expand", "expand"), ("transition-id", "transitionId")] {
        if let Some(value) = args.value(option) {
            request = request.with(parameter, value);
        }
    }
    for (option, parameter) in [
        ("include-unavailable", "includeUnavailableTransitions"),
        ("skip-remote-only", "skipRemoteOnlyCondition"),
        ("sort-by-ops-bar", "sortByOpsBarAndStatus"),
    ] {
        if args.has(option) {
            request = request.with(parameter, "true");
        }
    }
    let found = connect(ctx)?.transport.get_json(&request)?;
    if args.has("json") {
        render::json(ctx, &found, args.has("adf"));
        return Ok(0);
    }
    let transitions = found["transitions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if transitions.is_empty() {
        render::line(ctx, &format!("{issue} has no transitions."));
    }
    for transition in transitions {
        let mut cells: Vec<String> = [
            &transition["id"],
            &transition["name"],
            &transition["to"]["name"],
        ]
        .iter()
        .map(|value| value.as_str().unwrap_or_default().to_string())
        .collect();
        if transition["isAvailable"] == false {
            cells.push("unavailable".to_string());
        }
        render::row(ctx, &cells);
    }
    Ok(0)
}
