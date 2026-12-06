//! The built page in a real browser, for what only a browser's engine shows: where things lie
//! and how big they are, scrolling, the colours the theme resolves to, the styles a phone gets,
//! and the browser's own history and reload. The rest of the page is tested in happy-dom
//! (client/src/page/*.test.ts).
//!
//! One `chrome-headless-shell` browser is shared across the run, driving up to four isolated
//! `BrowserContext`s in parallel over direct CDP WebSocket. Read-only faked-API tests share one
//! `itest-server` (the real router on an in-memory database, serving `client/build`: build it
//! first with `cd client && bun run build`); tests that seed images or mutate database/mock state
//! each get their own isolated `itest-server`. Set `CHROME_CDP_URL=ws://...` to reuse an already
//! running `chrome-headless-shell`. `cargo test --test page -- <words>` runs the tests whose
//! titles hold any of the words; `--skip <words>` leaves those out.
#![allow(clippy::unwrap_used)] // helpers outside #[test] fn s
use serde_json::{json, Value};
use std::{future::Future, pin::Pin, sync::Arc, time::Instant};
use tokio::sync::Semaphore;

use browser::{Browser, Page};
use itest::Itest;

#[path = "support/browser.rs"]
mod browser;
#[path = "support/cdp.rs"]
mod cdp;
#[path = "support/itest.rs"]
mod itest;

/// Maximum number of concurrent `BrowserContext`s sharing the single browser process.
const CONCURRENCY: usize = 4;

