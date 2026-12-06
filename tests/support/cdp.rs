//! Pure helpers for driving `chrome-headless-shell` over the Chrome `DevTools` Protocol.
use serde_json::{json, Value};
use std::path::Path;

const DEVTOOLS_PREFIX: &str = "DevTools listening on ";

/// Command-line flags for launching `chrome-headless-shell` on headless Linux.
///
/// Includes the proxy/keychain/GPU/shm flags required to prevent D-Bus and proxy hangs,
/// and omits `--single-process`.
pub fn chrome_args(profile_dir: &Path) -> Vec<String> {
    vec![
        "--remote-debugging-port=0".to_owned(),
        format!("--user-data-dir={}", profile_dir.display()),
        // without the scroll bars hidden a narrow window loses 15px to one
        "--window-size=1280,800".to_owned(),
        "--hide-scrollbars".to_owned(),
        "--no-first-run".to_owned(),
        "--no-default-browser-check".to_owned(),
        "--no-proxy-server".to_owned(),
        "--password-store=basic".to_owned(),
        "--use-mock-keychain".to_owned(),
        "--disable-gpu".to_owned(),
        "--disable-dev-shm-usage".to_owned(),
    ]
}

/// Extracts the `DevTools` WebSocket URL printed to stderr by `chrome-headless-shell`.
pub fn parse_ws_url(log: &str) -> Option<String> {
    log.lines().find_map(|line| {
        let rest = line.split_once(DEVTOOLS_PREFIX)?.1.trim();
        (rest.starts_with("ws://") || rest.starts_with("wss://")).then(|| rest.to_owned())
    })
}

/// Validates an optional `CHROME_CDP_URL` environment variable value.
pub fn normalize_cdp_url(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if value.starts_with("ws://") || value.starts_with("wss://") {
        Ok(Some(value.to_owned()))
    } else {
        Err(format!(
            "CHROME_CDP_URL must start with ws:// or wss:// (got {value:?})"
        ))
    }
}

/// Whether a JSON value is one JavaScript takes for true.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(yes) => *yes,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// Wraps a script body and `arguments` array into an async IIFE for `Runtime.evaluate`.
pub fn wrap_js(script: &str, args: &Value) -> String {
    let normalized = match args {
        Value::Array(_) => args.clone(),
        Value::Null => json!([]),
        one => json!([one]),
    };
    let serialized = serde_json::to_string(&normalized).unwrap_or_else(|_| "[]".to_owned());
    format!("(async function() {{\n{script}\n}}).apply(null, {serialized})")
}

/// Whether a `Runtime.evaluate` protocol error happened because the page navigated mid-poll.
pub fn is_transient_eval_error(error: &str) -> bool {
    error.contains("Execution context was destroyed")
        || error.contains("Cannot find context with specified id")
        || error.contains("Inspected target navigated or closed")
}

/// Builds CDP `Input.dispatchKeyEvent` payloads for pressing and releasing `key`
/// (`Escape`, `ArrowLeft`, `ArrowRight`, optionally prefixed with `Control+`).
pub fn key_events(key: &str) -> Option<Vec<Value>> {
    let (modifiers, name) = key
        .strip_prefix("Control+")
        .map_or((0u32, key), |rest| (2u32, rest));
    let code = match name {
        "Escape" => 27u32,
        "ArrowLeft" => 37u32,
        "ArrowRight" => 39u32,
        _ => return None,
    };
    Some(vec![
        json!({
            "type": "rawKeyDown",
            "key": name,
            "code": name,
            "windowsVirtualKeyCode": code,
            "modifiers": modifiers,
        }),
        json!({
            "type": "keyUp",
            "key": name,
            "code": name,
            "windowsVirtualKeyCode": code,
            "modifiers": modifiers,
        }),
    ])
}

/// Builds a CDP `Input.dispatchMouseEvent` payload for `pressed`, `moved`, or `released`.
pub fn mouse_event(kind: &str, x: f64, y: f64, button: &str) -> Option<Value> {
    let (event_type, clicks) = match kind {
        "pressed" => ("mousePressed", 1u32),
        "moved" => ("mouseMoved", 0u32),
        "released" => ("mouseReleased", 1u32),
        _ => return None,
    };
    let held = match (event_type, button) {
        ("mouseReleased", _) | (_, "none") => 0u32,
        (_, "right") => 2u32,
        _ => 1u32,
    };
    Some(json!({
        "type": event_type,
        "x": x,
        "y": y,
        "button": button,
        "buttons": held,
        "clickCount": clicks,
    }))
}

/// Resolves the target navigation history entry ID for `delta` (`-1` for back, `+1` for forward).
pub fn history_target_entry(history: &Value, delta: isize) -> Option<i64> {
    let current = usize::try_from(history.get("currentIndex")?.as_i64()?).ok()?;
    let target = current.checked_add_signed(delta)?;
    history
        .get("entries")?
        .as_array()?
        .get(target)?
        .get("id")?
        .as_i64()
}
