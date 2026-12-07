use crate::error::AppError;
use crate::fivech::dat::title_from_dat;
use crate::fivech::http::{self, DatFetch};
use crate::fivech::images::extract_image_urls;
use crate::fivech::next_thread::find_next_thread;
use crate::fivech::post;
use crate::fivech::refresh::{self, read_blob_posts};
use crate::fivech::subject::SubjectEntry;
use crate::fivech::url::{parse_thread_url, validate_ref};
use crate::models::{
    AddRequest, ArchivedRequest, DatResponse, Favorite, PostRequest, ProgressRequest,
    RatingRequest, ReloadResponse, ThreadPreviewResponse,
};
use crate::state::lock;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

type ThreadPath = Path<(String, String, String)>;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/favorites", get(list).post(add))
        .route("/api/archives", get(list_archives))
        .route(
            "/api/favorites/{server}/{board}/{thread_id}",
            delete(remove),
        )
        .route(
            "/api/favorites/{server}/{board}/{thread_id}/dat",
            get(get_dat),
        )
        .route(
            "/api/favorites/{server}/{board}/{thread_id}/reload",
            get(reload),
        )
        .route(
            "/api/favorites/{server}/{board}/{thread_id}/progress",
            // Read position: GET fetches, POST saves (POST so sendBeacon can be used on unload).
            get(get_progress).post(post_progress),
        )
        .route(
            "/api/favorites/{server}/{board}/{thread_id}/rating",
            patch(patch_rating),
        )
        .route(
            "/api/favorites/{server}/{board}/{thread_id}/archived",
            patch(patch_archived),
        )
        .route(
            "/api/favorites/{server}/{board}/{thread_id}/post",
            post(post_message),
        )
        .route(
            "/api/favorites/{server}/{board}/{thread_id}/find-next",
            post(find_next),
        )
        .route(
            "/api/threads/{server}/{board}/{thread_id}/preview",
            get(thread_preview),
        )
}

/// Shared SELECT columns for Favorite rows.
const SELECT_FAVORITE: &str =
    "SELECT server, board, board_name, thread_id, title, res_count, read_res, rating, status
     FROM favorites";

fn row_to_favorite(row: &rusqlite::Row<'_>) -> rusqlite::Result<Favorite> {
    Ok(Favorite {
        server: row.get(0)?,
        board: row.get(1)?,
        board_name: row.get(2)?,
        thread_id: row.get(3)?,
        title: row.get(4)?,
        res_count: row.get(5)?,
        read_res: row.get(6)?,
        rating: row.get(7)?,
        status: row.get(8)?,
        own_res: Vec::new(),
    })
}

/// Lists favorites filtered by `archived` (unordered; sorting is done by the frontend).
fn list_favorites(conn: &rusqlite::Connection, archived: i64) -> Result<Vec<Favorite>, AppError> {
    let sql = format!("{SELECT_FAVORITE} WHERE archived = ?1");
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt
        .query_map(params![archived], row_to_favorite)?
        .collect::<Result<Vec<_>, _>>()?;
    let mut own = crate::unread::own_posts_by_thread(conn)?;
    for f in &mut rows {
        let key = (f.server.clone(), f.board.clone(), f.thread_id.clone());
        f.own_res = own.remove(&key).unwrap_or_default();
    }
    Ok(rows)
}

/// List active favorites.
async fn list(State(state): State<AppState>) -> Result<Json<Vec<Favorite>>, AppError> {
    let conn = lock(&state.db);
    Ok(Json(list_favorites(&conn, 0)?))
}

/// List archived favorites.
async fn list_archives(State(state): State<AppState>) -> Result<Json<Vec<Favorite>>, AppError> {
    let conn = lock(&state.db);
    Ok(Json(list_favorites(&conn, 1)?))
}

/// Validates an optional star rating (defaults to 0; rejects values outside 0..=5).
fn validate_rating(rating: Option<i64>) -> Result<i64, AppError> {
    let value = rating.unwrap_or(0);
    if !(0..=5).contains(&value) {
        return Err(AppError::BadRequest("rating は 0〜5".into()));
    }
    Ok(value)
}

/// Add. Accepts a direct url or `server/board/thread_id`, validates optional `rating` (0..=5),
/// fetches `board_name` from SETTING.TXT, and immediately fetches the initial dat when newly
/// registered or when the stored dat blob still has 0 posts.
async fn add(
    State(state): State<AppState>,
    Json(req): Json<AddRequest>,
) -> Result<Json<Value>, AppError> {
    let (server, board, thread_id) = resolve_ref(&req)?;
    let rating = validate_rating(req.rating)?;
    let board_name =
        http::fetch_board_name(&state.http, &state.config.fivech_base_url, &server, &board).await;
    let title = req.title.unwrap_or_default();
    let needs_fetch = {
        let conn = lock(&state.db);
        insert_favorite_needs_fetch(
            &conn,
            &server,
            &board,
            &thread_id,
            &board_name,
            &title,
            rating,
        )?
    };
    if needs_fetch {
        // Best-effort initial fetch: temporary failures are logged inside refresh_thread
        // while keeping the registration itself successful.
        refresh::refresh_thread(&state, &server, &board, &thread_id).await;
    }
    Ok(Json(json!({
        "ok": true, "server": server, "board": board, "thread_id": thread_id,
    })))
}

