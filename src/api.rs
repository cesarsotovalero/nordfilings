//! The read-only HTTP API, and the web interface when it has been built.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tower_http::compression::CompressionLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

use crate::mapping::Mapping;
use crate::store::Store;

#[derive(Clone)]
struct App {
    database: Arc<PathBuf>,
    mapping: Arc<Mapping>,
}

pub fn router(database: PathBuf, mapping: Mapping, web: Option<&Path>) -> Router {
    let app = App {
        database: Arc::new(database),
        mapping: Arc::new(mapping),
    };
    let api = Router::new()
        .route("/health", get(health))
        .route("/companies", get(companies))
        .route("/companies/{id}/statements", get(statements))
        .route("/companies/{id}/values/{item}/{period_end}", get(explain))
        .route("/quality", get(quality))
        .route("/mapping", get(mapping_rules))
        .fallback(|| async { ApiError::NotFound })
        .with_state(app);
    let mut router = Router::new().nest("/api", api);
    if let Some(dir) = web {
        // The interface handles its own paths, so unknown ones get the start page.
        router = router.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(dir.join("index.html"))));
    }
    router
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http())
}

enum ApiError {
    NotFound,
    Internal(anyhow::Error),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::NotFound => (StatusCode::NOT_FOUND, "not found"),
            Self::Internal(error) => {
                tracing::error!("{error:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error")
            }
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

type Answer<T> = Result<Json<T>, ApiError>;

/// Runs a query on a blocking thread with its own connection, which SQLite opens in microseconds.
async fn ask<T: Serialize + Send + 'static>(
    app: App,
    question: impl FnOnce(&Store, &Mapping) -> Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(move || question(&Store::open(&app.database)?, &app.mapping))
        .await
        .map_err(|e| ApiError::Internal(e.into()))?
        .map_err(ApiError::Internal)
}

async fn health() -> Json<serde_json::Value> {
    Json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") }))
}

#[derive(Deserialize)]
struct CompanyFilter {
    #[serde(default)]
    q: String,
    country: Option<String>,
    limit: Option<u32>,
    offset: Option<u32>,
}

async fn companies(State(app): State<App>, Query(f): Query<CompanyFilter>) -> Answer<impl Serialize> {
    let limit = f.limit.unwrap_or(50).min(200);
    ask(app, move |store, _| {
        store.companies(&f.q, f.country.as_deref(), limit, f.offset.unwrap_or(0))
    })
    .await
    .map(Json)
}

#[derive(Deserialize)]
struct StatementFilter {
    as_of: Option<NaiveDate>,
    years: Option<usize>,
}

async fn statements(
    State(app): State<App>,
    UrlPath(id): UrlPath<String>,
    Query(f): Query<StatementFilter>,
) -> Answer<impl Serialize> {
    ask(app, move |store, mapping| {
        store.statements(mapping, &id, f.as_of, f.years)
    })
    .await?
    .map(Json)
    .ok_or(ApiError::NotFound)
}

async fn explain(
    State(app): State<App>,
    UrlPath((id, item, period_end)): UrlPath<(String, String, NaiveDate)>,
    Query(f): Query<StatementFilter>,
) -> Answer<impl Serialize> {
    ask(app, move |store, mapping| {
        store.explain(mapping, &id, &item, period_end, f.as_of)
    })
    .await?
    .map(Json)
    .ok_or(ApiError::NotFound)
}

#[derive(Deserialize)]
struct QualityFilter {
    country: Option<String>,
}

async fn quality(State(app): State<App>, Query(f): Query<QualityFilter>) -> Answer<impl Serialize> {
    ask(app, move |store, mapping| {
        store.quality(mapping, f.country.as_deref(), 200)
    })
    .await
    .map(Json)
}

async fn mapping_rules(State(app): State<App>) -> Json<Mapping> {
    Json(app.mapping.as_ref().clone())
}
