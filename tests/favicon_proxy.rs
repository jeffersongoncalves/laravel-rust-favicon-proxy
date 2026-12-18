use laravel::Application;
use laravel::config::Env;
use laravel::http::client;
use laravel::testing::MakesHttpRequests;
use laravel_rust_favicon_proxy::{
    FaviconProxy, FaviconProxyConfig, FaviconProxyServiceProvider, TRANSPARENT_PNG, favicon,
    is_hostname,
};

#[test]
fn hostnames() {
    assert!(is_hostname("example.com"));
    assert!(is_hostname("a-b.example.co.uk"));
    assert!(is_hostname("localhost"));
    assert!(!is_hostname(""));
    assert!(!is_hostname("-bad.com"));
    assert!(!is_hostname("a..b"));
    assert!(!is_hostname("evil.com/path"));
    assert!(!is_hostname(&"a".repeat(64)));
}

#[tokio::test]
async fn caches_hits_and_misses_and_rejects_svg_and_large() {
    Application::configure()
        .replace_env(Env::default())
        .create()
        .scope(async || {
            let http = client::fake()
                .with(
                    "*domain=ok.com*",
                    client::response()
                        .header("content-type", "image/png")
                        .body(&b"PNGDATA"[..]),
                )
                .with(
                    "*domain=svg.com*",
                    client::response()
                        .header("content-type", "image/svg+xml")
                        .body(&b"<svg/>"[..]),
                )
                .with(
                    "*domain=big.com*",
                    client::response()
                        .header("content-type", "image/png")
                        .body(vec![0u8; 11]),
                )
                .with("*domain=none.com*", client::response().status(404));
            let proxy = FaviconProxy::new(FaviconProxyConfig {
                max_bytes: 10,
                ..FaviconProxyConfig::default()
            });

            let icon = proxy.icon("OK.com").await.unwrap();
            assert_eq!(
                (&icon.body[..], icon.content_type.as_str()),
                (&b"PNGDATA"[..], "image/png")
            );
            proxy.icon("ok.com").await.unwrap();
            assert!(proxy.icon("svg.com").await.is_none());
            assert!(proxy.icon("big.com").await.is_none());
            assert!(proxy.icon("none.com").await.is_none());
            assert!(proxy.icon("none.com").await.is_none());
            assert!(proxy.icon("not a domain").await.is_none());

            let sent = http.sent();
            assert_eq!(
                sent.len(),
                4,
                "hit and miss are cached, invalid never fetched"
            );
            assert!(
                sent[0]
                    .url()
                    .starts_with("https://www.google.com/s2/favicons?")
            );
            assert!(sent[0].url().contains("sz=64"));
        })
        .await;
}

#[tokio::test]
async fn route_falls_back_to_a_transparent_png() {
    let env = Env::from_iter::<Vec<(String, String)>>(vec![(
        "APP_KEY".into(),
        "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".into(),
    )]);
    let app = Application::configure()
        .replace_env(env)
        .with_providers(|providers| {
            providers.add(FaviconProxyServiceProvider);
        })
        .with_routing(|route, _| {
            route.web(|route| {
                route.get("/favicon-proxy", favicon);
            });
        })
        .create();

    let response = app.get("/favicon-proxy?domain=-invalid-").await;
    response
        .assert_ok()
        .assert_header("content-type", "image/png");
    assert_eq!(response.text(), String::from_utf8_lossy(TRANSPARENT_PNG));
}
