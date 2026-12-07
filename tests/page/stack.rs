//! From the page to SQLite and back in one go: the page talks to the real router on an
//! in-memory database, and the stand-in for 5ch serves the dats (no answers are faked).
use super::{click, fire, shows, until_is, visit, Itest, Page, Test};
use reqwest::Method;
use serde_json::{json, Value};
use std::sync::Arc;

const THREAD: &str = "/api/favorites/egg/applism/1771127145";

/// A favorite on `board` whose stored dat holds `blob_posts` (本文N, ID:abcN).
async fn seed(
    app: &Itest,
    board: &str,
    thread_id: &str,
    title: &str,
    res_count: u32,
    blob_posts: u32,
) {
    app.post(
        &format!("{}/_control/seed-favorite", app.app),
        json!({"server": "egg", "board": board, "thread_id": thread_id, "title": title,
            "res_count": res_count, "blob_posts": blob_posts}),
    )
    .await;
}

/// What the stand-in's subject.txt reports and its dat holds, for the thread of `THREAD`.
async fn program(app: &Itest, title: &str, count: u32) {
    app.post(
        &format!("{}/_control/thread", app.mock),
        json!({"server": "egg", "board": "applism", "thread_id": "1771127145", "title": title,
            "res_count": count, "dat_posts": count, "gone": false}),
    )
    .await;
}

/// The button named `name`, by its text or its label.
fn button(name: &str) -> String {
    format!(
        "[...document.querySelectorAll('button')].find((b) => t.shows(b) && \
         (b.textContent.trim() === '{name}' || b.getAttribute('aria-label') === '{name}'))"
    )
}

/// The struck-through header of a hidden post that says `text`.
fn ng_header(text: &str) -> String {
    format!(
        "[...document.querySelectorAll('del.ng')].find((el) => el.textContent.includes('{text}'))"
    )
}

async fn gone(page: &Page, element: &str) {
    until_is(
        page,
        &format!("{element} is gone"),
        &format!("return ({element}) ?? null;"),
        Value::Null,
    )
    .await;
}

async fn footer_refresh_heals_a_drifted_favorite(page: Arc<Page>, app: Arc<Itest>) {
    // Drifted: the metadata says 117, the stored dat holds 111; 5ch has 117.
    seed(&app, "applism", "1771127145", "テストスレ", 117, 111).await;
    program(&app, "テストスレ", 117).await;

    visit(&page, &app, "/").await;
    click(&page, "t.$('.info')", "left").await;
    // The footer 更新 runs the real HEAD -> dat -> DB replace -> getDat flow.
    fire(
        &page,
        "[...t.$('.detail-pane').querySelectorAll('button')].find((b) => b.textContent.trim() === '更新' || b.getAttribute('aria-label') === '更新')",
        "click",
    )
    .await;
    shows(&page, "t.text('本文117')").await;
    shows(&page, "t.text('本文112')").await;
}

async fn a_post_from_the_viewer_is_not_unread(page: Arc<Page>, app: Arc<Itest>) {
    let api = format!("{}{THREAD}", app.app);
    seed(&app, "applism", "1771127145", "未読テストスレ", 20, 20).await;
    app.post(&format!("{api}/progress"), json!({"read_res": 20}))
        .await;
    let (status, _) = app
        .send(
            Method::PATCH,
            &format!("{api}/rating"),
            &json!({"rating": 3}),
        )
        .await;
    assert_eq!(status, 200, "status");

    // The user writes res 21; 5ch's dat then holds it.
    app.post(
        &format!("{}/_control/bbs-cgi", app.mock),
        json!({"next_res": 21}),
    )
    .await;
    program(&app, "未読テストスレ", 21).await;
    app.post(&format!("{api}/post"), json!({"message": "テスト"}))
        .await;
    app.get(&format!("{api}/reload")).await;

    let listed = app.get(&format!("{}/api/favorites", app.app)).await;
    let row = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["thread_id"] == json!("1771127145"))
        .unwrap()
        .clone();
    assert_eq!(
        [&row["res_count"], &row["read_res"], &row["own_res"]],
        [&json!(21), &json!(20), &json!([21])],
        "{row}"
    );
    let news = format!("{}/api/news", app.app);
    assert_eq!(
        app.get(&news).await["items"],
        json!([]),
        "app.get(&news).await[\"items\"]"
    );
    visit(&page, &app, "/").await;
    shows(
        &page,
        "[...document.querySelectorAll('.list-pane .thread')].find((el) => el.textContent.includes('未読テストスレ'))",
    )
    .await;
    gone(&page, "t.$('.list-pane .thread .unread')").await;

    // Someone else replies: only that post is unread.
    program(&app, "未読テストスレ", 22).await;
    app.get(&format!("{api}/reload")).await;
    let items = app.get(&news).await["items"].clone();
    assert_eq!(items[0]["id"], json!("egg/applism/1771127145"), "{items}");
    assert_eq!(items.as_array().unwrap().len(), 1, "{items}");
    assert_eq!(items[0]["_news"]["unread"], json!(1), "{items}");
    page.history("refresh").await;
    until_is(
        &page,
        "the unread badge",
        "return t.$('.list-pane .thread .unread')?.textContent.trim() ?? null;",
        json!("1"),
    )
    .await;
}

