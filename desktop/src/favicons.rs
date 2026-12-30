//! Safe website favicon discovery, SSRF-checked fetching, and PNG/JPEG/ICO decoding.

use std::{net::IpAddr, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use eframe::egui;
use serde_json::{Value, json};
use url::{Host, Url};

use crate::browser::BrowserClient;

const MAX_FAVICON_BYTES: usize = 256 * 1024;
const FAVICON_OUT_SIZE: u32 = 32;

/// Extracts candidate favicon URLs from the active document, preferring PNG/ICO
/// icons and falling back to `<origin>/favicon.ico`.
const FAVICON_DISCOVERY_JS: &str = r#"(() => {
  const links = Array.from(document.querySelectorAll('link[rel*="icon" i]'));
  const scored = [];
  for (const link of links) {
    const raw = link.getAttribute('href');
    if (!raw) continue;
    let resolved;
    try { resolved = new URL(raw, location.href).href; } catch (_) { continue; }
    if (!/^(https?:|data:image\/)/i.test(resolved)) continue;
    const rel = (link.getAttribute('rel') || '').toLowerCase();
    const type = (link.getAttribute('type') || '').toLowerCase();
    const sizes = (link.getAttribute('sizes') || '').toLowerCase();
    let score = 10;
    if (rel.includes('apple-touch-icon')) score -= 2;
    if (type.includes('png') || /\.png(\?|$)/i.test(resolved)) score += 30;
    else if (type.includes('icon') || /\.ico(\?|$)/i.test(resolved)) score += 20;
    else if (type.includes('jpeg') || /\.jpe?g(\?|$)/i.test(resolved)) score += 15;
    else if (type.includes('svg') || /\.svg(\?|$)/i.test(resolved)) score += 5;
    const m = sizes.match(/(\d+)x(\d+)/);
    if (m) {
      const sz = parseInt(m[1], 10);
      if (sz >= 32 && sz <= 192) score += 12;
      else if (sz >= 16) score += 6;
    }
    scored.push([score, resolved]);
  }
  scored.sort((a, b) => b[0] - a[0]);
  const out = [];
  const seen = new Set();
  for (const [, url] of scored) {
    if (!seen.has(url)) {
      seen.add(url);
      out.push(url);
      if (out.length >= 5) break;
    }
  }
  if (location.origin && /^https?:/i.test(location.origin)) {
    const fallback = location.origin + '/favicon.ico';
    if (!seen.has(fallback)) out.push(fallback);
  }
  return JSON.stringify(out);
})()"#;

fn is_private_or_local_host(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(domain) => {
            let d = domain.to_ascii_lowercase();
            d == "localhost"
                || d.ends_with(".localhost")
                || d.ends_with(".local")
                || d.ends_with(".internal")
        }
        Host::Ipv4(ip) => {
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_unspecified()
                || ip.is_multicast()
        }
        Host::Ipv6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || (ip.segments()[0] & 0xfe00) == 0xfc00
                || (ip.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// Ensures a public website cannot trick Crow into probing loopback or LAN IPs
/// via a forged `<link rel="icon" href="http://127.0.0.1:...">`.
pub fn is_safe_favicon_url(page_url: &str, icon_url: &str) -> bool {
    if icon_url.starts_with("data:image/") {
        return icon_url.len() <= MAX_FAVICON_BYTES * 2;
    }
    let Ok(icon) = Url::parse(icon_url) else {
        return false;
    };
    if !matches!(icon.scheme(), "http" | "https") {
        return false;
    }
    let Some(icon_host) = icon.host() else {
        return false;
    };
    let icon_is_local = is_private_or_local_host(&icon_host);
    if !icon_is_local {
        return true;
    }
    // Allow local favicons only when the page itself is on the exact same host.
    let Ok(page) = Url::parse(page_url) else {
        return false;
    };
    page.host() == Some(icon_host)
}

/// Decodes a `data:image/...;base64,...` URI into an `egui::ColorImage`.
pub fn decode_data_image_uri(uri: &str) -> Option<egui::ColorImage> {
    let rest = uri.strip_prefix("data:image/")?;
    let (meta, payload) = rest.split_once(',')?;
    if !meta.to_ascii_lowercase().contains(";base64") {
        return None;
    }
    if payload.len() > MAX_FAVICON_BYTES * 2 {
        return None;
    }
    let bytes = BASE64.decode(payload.trim()).ok()?;
    if bytes.len() > MAX_FAVICON_BYTES {
        return None;
    }
    decode_favicon_bytes(&bytes)
}

/// Safely decodes PNG, JPEG, or ICO bytes and resizes to a crisp 32x32 RGBA icon.
pub fn decode_favicon_bytes(bytes: &[u8]) -> Option<egui::ColorImage> {
    if bytes.is_empty() || bytes.len() > MAX_FAVICON_BYTES {
        return None;
    }
    let rgba = if bytes.len() >= 6 && bytes[0] == 0 && bytes[1] == 0 && bytes[2] == 1 && bytes[3] == 0
    {
        decode_ico_to_rgba(bytes)?
    } else {
        image::load_from_memory(bytes).ok()?.to_rgba8()
    };
    if rgba.width() == 0 || rgba.height() == 0 || rgba.width() > 2048 || rgba.height() > 2048 {
        return None;
    }
    let resized = image::imageops::resize(
        &rgba,
        FAVICON_OUT_SIZE,
        FAVICON_OUT_SIZE,
        image::imageops::FilterType::Lanczos3,
    );
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [FAVICON_OUT_SIZE as usize, FAVICON_OUT_SIZE as usize],
        resized.as_raw(),
    ))
}

