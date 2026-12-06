use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};
use tower::ServiceExt;
use url::{Url, form_urlencoded::Serializer};

use super::*;

const A: &str = "lehrkraft-a@example.test";
const B: &str = "lehrkraft-b@example.test";
const PASSWORD: &str = "Testpasswort 42!";
const TEACHER: &str = "https://workshop.example.test";
const LESSON: &str = "https://lessons.example.test";
const CALLBACK: &str = "https://agent.example.test/callback";
const VERIFIER: &str = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMN";
const ORIGINAL: &str = r#"<main><h1>Brüche vergleichen</h1><p>Welcher Bruch ist größer: 1/2 oder 1/4?</p>
<img src="assets/punkt.png" alt="Punkt"><form id="frage"><label for="antwort">Deine Antwort</label>
<input id="antwort" required><button>Prüfen</button></form><output id="feedback"></output></main>"#;
const SCRIPT: &str = r#"
const $ = id => document.getElementById(id);
const saved = thia.load();
if (saved) $("antwort").value = saved.antwort;
$("frage").addEventListener("submit", () => {
  const value = $("antwort").value;
  $("feedback").textContent = value === "1/2" ? "Richtig!" : "Versuch es noch einmal.";
  thia.save({antwort: value});
});
"#;

async fn request(
    router: &Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Response {
    let mut request = Request::builder().method(method).uri(path);
    for (key, value) in headers {
        request = request.header(*key, *value);
    }
    router
        .clone()
        .oneshot(request.body(Body::from(body.to_owned())).unwrap())
        .await
        .unwrap()
}

async fn text(response: Response, status: StatusCode) -> String {
    let actual = response.status();
    let body = to_bytes(response.into_body(), 4_000_000).await.unwrap();
    let body = String::from_utf8(body.to_vec()).unwrap();
    assert_eq!(actual, status, "{body}");
    body
}

async fn data(response: Response, status: StatusCode) -> Value {
    serde_json::from_str(&text(response, status).await).unwrap()
}

fn form(fields: &[(&str, &str)]) -> String {
    let mut query = Serializer::new(String::new());
    query.extend_pairs(fields);
    query.finish()
}

async fn teacher_mutation(router: &Router, cookie: &str, path: &str, body: Value) -> Response {
    request(
        router,
        "POST",
        path,
        &[
            ("cookie", cookie),
            ("origin", TEACHER),
            ("content-type", "application/json"),
        ],
        &body.to_string(),
    )
    .await
}

async fn register(router: &Router) -> String {
    data(request(router, "POST", "/oauth/register", &[("content-type", "application/json")],
        &json!({"redirect_uris": [CALLBACK], "client_name": "Test-Agent", "token_endpoint_auth_method": "none"}).to_string()).await,
        StatusCode::CREATED).await["client_id"].as_str().unwrap().to_owned()
}

async fn exchange(router: &Router, fields: &[(&str, &str)]) -> Response {
    request(
        router,
        "POST",
        "/oauth/token",
        &[("content-type", "application/x-www-form-urlencoded")],
        &form(fields),
    )
    .await
}

async fn connect(router: &Router, email: &str, client: &str) -> (String, Value) {
    let target = format!("{TEACHER}/mcp");
    let authorize = "/oauth/authorize?".to_owned()
        + &form(&[
            ("response_type", "code"),
            ("client_id", client),
            ("redirect_uri", CALLBACK),
            ("code_challenge_method", "S256"),
            ("code_challenge", &hash(VERIFIER)),
            ("resource", &target),
            ("scope", "drafts"),
            ("state", "original+state"),
        ]);
    let res = request(router, "GET", &authorize, &[], "").await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert!(
        res.headers()[header::LOCATION]
            .to_str()
            .unwrap()
            .starts_with("/login?next=")
    );
    let res = request(
        router,
        "POST",
        "/login",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("origin", TEACHER),
        ],
        &form(&[
            ("email", email),
            ("password", PASSWORD),
            ("next", &authorize),
        ]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(res.headers()[header::LOCATION], authorize);
    assert_eq!(res.headers()[header::REFERRER_POLICY], "same-origin");
    let cookie_header = res.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie_header.contains("HttpOnly; SameSite=Lax"));
    assert!(cookie_header.ends_with("; Secure"));
    assert!(cookie_header.starts_with("__Host-thia_session="));
    let cookie = cookie_header.split(';').next().unwrap().to_owned();
    let body = text(
        request(router, "GET", &authorize, &[("cookie", &cookie)], "").await,
        StatusCode::OK,
    )
    .await;
    assert!(body.contains("Test-Agent"));
    let res = request(
        router,
        "POST",
        &authorize,
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("cookie", &cookie),
            ("origin", TEACHER),
        ],
        "allow=yes",
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let callback = Url::parse(res.headers()[header::LOCATION].to_str().unwrap()).unwrap();
    let fields = callback
        .query_pairs()
        .collect::<std::collections::HashMap<_, _>>();
    assert_eq!(fields["state"], "original+state");
    let mut payload = [
        ("grant_type", "authorization_code"),
        ("client_id", client),
        ("redirect_uri", CALLBACK),
        ("code", fields["code"].as_ref()),
        (
            "code_verifier",
            "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
        ),
        ("resource", target.as_str()),
    ];
    assert_eq!(
        exchange(router, &payload).await.status(),
        StatusCode::BAD_REQUEST
    );
    payload[4].1 = VERIFIER;
    let tokens = data(exchange(router, &payload).await, StatusCode::OK).await;
    assert_eq!(
        exchange(router, &payload).await.status(),
        StatusCode::BAD_REQUEST
    );
    (cookie, tokens)
}

async fn rpc(router: &Router, access: &str, method: &str, params: Value) -> Response {
    request(
        router,
        "POST",
        "/mcp",
        &[
            ("authorization", &format!("Bearer {access}")),
            ("content-type", "application/json"),
            ("accept", "application/json, text/event-stream"),
            ("mcp-protocol-version", "2025-11-25"),
        ],
        &json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string(),
    )
    .await
}

async fn tool(
    router: &Router,
    access: &str,
    name: &str,
    args: Value,
) -> std::result::Result<Value, String> {
    let result = data(
        rpc(
            router,
            access,
            "tools/call",
            json!({"name": name, "arguments": args}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let message = result["result"]["content"][0]["text"].as_str().unwrap();
    if result["result"]["isError"] == true {
        return Err(message.to_owned());
    }
    Ok(serde_json::from_str(message).unwrap())
}

async fn write(
    router: &Router,
    access: &str,
    draft: &str,
    version: i64,
    path: &str,
    source: &str,
) -> i64 {
    tool(
        router,
        access,
        "write_file",
        json!({"draft": draft, "version": version, "path": path, "content": source}),
    )
    .await
    .unwrap()["version"]
        .as_i64()
        .unwrap()
}

fn test_app() -> App {
    App {
        teacher: TEACHER.into(),
        lesson: LESSON.into(),
        settings: Arc::new(Settings {
            db: db::Db::open(":memory:").unwrap(),
            chat_hosts: vec![
                "https://claude.ai".into(),
                "https://*.claudemcpcontent.com".into(),
            ],
            preview_key: random(),
            login_rate: Keyed::default(),
            login_failures: Keyed::default(),
            password_slots: tokio::sync::Semaphore::new(2),
            registration_rate: Mutex::default(),
            signup_rate: Mutex::default(),
            browser: None,
        }),
    }
}

/// Signs in through the login form and returns the session cookie.
async fn login(router: &Router, email: &str) -> String {
    let res = request(
        router,
        "POST",
        "/login",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("origin", TEACHER),
        ],
        &form(&[("email", email), ("password", PASSWORD), ("next", "")]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let cookie = res.headers()[header::SET_COOKIE].to_str().unwrap();
    cookie.split(';').next().unwrap().to_owned()
}

async fn teacher_put(router: &Router, cookie: &str, path: &str, body: Value) -> Response {
    request(
        router,
        "PUT",
        path,
        &[
            ("cookie", cookie),
            ("origin", TEACHER),
            ("content-type", "application/json"),
        ],
        &body.to_string(),
    )
    .await
}

#[tokio::test]
async fn workshop_hears_changes_to_own_drafts_only() {
    use futures_util::StreamExt;
    let app = test_app();
    for email in [A, B] {
        auth::create_teacher(&app.db, email, PASSWORD).unwrap();
    }
    let (teacher, _) = routers(&app);
    let cookie_a = login(&teacher, A).await;
    let cookie_b = login(&teacher, B).await;
    let res = request(&teacher, "GET", "/api/events", &[("cookie", &cookie_a)], "").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "text/event-stream");
    let mut events = res.into_body().into_data_stream();
    let create = async |cookie: &str, title: &str| {
        data(
            teacher_mutation(&teacher, cookie, "/api/drafts", json!({ "title": title })).await,
            StatusCode::CREATED,
        )
        .await["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    create(&cookie_b, "Fremd").await;
    let own = create(&cookie_a, "Eigen").await;
    let chunk = tokio::time::timeout(std::time::Duration::from_secs(5), events.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(
        String::from_utf8(chunk.to_vec()).unwrap(),
        format!("event: draft\ndata: {own}\n\n")
    );
}

#[tokio::test]
async fn profile_keeps_byline_and_chosen_curricula() {
    let app = test_app();
    auth::create_teacher(&app.db, A, PASSWORD).unwrap();
    let (teacher, _) = routers(&app);
    let cookie = login(&teacher, A).await;
    let profile = |cookie: String| {
        let teacher = teacher.clone();
        async move {
            data(
                request(&teacher, "GET", "/api/profile", &[("cookie", &cookie)], "").await,
                StatusCode::OK,
            )
            .await
        }
    };
    let all: Vec<_> = curriculum::editions()
        .iter()
        .map(|e| e.id.clone())
        .collect();
    let fresh = profile(cookie.clone()).await;
    assert_eq!(fresh["byline"], "");
    assert_eq!(fresh["chosen"], false);
    assert_eq!(fresh["editions"], json!(all));

    // Unchosen, the curricula of placed drafts come first.
    let created = data(
        teacher_mutation(
            &teacher,
            &cookie,
            "/api/drafts",
            json!({"title": "Magnete"}),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let draft = created["id"].as_str().unwrap();
    let physik = curriculum::editions()
        .iter()
        .find(|e| e.subject == "Physik")
        .unwrap();
    let magnets = curriculum::children(&physik.entries[0].id).next().unwrap();
    let res = teacher_put(
        &teacher,
        &cookie,
        &format!("/api/drafts/{draft}/placements"),
        json!({"placements": [{"entry": magnets.id, "relevance": 3}]}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        profile(cookie.clone()).await["editions"],
        json!([physik.id])
    );
    let owner: String = app
        .db
        .conn()
        .query_row("SELECT teacher FROM drafts WHERE id=?1", [draft], |r| {
            r.get(0)
        })
        .unwrap();
    let files = [
        ("index.html", include_str!("../demos/brueche/index.html")),
        ("exercise.js", include_str!("../demos/brueche/exercise.js")),
        ("lesson.json", include_str!("../demos/brueche/lesson.json")),
    ]
    .map(|(path, content)| (path.to_owned(), content.to_owned()))
    .into();
    app.db.save_files(&owner, draft, 1, &files).unwrap();

    for bad in [
        json!({"editions": []}),
        json!({"editions": ["unbekannt"]}),
        json!({"byline": "x".repeat(101)}),
    ] {
        assert_eq!(
            teacher_put(&teacher, &cookie, "/api/profile", bad)
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
    }
    let saved = data(
        teacher_put(
            &teacher,
            &cookie,
            "/api/profile",
            json!({"byline": " Frau Beispiel ", "editions": all}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(saved["byline"], "Frau Beispiel");
    assert_eq!(saved["chosen"], true);
    assert_eq!(saved["editions"], json!(all));

    // The catalog takes the stored name when none is given.
    let detail = data(
        request(
            &teacher,
            "GET",
            &format!("/api/drafts/{draft}"),
            &[("cookie", &cookie)],
            "",
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let version = detail["draft"]["version"].clone();
    let listing = data(
        teacher_mutation(
            &teacher,
            &cookie,
            &format!("/api/drafts/{draft}/catalog"),
            json!({"version": version, "consent": true}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let byline: String = app
        .db
        .conn()
        .query_row(
            "SELECT r.byline FROM catalog_listings l JOIN catalog_revisions r ON r.id=l.revision WHERE l.id=?1",
            [listing["id"].as_str().unwrap()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(byline, "Frau Beispiel");
}

#[tokio::test]
async fn oauth_mcp_ownership_and_immutable_publication() {
    let app = test_app();
    for email in [A, B] {
        auth::create_teacher(&app.db, email, PASSWORD).unwrap();
    }
    let (teacher, lesson) = routers(&app);
    let res = rpc(&teacher, "invalid", "tools/list", json!({})).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert!(
        res.headers()[header::WWW_AUTHENTICATE]
            .to_str()
            .unwrap()
            .contains("/.well-known/oauth-protected-resource/mcp")
    );
    let meta = data(
        request(
            &teacher,
            "GET",
            "/.well-known/oauth-protected-resource/mcp",
            &[],
            "",
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(meta["resource"], format!("{TEACHER}/mcp"));
    let client = register(&teacher).await;
    let (cookie_a, pair_a) = connect(&teacher, A, &client).await;
    let (cookie_b, pair_b) = connect(&teacher, B, &client).await;
    let refresh = [
        ("grant_type", "refresh_token"),
        ("client_id", &client),
        ("refresh_token", pair_a["refresh_token"].as_str().unwrap()),
    ];
    let rotated = data(exchange(&teacher, &refresh).await, StatusCode::OK).await;
    assert_eq!(
        exchange(&teacher, &refresh).await.status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        rpc(
            &teacher,
            pair_a["access_token"].as_str().unwrap(),
            "tools/list",
            json!({})
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    let access = rotated["access_token"].as_str().unwrap();
    let other = pair_b["access_token"].as_str().unwrap();
    let hello = data(
        rpc(
            &teacher,
            access,
            "initialize",
            json!({"protocolVersion":"2025-11-25"}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(hello["result"]["protocolVersion"], "2025-11-25");
    assert!(hello["result"]["capabilities"]["resources"].is_object());
    let list = data(
        rpc(&teacher, access, "tools/list", json!({})).await,
        StatusCode::OK,
    )
    .await;
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 12);
    let find = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap().clone();
    assert_eq!(
        find("show_preview")["_meta"]["ui"]["resourceUri"],
        "ui://thia/vorschau"
    );
    assert_eq!(
        find("report_preview_error")["_meta"]["ui"]["visibility"],
        json!(["app"])
    );
    let resources = data(
        rpc(&teacher, access, "resources/list", json!({})).await,
        StatusCode::OK,
    )
    .await;
    let view = &resources["result"]["resources"][0];
    assert_eq!(view["uri"], "ui://thia/vorschau");
    assert_eq!(view["mimeType"], "text/html;profile=mcp-app");
    assert_eq!(view["_meta"]["ui"]["csp"]["frameDomains"], json!([LESSON]));
    let read = data(
        rpc(
            &teacher,
            access,
            "resources/read",
            json!({"uri": "ui://thia/vorschau"}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let contents = &read["result"]["contents"][0];
    assert_eq!(contents["mimeType"], "text/html;profile=mcp-app");
    assert!(contents["text"].as_str().unwrap().contains("ui/initialize"));
    let missing = data(
        rpc(
            &teacher,
            access,
            "resources/read",
            json!({"uri": "ui://thia/fehlt"}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(missing["error"]["code"], -32002);

    let created = data(
        teacher_mutation(
            &teacher,
            &cookie_a,
            "/api/drafts",
            json!({"title": "Brüche vergleichen"}),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let id = created["id"].as_str().unwrap();
    let path = format!("/api/drafts/{id}");
    let draft = json!({"draft": id});
    let opened = tool(&teacher, access, "open_draft", draft.clone())
        .await
        .unwrap();
    assert_eq!(opened["brief"], "");
    assert_eq!(opened["files"], json!([]));
    assert_eq!(
        tool(&teacher, access, "check", draft.clone())
            .await
            .unwrap()["ok"],
        false
    );
    assert_eq!(
        teacher_mutation(
            &teacher,
            &cookie_a,
            &format!("{path}/publish"),
            json!({"version":1})
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        tool(&teacher, other, "list_drafts", json!({}))
            .await
            .unwrap(),
        json!([])
    );
    for name in [
        "open_draft",
        "read_file",
        "write_file",
        "delete_file",
        "check",
    ] {
        assert!(
            tool(&teacher, other, name, draft.clone())
                .await
                .unwrap_err()
                .contains("nicht gefunden")
        );
    }

    // Curriculum placement through the connector.
    const GRADE: &str = "outline-entry-7d23560a18fbd28f";
    const MAGNETS: &str = "outline-entry-84fe2565d6f00265";
    const LEAF: &str = "outline-entry-1a37a8dba703667c";
    let curricula = tool(&teacher, access, "find_topics", json!({}))
        .await
        .unwrap();
    let listed = curricula["curricula"].as_array().unwrap();
    assert_eq!(listed.len(), curriculum::editions().len());
    // Fresh teachers have not chosen yet, so every curriculum counts as theirs.
    assert!(listed.iter().all(|e| e["mine"] == true));
    let browse = tool(&teacher, access, "find_topics", json!({"scope": MAGNETS}))
        .await
        .unwrap();
    assert_eq!(browse["subtopics"][0]["id"], LEAF);
    assert_eq!(browse["subtopics"][0]["selectable"], true);
    let found = tool(
        &teacher,
        access,
        "find_topics",
        json!({"query": "DAUERMAGNETE nord", "scope": "de-ni-gym-physik-2015"}),
    )
    .await
    .unwrap();
    assert!(found["total"].as_u64().unwrap() >= 1);
    assert!(found["matches"].as_array().unwrap().iter().all(|m| {
        m["path"]
            .as_str()
            .unwrap()
            .starts_with("Physik › 5/6 › Dauermagnete")
    }));
    assert!(
        tool(&teacher, access, "find_topics", json!({"scope": "nope"}))
            .await
            .is_err()
    );
    let place = |placements: Value| json!({"draft": id, "placements": placements});
    let placed = tool(
        &teacher,
        access,
        "set_placements",
        place(json!([{"entry": LEAF, "relevance": 3}, {"entry": MAGNETS, "relevance": 1}])),
    )
    .await
    .unwrap();
    assert_eq!(placed["placements"].as_array().unwrap().len(), 2);
    for bad in [
        json!([{"entry": LEAF, "relevance": 4}]),
        json!([{"entry": GRADE, "relevance": 2}]),
        json!([{"entry": "unknown", "relevance": 2}]),
        json!(["not an object"]),
    ] {
        assert!(
            tool(&teacher, access, "set_placements", place(bad))
                .await
                .is_err()
        );
    }
    assert!(
        tool(&teacher, other, "set_placements", place(json!([])))
            .await
            .unwrap_err()
            .contains("nicht gefunden")
    );
    let opened = tool(&teacher, access, "open_draft", draft.clone())
        .await
        .unwrap();
    assert_eq!(opened["placements"][0]["entry"], LEAF);
    assert_eq!(opened["placements"][0]["relevance"], 3);
    assert_eq!(opened["placements"][0]["relevanceLabel"], "Kernthema");
    assert_eq!(opened["placements"][1]["relevance"], 1);
    let detail = data(
        request(&teacher, "GET", &path, &[("cookie", &cookie_a)], "").await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(detail["curriculum"]["relevance"][LEAF], 3);
    tool(&teacher, access, "set_placements", place(json!([])))
        .await
        .unwrap();
    assert_eq!(
        request(&teacher, "GET", &path, &[("cookie", &cookie_b)], "")
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        teacher_mutation(
            &teacher,
            &cookie_b,
            &format!("{path}/publish"),
            json!({"version":1})
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        teacher_mutation(&teacher, &cookie_b, &format!("{path}/disable"), json!({}))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &teacher,
            "POST",
            &format!("{path}/disable"),
            &[("cookie", &cookie_a), ("origin", LESSON)],
            ""
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
    assert!(
        tool(&teacher, access, "publish", draft.clone())
            .await
            .is_err()
    );

    let mut version = 1;
    for (file, value) in [
        ("index.html", ORIGINAL),
        ("exercise.js", SCRIPT),
        ("lesson.json", r#"{"progressVersion":1}"#),
        (
            "assets/punkt.png",
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aKrsAAAAASUVORK5CYII=",
        ),
    ] {
        version = write(&teacher, access, id, version, file, value).await;
    }
    assert!(
        tool(&teacher, access, "preview", draft.clone())
            .await
            .unwrap_err()
            .contains("keine Browser-Vorschau")
    );
    assert_eq!(
        tool(
            &teacher,
            access,
            "read_file",
            json!({"draft": id, "path": "exercise.js"})
        )
        .await
        .unwrap()["content"],
        SCRIPT
    );
    assert!(
        tool(
            &teacher,
            access,
            "write_file",
            json!({"draft": id, "path": "index.html", "version": 1, "content": "zu alt"})
        )
        .await
        .is_err()
    );

    let details = data(
        request(&teacher, "GET", &path, &[("cookie", &cookie_a)], "").await,
        StatusCode::OK,
    )
    .await;
    let preview = details["preview"]
        .as_str()
        .unwrap()
        .strip_prefix(LESSON)
        .unwrap();
    assert_eq!(
        request(
            &lesson,
            "GET",
            &format!("/preview/{id}?version={version}&expires=9999999999&key=invalid"),
            &[],
            ""
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    let res = request(&lesson, "GET", preview, &[], "").await;
    assert!(
        res.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains(
                "frame-ancestors https://workshop.example.test; sandbox allow-scripts allow-forms"
            )
    );
    let body = text(res, StatusCode::OK).await;
    assert!(body.contains("Welcher Bruch"));
    assert!(body.contains("data:image/png;base64,"));

    let shown = data(
        rpc(
            &teacher,
            access,
            "tools/call",
            json!({"name": "show_preview", "arguments": draft.clone()}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let summary: Value =
        serde_json::from_str(shown["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(summary["ok"], true);
    assert_eq!(summary["workshop"], format!("{TEACHER}/workshop"));
    assert!(summary.get("url").is_none());
    let view = &shown["result"]["structuredContent"];
    assert_eq!(view["version"], version);
    let chat_url = view["url"].as_str().unwrap().strip_prefix(LESSON).unwrap();
    let res = request(
        &lesson,
        "GET",
        &format!("{chat_url}&host=https%3A%2F%2Fa1b2.claudemcpcontent.com"),
        &[],
        "",
    )
    .await;
    assert!(
        res.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("frame-ancestors https://claude.ai https://*.claudemcpcontent.com; sandbox")
    );
    let body = text(res, StatusCode::OK).await;
    assert!(body.contains(r#""parent":"https://a1b2.claudemcpcontent.com""#));
    assert!(body.contains(r#""chat":true"#));
    for host in [
        "https%3A%2F%2Fevil.example",
        "https%3A%2F%2Fclaudemcpcontent.com",
        "https%3A%2F%2Fevilclaudemcpcontent.com",
        "http%3A%2F%2Fclaude.ai",
        "null",
    ] {
        assert_eq!(
            request(&lesson, "GET", &format!("{chat_url}&host={host}"), &[], "")
                .await
                .status(),
            StatusCode::NOT_FOUND,
            "{host}"
        );
    }
    assert_eq!(
        tool(
            &teacher,
            access,
            "report_preview_error",
            json!({"draft": id, "version": version, "message": "Chatfehler"})
        )
        .await
        .unwrap()["ok"],
        true
    );
    assert_eq!(
        tool(&teacher, access, "check", draft.clone())
            .await
            .unwrap()["previewError"],
        "Chatfehler"
    );
    assert_eq!(
        teacher_mutation(
            &teacher,
            &cookie_a,
            &format!("{path}/diagnostics"),
            json!({"version": version, "message": "Testfehler"})
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        tool(&teacher, access, "check", draft.clone())
            .await
            .unwrap()["previewError"],
        "Testfehler"
    );
    version = write(&teacher, access, id, version, "exercise.js", SCRIPT).await;
    assert_eq!(
        tool(&teacher, access, "check", draft.clone())
            .await
            .unwrap()["ok"],
        true
    );

    let published = data(
        teacher_mutation(
            &teacher,
            &cookie_a,
            &format!("{path}/publish"),
            json!({"version": version}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let share = published["url"]
        .as_str()
        .unwrap()
        .strip_prefix(LESSON)
        .unwrap();
    let get_player = || request(&lesson, "GET", share, &[], "");
    let player = text(get_player().await, StatusCode::OK).await;
    let first_frame = player
        .split_once("data-frame=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    let progress_key = player
        .split_once("data-progress=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    assert!(progress_key.ends_with(":1"));
    let frame_response = request(&lesson, "GET", first_frame, &[], "").await;
    let csp = frame_response.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(csp.contains("connect-src 'none'"));
    assert!(csp.contains(
        "frame-ancestors https://lessons.example.test; sandbox allow-scripts allow-forms"
    ));
    assert!(
        text(frame_response, StatusCode::OK)
            .await
            .contains("Welcher Bruch")
    );
    assert_eq!(
        request(&lesson, "POST", share, &[], "antwort=1/2")
            .await
            .status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
    assert_eq!(
        request(&lesson, "POST", &path, &[], "antwort=1/2")
            .await
            .status(),
        StatusCode::NOT_FOUND
    );

    let revised = ORIGINAL.replace("Welcher Bruch ist größer:", "Schreibe den größeren Bruch:");
    version = write(&teacher, access, id, version, "index.html", &revised).await;
    assert_eq!(text(get_player().await, StatusCode::OK).await, player);
    version = write(&teacher, access, id, version, "exercise.js", "const =").await;
    assert_eq!(
        teacher_mutation(
            &teacher,
            &cookie_a,
            &format!("{path}/publish"),
            json!({"version": version})
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(text(get_player().await, StatusCode::OK).await, player);
    version = write(&teacher, access, id, version, "exercise.js", SCRIPT).await;
    let republish = data(
        teacher_mutation(
            &teacher,
            &cookie_a,
            &format!("{path}/publish"),
            json!({"version": version}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(republish, published);
    let player = text(get_player().await, StatusCode::OK).await;
    let revised_frame = player
        .split_once("data-frame=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    assert!(!player.contains(first_frame));
    assert!(player.contains(progress_key));
    assert!(
        text(
            request(&lesson, "GET", revised_frame, &[], "").await,
            StatusCode::OK
        )
        .await
        .contains("Schreibe den größeren Bruch:")
    );

    version = write(
        &teacher,
        access,
        id,
        version,
        "lesson.json",
        r#"{"progressVersion":2}"#,
    )
    .await;
    assert_eq!(
        teacher_mutation(
            &teacher,
            &cookie_a,
            &format!("{path}/publish"),
            json!({"version": version})
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert!(
        text(get_player().await, StatusCode::OK)
            .await
            .contains(&progress_key.replace(":1", ":2"))
    );
    assert_eq!(
        teacher_mutation(&teacher, &cookie_a, &format!("{path}/disable"), json!({}))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert!(
        text(get_player().await, StatusCode::GONE)
            .await
            .contains("Übung nicht verfügbar")
    );
    for frame in [first_frame, revised_frame] {
        assert_eq!(
            request(&lesson, "GET", frame, &[], "").await.status(),
            StatusCode::GONE
        );
    }

    assert_eq!(
        request(
            &teacher,
            "DELETE",
            &format!("/api/oauth/connections/{client}"),
            &[("cookie", &cookie_a), ("origin", TEACHER)],
            ""
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        rpc(&teacher, access, "tools/list", json!({}))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        rpc(&teacher, other, "tools/list", json!({})).await.status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn failed_sign_ins_lock_only_that_account() {
    let app = test_app();
    auth::create_teacher(&app.db, A, PASSWORD).unwrap();
    auth::create_teacher(&app.db, B, PASSWORD).unwrap();
    let (teacher, _) = routers(&app);
    let attempt = async |email: &str, password: &str, client: &str| {
        request(
            &teacher,
            "POST",
            "/login",
            &[
                ("content-type", "application/x-www-form-urlencoded"),
                ("origin", TEACHER),
                ("x-forwarded-for", client),
            ],
            &form(&[("email", email), ("password", password), ("next", "")]),
        )
        .await
        .status()
    };
    // Different addresses, so only the per-account limit applies.
    for n in 0..10 {
        let client = format!("192.0.2.{n}");
        assert_eq!(
            attempt(A, "falsches Passwort!", &client).await,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        attempt(A, PASSWORD, "198.51.100.1").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        attempt(B, PASSWORD, "198.51.100.1").await,
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn sign_ins_are_limited_per_client_address() {
    let app = test_app();
    auth::create_teacher(&app.db, A, PASSWORD).unwrap();
    let (teacher, _) = routers(&app);
    let attempt = async |email: &str, client: &str| {
        request(
            &teacher,
            "POST",
            "/login",
            &[
                ("content-type", "application/x-www-form-urlencoded"),
                ("origin", TEACHER),
                ("x-forwarded-for", client),
            ],
            &form(&[
                ("email", email),
                ("password", "falsches Passwort!"),
                ("next", ""),
            ]),
        )
        .await
        .status()
    };
    // Unknown accounts, so only the per-address limit applies.
    for n in 0..30 {
        let email = format!("niemand-{n}@example.test");
        assert_eq!(
            attempt(&email, "2001:db8:1:1::1").await,
            StatusCode::UNAUTHORIZED
        );
    }
    // Same /64 network, another address.
    assert_eq!(
        attempt("niemand@example.test", "2001:db8:1:1::2").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        attempt("niemand@example.test", "2001:db8:1:2::1").await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn invited_signup_creates_account_and_session() {
    let app = test_app();
    let (teacher, _) = routers(&app);
    let login = text(
        request(&teacher, "GET", "/login", &[], "").await,
        StatusCode::OK,
    )
    .await;
    assert!(!login.contains(r#"href="/signup""#));
    assert!(login.contains("auf Einladung"));
    // Without an invite there is no form.
    let page = text(
        request(&teacher, "GET", "/signup", &[], "").await,
        StatusCode::FORBIDDEN,
    )
    .await;
    assert!(!page.contains(r#"action="/signup""#));
    assert!(page.contains("nur auf Einladung"));

    let invite = auth::create_invite(&app.db).unwrap();
    let page = text(
        request(
            &teacher,
            "GET",
            &format!("/signup?invite={invite}"),
            &[],
            "",
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert!(page.contains(r#"action="/signup""#));
    assert!(page.contains(&format!(r#"name="invite" value="{invite}""#)));
    // Pages move a tab on another address to the configured origin.
    assert!(page.contains(r#"<script src="/origin.js"></script>"#));
    let origin = text(
        request(&teacher, "GET", "/origin.js", &[], "").await,
        StatusCode::OK,
    )
    .await;
    assert!(origin.contains(&format!(r#"location.origin !== "{TEACHER}""#)));

    let headers = [
        ("content-type", "application/x-www-form-urlencoded"),
        ("origin", TEACHER),
    ];
    let signup =
        |email: &'static str, password: &'static str, origin: &'static str, invite: String| {
            let teacher = teacher.clone();
            async move {
                request(
                    &teacher,
                    "POST",
                    "/signup",
                    &[headers[0], ("origin", origin)],
                    &form(&[
                        ("email", email),
                        ("password", password),
                        ("next", ""),
                        ("invite", &invite),
                    ]),
                )
                .await
            }
        };
    // A foreign origin is refused with a readable hint to the configured one.
    let foreign = data(
        signup(A, PASSWORD, "https://evil.example.test", invite.clone()).await,
        StatusCode::FORBIDDEN,
    )
    .await;
    assert!(foreign["error"].as_str().unwrap().contains(TEACHER));
    let uninvited = text(
        signup(A, PASSWORD, TEACHER, "erfunden".into()).await,
        StatusCode::FORBIDDEN,
    )
    .await;
    assert!(uninvited.contains("nur auf Einladung"));
    let short = text(
        signup(A, "zu kurz", TEACHER, invite.clone()).await,
        StatusCode::BAD_REQUEST,
    )
    .await;
    assert!(short.contains("mindestens 12 Zeichen"));
    assert!(short.contains(&format!(r#"name="invite" value="{invite}""#)));
    let res = signup(
        " Lehrkraft-A@Example.test ",
        PASSWORD,
        TEACHER,
        invite.clone(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(res.headers()[header::LOCATION], "/workshop");
    let cookie = res.headers()[header::SET_COOKIE].to_str().unwrap();
    let cookie = cookie.split(';').next().unwrap().to_owned();
    let res = request(&teacher, "GET", "/workshop", &[("cookie", &cookie)], "").await;
    assert_eq!(res.status(), StatusCode::OK);
    // An invite works once.
    let reused = text(
        signup(B, PASSWORD, TEACHER, invite.clone()).await,
        StatusCode::FORBIDDEN,
    )
    .await;
    assert!(reused.contains("schon verwendet"));
    // A taken address keeps the invite for another try.
    let second = auth::create_invite(&app.db).unwrap();
    let taken = text(
        signup(A, PASSWORD, TEACHER, second.clone()).await,
        StatusCode::CONFLICT,
    )
    .await;
    assert!(taken.contains("schon ein Konto"));
    let res = signup(B, PASSWORD, TEACHER, second).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    // Expired invites are refused.
    let expired = auth::create_invite(&app.db).unwrap();
    app.db
        .conn()
        .execute("UPDATE invites SET expires = 0 WHERE used_by IS NULL", [])
        .unwrap();
    let late = text(
        signup("c@example.test", PASSWORD, TEACHER, expired).await,
        StatusCode::FORBIDDEN,
    )
    .await;
    assert!(late.contains("abgelaufen"));
    let res = request(
        &teacher,
        "POST",
        "/login",
        &headers,
        &form(&[("email", A), ("password", PASSWORD), ("next", "")]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
}

#[test]
fn demo_projects_bundle_and_reference_seeded_topics() {
    let db = db::Db::open(":memory:").unwrap();
    catalog::initialize(&mut db.conn()).unwrap();
    let db = db.conn();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("demos");
    for slug in ["runden", "brueche", "symmetrie"] {
        let dir = root.join(slug);
        let metadata: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("draft.json")).unwrap())
                .unwrap();
        let entry = metadata["entry"].as_str().unwrap();
        assert!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM curriculum_entries WHERE id=?1)",
                [entry],
                |r| r.get::<_, bool>(0)
            )
            .unwrap()
        );
        let files = ["index.html", "exercise.js", "lesson.json", "style.css"]
            .into_iter()
            .map(|name| {
                (
                    name.to_string(),
                    std::fs::read_to_string(dir.join(name)).unwrap(),
                )
            })
            .collect();
        project::bundle(&files).unwrap_or_else(|error| panic!("{slug}: {error}"));
    }
}

#[test]
fn seeding_demos_lists_them_once_and_is_repeatable() {
    let db = db::Db::open(":memory:").unwrap();
    auth::create_teacher(&db, A, PASSWORD).unwrap();
    let count = |sql: &str| {
        db.conn()
            .query_row(sql, [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert!(catalog::seed_demos(&mut db.conn(), "nobody@example.test").is_err());
    assert_eq!(catalog::seed_demos(&mut db.conn(), A).unwrap().len(), 3);
    let first = count("SELECT COUNT(*) FROM catalog_listings WHERE enabled=1");
    catalog::seed_demos(&mut db.conn(), &A.to_uppercase()).unwrap();
    assert_eq!(first, 3);
    assert_eq!(
        count("SELECT COUNT(*) FROM catalog_listings WHERE enabled=1"),
        3
    );
    assert_eq!(count("SELECT COUNT(*) FROM drafts"), 3);
    assert_eq!(count("SELECT COUNT(*) FROM draft_curriculum_entries"), 3);
    assert_eq!(count("SELECT MAX(version) FROM drafts"), 1);
}

#[test]
fn bundled_curricula_index_and_sync() {
    use crate::curriculum;
    let subjects: Vec<_> = curriculum::editions()
        .iter()
        .map(|e| e.subject.as_str())
        .collect();
    assert_eq!(
        subjects,
        ["Französisch", "Mathematik", "Mathematik", "Physik"]
    );
    let edition = |id: &str| curriculum::edition(id).unwrap();
    let physik = edition("de-ni-gym-physik-2015");
    let grades: Vec<_> = curriculum::children(&physik.id)
        .map(|e| e.short())
        .collect();
    assert_eq!(grades, ["5/6", "7/8", "9/10"]);
    let magnets = curriculum::children(&physik.entries[0].id).next().unwrap();
    assert_eq!(magnets.label, "Dauermagnete");
    let leaf = curriculum::children(&magnets.id).next().unwrap();
    assert!(curriculum::within(&leaf.id, &physik.id));
    assert!(curriculum::within(&leaf.id, &magnets.id));
    assert!(!curriculum::within(&leaf.id, "de-ni-gym-mathe-2015"));
    assert_eq!(
        curriculum::breadcrumb(&magnets.id).unwrap(),
        "Physik › 5/6 › Dauermagnete"
    );
    assert_eq!(curriculum::breadcrumb(&physik.id).unwrap(), "Physik");

    // Two curricula of one subject are told apart by their Land.
    let berlin = edition("de-be-mathe-2023");
    let levels: Vec<_> = curriculum::children(&berlin.id)
        .map(|e| e.short())
        .collect();
    assert_eq!(levels, ["A", "B", "C", "D", "E", "F", "G", "H"]);
    let numbers = curriculum::children(&berlin.entries[0].id).next().unwrap();
    assert_eq!(
        curriculum::breadcrumb(&numbers.id).unwrap(),
        "Mathematik · Berlin-Brandenburg › A › Zahlen und Operationen"
    );
    let ni_grade = curriculum::children("de-ni-gym-mathe-2015").next().unwrap();
    assert_eq!(
        curriculum::breadcrumb(&ni_grade.id).unwrap(),
        "Mathematik · Niedersachsen › 5/6"
    );
    let passe = curriculum::search("passé composé", None);
    assert!(!passe.is_empty());
    assert!(
        passe
            .iter()
            .all(|e| e.edition == "de-ni-sek1-franzoesisch-2025")
    );
    assert!(curriculum::entry("outline-entry-07fab0dd660c0d97").is_some());

    // Sync is idempotent and refreshes changed labels without dropping rows.
    let db = db::Db::open(":memory:").unwrap();
    let count = |sql: &str| {
        db.conn()
            .query_row(sql, [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let entries = count("SELECT COUNT(*) FROM curriculum_entries");
    assert_eq!(entries as usize, curriculum::all().len());
    db.conn()
        .execute(
            "UPDATE curriculum_entries SET label='alt' WHERE id=?1",
            [&magnets.id],
        )
        .unwrap();
    catalog::initialize(&mut db.conn()).unwrap();
    assert_eq!(count("SELECT COUNT(*) FROM curriculum_entries"), entries);
    assert_eq!(
        count("SELECT COUNT(*) FROM curriculum_entries WHERE label='alt'"),
        0
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM curriculum_editions") as usize,
        curriculum::editions().len()
    );
}

#[test]
fn relevance_column_is_added_to_existing_catalogs() {
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE draft_curriculum_entries (draft TEXT NOT NULL, entry TEXT NOT NULL, PRIMARY KEY (draft, entry));
        CREATE TABLE catalog_revision_entries (revision TEXT NOT NULL, entry TEXT NOT NULL, PRIMARY KEY (revision, entry));
        INSERT INTO catalog_revision_entries VALUES ('r', 'e');",
    )
    .unwrap();
    catalog::initialize(&mut db).unwrap();
    catalog::initialize(&mut db).unwrap();
    let level: i64 = db
        .query_row("SELECT relevance FROM catalog_revision_entries", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(level, 2);
    assert!(
        db.execute(
            "INSERT INTO draft_curriculum_entries VALUES ('d', 'e', 5)",
            []
        )
        .is_err()
    );
}

fn preview_package(html: &str, script: &str) -> project::Package {
    let files = [
        ("index.html", html),
        ("exercise.js", script),
        ("lesson.json", r#"{"progressVersion":1}"#),
    ]
    .into_iter()
    .map(|(path, value)| (path.to_owned(), value.to_owned()))
    .collect();
    project::bundle(&files).unwrap()
}

/// Needs a headless Chromium: THIA_PREVIEW_BROWSER or Playwright's chromium-headless-shell.
#[tokio::test]
async fn preview_runs_exercise_in_headless_browser() {
    let Some(browser) = browser::Browser::from_env() else {
        eprintln!(
            "Übersprungen: kein Headless-Chromium (npx playwright install chromium-headless-shell)."
        );
        return;
    };
    let html = r#"<main><form id="frage"><label for="antwort">Antwort</label><input id="antwort">
        <button id="pruefen">Prüfen</button></form><p id="feedback"></p><p id="geheim" hidden>Lösung</p></main>"#;
    let package = preview_package(html, SCRIPT);
    let actions: Vec<preview::Action> = serde_json::from_value(json!([
        {"action": "fill", "id": "antwort", "value": "1/4"},
        {"action": "click", "id": "pruefen"},
        {"action": "fill", "id": "antwort", "value": "1/2"},
        {"action": "submit", "id": "frage"},
        {"action": "click", "id": "geheim"},
        {"action": "click", "id": "pruefen"},
    ]))
    .unwrap();
    let report = preview::run(&browser, "Brüche", &package, 640, &actions)
        .await
        .unwrap();
    assert_eq!(report.failure, None);
    let details = &report.details;
    assert_eq!(details["running"], true);
    assert!(
        details["elements"]
            .as_array()
            .unwrap()
            .contains(&json!({"id": "geheim", "tag": "p", "text": "Lösung", "hidden": true}))
    );
    let steps = details["steps"].as_array().unwrap();
    assert_eq!(
        steps[0]["changed"],
        json!([{"id": "antwort", "tag": "input", "type": "text", "value": "1/4"}])
    );
    assert!(
        steps[1]["changed"]
            .as_array()
            .unwrap()
            .contains(&json!({"id": "feedback", "tag": "p", "text": "Versuch es noch einmal."}))
    );
    assert!(
        steps[3]["changed"]
            .as_array()
            .unwrap()
            .contains(&json!({"id": "feedback", "tag": "p", "text": "Richtig!"}))
    );
    assert_eq!(steps[4]["error"], "Element „geheim“ ist nicht sichtbar.");
    assert_eq!(steps.len(), 5, "stops after the first failed action");
    let png = base64::engine::general_purpose::STANDARD
        .decode(&report.screenshot)
        .unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 640);

    let broken = preview_package(html, "fehlt();");
    let report = preview::run(&browser, "Defekt", &broken, 800, &actions)
        .await
        .unwrap();
    assert!(
        report.failure.as_deref().unwrap().contains("fehlt"),
        "{:?}",
        report.failure
    );
    assert!(report.details["steps"][0]["skipped"].is_string());

    let thrown = preview_package(html, "throw new Error(\"Absicht\");");
    let report = preview::run(&browser, "Defekt", &thrown, 800, &[])
        .await
        .unwrap();
    assert!(
        report.failure.as_deref().unwrap().contains("Absicht"),
        "{:?}",
        report.failure
    );
}

#[tokio::test]
async fn pinned_libraries_are_served_for_exercise_frames() {
    let app = test_app();
    let (_, lesson) = routers(&app);
    let map: Value = serde_json::from_str(&libs::import_map(LESSON)).unwrap();
    for specifier in [
        "three",
        "three/addons/controls/OrbitControls.js",
        "d3",
        "katex",
    ] {
        assert!(libs::allowed(specifier));
        let url = map["imports"][specifier].as_str().unwrap();
        let path = url.strip_prefix(LESSON).unwrap();
        let res = request(&lesson, "GET", path, &[], "").await;
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        assert_eq!(
            res.headers()[header::CONTENT_TYPE],
            "text/javascript; charset=utf-8"
        );
        assert_eq!(
            res.headers()[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
        assert_eq!(res.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
    }
    assert!(!libs::allowed("three/addons/loaders/GLTFLoader.js"));
    let css = format!("/lib/{}", libs::KATEX_CSS);
    let res = request(&lesson, "GET", &css, &[], "").await;
    let font = text(res, StatusCode::OK).await;
    let font = font
        .split("url(fonts/")
        .nth(1)
        .unwrap()
        .split(')')
        .next()
        .unwrap();
    let font = css.replace("katex.min.css", &format!("fonts/{font}"));
    assert!(font.ends_with(".woff2"));
    let res = request(&lesson, "GET", &font, &[], "").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "font/woff2");
    let res = request(&lesson, "GET", "/lib/three@0.0.0/three.js", &[], "").await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

/// Needs a headless Chromium, like `preview_runs_exercise_in_headless_browser`.
#[tokio::test]
async fn preview_drags_svg_presses_keys_and_loads_libraries() {
    let Some(browser) = browser::Browser::from_env() else {
        eprintln!("Übersprungen: kein Headless-Chromium.");
        return;
    };
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("demos/symmetrie");
    let files = ["index.html", "exercise.js", "lesson.json", "style.css"]
        .into_iter()
        .map(|name| {
            (
                name.to_owned(),
                std::fs::read_to_string(dir.join(name)).unwrap(),
            )
        })
        .collect();
    let package = project::bundle(&files).unwrap();
    // A′ of the first figure belongs four squares right of its start on the axis.
    let actions: Vec<preview::Action> = serde_json::from_value(json!([
        {"action": "key", "id": "punkt-a", "value": "ArrowRight"},
        {"action": "key", "id": "punkt-a", "value": "ArrowRight"},
        {"action": "key", "id": "punkt-a", "value": "ArrowRight"},
        {"action": "key", "id": "punkt-a", "value": "ArrowRight"},
        {"action": "drag", "id": "punkt-b", "from": [12, 12], "to": [300, 12]},
        {"action": "click", "id": "check"},
    ]))
    .unwrap();
    let report = preview::run(&browser, "Spiegeln", &package, 640, &actions)
        .await
        .unwrap();
    assert_eq!(report.failure, None);
    let steps = report.details["steps"].as_array().unwrap();
    assert!(
        steps.iter().all(|step| step.get("error").is_none()),
        "{steps:?}"
    );
    let label = |step: &Value, id: &str| {
        step["changed"]
            .as_array()
            .unwrap()
            .iter()
            .find(|element| element["id"] == id)
            .map(|element| element["label"].clone())
    };
    assert_eq!(
        label(&steps[3], "punkt-a"),
        Some(json!("Punkt A′ bei Spalte 9, Zeile 2"))
    );
    assert_eq!(
        label(&steps[4], "punkt-b"),
        Some(json!("Punkt B′ bei Spalte 10, Zeile 4"))
    );
    let feedback = steps[5]["changed"]
        .as_array()
        .unwrap()
        .iter()
        .find(|element| element["id"] == "feedback")
        .unwrap()["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        feedback.contains("B′ liegt nicht gegenüber von B"),
        "{feedback}"
    );
    assert!(!feedback.contains("A′"), "{feedback}");

    let html = r#"<p id="formel"></p><p id="skala"></p><p id="revision"></p><canvas id="szene" width="40" height="40"></canvas>"#;
    let script = r#"
import * as THREE from "three";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import * as d3 from "d3";
import katex from "katex";
katex.render("\\frac{3}{4}", document.getElementById("formel"));
document.getElementById("skala").textContent = String(d3.scaleLinear([0, 10], [0, 100])(5));
const camera = new THREE.PerspectiveCamera();
document.getElementById("revision").textContent = THREE.REVISION + (typeof OrbitControls);
"#;
    let package = preview_package(html, script);
    assert_eq!(package.imports.len(), 4);
    let report = preview::run(&browser, "Bibliotheken", &package, 640, &[])
        .await
        .unwrap();
    assert_eq!(report.failure, None);
    let elements = report.details["elements"].as_array().unwrap();
    let text = |id: &str| {
        elements
            .iter()
            .find(|element| element["id"] == id)
            .and_then(|element| element["text"].as_str())
            .unwrap_or_default()
            .to_owned()
    };
    assert_eq!(text("skala"), "50");
    assert_eq!(text("revision"), "187function");
    assert!(text("formel").contains('3') && text("formel").contains('4'));

    // The frame has no way out: blocked requests stay blocked, WebRTC is gone,
    // and navigating away ends the exercise.
    let escape = preview_package(
        r#"<p id="webrtc"></p><p id="bild"></p>"#,
        r#"
document.getElementById("webrtc").textContent = typeof document.defaultView["RTC" + "PeerConnection"];
const image = new Image();
image.onerror = () => { document.getElementById("bild").textContent = "blockiert"; };
image.onload = () => { document.getElementById("bild").textContent = "geladen"; };
image.src = ["htt", "ps://example.org/x.gif"].join("");
"#,
    );
    let report = preview::run(&browser, "Ausbruch", &escape, 640, &[])
        .await
        .unwrap();
    let elements = report.details["elements"].as_array().unwrap();
    assert!(elements.contains(&json!({"id": "webrtc", "tag": "p", "text": "undefined"})));
    assert!(elements.contains(&json!({"id": "bild", "tag": "p", "text": "blockiert"})));
    let away = preview_package(
        r#"<button id="weg" type="button">Weg</button>"#,
        r#"document.getElementById("weg").addEventListener("click", () => { document.defaultView["loc" + "ation"].href = "about:blank#weg"; });"#,
    );
    let actions: Vec<preview::Action> =
        serde_json::from_value(json!([{"action": "click", "id": "weg"}])).unwrap();
    let report = preview::run(&browser, "Weg", &away, 640, &actions)
        .await
        .unwrap();
    assert!(
        report.details["steps"][0]["runtimeError"]
            .as_str()
            .is_some_and(|message| message.contains("Seite zu verlassen")),
        "{:?}",
        report.details
    );
}

#[test]
fn package_checks_allow_svg_and_name_ways_out() {
    let bundle = |html: &str, script: &str, css: &str| {
        let files = [
            ("index.html", html),
            ("exercise.js", script),
            ("lesson.json", r#"{"progressVersion":1}"#),
            ("style.css", css),
            (
                "assets/punkt.png",
                "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aKrsAAAAASUVORK5CYII=",
            ),
        ]
        .into_iter()
        .map(|(path, value)| (path.to_owned(), value.to_owned()))
        .collect();
        project::bundle(&files)
    };
    let fine = bundle(
        r##"<svg id="feld" viewBox="0 0 10 10"><defs><linearGradient id="g"></linearGradient></defs>
        <circle id="p" r="2" style="fill: url(#g)"></circle><image href="assets/punkt.png"></image><use href="#p"></use></svg>
        <canvas id="c" width="10" height="10"></canvas>"##,
        r#"import * as d3 from "d3";
const NS = "http://www.w3.org/2000/svg";
const open = true;
document.getElementById("feld").append(document.createElementNS(NS, "g"));"#,
        "#feld { background: url(assets/punkt.png); fill: url(#g); }",
    )
    .unwrap();
    assert_eq!(fine.imports, ["d3"]);
    assert!(fine.html.contains("<linearGradient"));
    assert!(fine.html.contains(r#"<image href="data:image/png;base64,"#));
    assert!(fine.html.contains(r##"<use href="#p">"##));
    assert!(fine.css.contains(r#"url("data:image/png;base64,"#));
    assert!(fine.assets["assets/punkt.png"].starts_with("data:image/png;base64,"));

    let html = "<p id=\"x\">Text</p>";
    for (html, script, css, message) in [
        ("<script>1</script>", "", "", "<script>"),
        ("<a href=\"#x\">Link</a>", "", "", "<a>"),
        ("<button onclick=\"x()\">B</button>", "", "", "onclick"),
        ("<img src=\"https://example.org/x.png\">", "", "", "nur #id"),
        ("<form action=\"/x\"></form>", "", "", "action"),
        (html, "import x from \"lodash\";", "", "lodash"),
        (html, "fetch(\"/x\");", "", "fetch"),
        (html, "window.location.href = \"/\";", "", "window.location"),
        (
            html,
            "navigator.sendBeacon(\"/x\");",
            "",
            "navigator.sendBeacon",
        ),
        (html, "const x = document.defaultView[\"open\"];", "", ""),
        (html, "new RTCPeerConnection();", "", "RTCPeerConnection"),
        (html, "import(\"d3\");", "", "import()"),
        (
            html,
            "const bild = \"https://example.org/x.png\";",
            "",
            "https://example.org/x.png",
        ),
        (html, "", "@import \"x.css\";", "@import"),
        (
            html,
            "",
            "p { background: url(https://example.org/x.png) }",
            "url(https://example.org/x.png)",
        ),
    ] {
        let result = bundle(html, if script.is_empty() { "1;" } else { script }, css);
        if message.is_empty() {
            assert!(result.is_ok(), "{script}");
            continue;
        }
        let error = result
            .err()
            .unwrap_or_else(|| panic!("accepted: {html} {script} {css}"));
        assert!(error.contains(message), "{error}");
    }
}
