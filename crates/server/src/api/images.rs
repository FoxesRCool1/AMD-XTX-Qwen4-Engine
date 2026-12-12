//! Image parts of a chat request (TODO V7): from `image_url` to preprocessed pixels, and their cells in
//! the prompt.
//!
//! Accepted: `{"type": "image_url", "image_url": {"url": U}}` (or `"image_url": U`) with `U` a
//! `data:<mime>;base64,<data>` URI or bare base64; PNG, JPEG, WebP, GIF (first frame) and BMP. Nothing
//! is fetched: an `http(s)://` or `file://` URL is refused. The chat template renders an image part as
//! `<|vision_start|><|image_pad|><|vision_end|>`; after tokenization each pad becomes the image's
//! `nx · ny` cells (`research/01` §13.3).

use super::*;
use crate::worker::ImageInput;
use image::ImageDecoder;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::LazyLock;
use vision::{IMAGE_PAD, prep};

/// 192 MiB of normalized RGB32 pixels at 32 x 32 per embedding.
const MAX_IMAGE_CELLS: u32 = 16384;

/// What the API side needs of the vision tower: its geometry and the token limits per image.
pub struct VisionApi {
    pub cfg: vision::Config,
    pub min_tokens: u32,
    pub max_tokens: u32,
    /// Fit oversize grids within the configured maximum before checking tower capacity.
    pub strict_max: bool,
    /// The largest image the tower is built for, in embeddings. Above `max_tokens`: an image below
    /// `min_tokens` is scaled up with both sides rounded up to whole cells, which can pass `max_tokens`
    /// (1000 × 620 at 1024 / 1024 gives 41 × 26 = 1066; a long strip far more), as in llama.cpp.
    pub cap: u32,
}

/// Largest decoded image taken, in pixels (a 16 K × 6 K scan; the tower sees at most 4 M of them).
const MAX_PIXELS: u64 = 100_000_000;

fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// Process-local identity of the pixels the tower will see.
fn content_id(px: &prep::Pixels) -> u64 {
    static KEYS: LazyLock<RandomState> = LazyLock::new(RandomState::new);
    let mut h = KEYS.build_hasher();
    h.write_usize(px.w);
    h.write_usize(px.h);
    for v in &px.data {
        h.write_u32(v.to_bits());
    }
    h.finish()
}

fn load(v: &VisionApi, part: &Value, remaining: u32) -> Result<(prep::Pixels, u64), ApiError> {
    let url = part
        .get("image_url")
        .and_then(|u| u.as_str().or_else(|| u.get("url").and_then(Value::as_str)))
        .ok_or_else(|| ApiError::bad("an image_url part needs \"image_url\": {\"url\": ...}"))?;
    if ["http://", "https://", "file://"]
        .iter()
        .any(|p| url.starts_with(p))
    {
        return Err(ApiError::bad(
            "image URLs are not fetched: send the image as a data: URI (base64)",
        ));
    }
    let data = match url.strip_prefix("data:") {
        Some(rest) => rest
            .split_once(";base64,")
            .map(|(_, d)| d)
            .ok_or_else(|| ApiError::bad("a data: URI must be base64 encoded"))?,
        None => url,
    };
    let bytes = base64(data).ok_or_else(|| ApiError::bad("the image is not valid base64"))?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|e| ApiError::bad(format!("cannot read the image: {e}")))?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 4);
    reader.limits(limits);
    let decoder = reader
        .into_decoder()
        .map_err(|e| ApiError::bad(format!("cannot decode the image: {e}")))?;
    let (w, h) = decoder.dimensions();
    if w == 0
        || h == 0
        || w as u64 * h as u64 > MAX_PIXELS
        || decoder.total_bytes() > MAX_PIXELS * 4
    {
        return Err(ApiError::bad(format!(
            "an image of {w} x {h} pixels is not accepted"
        )));
    }
    // Bound the resize and the accumulated inputs before decoding or allocating pixels.
    let align = v.cfg.align() as u32;
    let (wo, ho) = if v.strict_max {
        prep::capped_target_size(w, h, align, v.min_tokens, v.max_tokens).ok_or_else(|| {
            ApiError::bad(format!(
                "the aspect ratio of {w} x {h} cannot fit the strict limit of {} image tokens",
                v.max_tokens
            ))
        })?
    } else {
        prep::target_size(w, h, align, v.min_tokens, v.max_tokens)
    };
    let (nx, ny) = (wo / align, ho / align);
    let cells = u64::from(nx) * u64::from(ny);
    if cells > u64::from(v.cap) {
        return Err(ApiError::bad(format!(
            "the image ({w} x {h}) becomes {} x {} = {} embeddings, more than the {} this server takes per image",
            nx, ny, cells, v.cap
        )));
    }
    if cells > u64::from(remaining) {
        return Err(ApiError::bad(format!(
            "images exceed {MAX_IMAGE_CELLS} embeddings per request"
        )));
    }
    let rgb = image::DynamicImage::from_decoder(decoder)
        .map_err(|e| ApiError::bad(format!("cannot decode the image: {e}")))?
        .into_rgb8();
    let px = prep::preprocess_to(&v.cfg, rgb.as_raw(), w, h, wo, ho);
    let id = content_id(&px);
    Ok((px, id))
}