/// The rules at `/api/ng-<kind>`, without their wall-clock `created_at`.
async fn rules(app: &Itest, kind: &str) -> Value {
    let mut listed = app.get(&format!("{}/api/ng-{kind}", app.app)).await;
    for rule in listed.as_array_mut().unwrap() {
        rule.as_object_mut().unwrap().remove("created_at");
    }
    listed
}

async fn an_ng_word_hides_posts_on_its_board_only(page: Arc<Page>, app: Arc<Itest>) {
    seed(&app, "applism", "1771127145", "板Aのスレ1", 3, 3).await;
    seed(&app, "applism", "1771127146", "板Aのスレ2", 3, 3).await;
    seed(&app, "other", "1771127147", "板Bのスレ", 3, 3).await;
    app.post(
        &format!("{}/api/ng-words", app.app),
        json!({"server": "egg", "board": "applism", "kind": "text", "pattern": "本文2"}),
    )
    .await;

    // Board A, thread 1: post 2 is hidden behind the NG Word disclosure.
    visit(&page, &app, "/egg/applism/1771127145").await;
    shows(&page, "t.text('本文1')").await;
    shows(&page, &ng_header("2 NG Word")).await;
    gone(&page, "t.text('本文2')").await;
    // Board A, thread 2: the same rule applies without registering it again.
    visit(&page, &app, "/egg/applism/1771127146").await;
    shows(&page, "t.text('本文1')").await;
    gone(&page, "t.text('本文2')").await;
    // Board B: identical body, no rule: shown.
    visit(&page, &app, "/egg/other/1771127147").await;
    shows(&page, "t.text('本文2')").await;
    gone(&page, "t.$('del.ng')").await;
}

async fn an_ng_id_hides_posts_on_its_board_only(page: Arc<Page>, app: Arc<Itest>) {
    seed(&app, "applism", "1771127145", "板Aのスレ1", 3, 3).await;
    seed(&app, "other", "1771127147", "板Bのスレ", 3, 3).await;
    // The seeded post N has ID:abcN, so abc2 is post 2 on both boards.
    app.post(
        &format!("{}/api/ng-ids", app.app),
        json!({"server": "egg", "board": "applism", "ng_id": "abc2"}),
    )
    .await;

    visit(&page, &app, "/egg/applism/1771127145").await;
    shows(&page, &ng_header("2 NG ID")).await;
    gone(&page, "t.text('本文2')").await;
    visit(&page, &app, "/egg/other/1771127147").await;
    shows(&page, "t.text('本文2')").await;
    gone(&page, "t.$('del.ng')").await;
}

