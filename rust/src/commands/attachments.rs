use std::path::PathBuf;

use super::shared::{not_logged_in, printable, session};
use crate::api::attachments::{Attachment, AttachmentClient};
use crate::api::keys::check_issue_key;
use crate::args::ParsedArgs;
use crate::cli_error::CliError;
use crate::ctx::Ctx;
use crate::download::{
    DownloadOptions, DownloadResult, DownloadStatus, download_attachments, select_attachments,
};
use crate::format::{format_size, js_number};
use crate::render::{self, json_text};
use crate::upload::{UploadFile, explain_upload_error, open_upload_files};

const DEFAULT_MAX_MB: f64 = 200.0;

fn issue_key(args: &ParsedArgs) -> Result<String, String> {
    let key = args
        .operands()
        .first()
        .map(|key| key.to_uppercase())
        .unwrap_or_default();
    check_issue_key(&key)?;
    Ok(key)
}

fn with_client<T>(
    ctx: &mut Ctx,
    work: impl FnOnce(&AttachmentClient) -> Result<T, String>,
) -> Result<T, String> {
    let session = session(ctx)?.ok_or_else(not_logged_in)?;
    let token = session.token()?;
    let config = &session.config;
    let client = AttachmentClient::new(ctx.http, &config.api_base, &config.email, &token)?;
    work(&client)
}

fn attachment_row(a: &Attachment) -> String {
    format!(
        "{}\t{}\t{}\t{}",
        a.id,
        format_size(a.size_bytes()),
        printable(&a.mime_type_text()),
        printable(&a.filename_text())
    )
}

fn print_rows(ctx: &mut Ctx, attachments: &[Attachment]) {
    for attachment in attachments {
        let _ = writeln!(ctx.out, "{}", attachment_row(attachment));
    }
}

pub fn list(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let key = issue_key(args)?;
    let filter = args.value("filter");
    let attachments = with_client(ctx, |client| {
        Ok(select_attachments(client.list_attachments(&key)?, filter))
    })?;
    if args.has("json") {
        let _ = writeln!(ctx.out, "{}", json_text(&attachments));
        return Ok(0);
    }
    if attachments.is_empty() {
        let _ = match filter.filter(|filter| !filter.is_empty()) {
            Some(_) => writeln!(ctx.out, "{key}: no matching attachments."),
            None => writeln!(ctx.out, "{key} has no attachments."),
        };
    }
    print_rows(ctx, &attachments);
    Ok(0)
}

/// The upload is multipart, so a dry run lists the files instead of a JSON body.
fn print_upload(ctx: &mut Ctx, key: &str, files: &[UploadFile]) {
    render::line(ctx, &format!("POST /rest/api/3/issue/{key}/attachments"));
    for file in files {
        render::line(ctx, &format!("file: {} ({} bytes)", file.name, file.size));
    }
}

pub fn upload(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let key = issue_key(args)?;
    let files = open_upload_files(args.operands().get(1..).unwrap_or_default())?;
    if args.has("dry-run") {
        print_upload(ctx, &key, &files);
        return Ok(0);
    }
    let created = with_client(ctx, |client| {
        client
            .upload_attachments(&key, &files)
            .map_err(|error| explain_upload_error(error, &key))
    })?;
    if args.has("json") {
        let _ = writeln!(ctx.out, "{}", json_text(&created));
        return Ok(0);
    }
    print_rows(ctx, &created);
    Ok(0)
}

pub fn get(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let key = issue_key(args)?;
    let max_mb = args.value("max-size").map_or(DEFAULT_MAX_MB, js_number);
    if !max_mb.is_finite() || max_mb <= 0.0 {
        return Err(CliError::Failed(
            "--max-size must be a positive number of MB".to_string(),
        ));
    }
    let out_dir = std::path::absolute(PathBuf::from(args.value("out").unwrap_or(&key)))
        .map_err(|error| error.to_string())?;
    let options = DownloadOptions {
        out_dir: &out_dir,
        filter: args.value("filter"),
        max_bytes: (max_mb * 1024.0 * 1024.0).floor(),
    };
    let results = with_client(ctx, |client| download_attachments(client, &key, &options))?;
    if args.has("json") {
        let _ = writeln!(ctx.out, "{}", json_text(&results));
    } else {
        print_results(ctx, &key, &results);
    }
    let failed = results.iter().any(|r| r.status == DownloadStatus::Failed);
    Ok(i32::from(failed))
}

fn print_results(ctx: &mut Ctx, key: &str, results: &[DownloadResult]) {
    if results.is_empty() {
        let _ = writeln!(ctx.out, "{key}: no matching attachments.");
    }
    for result in results {
        let path = result.path.as_deref().unwrap_or_default();
        let _ = match result.status {
            DownloadStatus::Downloaded => writeln!(ctx.out, "downloaded  {path}"),
            DownloadStatus::Exists => writeln!(ctx.out, "exists      {path}"),
            status => writeln!(
                ctx.err,
                "{:<11} {}: {}",
                status.as_str(),
                printable(&result.attachment.filename_text()),
                printable(result.reason.as_deref().unwrap_or_default())
            ),
        };
    }
}