/// Checks the content parts of `msgs` and returns the images in the order the template renders them
/// (message by message, part by part). Without `vision` an image part is refused.
pub(super) fn collect(
    vision: Option<&VisionApi>,
    msgs: &[Value],
) -> Result<Vec<(prep::Pixels, u64)>, ApiError> {
    let mut images = Vec::new();
    let mut remaining = MAX_IMAGE_CELLS;
    for m in msgs {
        for p in m
            .get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            match (p.get("type").and_then(Value::as_str), vision) {
                (Some("text"), _) => {}
                (Some("image_url"), Some(v)) => {
                    let image = load(v, p, remaining)?;
                    remaining -= image.0.grid.tokens();
                    images.push(image);
                }
                (Some("image_url"), None) => {
                    return Err(ApiError::bad(
                        "image input is not supported: the server runs without --mmproj (got a part of type \"image_url\")",
                    ));
                }
                _ => {
                    return Err(ApiError::bad(format!(
                        "only text and image_url content is supported (got a part of type {})",
                        p.get("type").unwrap_or(&Value::Null)
                    )));
                }
            }
        }
    }
    Ok(images)
}

/// The token's text. A request may hold it as text — a file about this very format, read by a tool —
/// and then it is a plain token, as in llama.cpp (mtmd splits the prompt at its own media marker and
/// tokenizes the text between with special tokens). Before 2026-12-09 such a request was refused,
/// which ended G2's second session at the first source file that names the token.
const PAD: &str = "<|image_pad|>";

/// Tells the template's pads (one per image part) from pads typed as text: the request's strings are
/// rendered with a stand-in for the token's text, so every `<|image_pad|>` of the rendered prompt is
/// the template's; [`Shield::lift`] then puts the text back and says which pad is which.
pub(super) struct Shield {
    /// A text that no string of the request holds.
    stand_in: String,
}

fn any_string(v: &Value, f: &mut impl FnMut(&str) -> bool) -> bool {
    match v {
        Value::String(s) => f(s),
        Value::Array(a) => a.iter().any(|x| any_string(x, f)),
        Value::Object(o) => o.iter().any(|(k, x)| f(k) || any_string(x, f)),
        _ => false,
    }
}

impl Shield {
    /// `None` when no string of the messages and tools holds the token's text (nearly every request:
    /// nothing is copied then).
    pub(super) fn of(msgs: &[Value], tools: Option<&Value>) -> Option<Shield> {
        let all = || msgs.iter().chain(tools);
        if !all().any(|v| any_string(v, &mut |s| s.contains(PAD))) {
            return None;
        }
        let stand_in = (0..)
            .map(|n| format!("<|text_image_pad_{n}|>"))
            .find(|c| !all().any(|v| any_string(v, &mut |s| s.contains(c.as_str()))))
            .unwrap();
        Some(Shield { stand_in })
    }

    pub(super) fn text(&self, s: &str) -> String {
        s.replace(PAD, &self.stand_in)
    }

