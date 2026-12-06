use serde_json::json;
use std::path::Path;

#[path = "support/cdp.rs"]
mod cdp;

#[test]
fn chrome_args_include_required_headless_flags_and_exclude_single_process() {
    let args = cdp::chrome_args(Path::new("/tmp/test-profile"));

    for required in [
        "--remote-debugging-port=0",
        "--user-data-dir=/tmp/test-profile",
        "--window-size=1280,800",
        "--hide-scrollbars",
        "--no-first-run",
        "--no-default-browser-check",
        "--no-proxy-server",
        "--password-store=basic",
        "--use-mock-keychain",
        "--disable-gpu",
        "--disable-dev-shm-usage",
    ] {
        assert!(
            args.iter().any(|arg| arg == required),
            "missing required chrome flag {required}: {args:?}"
        );
    }
    assert!(
        !args.iter().any(|arg| arg.starts_with("--single-process")),
        "must not pass --single-process: {args:?}"
    );
    assert!(
        !args.iter().any(|arg| arg.starts_with("--headless=new")),
        "must not pass --headless=new: {args:?}"
    );
}

#[test]
fn parse_ws_url_extracts_devtools_endpoint_from_stderr_log() {
    let log =
        "\nDevTools listening on ws://127.0.0.1:40359/devtools/browser/97ace592\n[WARNING] noise\n";
    assert_eq!(
        cdp::parse_ws_url(log).as_deref(),
        Some("ws://127.0.0.1:40359/devtools/browser/97ace592"),
        "should extract the DevTools WebSocket URL from stderr log"
    );
    assert_eq!(
        cdp::parse_ws_url("[WARNING] no endpoint yet\n"),
        None,
        "should return None until DevTools prints its listening URL"
    );
}

#[test]
fn normalize_cdp_url_handles_empty_valid_and_invalid_values() {
    assert_eq!(
        cdp::normalize_cdp_url(None),
        Ok(None),
        "unset CHROME_CDP_URL should launch a managed browser"
    );
    assert_eq!(
        cdp::normalize_cdp_url(Some("   ")),
        Ok(None),
        "blank CHROME_CDP_URL should launch a managed browser"
    );
    assert_eq!(
        cdp::normalize_cdp_url(Some(" ws://127.0.0.1:9222/devtools/browser/abc \n")),
        Ok(Some("ws://127.0.0.1:9222/devtools/browser/abc".to_owned())),
        "ws:// URL should be trimmed and accepted"
    );
    assert_eq!(
        cdp::normalize_cdp_url(Some("wss://example.test/devtools/browser/abc")),
        Ok(Some("wss://example.test/devtools/browser/abc".to_owned())),
        "wss:// URL should be accepted"
    );
    assert!(
        cdp::normalize_cdp_url(Some("http://127.0.0.1:9222")).is_err(),
        "non-WebSocket URL should be rejected"
    );
}

#[test]
fn truthy_follows_javascript_semantics() {
    for falsy in [json!(null), json!(false), json!(0), json!(0.0), json!("")] {
        assert!(!cdp::truthy(&falsy), "{falsy} should be falsy");
    }
    for truthy in [
        json!(true),
        json!(1),
        json!(-1),
        json!("ok"),
        json!([]),
        json!({}),
    ] {
        assert!(cdp::truthy(&truthy), "{truthy} should be truthy");
    }
}

#[test]
fn wrap_js_normalizes_args_and_guards_trailing_line_comments() {
    let no_args = cdp::wrap_js("return 1; // comment", &json!(null));
    assert!(
        no_args.contains("return 1; // comment\n}).apply(null, [])"),
        "null args should become [] and trailing comment must not swallow closing brace: {no_args}"
    );

    let single = cdp::wrap_js("return arguments[0];", &json!("card"));
    assert!(
        single.ends_with(".apply(null, [\"card\"])"),
        "scalar arg should be wrapped in a 1-element array: {single}"
    );

    let many = cdp::wrap_js("return arguments.length;", &json!([1, "two"]));
    assert!(
        many.ends_with(".apply(null, [1,\"two\"])"),
        "array args should be forwarded as-is: {many}"
    );
}

