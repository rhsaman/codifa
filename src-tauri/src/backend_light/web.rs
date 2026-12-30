use super::*;

/// Permissive CORS for the webview: the renderer origin (vite dev server or
/// tauri://localhost) is cross-origin to this loopback port and WKWebView
/// enforces CORS strictly — without these headers every renderer fetch fails
/// even though the proxy itself works (curl never notices the difference).
/// The Python sidecar used to send them directly (allow_origins=["*"]); the
/// proxy must behave the same now that all traffic flows through it.
pub(super) async fn cors(req: Request<Body>, next: Next) -> Response<Body> {
    // Answer preflight here: the browser sends OPTIONS before any JSON POST
    // and must get the allow headers without a round trip to the sidecar.
    if req.method() == axum::http::Method::OPTIONS {
        let mut res = StatusCode::NO_CONTENT.into_response();
        add_cors_headers(&mut res);
        return res;
    }
    let mut res = next.run(req).await;
    add_cors_headers(&mut res);
    res
}

pub(super) fn add_cors_headers(res: &mut Response<Body>) {
    let h = res.headers_mut();
    // `*` is safe here because the session cookie is `SameSite=Strict`: a
    // cross-site request never carries it, so a foreign page can read only
    // unauthenticated responses (a 401).
    h.insert(
        axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN,
        axum::http::HeaderValue::from_static("*"),
    );
    h.insert(
        axum::http::header::ACCESS_CONTROL_ALLOW_HEADERS,
        axum::http::HeaderValue::from_static("*"),
    );
    h.insert(
        axum::http::header::ACCESS_CONTROL_ALLOW_METHODS,
        axum::http::HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
    );
    h.insert(
        axum::http::header::ACCESS_CONTROL_MAX_AGE,
        axum::http::HeaderValue::from_static("86400"),
    );
}

pub(super) async fn health() -> Response<Body> {
    Json(json!({"status": "ok", "version": "1.0.0"})).into_response()
}

// ---------- web (serve) mode: token auth + static frontend ------------------

/// What an unauthenticated caller sees in serve mode: a plain 404.
///
/// Deliberately NOT a 401 and NOT a redirect to `/login`. Both of those confirm
/// that a Codifa server is listening on this port, which is the one fact a
/// scanner is looking for; a bare 404 is indistinguishable from an empty
/// virtual host. The sign-in page is hidden behind the access link too, because
/// exposing it tells an attacker which product, which version, and which
/// credential model to attack.
fn hidden() -> Response<Body> {
    (StatusCode::NOT_FOUND, "Not Found").into_response()
}

/// The `?token=` value from a request URI, percent-decoded.
///
/// This is the printed access link — the one credential that exists before any
/// cookie does. `+` is accepted as a space for symmetry with query encoding,
/// though a hex token never contains one.
fn token_from_query(uri: &axum::http::Uri) -> Option<String> {
    let query = uri.query()?;
    for pair in query.split('&') {
        let Some(raw) = pair.strip_prefix("token=") else {
            continue;
        };
        let mut out = Vec::with_capacity(raw.len());
        let bytes = raw.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'%' if i + 3 <= bytes.len() => {
                    let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                    match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                        Some(b) => {
                            out.push(b);
                            i += 3;
                        }
                        None => {
                            out.push(b'%');
                            i += 1;
                        }
                    }
                }
                b'+' => {
                    out.push(b' ');
                    i += 1;
                }
                b => {
                    out.push(b);
                    i += 1;
                }
            }
        }
        let token = String::from_utf8_lossy(&out).trim().to_string();
        if !token.is_empty() {
            return Some(token);
        }
    }
    None
}

/// The gate, active ONLY in serve mode (`codifa serve`). The desktop app's
/// loopback router stays unauthenticated so the Tauri renderer keeps working —
/// reaching a loopback port already means being the local user.
///
/// Serve mode is hidden until the caller proves they hold the access link:
///
///   1. **No link and no cookie → `404 Not Found`, for every path.** Not the
///      sign-in page, not a redirect, not a 401 — those all announce that a
///      Codifa server is here. This is what makes the port uninteresting to a
///      scanner.
///   2. **Valid link → the sign-in surface only** (`/login` and the `/web/auth`
///      endpoints). Nothing else is served, and the link is copied into a
///      cookie so it does not have to stay in the URL.
///   3. **Valid link AND a signed session → the app.** Both credentials are
///      required on EVERY request: a password-holding session alone is not
///      enough, so a stolen cookie does not open the install.
///
/// Every branch reads the credential file from disk per request, so setting a
/// password closes the setup door immediately, with no restart.
/// Plant the access link as a cookie on a response.
///
/// A token that arrived in the URL is copied into `codifa_token` here, so the
/// next request does not need it in the address bar (and the page can strip it
/// from history). Takes the parsed value rather than the request, because the
/// caller has already moved `req` into `next.run(..)` by then.
fn plant_token_cookie(res: &mut Response<Body>, from_query: Option<&str>, headers: &axum::http::HeaderMap) {
    let Some(t) = from_query else { return };
    if let Ok(hv) = axum::http::HeaderValue::from_str(&crate::webauth::token_cookie(t, headers)) {
        res.headers_mut().append(axum::http::header::SET_COOKIE, hv);
    }
}