/// Inserts a favorite row (ignoring duplicates) and returns whether an initial dat fetch
/// should run: true when the row is newly inserted or an existing row holds 0 dat posts.
fn insert_favorite_needs_fetch(
    conn: &rusqlite::Connection,
    server: &str,
    board: &str,
    thread_id: &str,
    board_name: &str,
    title: &str,
    rating: i64,
) -> Result<bool, AppError> {
    let inserted = conn.execute(
        "INSERT OR IGNORE INTO favorites (server, board, thread_id, board_name, title, rating)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![server, board, thread_id, board_name, title, rating],
    )?;
    Ok(inserted > 0 || refresh::count_blob_posts(conn, server, board, thread_id)? == 0)
}

struct StoredPreview {
    title: String,
    rating: i64,
    archived: bool,
}

fn lookup_favorite_preview(
    conn: &rusqlite::Connection,
    server: &str,
    board: &str,
    thread_id: &str,
) -> Result<Option<StoredPreview>, AppError> {
    Ok(conn
        .query_row(
            "SELECT title, rating, archived FROM favorites
             WHERE server=?1 AND board=?2 AND thread_id=?3",
            params![server, board, thread_id],
            |r| {
                Ok(StoredPreview {
                    title: r.get(0)?,
                    rating: r.get(1)?,
                    archived: r.get::<_, i64>(2)? != 0,
                })
            },
        )
        .optional()?)
}

fn title_from_subject(entries: &[SubjectEntry], thread_id: &str) -> Option<String> {
    entries.iter().find_map(|entry| {
        if entry.thread_id == thread_id {
            let trimmed = entry.title.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        } else {
            None
        }
    })
}

/// Returns preview metadata for a 5ch thread URL without mutating the database.
/// If the thread is already registered with a non-empty title, returns it immediately without
/// contacting 5ch. Otherwise fetches `subject.txt` and falls back to the first line of `dat`.
async fn thread_preview(
    State(state): State<AppState>,
    Path((server, board, thread_id)): ThreadPath,
) -> Result<Json<ThreadPreviewResponse>, AppError> {
    validate_ref(&server, &board, &thread_id)?;

    let stored = {
        let conn = lock(&state.db);
        lookup_favorite_preview(&conn, &server, &board, &thread_id)?
    };

    if let Some(ref fav) = stored {
        if !fav.title.trim().is_empty() {
            return Ok(Json(ThreadPreviewResponse {
                server,
                board,
                thread_id,
                title: fav.title.clone(),
                already_favorite: true,
                rating: Some(fav.rating),
                archived: fav.archived,
            }));
        }
    }

    let subject_res =
        http::fetch_subject(&state.http, &state.config.fivech_base_url, &server, &board).await;

    let title = match subject_res
        .as_ref()
        .ok()
        .and_then(|entries| title_from_subject(entries, &thread_id))
    {
        Some(found) => found,
        None => match http::fetch_dat(
            &state.http,
            &state.config.fivech_base_url,
            &server,
            &board,
            &thread_id,
        )
        .await
        {
            Ok(DatFetch::Replace { bytes }) => {
                let text = http::decode_shift_jis(&bytes);
                title_from_dat(&text).unwrap_or_default()
            }
            Ok(DatFetch::Gone) => String::new(),
            Err(_) if stored.is_some() => String::new(),
            Err(dat_err) => return Err(dat_err),
        },
    };

    Ok(Json(ThreadPreviewResponse {
        server,
        board,
        thread_id,
        title,
        already_favorite: stored.is_some(),
        rating: stored.as_ref().map(|f| f.rating),
        archived: stored.as_ref().is_some_and(|f| f.archived),
    }))
}

fn resolve_ref(req: &AddRequest) -> Result<(String, String, String), AppError> {
    let (server, board, thread_id) = if let Some(url) = &req.url {
        let t = parse_thread_url(url)
            .ok_or_else(|| AppError::BadRequest(format!("invalid thread url: {url}")))?;
        (t.server, t.board, t.thread_id)
    } else {
        match (&req.server, &req.board, &req.thread_id) {
            (Some(s), Some(b), Some(t)) => (s.clone(), b.clone(), t.clone()),
            _ => {
                return Err(AppError::BadRequest(
                    "url または server/board/thread_id が必要".into(),
                ))
            }
        }
    };
    // SSRF mitigation: strictly validate user input (URL/direct/search result).
    validate_ref(&server, &board, &thread_id)?;
    Ok((server, board, thread_id))
}

async fn remove(
    State(state): State<AppState>,
    Path((server, board, thread_id)): ThreadPath,
) -> Result<Json<Value>, AppError> {
    validate_ref(&server, &board, &thread_id)?;
    let conn = lock(&state.db);
    let n = conn.execute(
        "DELETE FROM favorites WHERE server=?1 AND board=?2 AND thread_id=?3",
        params![server, board, thread_id],
    )?;
    if n == 0 {
        return Err(AppError::NotFound("favorite not found".into()));
    }
    Ok(Json(json!({ "ok": true })))
}

