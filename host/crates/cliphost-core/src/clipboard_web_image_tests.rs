use super::*;
use crate::cf_html::build_clipboard_html;
use image::{ImageDecoder, ImageEncoder, Rgb, RgbImage};
use std::io::Cursor;

#[test]
fn only_single_image_fragment_can_supply_a_url() {
    let raw = build_clipboard_html(
        r#"<a href="https://page.example/"><IMG alt='图片' SRC="https://img.example/x?size=3&amp;q=4#x" /></a>"#,
        Some("https://page.example/"),
    );
    assert_eq!(
        image_url(&raw).unwrap().as_str(),
        "https://img.example/x?size=3&q=4"
    );
    assert!(image_url("<img src=http://img.example/path>").is_some());
    for html in [
        "<img src='https://a.example/'><img>",
        "<img><img src='https://a.example/'>",
        "<img src='https://a.example/'><img src='https://a.example/'>",
        "<!-- <img src='https://a.example/'> -->",
        "<script><img src='https://a.example/'></script>",
        "caption <img src='https://a.example/'>",
        "<img srcset='https://a.example/'>",
        "<img src='/rel.jpg'>",
        "<img src='data:image/png;base64,a'>",
        "<img src='file:///d:/a'>",
        "<img src='https://user:pass@a.example/'>",
        "<img src='https://site.example:8080/'>",
        "<img src='http://localhost/'>",
        "<img src='http://printer.local/'>",
        "<img src='http://127.1/'>",
        "<img src='http://[::1]/'>",
    ] {
        assert!(image_url(html).is_none(), "{html}");
    }
}

#[test]
fn rejects_nonpublic_dns_results() {
    for addr in [
        "0.0.0.0",
        "10.0.0.1",
        "100.64.1.1",
        "127.0.0.1",
        "169.254.169.254",
        "172.16.0.1",
        "192.168.0.1",
        "192.0.2.1",
        "198.19.0.2",
        "203.0.113.1",
        "224.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "::ffff:127.0.0.1",
        "fc00::1",
        "fe80::1",
        "2001:db8::1",
        "2002:7f00:1::",
        "64:ff9b::7f00:1",
    ] {
        assert!(!public(addr.parse().unwrap()), "{addr}");
    }
    for addr in ["1.1.1.1", "2606:4700:4700::1111"] {
        assert!(public(addr.parse().unwrap()));
    }
}

fn fixture(dir: &Path, image: &RgbImage) -> ClipRecord {
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).unwrap();
    super::super::save_png(dir, png.into_inner(), "msedge.exe").unwrap()
}

#[test]
fn preserves_original_bytes_profile_hashes_and_file_type() {
    let image = RgbImage::from_pixel(10, 8, Rgb([240, 130, 3]));
    let icc = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    for extension in ["jpg", "webp", "png"] {
        let dir = tempfile::tempdir().unwrap();
        let mut item = fixture(dir.path(), &image);
        let fallback = item.image_path.clone().unwrap();
        let mut bytes = Vec::new();
        match extension {
            "jpg" => {
                let mut encoder = image::codecs::jpeg::JpegEncoder::new(&mut bytes);
                encoder.set_icc_profile(icc.clone()).unwrap();
                encoder.encode_image(&image).unwrap();
            }
            "webp" => {
                let mut encoder = image::codecs::webp::WebPEncoder::new_lossless(&mut bytes);
                encoder.set_icc_profile(icc.clone()).unwrap();
                encoder
                    .write_image(&image, 10, 8, image::ExtendedColorType::Rgb8)
                    .unwrap();
            }
            _ => {
                let mut encoder = image::codecs::png::PngEncoder::new(&mut bytes);
                encoder.set_icc_profile(icc.clone()).unwrap();
                encoder
                    .write_image(&image, 10, 8, image::ExtendedColorType::Rgb8)
                    .unwrap();
            }
        }
        Original::verify(&item, bytes.clone())
            .unwrap()
            .publish(&mut item)
            .unwrap();
        assert!(!Path::new(&fallback).exists());
        let path = Path::new(item.image_path.as_deref().unwrap());
        assert_eq!(path.extension().unwrap(), extension);
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        assert_eq!(item.content_hash, crate::model::sha256_hex(&bytes));
        assert_eq!(
            item.perceptual_hash,
            crate::model::perceptual_hash_png(&bytes).unwrap()
        );
        assert_eq!(item.source_process_name, "msedge.exe");
        let mut decoder =
            crate::clipboard_payload::static_decoder(&bytes, image::guess_format(&bytes).unwrap())
                .unwrap();
        assert_eq!(decoder.icc_profile().unwrap().unwrap(), icc);
    }
}