pub(super) async fn web_auth(req: Request<Body>, next: Next) -> Response<Body> {
    // `token()` is only Some in serve mode, so the desktop router is untouched.
    if crate::webmode::token().is_none() {
        return next.run(req).await;
    }
    if req.method() == axum::http::Method::OPTIONS || req.uri().path() == "/health" {
        // Preflights are answered by the cors layer below; /health carries no
        // data and lets uptime probes work without the token.
        return next.run(req).await;
    }
    // Fleet traffic authenticates ITSELF: a node holds a node token, not the
    // operator link, and a routed `/n/<node>/` request belongs to that node's
    // own session gate — the hub holds no data for either to protect.
    let fleet_path = req.uri().path();
    if fleet_path == "/fleet/connect"
        || fleet_path == "/fleet/pair"
        || crate::fleet::proto::split_node_path(fleet_path).is_some()
    {
        return next.run(req).await;
    }

    // DEBUG BUILDS ONLY, and only when `CODIFA_DEV_NO_AUTH=1` was set: the
    // request runs as the machine's owner. The access link is still required —
    // this skips the PASSWORD, not the credential, so a browser can exercise the
    // bots without signing in on every restart. A release build never reaches
    // here (see `webauth::dev_desk`).
    let dev_desk = crate::webauth::dev_desk();

    // Step 1: does this caller hold the access link, in any of its three
    // carriers (query on the first visit, then the cookie, or an API header)?
    //
    // A `?token=` value is VALIDATED, not merely detected. Checking only that the
    // parameter exists let any value at all open the sign-in surface — including
    // one revoked by a rotation, which made "regenerate the link" a no-op.
    // Step 1: does this caller hold the access link, in any of its three
    // carriers (query on the first visit, then the cookie, or an API header)?
    //
    // A `?token=` value is VALIDATED, not merely detected. Checking only that the
    // parameter exists let any value at all open the sign-in surface — including
    // one revoked by a rotation, which made "regenerate the link" a no-op.
    //
    // A LIVE SESSION also passes. The token cookie is a session cookie (it dies
    // with the browser), so requiring the link on every request would sign a
    // working browser out the moment it reopened — and the signed session is
    // already the stronger credential: it names one desk and is revoked on
    // sign-out. The token is only needed to REACH the sign-in surface.
    let from_query = token_from_query(req.uri()).filter(|t| crate::webmode::token_matches(t));
    let signed_in = crate::webauth::session_desk(req.headers()).is_some();
    let proven = from_query.is_some() || crate::webauth::operator_token(req.headers()) || signed_in;
    if !proven {
        return hidden();
    }

    let path = req.uri().path();
    // Step 2: the sign-in surface. Reachable ONLY once the link is proven —
    // that is the whole point of checking above instead of exempting `/login`.
    let is_auth_surface = matches!(
        path,
        "/login"
            | "/web/auth/status"
            | "/web/auth/login"
            | "/web/auth/logout"
            | "/web/auth/password"
            | "/web/auth/switch"
            | "/web/auth/token"
    );

    // A token that arrived in the URL is planted as a cookie on the way out, so
    // the next request does not need it in the address bar. Cloned out of the
    // request BEFORE it is moved into `next.run(..)`.
    let cookie_headers = req.headers().clone();

    if is_auth_surface {
        let mut res = next.run(req).await;
        plant_token_cookie(&mut res, from_query.as_deref(), &cookie_headers);
        return res;
    }

    // Step 3: everything else needs a live session — or, in a debug build with
    // `CODIFA_DEV_NO_AUTH=1`, the dev desk stands in for one.
    let session_desk = crate::webauth::session_desk(req.headers()).or(dev_desk);
    if let Some(desk) = session_desk {
        // Every handler below now knows WHICH desk is asking, without reading a
        // process-wide variable two concurrent browsers would fight over.
        let mut res = crate::webauth::REQUEST_DESK
            .scope(desk, next.run(req))
            .await;
        plant_token_cookie(&mut res, from_query.as_deref(), &cookie_headers);
        return res;
    }

    // Link proven but not signed in yet (or no password chosen yet): send a
    // browser navigation to the sign-in page, and give an asset/API call the
    // same 401 the renderer already knows how to show.
    let looks_like_document = !path
        .rsplit('/')
        .next()
        .map(|seg| seg.contains('.'))
        .unwrap_or(false);
    if looks_like_document {
        // The link rides along, or the sign-in page would have no credential to
        // post when the first password is set.
        let location = match from_query.as_deref() {
            Some(t) => format!("/login?token={t}"),
            None => "/login".to_string(),
        };
        let mut res = Response::builder()
            .status(StatusCode::FOUND)
            .header(axum::http::header::LOCATION, location)
            .body(Body::empty())
            .unwrap();
        plant_token_cookie(&mut res, from_query.as_deref(), &cookie_headers);
        return res;
    }
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": "unauthorized" })),
    )
        .into_response()
}