/// Bounds-checked ICO decoder supporting both PNG-in-ICO and 32-bit/24-bit BMP DIBs.
fn decode_ico_to_rgba(bytes: &[u8]) -> Option<image::RgbaImage> {
    if bytes.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    if count == 0 || count > 64 {
        return None;
    }
    let table_end = 6usize.checked_add(count.checked_mul(16)?)?;
    if bytes.len() < table_end {
        return None;
    }

    // Collect valid entries and prefer sizes >= 32px (or the largest available).
    let mut entries: Vec<(u32, usize, usize)> = Vec::new();
    for i in 0..count {
        let base = 6 + i * 16;
        let w = if bytes[base] == 0 {
            256_u32
        } else {
            bytes[base] as u32
        };
        let size = u32::from_le_bytes([
            bytes[base + 8],
            bytes[base + 9],
            bytes[base + 10],
            bytes[base + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            bytes[base + 12],
            bytes[base + 13],
            bytes[base + 14],
            bytes[base + 15],
        ]) as usize;
        let end = offset.checked_add(size)?;
        if size > 0 && end <= bytes.len() {
            entries.push((w, offset, end));
        }
    }
    entries.sort_by_key(|(w, _, _)| {
        let ideal = (*w as i32 - 48).abs();
        (if *w >= 32 { 0 } else { 1 }, ideal, std::cmp::Reverse(*w))
    });

    for (_, start, end) in entries {
        let slice = &bytes[start..end];
        if slice.len() >= 8 && &slice[..8] == b"\x89PNG\r\n\x1a\n" {
            if let Ok(img) = image::load_from_memory_with_format(slice, image::ImageFormat::Png) {
                return Some(img.to_rgba8());
            }
            continue;
        }
        if let Some(img) = decode_ico_dib(slice) {
            return Some(img);
        }
    }
    None
}

fn decode_ico_dib(slice: &[u8]) -> Option<image::RgbaImage> {
    if slice.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes(slice[0..4].try_into().ok()?) as usize;
    if header_size < 40 || header_size > slice.len() {
        return None;
    }
    let width = i32::from_le_bytes(slice[4..8].try_into().ok()?);
    let raw_height = i32::from_le_bytes(slice[8..12].try_into().ok()?);
    let bpp = u16::from_le_bytes(slice[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(slice[16..20].try_into().ok()?);
    if compression != 0 || width <= 0 || width > 256 || raw_height == 0 {
        return None;
    }
    // ICO DIB height includes both XOR + AND masks, so actual height is half.
    let height = (raw_height.abs() / 2) as u32;
    let width = width as u32;
    if height == 0 || height > 256 {
        return None;
    }
    let top_down = raw_height < 0;
    let pixel_data = &slice[header_size..];

    match bpp {
        32 => {
            let row_bytes = (width as usize).checked_mul(4)?;
            let needed = row_bytes.checked_mul(height as usize)?;
            if pixel_data.len() < needed {
                return None;
            }
            let mut out = image::RgbaImage::new(width, height);
            for y in 0..height {
                let src_y = if top_down { y } else { height - 1 - y } as usize;
                let row = &pixel_data[src_y * row_bytes..(src_y + 1) * row_bytes];
                for x in 0..width {
                    let i = x as usize * 4;
                    out.put_pixel(x, y, image::Rgba([row[i + 2], row[i + 1], row[i], row[i + 3]]));
                }
            }
            Some(out)
        }
        24 => {
            let row_stride = ((width as usize * 3) + 3) & !3;
            let xor_size = row_stride.checked_mul(height as usize)?;
            if pixel_data.len() < xor_size {
                return None;
            }
            let mask_stride = ((width as usize).div_ceil(8) + 3) & !3;
            let mask_data = pixel_data.get(xor_size..);
            let mut out = image::RgbaImage::new(width, height);
            for y in 0..height {
                let src_y = if top_down { y } else { height - 1 - y } as usize;
                let row = &pixel_data[src_y * row_stride..src_y * row_stride + width as usize * 3];
                for x in 0..width {
                    let i = x as usize * 3;
                    let mut alpha = 255_u8;
                    if let Some(mask) = mask_data {
                        let byte_idx = src_y * mask_stride + (x as usize / 8);
                        if let Some(&mask_byte) = mask.get(byte_idx)
                            && (mask_byte & (0x80 >> (x % 8))) != 0
                        {
                            alpha = 0;
                        }
                    }
                    out.put_pixel(x, y, image::Rgba([row[i + 2], row[i + 1], row[i], alpha]));
                }
            }
            Some(out)
        }
        _ => None,
    }
}

/// Fetches a favicon for the active page via CDP link discovery + safe direct HTTP fetch,
/// falling back to sandboxed in-page `<canvas>` rasterization for SVG/WebP icons.
pub async fn fetch_favicon_for_page(
    client: &BrowserClient,
    http: &reqwest::Client,
    page_url: &str,
) -> Option<egui::ColorImage> {
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(result) = client
        .request(
            "Runtime.evaluate",
            json!({
                "expression": FAVICON_DISCOVERY_JS,
                "returnByValue": true
            }),
        )
        .await
        && let Some(raw) = result.pointer("/result/value").and_then(Value::as_str)
        && let Ok(parsed) = serde_json::from_str::<Vec<String>>(raw)
    {
        candidates = parsed;
    }
    if candidates.is_empty()
        && let Ok(parsed) = Url::parse(page_url)
        && matches!(parsed.scheme(), "http" | "https")
    {
        let origin = parsed.origin().ascii_serialization();
        if origin != "null" {
            candidates.push(format!("{origin}/favicon.ico"));
        }
    }

    let mut svg_or_webp_fallback: Option<String> = None;
    for icon_url in candidates {
        if !is_safe_favicon_url(page_url, &icon_url) {
            continue;
        }
        if icon_url.starts_with("data:image/") {
            if let Some(img) = decode_data_image_uri(&icon_url) {
                return Some(img);
            }
            continue;
        }
        if svg_or_webp_fallback.is_none()
            && (icon_url.to_ascii_lowercase().contains(".svg")
                || icon_url.to_ascii_lowercase().contains(".webp"))
        {
            svg_or_webp_fallback = Some(icon_url.clone());
        }
        if let Some(bytes) = fetch_icon_bytes_safe(http, &icon_url).await {
            if let Some(img) = decode_favicon_bytes(&bytes) {
                return Some(img);
            }
            if svg_or_webp_fallback.is_none() {
                svg_or_webp_fallback = Some(icon_url);
            }
        }
    }

    if let Some(icon_url) = svg_or_webp_fallback {
        return rasterize_favicon_in_page(client, &icon_url).await;
    }
    None
}

async fn fetch_icon_bytes_safe(http: &reqwest::Client, url: &str) -> Option<Vec<u8>> {
    let parsed = Url::parse(url).ok()?;
    if let Some(host_str) = parsed.host_str()
        && let Ok(ip) = host_str.parse::<IpAddr>()
        && (ip.is_loopback() || ip.is_unspecified())
        && !url.starts_with("http://127.0.0.1")
        && !url.starts_with("http://[::1]")
    {
        return None;
    }
    let resp = http
        .get(url)
        .timeout(Duration::from_secs(4))
        .header(reqwest::header::USER_AGENT, "Crow-Browser")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if let Some(len) = resp.content_length()
        && len as usize > MAX_FAVICON_BYTES
    {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() || bytes.len() > MAX_FAVICON_BYTES {
        return None;
    }
    Some(bytes.to_vec())
}

async fn rasterize_favicon_in_page(
    client: &BrowserClient,
    icon_url: &str,
) -> Option<egui::ColorImage> {
    let url_json = serde_json::to_string(icon_url).ok()?;
    let expression = format!(
        r#"new Promise((resolve) => {{
            const img = new Image();
            img.crossOrigin = "anonymous";
            const timer = setTimeout(() => resolve(""), 3000);
            img.onload = () => {{
                clearTimeout(timer);
                try {{
                    const c = document.createElement("canvas");
                    c.width = 32; c.height = 32;
                    const ctx = c.getContext("2d");
                    ctx.drawImage(img, 0, 0, 32, 32);
                    resolve(c.toDataURL("image/png"));
                }} catch (_) {{ resolve(""); }}
            }};
            img.onerror = () => {{ clearTimeout(timer); resolve(""); }};
            img.src = {url_json};
        }})"#
    );
    let result = client
        .request(
            "Runtime.evaluate",
            json!({
                "expression": expression,
                "returnByValue": true,
                "awaitPromise": true
            }),
        )
        .await
        .ok()?;
    let data_uri = result.pointer("/result/value").and_then(Value::as_str)?;
    decode_data_image_uri(data_uri)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssrf_guard_blocks_private_icon_targets_from_public_pages() {
        assert!(is_safe_favicon_url(
            "https://music.youtube.com/playlist",
            "https://music.youtube.com/img/favicon_144.png"
        ));
        assert!(is_safe_favicon_url(
            "https://music.youtube.com/",
            "https://s.ytimg.com/yts/img/favicon_32.png"
        ));
        assert!(!is_safe_favicon_url(
            "https://evil.example/",
            "http://127.0.0.1:8080/favicon.ico"
        ));
        assert!(!is_safe_favicon_url(
            "https://evil.example/",
            "http://192.168.1.1/admin.png"
        ));
        assert!(!is_safe_favicon_url(
            "https://evil.example/",
            "http://localhost:3000/favicon.ico"
        ));
        assert!(is_safe_favicon_url(
            "http://127.0.0.1:3000/app",
            "http://127.0.0.1:3000/favicon.ico"
        ));
    }

    #[test]
    fn decodes_32bit_bmp_ico_and_rejects_corrupt_data() {
        // Minimal valid 2x2 32-bit BGRA ICO.
        let mut ico = Vec::new();
        // ICONDIR: reserved=0, type=1, count=1
        ico.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
        let dib_size: u32 = 40 + 2 * 2 * 4;
        // ICONDIRENTRY: w=2, h=2, colors=0, res=0, planes=1, bpp=32, size, offset=22
        ico.extend_from_slice(&[2, 2, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&dib_size.to_le_bytes());
        ico.extend_from_slice(&22u32.to_le_bytes());
        // BITMAPINFOHEADER (40 bytes): width=2, height=4 (2*2), planes=1, bpp=32
        ico.extend_from_slice(&40u32.to_le_bytes());
        ico.extend_from_slice(&2i32.to_le_bytes());
        ico.extend_from_slice(&4i32.to_le_bytes());
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&[0u8; 24]);
        // 4 pixels of solid red (BGRA: 0, 0, 255, 255)
        for _ in 0..4 {
            ico.extend_from_slice(&[0, 0, 255, 255]);
        }

        let decoded = decode_favicon_bytes(&ico).expect("valid ICO should decode");
        assert_eq!(decoded.size, [32, 32]);
        assert_eq!(decoded.pixels[0].r(), 255);
        assert_eq!(decoded.pixels[0].a(), 255);

        assert!(decode_favicon_bytes(&[0, 0, 1, 0, 5, 0]).is_none());
        assert!(decode_favicon_bytes(b"not an image").is_none());
    }
}