/// Read position: GET the saved `read_res` for a thread (viewer semantics).
async fn get_progress(
    State(state): State<AppState>,
    Path((server, board, thread_id)): ThreadPath,
) -> Result<Json<Value>, AppError> {
    validate_ref(&server, &board, &thread_id)?;
    let conn = lock(&state.db);
    let read_res: i64 = conn
        .query_row(
            "SELECT read_res FROM favorites WHERE server=?1 AND board=?2 AND thread_id=?3",
            params![server, board, thread_id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound("favorite not found".into()))?;
    Ok(Json(json!({ "read_res": read_res })))
}

/// Read position: POST saves `read_res`. POST (not PATCH) so the client can use
/// navigator.sendBeacon on unload, which only issues POST.
async fn post_progress(
    State(state): State<AppState>,
    Path((server, board, thread_id)): ThreadPath,
    Json(req): Json<ProgressRequest>,
) -> Result<Json<Value>, AppError> {
    validate_ref(&server, &board, &thread_id)?;
    let conn = lock(&state.db);
    let n = save_progress(&conn, &server, &board, &thread_id, req.read_res)?;
    if n == 0 {
        return Err(AppError::NotFound("favorite not found".into()));
    }
    Ok(Json(json!({ "ok": true })))
}

/// Saves the read position, monotonically. `read_res` is the max res number the viewer
/// has read; `MAX()` guards against stale writes from another device (an open tab that
/// debounces/beacons a lower value) rolling the position backward. Returns the number
/// of updated rows (0 = not found).
fn save_progress(
    conn: &rusqlite::Connection,
    server: &str,
    board: &str,
    thread_id: &str,
    read_res: i64,
) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE favorites SET read_res=MAX(read_res, ?4), updated_at=strftime('%s','now')
         WHERE server=?1 AND board=?2 AND thread_id=?3",
        params![server, board, thread_id, read_res],
    )
}

async fn patch_rating(
    State(state): State<AppState>,
    Path((server, board, thread_id)): ThreadPath,
    Json(req): Json<RatingRequest>,
) -> Result<Json<Value>, AppError> {
    validate_ref(&server, &board, &thread_id)?;
    if !(0..=5).contains(&req.rating) {
        return Err(AppError::BadRequest("rating は 0〜5".into()));
    }
    let conn = lock(&state.db);
    let n = conn.execute(
        "UPDATE favorites SET rating=?4, updated_at=strftime('%s','now')
         WHERE server=?1 AND board=?2 AND thread_id=?3",
        params![server, board, thread_id, req.rating],
    )?;
    if n == 0 {
        return Err(AppError::NotFound("favorite not found".into()));
    }
    Ok(Json(json!({ "ok": true })))
}

async fn patch_archived(
    State(state): State<AppState>,
    Path((server, board, thread_id)): ThreadPath,
    Json(req): Json<ArchivedRequest>,
) -> Result<Json<Value>, AppError> {
    validate_ref(&server, &board, &thread_id)?;
    let archived: i64 = i64::from(req.archived);
    let conn = lock(&state.db);
    let n = set_archived(&conn, &server, &board, &thread_id, archived)?;
    if n == 0 {
        return Err(AppError::NotFound("favorite not found".into()));
    }
    Ok(Json(json!({ "ok": true })))
}

/// Sets the `archived` flag for a favorite. Returns the number of updated rows (0 = not found).
fn set_archived(
    conn: &rusqlite::Connection,
    server: &str,
    board: &str,
    thread_id: &str,
    archived: i64,
) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE favorites SET archived=?4, updated_at=strftime('%s','now')
         WHERE server=?1 AND board=?2 AND thread_id=?3",
        params![server, board, thread_id, archived],
    )
}

