//! Transcript storage. Stream ownership is independent of the last visible block.
use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Role {
    User,
    Correction,
    Question,
    Assistant,
    Side,
    Tool,
    Status,
    Done,
    Unverified,
    Error,
    Welcome,
    Storage,
    AutoSave,
    Connection,
    Plain,
}
impl Role {
    pub fn user(self) -> bool {
        matches!(self, Self::User | Self::Correction | Self::Question)
    }
}

#[derive(Default)]
struct Stream {
    language: Option<String>,
    last: Option<usize>,
    number: usize,
}

pub(super) struct Line {
    pub id: usize,
    pub block: usize,
    pub role: Role,
    pub text: String,
    pub language: Option<String>,
    pub fence: bool,
    pub number: usize,
    pub stamp: Option<[u8; 2]>,
}

pub(super) struct Preview {
    pub stamp: Option<[u8; 2]>,
    pub block: usize,
    pub text: String,
}

#[derive(Default)]
pub(super) struct Log {
    pub lines: VecDeque<Line>,
    pub anchor: Option<(usize, usize)>,
    pub active: Option<Preview>,
    pub correction: Option<Preview>,
    id: usize,
    bytes: usize,
    main: Stream,
    side: Stream,
}

impl Log {
    pub fn welcome(&mut self, notes: &[String]) {
        self.add(
            Role::Welcome,
            "Crimson    F5 Engine    Ctrl+P actions    /help",
        );
        for note in notes {
            let storage = note.starts_with("new session ")
                && note.contains(". Messages, project files and tool results stay unencrypted in ");
            self.add(if storage { Role::Storage } else { Role::Status }, note);
        }
    }

    pub fn failure(&mut self, line: &str, error: &anyhow::Error) {
        let role = if line == "/engine refresh"
            && error
                .to_string()
                .starts_with("Cannot connect to 127.0.0.1:")
        {
            Role::Connection
        } else {
            Role::Error
        };
        self.add(role, &format!("{error:#}"));
    }

    pub fn add(&mut self, role: Role, text: &str) {
        let block = self.id + 1;
        if role.user() {
            let text = admission::public(text);
            let preview = Preview {
                stamp: None,
                block,
                text: compact(text),
            };
            if role == Role::User {
                self.active = Some(preview);
                self.correction = None;
                self.end(Role::Assistant);
            } else if role == Role::Correction {
                self.correction = Some(preview);
            }
            self.write(role, text, block, false);
        } else {
            self.write(role, text, block, false);
        }
    }

    // Reloaded messages have no local send time. Leave those unstamped.
    pub fn stamp(&mut self) {
        let Some(last) = self.lines.back() else {
            return;
        };
        let block = last.block;
        let mut local = std::mem::MaybeUninit::uninit();
        // SAFETY: localtime_r writes one tm on success, without shared storage.
        let local = unsafe {
            let now = libc::time(std::ptr::null_mut());
            if libc::localtime_r(&now, local.as_mut_ptr()).is_null() {
                return;
            }
            local.assume_init()
        };
        let stamp = Some([local.tm_hour as u8, local.tm_min as u8]);
        if let Some(line) = self
            .lines
            .get_mut(self.lines.len().saturating_sub(self.id - block + 1))
            && line.id == block
        {
            line.stamp = stamp;
        }
        if let Some(preview) = &mut self.active
            && preview.block == block
        {
            preview.stamp = stamp;
        }
    }

    fn stream(&mut self, role: Role) -> &mut Stream {
        if role == Role::Side {
            &mut self.side
        } else {
            &mut self.main
        }
    }

    pub fn delta(&mut self, role: Role, text: &str) {
        if text.is_empty() {
            return;
        }
        let last = self.stream(role).last;
        let resume = last == Some(self.id) && !self.lines.is_empty();
        let block = if resume {
            self.lines.back().unwrap().block
        } else {
            self.id + 1
        };
        self.write(role, text, block, resume);
        self.stream(role).last = Some(self.id);
    }

    pub fn end(&mut self, role: Role) {
        if let Some(id) = self.stream(role).last {
            self.fence(role, id);
        }
        *self.stream(role) = Stream::default();
    }

    // Only classify a complete line. Split backticks are ordinary text until then.
    fn fence(&mut self, role: Role, id: usize) {
        let Some(line) = self
            .lines
            .get_mut(self.lines.len().saturating_sub(self.id - id + 1))
        else {
            return;
        };
        if line.id != id || line.text.len() > 80 {
            return;
        }
        let Some(tag) = line.text.trim().strip_prefix("```") else {
            return;
        };
        let open = line.language.is_none();
        if (!open && !tag.is_empty())
            || !tag
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+#-._".contains(c))
        {
            return;
        }
        let lang = if tag.is_empty() { "Code" } else { tag }.to_owned();
        line.fence = true;
        if open {
            line.language = Some(lang.clone());
        } else {
            line.language = Some(String::new());
        }
        let stream = self.stream(role);
        stream.language = open.then_some(lang);
        stream.number = 0;
    }

    fn push(&mut self, role: Role, block: usize, stream: bool) {
        let language = if stream {
            self.stream(role).language.clone()
        } else {
            None
        };
        let number = if language.is_some() {
            let stream = self.stream(role);
            stream.number += 1;
            stream.number
        } else {
            0
        };
        self.id += 1;
        self.lines.push_back(Line {
            id: self.id,
            block,
            role,
            text: String::new(),
            language,
            fence: false,
            number,
            stamp: None,
        });
    }

    fn write(&mut self, role: Role, text: &str, block: usize, resume: bool) {
        let stream = matches!(role, Role::Assistant | Role::Side);
        if !resume {
            self.push(role, block, stream);
        }
        for (i, s) in clean(text).replace('\t', "    ").split('\n').enumerate() {
            if i != 0 {
                if stream {
                    self.fence(role, self.id);
                }
                self.push(role, block, stream);
            }
            self.bytes += s.len();
            self.lines.back_mut().unwrap().text.push_str(s);
            // Bound layout cost even for a generated file without a newline.
            const CHUNK: usize = 16384;
            if self.lines.back().unwrap().text.len() > CHUNK {
                let long = std::mem::take(&mut self.lines.back_mut().unwrap().text);
                let mut start = 0;
                for (i, _) in long.grapheme_indices(true) {
                    if i - start >= CHUNK / 2 {
                        self.lines.back_mut().unwrap().text = long[start..i].into();
                        self.push(role, block, stream);
                        start = i;
                    }
                }
                self.lines.back_mut().unwrap().text = long[start..].into();
            }
            while self.lines.len() > 20000 || self.bytes > 8 << 20 {
                let Some(line) = self.lines.pop_front() else {
                    break;
                };
                self.bytes -= line.text.len();
            }
        }
    }
}

pub(super) fn compact(text: &str) -> String {
    let end = text.floor_char_boundary(2048.min(text.len()));
    let mut result = clean(&text[..end]).replace('\t', "    ");
    if end < text.len() {
        result.push('…')
    }
    result
}