/// Desktop router: unknown paths are real 404s (see `not_found`). Serve mode
/// falls through to the built frontend instead.
pub(super) async fn mode_fallback(req: Request<Body>) -> Response<Body> {
    // A hub path routed to a node: `/n/<node>/…` never falls through to the
    // hub's own frontend, because the node serves its own.
    if crate::fleet::proto::split_node_path(req.uri().path()).is_some() {
        return crate::fleet::proxy(req).await;
    }
    if crate::webmode::active().is_some() {
        return static_file(req).await;
    }
    not_found(req).await
}

/// Serve the built frontend: embedded assets first (a packaged build has the
/// renderer INSIDE the binary through Tauri's asset embedding), then the
/// `--dist` directory for a dev/cargo run. SPA routes (no extension) fall back
/// to `index.html`.
pub(super) async fn static_file(req: Request<Body>) -> Response<Body> {
    let raw = req.uri().path().trim_start_matches('/');
    let path = if raw.is_empty() { "index.html" } else { raw };
    if path.split('/').any(|seg| seg == "..") {
        return (StatusCode::BAD_REQUEST, "bad path").into_response();
    }
    // The sign-in document is generated, never bundled: it has to render before
    // any asset is served (assets need the session it creates).
    if path == "login" {
        return crate::webauth::login_page().await;
    }

    if let Some(app) = crate::webmode::app() {
        if let Some(asset) = app.asset_resolver().get(path.to_string()) {
            let mut res = Response::builder()
                .status(StatusCode::OK)
                .header(axum::http::header::CONTENT_TYPE, asset.mime_type)
                .header(
                    axum::http::header::CACHE_CONTROL,
                    cache_control_for(path),
                )
                .body(Body::from(asset.bytes))
                .unwrap();
            if let Some(csp) = asset.csp_header {
                if let Ok(hv) = axum::http::HeaderValue::from_str(&csp) {
                    res.headers_mut().append("content-security-policy", hv);
                }
            }
            return res;
        }
    }

    if let Some(dist) = crate::webmode::dist_dir() {
        let mut resolved: Option<PathBuf> = None;
        let candidate = dist.join(path);
        if candidate.is_file() {
            resolved = Some(candidate);
        } else if !path.contains('.') {
            // SPA fallback: /chats/abc and friends are index.html's routes.
            let index = dist.join("index.html");
            if index.is_file() {
                resolved = Some(index);
            }
        }
        if let Some(file) = resolved {
            if let Ok(bytes) = tokio::fs::read(&file).await {
                let mime = mime_for_path(&file);
                return (
                    StatusCode::OK,
                    [
                        (axum::http::header::CONTENT_TYPE, mime),
                        (axum::http::header::CACHE_CONTROL, cache_control_for(path)),
                    ],
                    bytes,
                )
                    .into_response();
            }
        }
    }

    (
        StatusCode::NOT_FOUND,
        Json(json!({ "error": format!("no such file: {path}") })),
    )
        .into_response()
}

/// Hashed asset filenames are immutable; the entry document is not.
pub(super) fn cache_control_for(path: &str) -> &'static str {
    if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

/// The static-mime map for the disk fallback. The embedded-asset path carries
/// its own mime from the bundler, so this only ever sees `--dist` files.
pub(super) fn mime_for_path(path: &PathBuf) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "wasm" => "application/wasm",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