async fn registering_and_removing_re_evaluate_the_view(page: Arc<Page>, app: Arc<Itest>) {
    seed(&app, "applism", "1771127145", "板Aのスレ1", 3, 3).await;
    visit(&page, &app, "/egg/applism/1771127145").await;
    shows(&page, "t.text('本文2')").await;

    // A word plus the poster ID from the res body's menu.
    fire(&page, "t.text('本文2')", "contextmenu").await;
    fire(&page, &button("NG Word に追加"), "click").await;
    shows(&page, "t.$('[data-testid=\"ng-word-form\"]')").await;
    fire(&page, &button("追加"), "click").await;

    // Hidden at once, and both rules reached SQLite with this board's scope.
    gone(&page, "t.text('本文2')").await;
    assert_eq!(
        rules(&app, "words").await,
        json!([{"server": "egg", "board": "applism", "kind": "text", "pattern": "本文2"}]),
        "rules(&app, \"words\").await"
    );
    assert_eq!(
        rules(&app, "ids").await,
        json!([{"server": "egg", "board": "applism", "ng_id": "abc2"}]),
        "rules(&app, \"ids\").await"
    );

    // NG ID wins the disclosure; removing it reveals the remaining NG Word reason.
    fire(&page, &ng_header("2 NG ID"), "contextmenu").await;
    fire(&page, &button("NG IDから削除"), "click").await;
    shows(&page, &ng_header("2 NG Word")).await;
    assert_eq!(
        rules(&app, "ids").await,
        json!([]),
        "rules(&app, \"ids\").await"
    );

    // Removing the word too brings the body back.
    fire(&page, &ng_header("2 NG Word"), "contextmenu").await;
    fire(&page, &button("NG Wordから削除"), "click").await;
    shows(&page, "t.text('本文2')").await;
    assert_eq!(
        rules(&app, "words").await,
        json!([]),
        "rules(&app, \"words\").await"
    );
}

async fn dat_hits(app: &Itest, board: &str, thread_id: &str) -> Value {
    app.get(&format!(
        "{}/_control/dat-hits/{board}/{thread_id}",
        app.mock
    ))
    .await
}

async fn registering_by_url_immediately_shows_fetched_title_count_and_posts(
    page: Arc<Page>,
    app: Arc<Itest>,
) {
    app.post(
        &format!("{}/_control/thread", app.mock),
        json!({
            "server": "egg",
            "board": "applism",
            "thread_id": "1771127301",
            "title": "URL直登録スレ",
            "res_count": 3,
            "dat_posts": 3,
            "gone": false,
        }),
    )
    .await;

    visit(&page, &app, "/register").await;
    shows(&page, "t.$('.add select')").await;
    page.js(
        "const sel = t.$('.add select'); \
         sel.value = 'url'; \
         sel.dispatchEvent(new Event('change', { bubbles: true })); \
         const input = t.$('.add input'); \
         input.value = 'https://egg.5ch.io/test/read.cgi/applism/1771127301/'; \
         input.dispatchEvent(new Event('input', { bubbles: true }));",
        Value::Null,
    )
    .await;
    click(&page, &button("追加"), "left").await;
    until_is(
        &page,
        "url input clears after registration",
        "return t.$('.add input')?.value ?? null;",
        json!(""),
    )
    .await;

    click(&page, "t.$('[data-testid=\"tab-favorites\"]')", "left").await;
    shows(
        &page,
        "[...document.querySelectorAll('.list-pane .thread')].find((el) => el.textContent.includes('URL直登録スレ'))",
    )
    .await;
    until_is(
        &page,
        "unread badge shows 3 immediately",
        "return t.$('.list-pane .thread .unread')?.textContent.trim() ?? null;",
        json!("3"),
    )
    .await;
    assert_eq!(
        dat_hits(&app, "applism", "1771127301").await,
        json!(1),
        "registration must fetch the initial dat once"
    );

    click(&page, "t.$('.list-pane .thread .info')", "left").await;
    shows(&page, "t.text('本文3')").await;
    shows(&page, "t.text('本文1')").await;
    assert_eq!(
        dat_hits(&app, "applism", "1771127301").await,
        json!(1),
        "opening an already-fetched thread must not contact 5ch again"
    );
}

