use crate::fivech::dat::Res;
use serde::{Deserialize, Serialize};

/// Favorite thread (list API response).
/// Returned unordered (no ORDER BY) since sorting is the frontend's responsibility.
#[derive(Debug, Serialize)]
pub struct Favorite {
    pub server: String,
    pub board: String,
    pub board_name: String,
    pub thread_id: String,
    pub title: String,
    pub res_count: i64,
    pub read_res: i64,
    pub rating: i64,
    pub status: String,
    /// The user's own post numbers in this thread. They never count as unread.
    pub own_res: Vec<i64>,
}

/// Add-favorite request. Either a direct url or `server/board/thread_id`.
#[derive(Debug, Deserialize)]
pub struct AddRequest {
    pub url: Option<String>,
    pub server: Option<String>,
    pub board: Option<String>,
    pub thread_id: Option<String>,
    pub title: Option<String>,
    pub rating: Option<i64>,
}

/// Preview metadata for an arbitrary 5ch thread URL.
#[derive(Debug, Serialize)]
pub struct ThreadPreviewResponse {
    pub server: String,
    pub board: String,
    pub thread_id: String,
    pub title: String,
    pub already_favorite: bool,
    pub rating: Option<i64>,
    pub archived: bool,
}

#[derive(Debug, Deserialize)]
pub struct ProgressRequest {
    pub read_res: i64,
}

#[derive(Debug, Deserialize)]
pub struct RatingRequest {
    pub rating: i64,
}

#[derive(Debug, Deserialize)]
pub struct ArchivedRequest {
    pub archived: bool,
}

/// Thread body (stored dat) response.
#[derive(Debug, Serialize)]
pub struct DatResponse {
    pub title: String,
    pub res_count: i64,
    pub read_res: i64,
    pub status: String,
    pub res: Vec<Res>,
    /// URLs of images in this thread whose mosaic flag is set to 1.
    pub mosaic_urls: Vec<String>,
}

/// Reload (cache-or-fetch full dat) result.
#[derive(Debug, Serialize)]
pub struct ReloadResponse {
    pub res_count: i64,
    pub read_res: i64,
    pub status: String,
    /// Whether the dat changed (false on `NotModified`).
    pub updated: bool,
}

/// One NGID entry returned by the list endpoint. Scoped to a single (server, board):
/// the same ID string on another board is a separate rule.
#[derive(Debug, Serialize)]
pub struct NgId {
    pub server: String,
    pub board: String,
    pub ng_id: String,
    pub created_at: i64,
}

/// Request body for POST /api/ng-ids.
#[derive(Debug, Deserialize)]
pub struct AddNgRequest {
    pub server: String,
    pub board: String,
    pub ng_id: String,
}

/// One NG word entry returned by the list endpoint. Scoped to a single (server, board)
/// and never tied to a thread. `kind` is `"text"` (literal substring) or `"regex"`.
#[derive(Debug, Serialize)]
pub struct NgWord {
    pub server: String,
    pub board: String,
    pub kind: String,
    pub pattern: String,
    pub created_at: i64,
}

/// Request body for POST /api/ng-words.
#[derive(Debug, Deserialize)]
pub struct AddNgWordRequest {
    pub server: String,
    pub board: String,
    pub kind: String,
    pub pattern: String,
}

/// One thread's matching posts, returned by the id-search endpoint.
#[derive(Debug, Serialize)]
pub struct IdSearchThread {
    pub thread_id: String,
    pub title: String,
    pub res: Vec<Res>,
}

/// One NG wacchoi entry returned by the list endpoint.
#[derive(Debug, Serialize)]
pub struct NgWacchoi {
    pub suffix: String,
    pub board: String,
    pub week_key: String,
    pub wacchoi: Option<String>,
    pub created_at: i64,
}

/// Request body for POST /api/ng-wacchoi.
#[derive(Debug, Deserialize)]
pub struct AddNgWacchoiRequest {
    pub suffix: String,
    pub board: String,
    pub week_key: String,
    pub wacchoi: Option<String>,
}

/// Request body for POST /`api/favorites/{server}/{board}/{thread_id}/post`.
#[derive(Debug, Deserialize)]
pub struct PostRequest {
    pub message: String,
    pub name: Option<String>,
    pub mail: Option<String>,
}

/// Request body for POST /api/images/mosaic and DELETE /api/images/mosaic.
#[derive(Debug, Deserialize)]
pub struct MosaicRequest {
    pub url: String,
}