type Run = Pin<Box<dyn Future<Output = ()> + Send>>;
/// A test: its title, and what it does on the page and the app.
type Test = (&'static str, fn(Arc<Page>, Arc<Itest>) -> Run);

macro_rules! test {
    ($title:literal, $test:ident) => {
        ($title, |page, app| Box::pin($test(page, app)))
    };
}

#[path = "page/history.rs"]
mod history;
#[path = "page/layout.rs"]
mod layout;
#[path = "page/scroll.rs"]
mod scroll;
#[path = "page/stack.rs"]
mod stack;
#[path = "page/style.rs"]
mod style;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fixture {
    /// Read-only static/faked-API tests share one `itest-server`.
    Shared,
    /// Tests that seed images or mutate DB/mock state run against an isolated `itest-server`.
    Isolated,
}

/// The test groups and their server isolation mode.
const PARTS: [(Fixture, &[Test]); 6] = [
    (Fixture::Shared, layout::TESTS),
    (Fixture::Shared, style::TESTS),
    (Fixture::Isolated, style::ISOLATED_TESTS),
    (Fixture::Shared, scroll::TESTS),
    (Fixture::Isolated, history::TESTS),
    (Fixture::Isolated, stack::TESTS),
];

/// What every document of the page runs first: the stand-in for the app's answers, and the
/// finders and measures of the tests.
const PAGE_JS: &str = include_str!("support/page.js");

/// Has the documents the page opens from now on answer their fetches of /api/* from
/// `routes` (`[{method?, path | pattern, json, status?}]`, the first that matches), as the
/// happy-dom tests' fake server does.
async fn fake(page: &Page, routes: Value) {
    fake_js(page, &format!("window.__routes = {routes};")).await;
}

/// As [`fake`], with the documents running `script` to set `window.__routes`: a route may
/// then answer with `answer(asked)` (`{method, path, body}`) and keep state in the document.
async fn fake_js(page: &Page, script: &str) {
    page.cdp(
        "Page.addScriptToEvaluateOnNewDocument",
        json!({"source": script}),
    )
    .await;
}

/// Opens `path` of the app.
async fn visit(page: &Page, app: &Itest, path: &str) {
    page.open(&format!("{}{path}", app.app)).await;
}

/// Waits until the element `element` (a script that finds it, with `t.…`) is on the screen.
async fn shows(page: &Page, element: &str) {
    page.until(
        &format!("{element} shows"),
        &format!("return t.shows({element});"),
        Value::Null,
    )
    .await;
}

/// Waits until the element `element` is in the page but not on the screen, or not there.
async fn hidden(page: &Page, element: &str) {
    page.until(
        &format!("{element} is hidden"),
        &format!("return !t.shows({element});"),
        Value::Null,
    )
    .await;
}

/// Waits until `script` returns `want`; fails saying what it returned last.
async fn until_is(page: &Page, what: &str, script: &str, want: Value) {
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match page.try_js(script, Value::Null).await {
            Ok(value) if value == want => return,
            Ok(value) => {
                assert!(Instant::now() < deadline, "{what}: {value}, not {want}");
            }
            Err(error) if cdp::is_transient_eval_error(&error) && Instant::now() < deadline => {}
            Err(error) => {
                panic!("the page could not run `{script}` while waiting for {what}: {error}");
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// Clicks the middle of the element `element` with the mouse `button` ("left", "right"),
/// as a person does: the browser scrolls it into sight first.
async fn click(page: &Page, element: &str, button: &str) {
    let box_ = page
        .until(
            &format!("{element} can be clicked"),
            // in sight, still for a frame, and the element itself under its middle
            &format!(
                "const el = {element}; if (!t.shows(el)) return null; \
                 el.scrollIntoView({{block: 'nearest', inline: 'nearest'}}); \
                 const before = t.box(el).join(); \
                 return new Promise((done) => requestAnimationFrame(() => {{ \
                   const box = t.box(el); if (box.join() !== before) return done(null); \
                   const hit = document.elementFromPoint(box[0] + box[2] / 2, box[1] + box[3] / 2); \
                   done(hit && (hit === el || el.contains(hit)) ? box : null); }}));"
            ),
            Value::Null,
        )
        .await;
    let x = box_[0].as_f64().unwrap() + box_[2].as_f64().unwrap() / 2.0;
    let y = box_[1].as_f64().unwrap() + box_[3].as_f64().unwrap() / 2.0;
    page.mouse("moved", x, y, "none").await;
    page.mouse("pressed", x, y, button).await;
    page.mouse("released", x, y, button).await;
}

/// Fires `kind` ("click", "contextmenu") at the element `element`, once it is on the screen:
/// for a test that measures what opens, not the press that opens it.
async fn fire(page: &Page, element: &str, kind: &str) {
    page.until(
        &format!("{element} takes a {kind}"),
        &format!(
            "const el = {element}; if (!t.shows(el)) return false; \
             el.dispatchEvent(new MouseEvent('{kind}', {{bubbles: true, cancelable: true, \
               button: '{kind}' === 'contextmenu' ? 2 : 0}})); return true;"
        ),
        Value::Null,
    )
    .await;
}

/// The box of the element `element`: [left, top, width, height, right, bottom].
async fn box_of(page: &Page, element: &str) -> Vec<f64> {
    let found = page
        .until(
            &format!("{element} is there"),
            &format!("const el = {element}; return el ? t.box(el) : null;"),
            Value::Null,
        )
        .await;
    found
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_f64().unwrap())
        .collect()
}

/// A favorite as `GET /api/favorites` lists it.
fn favorite(thread_id: &str, title: &str, res_count: u32, read_res: u32) -> Value {
    json!({
        "server": "egg", "board": "applism", "board_name": "アプリ", "thread_id": thread_id,
        "title": title, "res_count": res_count, "read_res": read_res, "rating": 0,
        "status": "active",
    })
}

/// A stored dat of `count` posts (本文1…), with `read_res`.
fn dat(title: &str, count: u32, read_res: u32) -> Value {
    let res: Vec<Value> = (1..=count)
        .map(|n| {
            json!({"num": n, "name": "名無し", "mail": "", "date": format!("2025 ID:x{n}"),
                "body": format!("本文{n}")})
        })
        .collect();
    json!({"title": title, "res_count": count, "read_res": read_res, "status": "active",
        "mosaic_urls": [], "res": res})
}

/// The answers of a list of `favorites` whose threads all hold `dat`.
fn thread_routes(favorites: &Value, dat: &Value) -> Value {
    json!([
        {"path": "/api/favorites", "json": favorites},
        {"pattern": "/dat$", "json": dat},
        {"pattern": "/reload$", "json": {"res_count": dat["res_count"], "read_res": 0, "status": "active"}},
        {"pattern": "/progress$", "json": {"ok": true}},
        {"pattern": "^/api/(ng-ids|ng-words|ng-wacchoi)$", "method": "GET", "json": []},
    ])
}

// ---- running them ----

/// Which tests a run takes, as `cargo test` passes its words on: titles that hold any of the
/// words (all, when there are none), and none that hold a word after `--skip`; with
/// `--exact`, a word is a whole title. Other options are left alone.
fn chosen(args: &[String]) -> impl Fn(&str) -> bool {
    let mut words = Vec::new();
    let mut skipped = Vec::new();
    let mut exact = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--skip" => skipped.extend(args.next().cloned()),
            "--exact" => exact = true,
            option if option.starts_with('-') => {}
            word => words.push(word.to_owned()),
        }
    }
    move |title: &str| {
        let holds = |word: &String| {
            if exact {
                title == word
            } else {
                title.contains(word.as_str())
            }
        };
        (words.is_empty() || words.iter().any(holds)) && !skipped.iter().any(holds)
    }
}

/// What a panic said.
fn said(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|&said| said.to_owned()))
        .unwrap_or_default()
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let chosen = chosen(&args);
    let tests: Vec<(Fixture, &Test)> = PARTS
        .iter()
        .flat_map(|&(fixture, part)| part.iter().map(move |test| (fixture, test)))
        .filter(|(_, test)| chosen(test.0))
        .collect();
    if args.iter().any(|arg| arg == "--list") {
        for (_, (title, _)) in &tests {
            println!("{title}: test");
        }
        return std::process::ExitCode::SUCCESS;
    }
    let count = tests.len();
    println!("\nrunning {count} tests");
    if count == 0 {
        return std::process::ExitCode::SUCCESS;
    }
    assert!(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("client/build/index.html")
            .is_file(),
        "the page is not built: run `bun run build` in client/ first"
    );
    let began = Instant::now();
    let shared_app = if tests.iter().any(|(fixture, _)| *fixture == Fixture::Shared) {
        Some(Arc::new(
            tokio::task::spawn_blocking(Itest::start).await.unwrap(),
        ))
    } else {
        None
    };
    let browser = Arc::new(Browser::start().await);
    let limit = Arc::new(Semaphore::new(CONCURRENCY));

    let mut handles = Vec::with_capacity(count);
    for (fixture, &(title, test)) in tests {
        let browser = Arc::clone(&browser);
        let limit = Arc::clone(&limit);
        let shared = shared_app.clone();
        handles.push(tokio::spawn(async move {
            let _permit = limit.acquire_owned().await.unwrap();
            let app = match fixture {
                Fixture::Shared => shared.expect("shared itest-server started"),
                Fixture::Isolated => {
                    Arc::new(tokio::task::spawn_blocking(Itest::start).await.unwrap())
                }
            };
            let page = Arc::new(browser.new_page(&[PAGE_JS]).await);
            // each test begins in an isolated BrowserContext in a 1280 by 720 light window
            page.look("light", 1280, 720, 1.0, false).await;
            let started = Instant::now();
            let ran = tokio::spawn(test(Arc::clone(&page), Arc::clone(&app))).await;
            let took = started.elapsed().as_secs_f64();
            page.close().await;
            drop(app);
            (title, ran, took)
        }));
    }

    let mut failed = Vec::new();
    for handle in handles {
        let (title, ran, took) = handle.await.unwrap();
        match ran {
            Ok(()) => println!("test {title} ... ok ({took:.2}s)"),
            Err(error) => {
                println!("test {title} ... FAILED: {}", said(&*error.into_panic()));
                failed.push(title);
            }
        }
    }
    drop(shared_app);
    Arc::try_unwrap(browser).ok().unwrap().close().await;
    let seconds = began.elapsed().as_secs_f64();
    if failed.is_empty() {
        println!("\ntest result: ok. {count} passed; 0 failed; finished in {seconds:.2}s\n");
        std::process::ExitCode::SUCCESS
    } else {
        println!("\nfailures:");
        for title in &failed {
            println!("    {title}");
        }
        println!(
            "\ntest result: FAILED. {} passed; {} failed; finished in {seconds:.2}s\n",
            count - failed.len(),
            failed.len()
        );
        std::process::ExitCode::from(101)
    }
}