    /// `v` with the stand-in in every string and key.
    pub(super) fn value(&self, v: &Value) -> Value {
        match v {
            Value::String(s) => Value::String(self.text(s)),
            Value::Array(a) => Value::Array(a.iter().map(|x| self.value(x)).collect()),
            Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, x)| (self.text(k), self.value(x)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    /// Puts the token's text back into the rendered `prompt`; per pad of the prompt, in order: is
    /// it the template's (an image part)? Without a shield every pad is.
    pub(super) fn lift(shield: Option<&Shield>, prompt: &mut String) -> Vec<bool> {
        let Some(sh) = shield else {
            return vec![true; prompt.matches(PAD).count()];
        };
        let mut at: Vec<(usize, bool)> =
            prompt.match_indices(PAD).map(|(i, _)| (i, true)).collect();
        at.extend(prompt.match_indices(&sh.stand_in).map(|(i, _)| (i, false)));
        at.sort_unstable();
        *prompt = prompt.replace(&sh.stand_in, PAD);
        at.into_iter().map(|(_, template)| template).collect()
    }
}

/// Replaces the pads of `ids` that the template wrote (`template[k]` for the k-th pad) by the cells
/// of the images, in order; a pad typed as text stays one token.
pub(super) fn expand(
    ids: Vec<u32>,
    images: Vec<(prep::Pixels, u64)>,
    template: &[bool],
) -> Result<(Vec<u32>, Vec<ImageInput>), ApiError> {
    let pads = ids.iter().filter(|&&t| t == IMAGE_PAD).count();
    let slots = template.iter().filter(|&&t| t).count();
    if pads != template.len() || slots != images.len() {
        return Err(ApiError::bad(format!(
            "the prompt holds {pads} <|image_pad|> tokens ({} in its text, {slots} of them for image parts) for {} images",
            template.len(),
            images.len()
        )));
    }
    let extra: usize = images
        .iter()
        .map(|(px, _)| px.grid.tokens() as usize - 1)
        .sum();
    let mut out = Vec::with_capacity(ids.len() + extra);
    let mut inputs = Vec::with_capacity(images.len());
    let mut images = images.into_iter();
    let mut template = template.iter();
    for t in ids {
        if t == IMAGE_PAD && *template.next().unwrap() {
            let (px, id) = images.next().unwrap();
            let n = px.grid.tokens() as usize;
            inputs.push(ImageInput {
                at: out.len(),
                id,
                px,
            });
            out.resize(out.len() + n, IMAGE_PAD);
        } else {
            out.push(t);
        }
    }
    Ok((out, inputs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decodes() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("aGVs\nbG8").unwrap(), b"hello");
        assert_eq!(base64("-_8=").unwrap(), [0xfb, 0xff]);
        assert!(base64("a*b").is_none());
    }

    #[test]
    fn shield_tells_text_pads_from_the_templates() {
        let plain = [serde_json::json!({"role": "user", "content": "hi"})];
        assert!(Shield::of(&plain, None).is_none());
        let mut p = format!("a{PAD}b{PAD}");
        assert_eq!(Shield::lift(None, &mut p), [true, true]);
        // the first stand-in is taken by the request itself
        let msgs = [
            serde_json::json!({"role": "tool", "content": [{"type": "text",
            "text": format!("x {PAD} <|text_image_pad_0|> {PAD}")}], format!("k{PAD}"): 1}),
        ];
        let sh = Shield::of(&msgs, None).unwrap();
        assert_eq!(sh.stand_in, "<|text_image_pad_1|>");
        let v = sh.value(&msgs[0]);
        assert!(!v.to_string().contains(PAD));
        // as a template would write it: an image part, the text, another image part
        let text = v["content"][0]["text"].as_str().unwrap();
        let mut p = format!("<|vision_start|>{PAD}<|vision_end|>{text}{PAD}!");
        assert_eq!(Shield::lift(Some(&sh), &mut p), [true, false, false, true]);
        assert_eq!(
            p,
            format!("<|vision_start|>{PAD}<|vision_end|>x {PAD} <|text_image_pad_0|> {PAD}{PAD}!")
        );
        let tools = serde_json::json!([{"function": {"description": PAD}}]);
        assert!(Shield::of(&plain, Some(&tools)).is_some());
    }
}