async fn opening_an_unfetched_thread_auto_reloads_and_updates_list(
    page: Arc<Page>,
    app: Arc<Itest>,
) {
    // Register while upstream fails temporarily so the favorite enters with 0 stored posts.
    app.post(
        &format!("{}/_control/thread", app.mock),
        json!({
            "server": "egg",
            "board": "applism",
            "thread_id": "1771127302",
            "title": "開封初回取得スレ",
            "res_count": 4,
            "dat_posts": 4,
            "dat_status": 429,
        }),
    )
    .await;
    app.post(
        &format!("{}/api/favorites", app.app),
        json!({"url": "https://egg.5ch.io/test/read.cgi/applism/1771127302/"}),
    )
    .await;

    // Upstream recovers before the user opens the thread.
    app.post(
        &format!("{}/_control/thread", app.mock),
        json!({
            "server": "egg",
            "board": "applism",
            "thread_id": "1771127302",
            "title": "開封初回取得スレ",
            "res_count": 4,
            "dat_posts": 4,
        }),
    )
    .await;

    visit(&page, &app, "/").await;
    click(&page, "t.$('.list-pane .thread .info')", "left").await;
    shows(&page, "t.text('本文4')").await;
    shows(&page, "t.text('本文1')").await;
    until_is(
        &page,
        "thread title populated after initial fetch",
        "return t.$('[data-testid=\"thread-title\"]')?.textContent.trim() ?? null;",
        json!("開封初回取得スレ"),
    )
    .await;
    shows(
        &page,
        "[...document.querySelectorAll('.list-pane .thread')].find((el) => el.textContent.includes('開封初回取得スレ'))",
    )
    .await;
}

async fn opening_an_unfetched_thread_shows_error_on_failure_and_recovers(
    page: Arc<Page>,
    app: Arc<Itest>,
) {
    app.post(
        &format!("{}/_control/thread", app.mock),
        json!({
            "server": "egg",
            "board": "applism",
            "thread_id": "1771127303",
            "title": "復旧スレ",
            "res_count": 2,
            "dat_posts": 2,
            "dat_status": 429,
        }),
    )
    .await;
    app.post(
        &format!("{}/api/favorites", app.app),
        json!({"url": "https://egg.5ch.io/test/read.cgi/applism/1771127303/"}),
    )
    .await;

    visit(&page, &app, "/egg/applism/1771127303").await;
    shows(&page, "t.$('[data-testid=\"refresh-error\"]')").await;
    gone(&page, "t.$('[data-testid=\"thread-start\"]')").await;
    let overflow = page
        .js(
            "return document.documentElement.scrollWidth <= window.innerWidth;",
            Value::Null,
        )
        .await;
    assert_eq!(
        overflow,
        json!(true),
        "error notice must not cause horizontal overflow"
    );

    // Recover upstream and click manual refresh.
    app.post(
        &format!("{}/_control/thread", app.mock),
        json!({
            "server": "egg",
            "board": "applism",
            "thread_id": "1771127303",
            "title": "復旧スレ",
            "res_count": 2,
            "dat_posts": 2,
        }),
    )
    .await;
    fire(
        &page,
        "[...t.$('.detail-pane').querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === '更新')",
        "click",
    )
    .await;
    shows(&page, "t.text('本文2')").await;
    gone(&page, "t.$('[data-testid=\"refresh-error\"]')").await;
}

