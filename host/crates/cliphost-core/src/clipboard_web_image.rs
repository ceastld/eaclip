//! Opt-in Windows history capture. Never use the page URL, credentials or
//! redirects. The already saved PNG remains the fallback until publication.
use super::ClipRecord;
use crate::clipboard_sync::MAX_IMAGE_BYTES;
use crate::storage_core::resources::{publish_bytes_compatible, read_local_file_bounded};
use html5ever::tokenizer::{BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer};
use image::{DynamicImage, ImageFormat, RgbaImage};
use std::{cell::Cell, net::IpAddr, path::Path, time::Duration};
use url::Url;

const TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Default)]
struct SingleImage {
    src: Cell<Option<String>>,
    invalid: Cell<bool>,
}

impl TokenSink for SingleImage {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        match token {
            Token::TagToken(tag) if tag.name.as_ref() == "img" && tag.kind == TagKind::StartTag => {
                let src = tag
                    .attrs
                    .iter()
                    .find(|attr| attr.name.local.as_ref() == "src");
                if self
                    .src
                    .replace(src.map(|attr| attr.value.to_string()))
                    .is_some()
                    || src.is_none()
                {
                    self.invalid.set(true);
                }
            }
            Token::TagToken(tag)
                if matches!(
                    tag.name.as_ref(),
                    "html" | "body" | "a" | "div" | "span" | "p" | "br"
                ) => {}
            Token::CharacterTokens(chars) if chars.trim().is_empty() => {}
            Token::CommentToken(_) | Token::EOFToken => {}
            _ => self.invalid.set(true),
        }
        TokenSinkResult::Continue
    }
}

pub(super) fn image_url(html: &str) -> Option<Url> {
    let fragment = crate::cf_html::try_extract_fragment_and_source_url(html);
    let html = fragment
        .as_ref()
        .map_or(html, |(fragment, _)| fragment.as_str());
    let tokenizer = Tokenizer::new(SingleImage::default(), Default::default());
    let input = BufferQueue::default();
    input.push_back(html.into());
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    if tokenizer.sink.invalid.get() {
        return None;
    }
    let src = tokenizer.sink.src.take()?;
    let src = src.trim();
    let (scheme, _) = src.split_once("://")?;
    if src.len() > 8192 || !matches!(scheme.to_ascii_lowercase().as_str(), "https" | "http") {
        return None;
    }
    let mut url = Url::parse(src).ok()?;
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return None;
    }
    let domain = url.domain()?.trim_end_matches('.');
    if domain == "home.arpa"
        || !domain.contains('.')
        || [
            ".localhost",
            ".local",
            ".internal",
            ".lan",
            ".home.arpa",
            ".onion",
        ]
        .iter()
        .any(|s| domain.ends_with(s))
    {
        return None;
    }
    url.set_fragment(None);
    Some(url)
}

// Only global unicast destinations. Reject special-use ranges, including
// mapped IPv4 and transition addresses, before pinning the resolver results.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => !matches!(
            ip.octets(),
            [0 | 10 | 127 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 0, 0 | 2, _]
                | [192, 88, 99, _]
                | [192, 168, ..]
                | [198, 18 | 19, ..]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
        ),
        IpAddr::V6(ip) => {
            matches!(ip.segments()[0], 0x2000..=0x3fff)
                && !matches!(
                    ip.segments(),
                    [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x2002, ..] | [0x3fff, 0..=0xfff, ..]
                )
        }
    }
}

// A local forward proxy can synthesize non-routable DNS answers. Let an
// explicitly configured HTTPS tunnel resolve the hostname. Never send HTTP
// or proxy credentials through this path. TLS still verifies the image host.
fn local_https_proxy(value: &str) -> Option<reqwest::Proxy> {
    let proxy = Url::parse(value).ok()?;
    if proxy.scheme() != "http"
        || !proxy.username().is_empty()
        || proxy.password().is_some()
        || !matches!(proxy.host()?, url::Host::Ipv4(ip) if ip.is_loopback())
            && !matches!(proxy.host()?, url::Host::Ipv6(ip) if ip.is_loopback())
    {
        return None;
    }
    Some(
        reqwest::Proxy::https(proxy)
            .ok()?
            .no_proxy(reqwest::NoProxy::from_env()),
    )
}

async fn download(url: Url) -> Option<Vec<u8>> {
    if url.scheme() == "https" {
        if let Some(proxy) = std::env::var("HTTPS_PROXY")
            .ok()
            .as_deref()
            .and_then(local_https_proxy)
        {
            // An empty address override prevents unvalidated direct resolution
            // if NO_PROXY excludes this host from the tunnel.
            return request(url, &[], Some(proxy)).await;
        }
    }
    let domain = url.domain()?;
    let addresses: Vec<_> = tokio::net::lookup_host((domain, url.port_or_known_default()?))
        .await
        .ok()?
        .collect();
    if addresses.is_empty() || !addresses.iter().all(|addr| public(addr.ip())) {
        return None;
    }
    request(url, &addresses, None).await
}