#[test]
fn transient_eval_errors_detect_navigation_races() {
    for error in [
        "Execution context was destroyed.",
        "Cannot find context with specified id",
        "Inspected target navigated or closed",
    ] {
        assert!(
            cdp::is_transient_eval_error(error),
            "{error} should be classified as a transient navigation error"
        );
    }
    assert!(
        !cdp::is_transient_eval_error("ReferenceError: x is not defined"),
        "ordinary script error must not be treated as transient"
    );
}

#[test]
fn key_events_maps_supported_keys_and_control_modifier() {
    let escape = cdp::key_events("Escape").expect("Escape should be supported");
    assert_eq!(
        escape,
        vec![
            json!({"type": "rawKeyDown", "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27, "modifiers": 0}),
            json!({"type": "keyUp", "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27, "modifiers": 0}),
        ],
        "Escape should emit rawKeyDown and keyUp with code 27 and modifiers 0"
    );

    let ctrl_left =
        cdp::key_events("Control+ArrowLeft").expect("Control+ArrowLeft should be supported");
    assert_eq!(
        ctrl_left,
        vec![
            json!({"type": "rawKeyDown", "key": "ArrowLeft", "code": "ArrowLeft", "windowsVirtualKeyCode": 37, "modifiers": 2}),
            json!({"type": "keyUp", "key": "ArrowLeft", "code": "ArrowLeft", "windowsVirtualKeyCode": 37, "modifiers": 2}),
        ],
        "Control+ArrowLeft should set Ctrl modifier bit (2) and key code 37"
    );

    assert!(
        cdp::key_events("ArrowRight").is_some(),
        "ArrowRight should be supported"
    );
    assert!(
        cdp::key_events("UnknownKey").is_none(),
        "unknown key should return None"
    );
}

#[test]
fn mouse_event_builds_cdp_payload_with_button_mask() {
    assert_eq!(
        cdp::mouse_event("moved", 10.0, 20.0, "none"),
        Some(
            json!({"type": "mouseMoved", "x": 10.0, "y": 20.0, "button": "none", "buttons": 0, "clickCount": 0})
        ),
        "moved with none should have buttons=0 and clickCount=0"
    );
    assert_eq!(
        cdp::mouse_event("pressed", 10.0, 20.0, "right"),
        Some(
            json!({"type": "mousePressed", "x": 10.0, "y": 20.0, "button": "right", "buttons": 2, "clickCount": 1})
        ),
        "pressed with right should have buttons=2 and clickCount=1"
    );
    assert_eq!(
        cdp::mouse_event("released", 10.0, 20.0, "left"),
        Some(
            json!({"type": "mouseReleased", "x": 10.0, "y": 20.0, "button": "left", "buttons": 0, "clickCount": 1})
        ),
        "released should clear buttons mask"
    );
    assert_eq!(
        cdp::mouse_event("unknown", 0.0, 0.0, "left"),
        None,
        "unknown mouse kind should return None"
    );
}

#[test]
fn history_target_entry_resolves_back_and_forward_safely() {
    let history = json!({
        "currentIndex": 1,
        "entries": [
            {"id": 10, "url": "http://127.0.0.1/"},
            {"id": 20, "url": "http://127.0.0.1/egg/applism/123"},
            {"id": 30, "url": "http://127.0.0.1/register"},
        ]
    });
    assert_eq!(
        cdp::history_target_entry(&history, -1),
        Some(10),
        "back from index 1 should pick entry 0 (id 10)"
    );
    assert_eq!(
        cdp::history_target_entry(&history, 1),
        Some(30),
        "forward from index 1 should pick entry 2 (id 30)"
    );
    assert_eq!(
        cdp::history_target_entry(&history, -2),
        None,
        "back past start of history should return None"
    );
    assert_eq!(
        cdp::history_target_entry(&history, 2),
        None,
        "forward past end of history should return None"
    );
}
