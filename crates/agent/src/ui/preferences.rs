//! Only a user-owned config file can move shortcuts. No shell actions.
use super::*;
use std::collections::BTreeMap;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub ascii: bool,
    pub high_contrast: bool,
    pub hide: Vec<String>,
    pub keys: BTreeMap<String, String>,
    #[serde(skip)]
    pub conflicts: Vec<String>,
}
fn parse(s: &str) -> Result<KeyEvent> {
    let mut m = M::NONE;
    let mut parts = s.split('+').peekable();
    while let Some(p) = parts.next() {
        if parts.peek().is_some() {
            m |= match p {
                "ctrl" => M::CONTROL,
                "alt" => M::ALT,
                "shift" => M::SHIFT,
                _ => bail!("unknown key modifier"),
            };
            continue;
        }
        let code = match p {
            "tab" => K::Tab,
            "enter" => K::Enter,
            "esc" => K::Esc,
            "backtab" => K::BackTab,
            "up" => K::Up,
            "down" => K::Down,
            "left" => K::Left,
            "right" => K::Right,
            "home" => K::Home,
            "end" => K::End,
            "pageup" => K::PageUp,
            "pagedown" => K::PageDown,
            "delete" => K::Delete,
            "backspace" => K::Backspace,
            _ if p.len() == 1 && p.is_ascii() => K::Char(p.chars().next().unwrap()),
            _ if p.starts_with('f') => K::F(p[1..].parse()?),
            _ => bail!("unknown key"),
        };
        return Ok(KeyEvent::new(code, m));
    }
    bail!("empty key")
}
impl Preferences {
    pub fn read() -> Result<Self> {
        let Ok(dir) = mcp::home() else {
            return Ok(Self::default());
        };
        let path = dir.join("tui.json");
        Self::from_path(&path).with_context(|| format!("Cannot load {}", path.display()))
    }
    fn from_path(path: &Path) -> Result<Self> {
        use std::io::Read;
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        // Check the opened target, so a symlinked home or dotfile works.
        let file = match fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
        {
            Err(e) if e.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
                return Ok(Self::default());
            }
            result => result?,
        };
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.uid() == unsafe { libc::geteuid() },
            "expected user-owned regular file"
        );
        let mut bytes = vec![];
        file.take(32768).read_to_end(&mut bytes)?;
        ensure!(bytes.len() < 32768, "preferences must be under 32 KiB");
        let mut settings: Self = serde_json::from_slice(&bytes)?;
        for key in &settings.hide {
            ensure!(
                matches!(
                    key.as_str(),
                    "path"
                        | "git"
                        | "slots"
                        | "model"
                        | "effort"
                        | "context"
                        | "decode"
                        | "hint"
                        | "probe"
                ),
                "unknown status field {key:?}"
            );
        }
        for (physical, mapped) in &settings.keys {
            let key = parse(physical)?;
            let target = parse(mapped)?;
            ensure!(
                !matches!(key.code, K::Char(_)) || key.modifiers.intersects(M::CONTROL | M::ALT),
                "do not remap typed characters"
            );
            ensure!(
                key != KeyEvent::new(K::Char('c'), M::CONTROL) && key.code != K::Esc,
                "Esc and Ctrl+C reserved"
            );
            ensure!(
                target != KeyEvent::new(K::Char('5'), M::CONTROL),
                "map to f5 instead"
            );
            if key != target {
                settings
                    .conflicts
                    .push(format!("{physical} now sends {mapped}"));
            }
        }
        Ok(settings)
    }
    pub fn map(&self, k: KeyEvent) -> KeyEvent {
        self.keys
            .iter()
            .find_map(|(src, dst)| {
                let s = parse(src).ok()?;
                (s.code == k.code && s.modifiers == k.modifiers)
                    .then(|| parse(dst).ok())
                    .flatten()
            })
            .unwrap_or(k)
    }
    pub fn show(&self, key: &str) -> bool {
        !self.hide.iter().any(|k| k == key)
    }
}