async fn request(
    url: Url,
    addresses: &[std::net::SocketAddr],
    proxy: Option<reqwest::Proxy>,
) -> Option<Vec<u8>> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut builder = reqwest::Client::builder().no_proxy();
    if let Some(proxy) = proxy {
        builder = builder.proxy(proxy);
    }
    let client = builder
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(url.domain()?, addresses)
        .timeout(TIMEOUT)
        .build()
        .ok()?;
    let mut response = client.get(url).send().await.ok()?;
    if response.status() != reqwest::StatusCode::OK
        || response
            .content_length()
            .is_some_and(|len| len > MAX_IMAGE_BYTES as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > MAX_IMAGE_BYTES - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

fn decode(bytes: &[u8], format: ImageFormat) -> Option<RgbaImage> {
    let decoder = crate::clipboard_payload::static_decoder(bytes, format)?;
    Some(DynamicImage::from_decoder(decoder).ok()?.into_rgba8())
}

// JPEG decoders differ slightly in chroma upsampling. Compare a grid of
// samples to reject a different resource or a same-sized hotlink placeholder.
fn matches_bitmap(a: &RgbaImage, b: &RgbaImage) -> bool {
    if a.dimensions() != b.dimensions() {
        return false;
    }
    let mut error = 0u64;
    let mut samples = 0u64;
    for y in (0..a.height()).step_by((a.height() / 64).max(1) as usize) {
        for x in (0..a.width()).step_by((a.width() / 64).max(1) as usize) {
            let (a, b) = (a.get_pixel(x, y), b.get_pixel(x, y));
            if a[3].abs_diff(b[3]) > 2 {
                return false;
            }
            for i in 0..3 {
                error += u64::from(a[i].abs_diff(b[i])) * u64::from(a[3]) / 255;
            }
            samples += 1;
        }
    }
    error <= samples * 3 * 6
}

struct Original {
    bytes: Vec<u8>,
    extension: &'static str,
    hash: String,
    perceptual: String,
}

impl Original {
    fn verify(fallback: &ClipRecord, bytes: Vec<u8>) -> Option<Self> {
        let format = image::guess_format(&bytes).ok()?;
        let extension = match format {
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Png => "png",
            ImageFormat::WebP => "webp",
            _ => return None,
        };
        let hash = crate::model::sha256_hex(&bytes);
        if hash == fallback.content_hash {
            return None;
        }
        let path = Path::new(fallback.image_path.as_deref()?);
        let png = read_local_file_bounded(path, MAX_IMAGE_BYTES as u64).ok()?;
        if crate::model::sha256_hex(&png) != fallback.content_hash {
            return None;
        }
        let original = decode(&bytes, format)?;
        if !matches_bitmap(&original, &decode(&png, ImageFormat::Png)?) {
            return None;
        }
        let perceptual = crate::model::perceptual_hash_pixels(&original)?;
        Some(Self {
            bytes,
            extension,
            hash,
            perceptual,
        })
    }

    fn publish(self, item: &mut ClipRecord) -> Option<()> {
        let path = Path::new(item.image_path.as_deref()?);
        let name = path.with_extension(self.extension);
        let new_path =
            publish_bytes_compatible(path.parent()?, name.file_name()?.to_str()?, &self.bytes)
                .ok()?;
        // Neither file has been exposed to history or FIFO yet.
        let _ = std::fs::remove_file(path);
        item.image_path = Some(new_path.to_string_lossy().into_owned());
        item.content_hash = self.hash;
        item.perceptual_hash = self.perceptual;
        Some(())
    }
}

#[derive(Default)]
pub(super) struct Downloader(Option<tokio::runtime::Runtime>);

impl Downloader {
    pub(super) fn prefer_original(
        &mut self,
        mut item: ClipRecord,
        url: Option<Url>,
        active: impl Fn() -> bool,
    ) -> ClipRecord {
        let Some(url) = url.filter(|_| active()) else {
            return item;
        };
        if self.0.is_none() {
            self.0 = tokio::runtime::Builder::new_current_thread()
                .max_blocking_threads(2)
                .enable_all()
                .build()
                .ok();
        }
        let Some(runtime) = &self.0 else {
            return item;
        };
        // The monitor is already a background thread. Never hold the clipboard
        // or store while waiting. A new copy cancels this request before the
        // next debounce and both items follow the normal FIFO/dedup path.
        let original = runtime.block_on(async {
            let fallback = item.clone();
            let fetch = async move {
                let bytes = download(url).await?;
                tokio::task::spawn_blocking(move || Original::verify(&fallback, bytes))
                    .await
                    .ok()?
            };
            while_current(fetch, &active).await
        });
        if let Some(original) = original.filter(|_| active()) {
            let _ = original.publish(&mut item);
        }
        item
    }
}

async fn while_current<T>(
    fetch: impl std::future::Future<Output = Option<T>>,
    active: impl Fn() -> bool,
) -> Option<T> {
    let cancelled = async {
        while active() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    };
    tokio::select! {
        result = tokio::time::timeout(TIMEOUT, fetch) => result.ok().flatten(),
        _ = cancelled => None,
    }
}

#[cfg(test)]
#[path = "clipboard_web_image_tests.rs"]
mod tests;
