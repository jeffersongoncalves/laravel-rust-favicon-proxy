![Laravel Rust Favicon Proxy](banners/laravel-rust-favicon-proxy.png)

# Laravel Rust Favicon Proxy

[![Release](https://img.shields.io/github/v/release/jeffersongoncalves/laravel-rust-favicon-proxy?style=flat-square)](https://github.com/jeffersongoncalves/laravel-rust-favicon-proxy/releases)
[![Tests](https://img.shields.io/github/actions/workflow/status/jeffersongoncalves/laravel-rust-favicon-proxy/tests.yml?branch=main&label=tests&style=flat-square)](https://github.com/jeffersongoncalves/laravel-rust-favicon-proxy/actions/workflows/tests.yml)
[![License](https://img.shields.io/github/license/jeffersongoncalves/laravel-rust-favicon-proxy?style=flat-square)](LICENSE.md)

Same-origin favicon proxy for [Laravel for Rust](https://laravel.com/rust). It fetches a domain's icon from an upstream (Google's favicon service by default). Hits are cached for days and misses for hours. Only raster images under a size cap are served, and anything else falls back to a transparent 1×1 PNG.

The proxy keeps third-party favicon requests (and your visitors' IPs) off external hosts, and keeps your CSP `img-src` at `'self'`.

Rust port of [jeffersongoncalves/laravel-favicon-proxy](https://github.com/jeffersongoncalves/laravel-favicon-proxy). The cache lives in process memory.

> Laravel for Rust is in beta (0.x). This crate follows it and may break with it until 1.0.

## Installation

```toml
[dependencies]
laravel-rust-favicon-proxy = { git = "https://github.com/jeffersongoncalves/laravel-rust-favicon-proxy" }
```

```rust
use laravel_rust_favicon_proxy::{FaviconProxyServiceProvider, favicon};

Application::configure()
    .with_providers(|providers| {
        providers.add(FaviconProxyServiceProvider);
    })
    .with_routing(|route, _| {
        route.web(|route| {
            route.get("/favicon-proxy", favicon); // add your throttle middleware here
        });
    })
```

```html
<img src="/favicon-proxy?domain=github.com" width="16" height="16" alt="">
```

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `FAVICON_PROXY_ENDPOINT` | `https://www.google.com/s2/favicons` | Called with `?domain=…&sz=…` |
| `FAVICON_PROXY_SIZE` | `64` | `sz` sent upstream |
| `FAVICON_PROXY_MAX_BYTES` | `102400` | Larger icons are rejected |
| `FAVICON_PROXY_CACHE_DAYS` | `30` | How long an icon is cached |
| `FAVICON_PROXY_NEGATIVE_CACHE_HOURS` | `6` | How long a miss is cached |

## Safety

- **Domain check**: the domain must be a valid hostname (letters, digits and inner hyphens, ≤ 63 per label). Anything else gets the fallback without an upstream call.
- **Raster only**: PNG, JPEG, GIF, WebP and ICO are served. SVG is refused, because an SVG served from your origin can carry `<script>` (stored XSS).
- **Headers**: served with `X-Content-Type-Options: nosniff` and `Cache-Control: public, max-age=2592000, immutable`. The fallback is cached for a day.

## Direct use

```rust
use laravel::container::Inject;
use laravel_rust_favicon_proxy::FaviconProxy;

async fn icon(proxy: Inject<FaviconProxy>) {
    if let Some(icon) = proxy.icon("github.com").await {
        // icon.body (Bytes), icon.content_type
    }
}
```

## Testing

```bash
cargo test
```

## License

The MIT License (MIT). See [LICENSE](LICENSE.md).