/// Returns the stored dat as an array of posts.
async fn get_dat(
    State(state): State<AppState>,
    Path((server, board, thread_id)): ThreadPath,
) -> Result<Json<DatResponse>, AppError> {
    validate_ref(&server, &board, &thread_id)?;
    let conn = lock(&state.db);
    let (title, res_count, read_res, status) = conn
        .query_row(
            "SELECT title, res_count, read_res, status FROM favorites
             WHERE server=?1 AND board=?2 AND thread_id=?3",
            params![server, board, thread_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound("favorite not found".into()))?;

    let mut res = read_blob_posts(&conn, &server, &board, &thread_id)?;

    // Mark own posts: collect res_num set from own_posts table, then flag matching entries.
    let own_nums: std::collections::HashSet<i64> = conn
        .prepare("SELECT res_num FROM own_posts WHERE server=?1 AND board=?2 AND thread_id=?3")?
        .query_map(params![server, board, thread_id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for r in &mut res {
        // Mark own posts (pink label) and HTML-sanitize the body (XSS mitigation;
        // the frontend renders bodies via {@html}).
        r.own = own_nums.contains(&r.num);
        r.body = crate::sanitize::clean(&r.body);
    }

    // Collect mosaic URLs: extract all image URLs from the raw dat, then filter by mosaic=1.
    let mosaic_urls = query_mosaic_urls(&conn, &server, &board, &thread_id)?;

    Ok(Json(DatResponse {
        title,
        res_count,
        read_res,
        status,
        res,
        mosaic_urls,
    }))
}

/// Cache-or-fetch: refreshes the dat for a single thread (GET, viewer semantics).
///
/// Uses a HEAD request to check the dat's Content-Length instead of fetching subject.txt,
/// so only one dat URL is hit (lightweight). If Content-Length matches the stored
/// `dat_bytes` the dat is unchanged and the fetch is skipped. Any mismatch (or HEAD failure)
/// triggers a full GET. This also means writes are detected immediately after posting
/// without needing a `?force` parameter.
async fn reload(
    State(state): State<AppState>,
    Path((server, board, thread_id)): ThreadPath,
) -> Result<Json<ReloadResponse>, AppError> {
    validate_ref(&server, &board, &thread_id)?;

    // 1. Read the stored dat_bytes from the DB.
    //    dat_bytes=0 means the column was not yet populated (migration or first fetch);
    //    treat it as "unknown" and always fall through to a full GET.
    let stored_dat_bytes: i64 = {
        let conn = lock(&state.db);
        conn.query_row(
            "SELECT COALESCE(db.dat_bytes, 0)
             FROM favorites f
             LEFT JOIN dat_blobs db
               ON f.server=db.server AND f.board=db.board AND f.thread_id=db.thread_id
             WHERE f.server=?1 AND f.board=?2 AND f.thread_id=?3",
            params![server, board, thread_id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound("favorite not found".into()))?
    };

    // 2. HEAD request to get the dat's current Content-Length without downloading the body.
    //    None = HEAD failed or header missing → fall back to full GET.
    let head_content_length: Option<i64> = http::head_dat_content_length(
        &state.http,
        &state.config.fivech_base_url,
        &server,
        &board,
        &thread_id,
    )
    .await;

    // 3. Gate: skip the full GET when we have a known stored size AND HEAD confirms no change.
    if stored_dat_bytes > 0 && head_content_length == Some(stored_dat_bytes) {
        let conn = lock(&state.db);
        conn.execute(
            "UPDATE favorites SET updated_at=strftime('%s','now')
             WHERE server=?1 AND board=?2 AND thread_id=?3",
            params![server, board, thread_id],
        )?;
        let (res_count, read_res, status) = read_meta(&conn, &server, &board, &thread_id)?;
        return Ok(Json(ReloadResponse {
            res_count,
            read_res,
            status,
            updated: false,
        }));
    }
    tracing::info!(
        "[reload] {server}/{board}/{thread_id}: HEAD={head_content_length:?} stored={stored_dat_bytes} -> fetching dat"
    );

    // 4. Fetch the entire dat (await without holding the lock).
    //    Claim the dat so a concurrent board prefetch does not double-download it.
    let updated = if let Some(_guard) =
        state.claim_dat(&(server.clone(), board.clone(), thread_id.clone()))
    {
        let fetch = http::fetch_dat(
            &state.http,
            &state.config.fivech_base_url,
            &server,
            &board,
            &thread_id,
        )
        .await?;
        // Persist: full UTF-8 TEXT replace + metadata recompute, or mark dead on Gone.
        refresh::persist_fetch(&state, &server, &board, &thread_id, fetch)?
    } else {
        tracing::info!(
            "[reload] {server}/{board}/{thread_id}: dat already in flight (prefetch), skipping duplicate fetch"
        );
        false
    };

    let conn = lock(&state.db);
    let (res_count, read_res, status) = read_meta(&conn, &server, &board, &thread_id)?;
    Ok(Json(ReloadResponse {
        res_count,
        read_res,
        status,
        updated,
    }))
}

/// Posts a message to 5ch and saves the result in `own_posts`.
///
/// Does not require the thread to be in favorites (a user can post without adding).
/// SSRF validation is delegated to `post::post_message` (called first).
async fn post_message(
    State(state): State<AppState>,
    Path((server, board, thread_id)): ThreadPath,
    Json(req): Json<PostRequest>,
) -> Result<Json<Value>, AppError> {
    validate_ref(&server, &board, &thread_id)?;
    if req.message.trim().is_empty() {
        return Err(AppError::BadRequest("message は空にできません".into()));
    }

    let from = req.name.as_deref().unwrap_or("");
    let mail = req.mail.as_deref().unwrap_or("");

    let result = post::post_message(
        &state.http,
        &state.config.fivech_base_url,
        &server,
        &board,
        &thread_id,
        from,
        mail,
        &req.message,
    )
    .await?;

    // Persist the own post (no FK to favorites — user can post to any thread).
    {
        let conn = lock(&state.db);
        conn.execute(
            "INSERT OR REPLACE INTO own_posts
             (server, board, thread_id, res_num, body, name, mail, poster_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                server,
                board,
                thread_id,
                result.res_num,
                req.message,
                req.name,
                req.mail,
                result.poster_id,
            ],
        )?;
    }

    // Save the cookie jar so acorn/MonaTicket survive process restarts.
    // Non-fatal: a save failure only means the next post will repeat the two-step confirmation.
    state.jar.save(&state.config.cookies_path);

    Ok(Json(json!({ "ok": true, "res_num": result.res_num })))
}

/// Manual "find next thread" rescue: fetches the board's subject.txt once and, if the next
/// thread (Part number +1) is present, registers it (INSERT OR IGNORE) inheriting the source
/// thread's rating and `board_name`, then immediately fetches its initial dat when newly
/// registered (or when its stored blob still holds 0 posts). This is the user-initiated
/// counterpart to the background sync auto-add; it exists because a thread can go dead before
/// its successor is posted, after which background polling stops. dead/archived source threads
/// are eligible (that is the whole point of the rescue), so status/archived are not filtered here.
async fn find_next(
    State(state): State<AppState>,
    Path((server, board, thread_id)): ThreadPath,
) -> Result<Json<Value>, AppError> {
    validate_ref(&server, &board, &thread_id)?;

    // Source favorite: title drives the search; rating/board_name are inherited on insert.
    let (title, rating, board_name): (String, i64, String) = {
        let conn = lock(&state.db);
        conn.query_row(
            "SELECT title, rating, board_name FROM favorites
             WHERE server=?1 AND board=?2 AND thread_id=?3",
            params![server, board, thread_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound("favorite not found".into()))?
    };

    let entries =
        http::fetch_subject(&state.http, &state.config.fivech_base_url, &server, &board).await?;

    let (next, needs_fetch) = {
        let conn = lock(&state.db);
        match register_next_thread(
            &conn,
            &server,
            &board,
            &board_name,
            rating,
            &title,
            &entries,
        )? {
            Some((n, inserted)) => {
                let needs = inserted
                    || refresh::count_blob_posts(&conn, &server, &board, &n.thread_id)? == 0;
                (n, needs)
            }
            None => return Ok(Json(json!({ "found": false }))),
        }
    };

    if needs_fetch {
        refresh::refresh_thread(&state, &server, &board, &next.thread_id).await;
    }

    Ok(Json(json!({
        "found": true,
        "server": server,
        "board": board,
        "thread_id": next.thread_id,
        "title": next.title,
    })))
}

/// Registers the successor of `source_title` (Part number +1) if it is present in `entries`,
/// inheriting `rating` and `board_name` (INSERT OR IGNORE — no duplicates). Returns the matched
/// next thread and whether it was newly inserted, or None when the successor is not yet posted.
///
/// `res_count` is intentionally omitted from the INSERT (schema DEFAULT 0): `favorites.res_count`
/// only ever reflects the stored blob's real post count, so the next thread enters at 0 and
/// gains a real count once `persist_fetch` writes the blob count after the dat fetch.
/// Seeding subject's count here would violate that invariant.
fn register_next_thread(
    conn: &rusqlite::Connection,
    server: &str,
    board: &str,
    board_name: &str,
    rating: i64,
    source_title: &str,
    entries: &[SubjectEntry],
) -> Result<Option<(SubjectEntry, bool)>, AppError> {
    let next = match find_next_thread(source_title, entries) {
        Some(n) => n.clone(),
        None => return Ok(None),
    };
    let inserted = conn.execute(
        "INSERT OR IGNORE INTO favorites
         (server, board, thread_id, board_name, title, rating)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            server,
            board,
            next.thread_id,
            board_name,
            next.title,
            rating
        ],
    )?;
    Ok(Some((next, inserted > 0)))
}

/// Reads the raw dat text and returns URLs whose mosaic flag is set to 1.
/// Extracts image URLs from the dat, then queries `image_cache` for mosaic=1 matches.
fn query_mosaic_urls(
    conn: &rusqlite::Connection,
    server: &str,
    board: &str,
    thread_id: &str,
) -> Result<Vec<String>, AppError> {
    // Read the raw dat text (UTF-8, already decoded at write time).
    let raw: Option<String> = conn
        .query_row(
            "SELECT raw FROM dat_blobs WHERE server=?1 AND board=?2 AND thread_id=?3",
            params![server, board, thread_id],
            |r| r.get(0),
        )
        .optional()?;

    let Some(raw) = raw else {
        return Ok(vec![]);
    };

    let urls = extract_image_urls(&raw);
    if urls.is_empty() {
        return Ok(vec![]);
    }

    // Build an IN(...) query to find which of those URLs have mosaic=1.
    let placeholders: String = urls
        .iter()
        .enumerate()
        .map(|(i, _)| format!("?{}", i + 1))
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!("SELECT url FROM image_cache WHERE url IN ({placeholders}) AND mosaic = 1");
    let params_vec: Vec<&dyn rusqlite::ToSql> =
        urls.iter().map(|u| u as &dyn rusqlite::ToSql).collect();
    let mut stmt = conn.prepare(&sql)?;
    let mosaic_urls: Vec<String> = stmt
        .query_map(params_vec.as_slice(), |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(mosaic_urls)
}

/// Reads the favorite's current `res_count` / `read_res` / status.
fn read_meta(
    conn: &rusqlite::Connection,
    server: &str,
    board: &str,
    thread_id: &str,
) -> Result<(i64, i64, String), AppError> {
    Ok(conn.query_row(
        "SELECT res_count, read_res, status FROM favorites
         WHERE server=?1 AND board=?2 AND thread_id=?3",
        params![server, board, thread_id],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        },
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fivech::dat::parse_dat;
    use crate::fivech::refresh::{compute_status, replace_blob};
    use rusqlite::Connection;

    // Mirrors the threshold in fivech::refresh (status is now res_count-only).
    const RES_WARN: i64 = 980;

    const SERVER: &str = "egg";
    const BOARD: &str = "applism";
    const THREAD: &str = "1771127145";

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        conn.execute_batch(crate::db::SCHEMA).unwrap();
        conn.execute(
            "INSERT INTO favorites (thread_id, server, board, board_name, title)
             VALUES (?1, ?2, ?3, 'name', '')",
            params![THREAD, SERVER, BOARD],
        )
        .unwrap();
        conn
    }

    fn column_type(conn: &Connection) -> String {
        conn.query_row(
            "SELECT typeof(raw) FROM dat_blobs WHERE server=?1 AND board=?2 AND thread_id=?3",
            params![SERVER, BOARD, THREAD],
            |r| r.get::<_, String>(0),
        )
        .unwrap()
    }

    /// Verifies that `replace_blob` stores the dat as TEXT (UTF-8) and that it parses correctly
    /// without any Shift-JIS decoding step. The column type must be "text", and reading via
    /// `r.get::`<String> must succeed.
    #[test]
    fn replace_blob_stores_text_and_parses() {
        let conn = setup();
        let first = "名無し<>sage<>2025/01/01 ID:abc<>本文1<>スレタイ\n";
        let full =
            "名無し<>sage<>2025/01/01 ID:abc<>本文1<>スレタイ\n名無し<><>2025/01/02 ID:def<>本文2<>\n";

        // initial store, then a full replace (the only write path now)
        replace_blob(&conn, SERVER, BOARD, THREAD, first, 0).unwrap();
        replace_blob(&conn, SERVER, BOARD, THREAD, full, 0).unwrap();

        // (a) the column type is TEXT (not BLOB)
        assert_eq!(column_type(&conn), "text");

        // (b) reading as String succeeds
        let raw: String = conn
            .query_row(
                "SELECT raw FROM dat_blobs WHERE server=?1 AND board=?2 AND thread_id=?3",
                params![SERVER, BOARD, THREAD],
                |r| r.get(0),
            )
            .unwrap();

        // (c) the replaced dat parses into both posts without any decode_shift_jis call
        let res = parse_dat(&raw);
        assert_eq!(res.len(), 2);
        assert_eq!(res[0].body, "本文1");
        assert_eq!(res[1].body, "本文2");
    }

    /// INVARIANT: `register_next_thread` (the "find next thread" rescue's insert) registers the
    /// next thread with `res_count=0` (schema default), NOT the subject's reported count. `res_count`
    /// only ever reflects the stored blob; the poll downloads the dat and `persist_fetch` writes
    /// the real count later.
    #[test]
    fn register_next_thread_uses_zero_res_count() {
        use crate::fivech::subject::SubjectEntry;
        let conn = setup();
        // Source favorite is the fixture (THREAD, title ''); give it a searchable title.
        conn.execute(
            "UPDATE favorites SET title='ブルアカ Part5862' WHERE thread_id=?1",
            params![THREAD],
        )
        .unwrap();

        // subject lists the successor with a non-zero count (777) that must NOT be copied.
        let entries = vec![
            SubjectEntry {
                thread_id: "1000000002".into(),
                title: "ブルアカ Part5862".into(),
                res_count: 995,
            },
            SubjectEntry {
                thread_id: "1000000003".into(),
                title: "ブルアカ Part5863".into(),
                res_count: 777,
            },
        ];

        let next = super::register_next_thread(
            &conn,
            SERVER,
            BOARD,
            "板",
            4,
            "ブルアカ Part5862",
            &entries,
        )
        .unwrap();
        let (entry, inserted) = next.expect("successor Part5863 must be found in subject");
        assert_eq!(entry.thread_id, "1000000003");
        assert!(inserted, "first registration must report inserted=true");

        let (res_count, rating): (i64, i64) = conn
            .query_row(
                "SELECT res_count, rating FROM favorites WHERE thread_id='1000000003'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            res_count, 0,
            "next thread must register with res_count=0, not subject's 777"
        );
        assert_eq!(rating, 4, "next thread must inherit the source rating");

        // Re-running on an already-registered successor reports inserted=false.
        let second = super::register_next_thread(
            &conn,
            SERVER,
            BOARD,
            "板",
            4,
            "ブルアカ Part5862",
            &entries,
        )
        .unwrap();
        let (_, inserted_again) = second.expect("successor must still match in subject");
        assert!(
            !inserted_again,
            "already-registered successor must report inserted=false"
        );
    }

    #[test]
    fn insert_favorite_needs_fetch_tracks_new_empty_and_populated_rows() {
        let conn = setup();
        // New row -> needs initial fetch and stores the requested rating.
        assert!(
            super::insert_favorite_needs_fetch(&conn, SERVER, BOARD, "2000000001", "板", "", 3)
                .unwrap(),
            "newly inserted row must request an initial fetch"
        );
        let stored_rating: i64 = conn
            .query_row(
                "SELECT rating FROM favorites WHERE server=?1 AND board=?2 AND thread_id='2000000001'",
                params![SERVER, BOARD],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored_rating, 3, "initial rating must be persisted");

        // Existing row still holding 0 stored dat posts -> needs initial fetch, keeps original rating.
        assert!(
            super::insert_favorite_needs_fetch(&conn, SERVER, BOARD, "2000000001", "板", "", 5)
                .unwrap(),
            "existing row with 0 stored dat posts must still request an initial fetch"
        );
        let rating_after_dup: i64 = conn
            .query_row(
                "SELECT rating FROM favorites WHERE server=?1 AND board=?2 AND thread_id='2000000001'",
                params![SERVER, BOARD],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            rating_after_dup, 3,
            "duplicate insert must not overwrite existing rating"
        );

        // Once a dat post is stored, re-adding does not need an initial fetch.
        replace_blob(
            &conn,
            SERVER,
            BOARD,
            "2000000001",
            "名無し<>sage<>2025/01/01 ID:abc<>本文1<>スレタイ\n",
            40,
        )
        .unwrap();
        assert!(
            !super::insert_favorite_needs_fetch(&conn, SERVER, BOARD, "2000000001", "板", "", 0)
                .unwrap(),
            "existing row with stored dat posts must skip initial fetch"
        );
    }

    #[test]
    fn validate_rating_accepts_zero_to_five_and_rejects_out_of_range() {
        assert_eq!(super::validate_rating(None).unwrap(), 0);
        for valid in 0..=5 {
            assert_eq!(super::validate_rating(Some(valid)).unwrap(), valid);
        }
        assert!(super::validate_rating(Some(-1)).is_err());
        assert!(super::validate_rating(Some(6)).is_err());
    }

    #[test]
    fn lookup_favorite_preview_and_title_from_subject_handle_stored_and_subject_cases() {
        let conn = setup();
        conn.execute(
            "UPDATE favorites SET title='保存タイトル', rating=4, archived=1
             WHERE server=?1 AND board=?2 AND thread_id=?3",
            params![SERVER, BOARD, THREAD],
        )
        .unwrap();

        let stored = super::lookup_favorite_preview(&conn, SERVER, BOARD, THREAD)
            .unwrap()
            .expect("existing row must be found");
        assert_eq!(stored.title, "保存タイトル");
        assert_eq!(stored.rating, 4);
        assert!(stored.archived);
        assert!(
            super::lookup_favorite_preview(&conn, SERVER, BOARD, "9999999999")
                .unwrap()
                .is_none()
        );

        let entries = vec![
            SubjectEntry {
                thread_id: "1001".into(),
                title: "  次スレタイトル  ".into(),
                res_count: 10,
            },
            SubjectEntry {
                thread_id: "1002".into(),
                title: "   ".into(),
                res_count: 1,
            },
        ];
        assert_eq!(
            super::title_from_subject(&entries, "1001"),
            Some("次スレタイトル".to_string())
        );
        assert_eq!(super::title_from_subject(&entries, "1002"), None);
        assert_eq!(super::title_from_subject(&entries, "9999"), None);
    }

    /// Reads the stored `read_res` of the fixture favorite.
    fn read_read_res(conn: &Connection) -> i64 {
        conn.query_row(
            "SELECT read_res FROM favorites WHERE server=?1 AND board=?2 AND thread_id=?3",
            params![SERVER, BOARD, THREAD],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// `save_progress` is monotonic: a stale, lower `read_res` (e.g. from another device's
    /// open tab) must NOT roll the saved position backward.
    #[test]
    fn save_progress_does_not_regress() {
        let conn = setup();
        // Advance to 28.
        let n = save_progress(&conn, SERVER, BOARD, THREAD, 28).unwrap();
        assert_eq!(n, 1);
        assert_eq!(read_read_res(&conn), 28);

        // A stale lower write must be ignored (MAX guard).
        save_progress(&conn, SERVER, BOARD, THREAD, 10).unwrap();
        assert_eq!(read_read_res(&conn), 28, "read_res must not regress to 10");

        // A higher write advances.
        save_progress(&conn, SERVER, BOARD, THREAD, 40).unwrap();
        assert_eq!(read_read_res(&conn), 40);
    }

    /// From the initial state (`read_res=0`) `save_progress` advances normally.
    #[test]
    fn save_progress_advances_from_zero() {
        let conn = setup();
        assert_eq!(read_read_res(&conn), 0, "fixture starts at read_res=0");
        save_progress(&conn, SERVER, BOARD, THREAD, 15).unwrap();
        assert_eq!(read_read_res(&conn), 15);
    }

    /// Reads the stored status of the fixture favorite.
    fn read_status(conn: &Connection) -> String {
        conn.query_row(
            "SELECT status FROM favorites WHERE server=?1 AND board=?2 AND thread_id=?3",
            params![SERVER, BOARD, THREAD],
            |r| r.get::<_, String>(0),
        )
        .unwrap()
    }

    /// Regression: when subject reports no new posts, the reload skip path must NOT recompute
    /// status. A thread that turned 'warned' by `res_count` must keep 'warned' across no-growth
    /// reloads. The skip path only touches `updated_at`, so the stored status is preserved.
    #[test]
    fn skip_path_preserves_res_count_derived_status() {
        let conn = setup();
        // A near-full thread: res_count is in the warned range.
        let res_count: i64 = RES_WARN;
        let status = compute_status(res_count);
        assert_eq!(status, "warned", "fixture must be warned");
        conn.execute(
            "UPDATE favorites SET res_count=?4, status=?5
             WHERE server=?1 AND board=?2 AND thread_id=?3",
            params![SERVER, BOARD, THREAD, res_count, status],
        )
        .unwrap();

        // Replicate the reload skip path (no subject growth): touch updated_at only.
        conn.execute(
            "UPDATE favorites SET updated_at=strftime('%s','now')
             WHERE server=?1 AND board=?2 AND thread_id=?3",
            params![SERVER, BOARD, THREAD],
        )
        .unwrap();

        assert_eq!(read_status(&conn), "warned");
    }

    /// Archived favorites must not appear in the list (archived=0 filter).
    #[test]
    fn list_excludes_archived() {
        let conn = setup();
        // Insert a second favorite and mark it archived.
        conn.execute(
            "INSERT INTO favorites (thread_id, server, board, board_name, title, archived)
             VALUES ('9999999999', ?1, ?2, 'name', 'archived', 1)",
            params![SERVER, BOARD],
        )
        .unwrap();

        let sql = format!("{SELECT_FAVORITE} WHERE archived = 0");
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows: Vec<Favorite> = stmt
            .query_map([], row_to_favorite)
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        // Only the fixture favorite (not archived) should appear.
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].thread_id, THREAD);
    }

    /// Each listed favorite carries its own post numbers so the client can leave
    /// them out of the unread badge (docs/spec.md §8.1).
    #[test]
    fn list_favorites_carries_own_post_numbers() {
        let conn = setup();
        conn.execute(
            "INSERT INTO favorites (thread_id, server, board, board_name, title)
             VALUES ('2', ?1, ?2, 'name', '')",
            params![SERVER, BOARD],
        )
        .unwrap();
        for num in [61, 12] {
            conn.execute(
                "INSERT INTO own_posts (server, board, thread_id, res_num, body)
                 VALUES (?1, ?2, ?3, ?4, '')",
                params![SERVER, BOARD, THREAD, num],
            )
            .unwrap();
        }

        let rows = list_favorites(&conn, 0).unwrap();
        let own = |id: &str| {
            rows.iter()
                .find(|f| f.thread_id == id)
                .unwrap()
                .own_res
                .clone()
        };
        assert_eq!(own(THREAD), vec![12, 61]);
        assert_eq!(own("2"), Vec::<i64>::new());
    }

    /// `list_archives` equivalent: only archived=1 favorites are returned.
    #[test]
    fn list_archives_returns_only_archived() {
        let conn = setup();
        // Archive the fixture favorite.
        conn.execute(
            "UPDATE favorites SET archived=1 WHERE server=?1 AND board=?2 AND thread_id=?3",
            params![SERVER, BOARD, THREAD],
        )
        .unwrap();
        // Insert a non-archived one.
        conn.execute(
            "INSERT INTO favorites (thread_id, server, board, board_name, title)
             VALUES ('8888888888', ?1, ?2, 'name', 'active')",
            params![SERVER, BOARD],
        )
        .unwrap();

        let sql = format!("{SELECT_FAVORITE} WHERE archived = 1");
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows: Vec<Favorite> = stmt
            .query_map([], row_to_favorite)
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].thread_id, THREAD);
    }

    /// `patch_archived` (via `set_archived`, the function the handler calls): archived
    /// toggles true→false→true without error.
    #[test]
    fn patch_archived_toggles_bidirectionally() {
        let conn = setup();

        // Set archived=1.
        let n = set_archived(&conn, SERVER, BOARD, THREAD, 1).unwrap();
        assert_eq!(n, 1);
        let archived: i64 = conn
            .query_row(
                "SELECT archived FROM favorites WHERE server=?1 AND board=?2 AND thread_id=?3",
                params![SERVER, BOARD, THREAD],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(archived, 1);

        // Set archived=0 (unarchive).
        let n = set_archived(&conn, SERVER, BOARD, THREAD, 0).unwrap();
        assert_eq!(n, 1);
        let archived: i64 = conn
            .query_row(
                "SELECT archived FROM favorites WHERE server=?1 AND board=?2 AND thread_id=?3",
                params![SERVER, BOARD, THREAD],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(archived, 0);

        // Set archived=1 again (round trip).
        let n = set_archived(&conn, SERVER, BOARD, THREAD, 1).unwrap();
        assert_eq!(n, 1);
        let archived: i64 = conn
            .query_row(
                "SELECT archived FROM favorites WHERE server=?1 AND board=?2 AND thread_id=?3",
                params![SERVER, BOARD, THREAD],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(archived, 1);
    }

    /// A second replace fully overwrites the previous body (no leftover text from the first).
    #[test]
    fn replace_blob_overwrites_previous_body() {
        let conn = setup();
        replace_blob(
            &conn,
            SERVER,
            BOARD,
            THREAD,
            "古い<>sage<>d ID:x<>古い本文<>t\n",
            0,
        )
        .unwrap();
        replace_blob(
            &conn,
            SERVER,
            BOARD,
            THREAD,
            "新しい<>sage<>d ID:y<>新本文<>t\n",
            0,
        )
        .unwrap();
        let raw: String = conn
            .query_row(
                "SELECT raw FROM dat_blobs WHERE server=?1 AND board=?2 AND thread_id=?3",
                params![SERVER, BOARD, THREAD],
                |r| r.get(0),
            )
            .unwrap();
        let res = parse_dat(&raw);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].body, "新本文");
    }

    /// `get_dat` own-post marking: after INSERT into `own_posts`, the matching res must have
    /// r.own = true and all other reses must have r.own = false.
    /// This directly tests the query + loop in the `get_dat` handler (without HTTP).
    #[test]
    fn get_dat_marks_own_posts() {
        let conn = setup();
        // Store a 3-post dat.
        let dat = "名無し<>sage<>d ID:aaa<>本文1<>スレタイ\n\
                   名無し<><>d ID:bbb<>本文2<>\n\
                   名無し<><>d ID:ccc<>本文3<>\n";
        replace_blob(&conn, SERVER, BOARD, THREAD, dat, 0).unwrap();

        // Register res 2 as an own post.
        conn.execute(
            "INSERT INTO own_posts (server, board, thread_id, res_num, body)
             VALUES (?1, ?2, ?3, 2, '本文2')",
            params![SERVER, BOARD, THREAD],
        )
        .unwrap();

        // Replicate the get_dat own-marking logic.
        let mut res = read_blob_posts(&conn, SERVER, BOARD, THREAD).unwrap();
        let own_nums: std::collections::HashSet<i64> = conn
            .prepare("SELECT res_num FROM own_posts WHERE server=?1 AND board=?2 AND thread_id=?3")
            .unwrap()
            .query_map(params![SERVER, BOARD, THREAD], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for r in &mut res {
            if own_nums.contains(&r.num) {
                r.own = true;
            }
        }

        assert_eq!(res.len(), 3);
        assert!(!res[0].own, "res 1 must NOT be own");
        assert!(res[1].own, "res 2 must be own (inserted into own_posts)");
        assert!(!res[2].own, "res 3 must NOT be own");
    }

    /// Inserting the same `own_post` twice (INSERT OR REPLACE) must not create duplicates.
    #[test]
    fn own_post_insert_or_replace_is_idempotent() {
        let conn = setup();
        for _ in 0..2 {
            conn.execute(
                "INSERT OR REPLACE INTO own_posts (server, board, thread_id, res_num, body)
                 VALUES (?1, ?2, ?3, 5, 'テスト本文')",
                params![SERVER, BOARD, THREAD],
            )
            .unwrap();
        }
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM own_posts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1, "INSERT OR REPLACE must produce exactly one row");

        // Verify the stored body.
        let body: String = conn
            .query_row(
                "SELECT body FROM own_posts WHERE server=?1 AND board=?2 AND thread_id=?3 AND res_num=5",
                params![SERVER, BOARD, THREAD],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(body, "テスト本文");
    }
}