async fn opening_a_dead_empty_thread_does_not_reload(page: Arc<Page>, app: Arc<Itest>) {
    app.post(
        &format!("{}/_control/seed-favorite", app.app),
        json!({
            "server": "egg",
            "board": "applism",
            "thread_id": "1771127304",
            "title": "死亡空スレ",
            "res_count": 0,
            "blob_posts": 0,
            "status": "dead",
        }),
    )
    .await;

    visit(&page, &app, "/egg/applism/1771127304").await;
    until_is(
        &page,
        "dead thread title renders",
        "return t.$('[data-testid=\"thread-title\"]')?.textContent.trim() ?? null;",
        json!("死亡空スレ"),
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    assert_eq!(
        dat_hits(&app, "applism", "1771127304").await,
        json!(0),
        "dead thread with 0 posts must not trigger reload on open"
    );
    gone(&page, "t.$('[data-testid=\"refresh-error\"]')").await;
    gone(&page, "t.$('[data-testid=\"thread-start\"]')").await;
}

async fn res_url_menu_registers_next_thread_keeping_rating_and_fetches_dat(
    page: Arc<Page>,
    app: Arc<Itest>,
) {
    let next_url = "https://egg.5ch.io/test/read.cgi/applism/1771127402/";
    // Seed currently viewed thread with rating=4 and a link to the next thread in post 1.
    app.post(
        &format!("{}/_control/seed-favorite", app.app),
        json!({
            "server": "egg",
            "board": "applism",
            "thread_id": "1771127401",
            "title": "【ブルアカ】ブルーアーカイブ -Blue Archive- Part5843",
            "res_count": 2,
            "blob_posts": 2,
            "rating": 4,
            "post1_body": format!("次スレ {next_url}"),
        }),
    )
    .await;
    // Program the next thread on the mock 5ch server.
    app.post(
        &format!("{}/_control/thread", app.mock),
        json!({
            "server": "egg",
            "board": "applism",
            "thread_id": "1771127402",
            "title": "【ブルアカ】ブルーアーカイブ -Blue Archive- Part5844",
            "res_count": 3,
            "dat_posts": 3,
            "gone": false,
        }),
    )
    .await;

    visit(&page, &app, "/egg/applism/1771127401").await;
    shows(
        &page,
        "t.$('.res[data-res=\"1\"] .body a[href*=\"1771127402\"]')",
    )
    .await;

    fire(
        &page,
        "t.$('.res[data-res=\"1\"] .body a[href*=\"1771127402\"]')",
        "contextmenu",
    )
    .await;
    shows(&page, "t.$('[data-testid=\"url-menu\"]')").await;
    shows(&page, &button("次スレとして登録（★4）")).await;
    shows(&page, &button("新規スレッドとして登録")).await;

    click(&page, &button("次スレとして登録（★4）"), "left").await;
    until_is(
        &page,
        "url menu shows next-thread registered status",
        "return t.$('[data-testid=\"url-menu-status\"]')?.textContent.trim() ?? null;",
        json!("次スレとして登録しました（★4）"),
    )
    .await;
    // Favorites list in left pane updates immediately and dat was eagerly fetched.
    shows(
        &page,
        "[...document.querySelectorAll('.list-pane .thread')].find((el) => el.textContent.includes('Part5844'))",
    )
    .await;
    assert_eq!(
        dat_hits(&app, "applism", "1771127402").await,
        json!(1),
        "registering from url-menu must eagerly fetch dat once"
    );

    // Check DB persisted rating=4 and res_count=3.
    let listed = app.get(&format!("{}/api/favorites", app.app)).await;
    let added = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["thread_id"] == json!("1771127402"))
        .expect("next thread registered in DB");
    assert_eq!(added["rating"], json!(4), "{added}");
    assert_eq!(added["res_count"], json!(3), "{added}");

    // Open the registered thread directly from the menu without re-fetching dat.
    click(&page, &button("このスレを開く"), "left").await;
    shows(&page, "t.text('本文3')").await;
    assert_eq!(
        dat_hits(&app, "applism", "1771127402").await,
        json!(1),
        "opening the newly registered thread must use stored dat"
    );
}

pub const TESTS: &[Test] = &[
    test!(
        "footer refresh heals a drifted favorite (meta 117 / blob 111 -> 117 posts shown)",
        footer_refresh_heals_a_drifted_favorite
    ),
    test!(
        "registering by URL immediately fetches dat and opens without re-fetching",
        registering_by_url_immediately_shows_fetched_title_count_and_posts
    ),
    test!(
        "opening an unfetched active thread auto-reloads posts and updates the list",
        opening_an_unfetched_thread_auto_reloads_and_updates_list
    ),
    test!(
        "opening an unfetched thread shows non-blocking error on failure and recovers on refresh",
        opening_an_unfetched_thread_shows_error_on_failure_and_recovers
    ),
    test!(
        "opening a dead empty thread does not trigger reload",
        opening_a_dead_empty_thread_does_not_reload
    ),
    test!(
        "a post from the viewer is not unread in the list or the news feed",
        a_post_from_the_viewer_is_not_unread
    ),
    test!(
        "an NG word registered on one board hides its posts in every thread of that board only",
        an_ng_word_hides_posts_on_its_board_only
    ),
    test!(
        "an NG ID registered on one board hides its posts on that board only",
        an_ng_id_hides_posts_on_its_board_only
    ),
    test!(
        "registering from the modal and removing from the NG menu both re-evaluate the view",
        registering_and_removing_re_evaluate_the_view
    ),
    test!(
        "res URL context menu registers next thread with inherited rating and eager dat fetch",
        res_url_menu_registers_next_thread_keeping_rating_and_fetches_dat
    ),
];
