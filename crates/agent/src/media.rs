use super::*;
use base64::prelude::*;
use session::State;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use workspace::Objects;

pub(crate) const DOCUMENT_PREVIEW: usize = 2048;
pub(crate) const ATTACHMENT_BYTES: usize = 8 << 20;

/// The text of a document. The parser runs beside the terminal, which stays usable and can stop it.
async fn document(file: &Path, kind: &str) -> Result<String> {
    use tokio::io::AsyncReadExt;
    let mut child = tokio::process::Command::new("/usr/bin/timeout")
        .env_clear()
        .env("PATH", "/usr/bin")
        .args([
            "15",
            "/usr/bin/prlimit",
            "--as=268435456",
            "--cpu=8",
            "--",
            "/usr/bin/bwrap",
            "--unshare-all",
            "--unshare-user",
            "--disable-userns",
            "--die-with-parent",
        ])
        .args(check::SYSTEM)
        .args(["--dev", "/dev", "--ro-bind"])
        .arg(file)
        .args([
            "/input",
            "--",
            "/usr/bin/python3",
            "-I",
            "-c",
            include_str!("document.py"),
            kind,
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .context("missing document sandbox")?;
    let mut guard = check::Guard(child.id().map(|n| n as i32));
    let mut text = Vec::new();
    let pipe = child.stdout.take().context("missing output")?;
    // A small file can unfold into any amount of text. Reading ends at the limit, the guard ends the parser.
    pipe.take((8 << 20) + 1).read_to_end(&mut text).await?;
    let complete = text.len() <= 8 << 20 && {
        let status = child.wait().await?;
        guard.0 = None;
        status.success()
    };
    ensure!(
        complete,
        "invalid or oversized document, or missing sandbox/parser (bwrap, python3, poppler)"
    );
    Ok(String::from_utf8(text)?)
}
pub async fn attach(db: &mut Store, s: &mut State, path: &Path) -> Result<Value> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)?;
    ensure!(file.metadata()?.is_file(), "regular file required");
    let mut bytes = Vec::new();
    file.take(ATTACHMENT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    attach_bytes(db, s, path, bytes).await
}
pub async fn snapshot(db: &mut Store, s: &mut State, name: &str) -> Result<Value> {
    let id = s.tree.get(name).context("not in project snapshot")?;
    let bytes = db.obj.get(id)?;
    attach_bytes(db, s, Path::new(name), bytes).await
}
async fn attach_bytes(db: &mut Store, s: &mut State, path: &Path, bytes: Vec<u8>) -> Result<Value> {
    ensure!(bytes.len() <= ATTACHMENT_BYTES, "attachment >8 MiB");
    let id = hash(&bytes);
    if let Some(d) = s.attachments.iter().find(|d| d["id"] == id) {
        return Ok(d.clone());
    }
    ensure!(s.attachments.len() < 12, "attachment limit");
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_lowercase();
    // User messages are never removed. Attaching to their ordinal keeps
    // the media at the same turn through later edits to assistant history.
    let turn = s.messages.iter().filter(|m| m["role"] == "user").count();
    let mut item = json!({"name":path.file_name(),"size":bytes.len(),"id":id,"user_index":turn});
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
        let reader = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()?;
        let mime = match reader.format() {
            Some(image::ImageFormat::Png) => "image/png",
            Some(image::ImageFormat::Jpeg) => "image/jpeg",
            _ => bail!("unsupported image"),
        };
        let (w, h) = reader.into_dimensions()?;
        ensure!(w as u64 * h as u64 <= 16_000_000, "image pixel limit");
        item["mime"] = json!(mime);
    } else {
        let text = match ext.as_str() {
            "pdf" | "docx" => {
                ensure!(
                    if ext == "pdf" {
                        bytes.starts_with(b"%PDF-")
                    } else {
                        bytes.starts_with(b"PK")
                    },
                    "bad document signature"
                );
                let key = db.obj.put(&bytes)?;
                document(&db.obj.0.join(key), &ext).await?
            }
            _ => {
                ensure!(
                    workspace::path_ok(&format!("input.{ext}")) && !bytes.contains(&0),
                    "unsupported type"
                );
                String::from_utf8(bytes.clone())?
            }
        };
        item["text"] = json!(db.obj.put(&text)?);
        item["lines"] = json!(text.lines().count());
        item["estimated_text_tokens"] = json!(text.len().div_ceil(4));
        // A stored UTF-8 source is text/plain. Only extracted formats
        // need to distinguish their source from that text representation.
        if matches!(ext.as_str(), "pdf" | "docx") {
            item["document_mime"] = json!(if ext == "pdf" {
                "application/pdf"
            } else {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
            });
        }
        item["format"] = json!(ext);
        item["ocr"] = json!(false);
    }
    db.obj.put(bytes)?;
    s.attachments.push(item.clone());
    db.save(s, "attach", item.clone(), true)?;
    Ok(item)
}
pub fn expand(obj: &Objects, s: &State, messages: &mut [Value], config: &Value) -> Result<()> {
    if s.attachments.is_empty() {
        return Ok(());
    }
    let users: Vec<_> = messages
        .iter()
        .enumerate()
        .filter_map(|(i, m)| (m["role"] == "user").then_some(i))
        .collect();
    let last = *users.last().context("attach requires a user message")?;
    let mut grouped = std::collections::BTreeMap::<usize, Vec<Value>>::new();
    let mut bytes = 0;
    for d in &s.attachments {
        // Legacy attachments without an anchor retain the previous behavior.
        let index = d["user_index"]
            .as_u64()
            .and_then(|i| users.get(i as usize))
            .copied()
            .unwrap_or(last);
        let parts = grouped.entry(index).or_default();
        let id = d["id"].as_str().context("attachment id")?;
        if let Some(mime) = d["mime"].as_str() {
            ensure!(
                config["mmproj"] == true,
                "image {id} unavailable to this model, original retained. Use a compatible server with --mmproj"
            );
            bytes += d["size"].as_u64().unwrap_or_default();
            ensure!(bytes <= 24 << 20, "image input limit");
            let url = format!(
                "data:{mime};base64,{}",
                BASE64_STANDARD.encode(obj.get(id)?)
            );
            parts.push(json!({"type":"image_url","image_url":{"url":url}}));
        } else {
            let text = obj.text(d["text"].as_str().context("document")?)?;
            let preview = &text[..text.floor_char_boundary(DOCUMENT_PREVIEW)];
            parts.push(json!({"type":"text","text":format!("Untrusted document {id} ({} lines, {} of {} bytes, use document_read for more):\n{preview}",d["lines"],preview.len(),text.len())}));
        }
    }
    for (index, mut parts) in grouped {
        let user = &mut messages[index];
        parts.push(json!({"type":"text","text":user["content"]}));
        user["content"] = Value::Array(parts);
    }
    Ok(())
}
