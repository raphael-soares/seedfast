use std::collections::BTreeSet;
use std::path::PathBuf;

use axum::extract::{FromRequest, Multipart, Request, State};
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use seedfast_core::engine::{AddRequest, AddSource};

use super::{Params, fail, text};
use crate::AppState;

/// What `torrents/add` carries besides the sources.
struct Form {
    params: Params,
    /// One entry per line of `urls`.
    urls: Vec<String>,
    /// The bytes of each `torrents` part.
    files: Vec<Vec<u8>>,
}

async fn multipart(request: Request, app: &AppState) -> Result<Form, Response> {
    let bad = |_| StatusCode::BAD_REQUEST.into_response();
    let mut parts = Multipart::from_request(request, app)
        .await
        .map_err(IntoResponse::into_response)?;
    let mut pairs = Vec::new();
    let mut files = Vec::new();
    while let Some(field) = parts
        .next_field()
        .await
        .map_err(IntoResponse::into_response)?
    {
        let name = field.name().unwrap_or_default().to_owned();
        if name == "torrents" {
            files.push(
                field
                    .bytes()
                    .await
                    .map_err(IntoResponse::into_response)?
                    .to_vec(),
            );
        } else {
            pairs.push((name, field.text().await.map_err(bad)?));
        }
    }
    let params = Params::from_pairs(pairs);
    let urls = lines(params.get("urls"));
    Ok(Form {
        params,
        urls,
        files,
    })
}

fn lines(urls: Option<&str>) -> Vec<String> {
    urls.unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

async fn form(request: Request, app: &AppState) -> Result<Form, Response> {
    let is_multipart = request
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|kind| kind.starts_with("multipart/form-data"));
    if is_multipart {
        return multipart(request, app).await;
    }
    let params = Params::from_request(request, app).await?;
    let urls = lines(params.get("urls"));
    Ok(Form {
        params,
        urls,
        files: Vec::new(),
    })
}

/// Magnets and `.torrent` files only: a link to a file on the web is not
/// fetched. Answers `Ok.` when at least one torrent went in, `Fails.` when
/// none did (a known torrent counts as none).
pub(crate) async fn add(State(app): State<AppState>, request: Request) -> Response {
    let form = match form(request, &app).await {
        Ok(form) => form,
        Err(response) => return response,
    };
    let category = form.params.get("category").unwrap_or_default().to_owned();
    if let Err(err) = app.engine().ensure_category(&category) {
        return fail(&err);
    }
    let tags: BTreeSet<String> = form
        .params
        .get("tags")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    let save_path = form
        .params
        .get("savepath")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let stopped = form.params.flag("stopped") || form.params.flag("paused");
    let sources = form
        .urls
        .into_iter()
        .map(AddSource::Magnet)
        .chain(form.files.into_iter().map(AddSource::Bytes));
    let mut added = 0;
    for source in sources {
        let request = AddRequest {
            category: category.clone(),
            tags: tags.clone(),
            save_path: save_path.clone(),
            stopped,
            ..AddRequest::new(source)
        };
        match app.engine().add(request).await {
            Ok(_) => added += 1,
            Err(err) => log::info!("API add refused: {err}"),
        }
    }
    text(StatusCode::OK, if added > 0 { "Ok." } else { "Fails." })
}