#[test]
fn invalid_response_or_cancel_keeps_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let item = fixture(dir.path(), &RgbImage::new(4, 3));
    let fallback = item.image_path.clone().unwrap();
    let original = std::fs::read(&fallback).unwrap();
    for response in [b"login".to_vec(), vec![0xff, 0xd8, 0xff], original.clone()] {
        assert!(Original::verify(&item, response).is_none());
    }
    for other in [
        RgbImage::new(3, 4),
        RgbImage::from_pixel(4, 3, Rgb([255, 0, 0])),
    ] {
        let mut png = Cursor::new(Vec::new());
        other.write_to(&mut png, ImageFormat::Png).unwrap();
        assert!(Original::verify(&item, png.into_inner()).is_none());
    }
    let mut downloader = Downloader::default();
    let saved = downloader.prefer_original(item, Url::parse("https://img.example/").ok(), || false);
    assert!(downloader.0.is_none());
    assert_eq!(std::fs::read(saved.image_path.unwrap()).unwrap(), original);
}

#[test]
#[ignore = "optional public WebKit sample, requires internet access"]
fn webkit_display_p3_original() {
    let url =
        image_url(r#"<img src="https://webkit.org/blog-files/color-gamut/YellowFlower-P3.jpg"/>"#)
            .unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let bytes = runtime
        .block_on(async {
            tokio::time::timeout(TIMEOUT, download(url.clone()))
                .await
                .unwrap()
        })
        .unwrap();
    let mut decoder = image::codecs::jpeg::JpegDecoder::new(Cursor::new(&bytes)).unwrap();
    assert!(decoder.icc_profile().unwrap().is_some());
    let dir = tempfile::tempdir().unwrap();
    let original = DynamicImage::from_decoder(decoder).unwrap().into_rgb8();
    let item = fixture(dir.path(), &original);
    let item = Downloader::default().prefer_original(item, Some(url), || true);
    let path = Path::new(item.image_path.as_deref().unwrap());
    assert_eq!(path.extension().unwrap(), "jpg");
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}

#[tokio::test]
async fn new_copy_cancels_an_in_flight_request_without_waiting_for_network_timeout() {
    let current = Cell::new(true);
    let request = async {
        current.set(false);
        std::future::pending::<Option<()>>().await
    };
    let result = tokio::time::timeout(
        Duration::from_secs(1),
        while_current(request, || current.get()),
    )
    .await
    .expect("a new copy should interrupt a stalled request");
    assert!(result.is_none());
    assert!(!current.get());
}

#[test]
fn only_explicit_loopback_tunnels_without_credentials_are_eligible() {
    assert!(local_https_proxy("http://127.0.0.1:8080").is_some());
    assert!(local_https_proxy("http://[::1]:8080").is_some());
    assert!(local_https_proxy("http://example.org:8080").is_none());
    assert!(local_https_proxy("http://user:pw@127.0.0.1:8080").is_none());
    assert!(local_https_proxy("socks5://127.0.0.1:1080").is_none());
}

#[tokio::test]
async fn pinned_request_sends_no_credentials_and_does_not_follow_redirects() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    for (headers, expected) in [
        ("200 OK\r\nContent-Length: 3", Some(b"abc".to_vec())),
        ("302 Found\r\nLocation: /elsewhere", None),
        ("403 Forbidden", None),
        ("200 OK\r\nContent-Length: 33554433", None),
    ] {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = server.local_addr().unwrap();
        let url = Url::parse(&format!("http://image.example:{}/x?y=1", address.port())).unwrap();
        let fixture = tokio::spawn(async move {
            let (mut stream, _) = server.accept().await.unwrap();
            let mut received = Vec::new();
            while !received.ends_with(b"\r\n\r\n") {
                received.push(stream.read_u8().await.unwrap());
                assert!(received.len() < 4096);
            }
            let headers = format!("HTTP/1.1 {headers}\r\nConnection: close\r\n\r\nabc");
            stream.write_all(headers.as_bytes()).await.unwrap();
            String::from_utf8(received).unwrap().to_ascii_lowercase()
        });
        assert_eq!(request(url, &[address], None).await, expected);
        let sent = tokio::time::timeout(TIMEOUT, fixture)
            .await
            .unwrap()
            .unwrap();
        assert!(sent.starts_with("get /x?y=1 http/1.1"));
        assert!(
            !sent.contains("referer:")
                && !sent.contains("cookie:")
                && !sent.contains("authorization:")
        );
    }
}
