//! Same-origin favicon proxy for Laravel for Rust: fetches a domain's icon from an upstream
//! (Google's favicon service by default), caches hits for days and misses for hours, serves
//! only raster images under a size cap, and falls back to a transparent 1×1 PNG.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use laravel::config::{Config, Env};
use laravel::container::{Inject, Registrar};
use laravel::foundation::ServiceProvider;
use laravel::http::client::PendingRequest;
use laravel::http::{Request, Response};

/// 1×1 transparent PNG served when there's no icon.
pub const TRANSPARENT_PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\nIDATx\x9cc\x00\x01\x00\x00\x05\x00\x01\r\n-\xb4\x00\x00\x00\x00IEND\xaeB`\x82";

/// Raster types only: an SVG served same-origin can carry `<script>` (stored XSS).
const ALLOWED_TYPES: [&str; 6] = [
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/x-icon",
    "image/vnd.microsoft.icon",
];

/// Package config, read from `FAVICON_PROXY_*` env vars.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaviconProxyConfig {
    /// `FAVICON_PROXY_ENDPOINT`, default `https://www.google.com/s2/favicons`.
    pub endpoint: String,
    /// Query parameter carrying the domain, on the upstream and on [`favicon`]. Default `domain`.
    pub query: String,
    /// `FAVICON_PROXY_SIZE` (`sz` upstream), default 64.
    pub size: u32,
    /// `FAVICON_PROXY_MAX_BYTES`, default 102400.
    pub max_bytes: usize,
    /// `FAVICON_PROXY_CACHE_DAYS`, default 30.
    pub cache_for: Duration,
    /// `FAVICON_PROXY_NEGATIVE_CACHE_HOURS`, default 6.
    pub negative_cache_for: Duration,
}

impl Default for FaviconProxyConfig {
    fn default() -> Self {
        Self {
            endpoint: "https://www.google.com/s2/favicons".into(),
            query: "domain".into(),
            size: 64,
            max_bytes: 102_400,
            cache_for: Duration::from_secs(30 * 86_400),
            negative_cache_for: Duration::from_secs(6 * 3600),
        }
    }
}

/// A cached icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Icon {
    pub body: Bytes,
    pub content_type: String,
}

type Cached = (Option<Icon>, Instant);

/// Favicon fetcher with a per-process cache.
#[derive(Debug, Clone, Default)]
pub struct FaviconProxy {
    config: FaviconProxyConfig,
    // ponytail: per-process cache, no cross-worker stampede lock; move to laravel cache + lock if needed.
    cache: Arc<Mutex<HashMap<String, Cached>>>,
}

impl FaviconProxy {
    #[must_use]
    pub fn new(config: FaviconProxyConfig) -> Self {
        Self {
            config,
            cache: Arc::default(),
        }
    }

    #[must_use]
    pub fn config(&self) -> &FaviconProxyConfig {
        &self.config
    }

    /// The icon for a domain, or `None` (invalid domain, upstream miss, non-raster or oversized).
    pub async fn icon(&self, domain: &str) -> Option<Icon> {
        let domain = domain.to_lowercase();
        if !is_hostname(&domain) {
            return None;
        }
        if let Some((icon, at)) = self.cache.lock().ok()?.get(&domain).cloned() {
            let ttl = if icon.is_some() {
                self.config.cache_for
            } else {
                self.config.negative_cache_for
            };
            if at.elapsed() < ttl {
                return icon;
            }
        }
        let icon = self.fetch(&domain).await;
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(domain, (icon.clone(), Instant::now()));
        }
        icon
    }

    async fn fetch(&self, domain: &str) -> Option<Icon> {
        let size = self.config.size.to_string();
        let response = PendingRequest::new()
            .get(&self.config.endpoint)
            .query([(self.config.query.as_str(), domain), ("sz", size.as_str())])
            .send()
            .await
            .ok()?;
        let advertised = response
            .header("content-length")
            .and_then(|l| l.parse::<usize>().ok());
        let body = response.bytes().clone();
        // ponytail: the body is buffered before this check; the Content-Length check covers honest upstreams.
        if !response.status().is_success()
            || body.is_empty()
            || body.len() > self.config.max_bytes
            || advertised.is_some_and(|l| l > self.config.max_bytes)
        {
            return None;
        }
        let content_type = response
            .header("content-type")?
            .split(';')
            .next()?
            .trim()
            .to_lowercase();
        ALLOWED_TYPES
            .contains(&content_type.as_str())
            .then_some(Icon { body, content_type })
    }
}

/// `FILTER_VALIDATE_DOMAIN` + `FILTER_FLAG_HOSTNAME`: dot-separated labels of letters, digits
/// and inner hyphens, each ≤ 63 chars, ≤ 253 in total.
#[must_use]
pub fn is_hostname(domain: &str) -> bool {
    !domain.is_empty()
        && domain.len() <= 253
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// Route handler: `route.get("/favicon-proxy", laravel_rust_favicon_proxy::favicon)`, called as
/// `/favicon-proxy?domain=example.com`. Add `throttle` middleware on the route.
pub async fn favicon(proxy: Inject<FaviconProxy>, request: Request) -> Response {
    let key = proxy.config().query.clone();
    let domain = request
        .uri()
        .query()
        .unwrap_or_default()
        .split('&')
        .find_map(|pair| pair.strip_prefix(&key)?.strip_prefix('='))
        .unwrap_or_default()
        .to_owned();
    match proxy.icon(&domain).await {
        Some(icon) => Response::new(icon.body).with_headers([
            ("content-type", icon.content_type.as_str()),
            ("x-content-type-options", "nosniff"),
            ("cache-control", "public, max-age=2592000, immutable"),
        ]),
        None => Response::new(TRANSPARENT_PNG).with_headers([
            ("content-type", "image/png"),
            ("cache-control", "public, max-age=86400"),
        ]),
    }
}

/// Reads `FAVICON_PROXY_*` env vars and registers a shared [`FaviconProxy`].
pub struct FaviconProxyServiceProvider;

impl ServiceProvider for FaviconProxyServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        let defaults = FaviconProxyConfig::default();
        config.set(FaviconProxyConfig {
            endpoint: env
                .get("FAVICON_PROXY_ENDPOINT")
                .unwrap_or(defaults.endpoint),
            size: env.get("FAVICON_PROXY_SIZE").unwrap_or(defaults.size),
            max_bytes: env
                .get("FAVICON_PROXY_MAX_BYTES")
                .unwrap_or(defaults.max_bytes),
            cache_for: env
                .get::<u64>("FAVICON_PROXY_CACHE_DAYS")
                .map_or(defaults.cache_for, |d| Duration::from_secs(d * 86_400)),
            negative_cache_for: env
                .get::<u64>("FAVICON_PROXY_NEGATIVE_CACHE_HOURS")
                .map_or(defaults.negative_cache_for, |h| {
                    Duration::from_secs(h * 3600)
                }),
            ..defaults
        });
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<FaviconProxyConfig>().clone();
        app.instance(FaviconProxy::new(config));
    }
}
