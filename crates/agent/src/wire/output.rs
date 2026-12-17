//! Reduce a generation in place. Only a sealed reply can reach the dispatcher.
use super::*;

pub(super) enum Event<'a> {
    Text(&'a str),
    ReasoningBytes(usize),
    ToolBegin(usize, &'a str, &'a str),
    Arguments(usize, &'a str),
    ToolEnd(usize),
    Usage(&'a Value),
    End,
    Cancelled,
    Error,
}

#[derive(Default, Debug, PartialEq)]
pub(super) enum State {
    #[default]
    Open,
    Complete,
    Cancelled,
    Failed,
}

#[derive(Default)]
pub(super) struct Output {
    pub reply: Reply,
    pub state: State,
    closed: usize,
}

impl Output {
    pub fn apply(&mut self, event: Event<'_>) -> Result<()> {
        ensure!(self.state == State::Open, "generation already closed");
        let r = &mut self.reply;
        match event {
            Event::Text(s) => r.text.push_str(s),
            Event::ReasoningBytes(n) => r.reasoning_bytes += n,
            Event::ToolBegin(i, id, name) => {
                ensure!(i < 32, "too many calls");
                ensure!(!r.calls.contains_key(&i), "duplicate tool start");

                ensure!(
                    id.len() <= 512 && !id.chars().any(char::is_control),
                    "invalid tool id"
                );

                ensure!(name.len() <= 512, "tool name too long");
                r.calls.insert(
                    i,
                    Call {
                        id: id.into(),
                        name: name.into(),
                        arguments: String::new(),
                    },
                );
            }
            Event::Arguments(i, fragment) => {
                let call = r.calls.get_mut(&i).context("missing tool start")?;
                ensure!(
                    call.arguments.len() + fragment.len() <= 1 << 20,
                    "tool arguments too large"
                );
                call.arguments.push_str(fragment);
            }
            Event::ToolEnd(i) => {
                let c = r.calls.get(&i).context("missing tool index")?;
                ensure!(
                    i == self.closed && !c.id.trim().is_empty() && !c.name.trim().is_empty(),
                    "invalid tool call"
                );
                ensure!(
                    !r.calls.values().take(i).any(|p| p.id == c.id),
                    "duplicate tool id"
                );
                self.closed += 1;
            }
            Event::Usage(v) => {
                ensure!(
                    v.is_object() && (r.usage.is_null() || r.usage == *v),
                    "conflicting usage"
                );
                r.usage = v.clone();
            }
            Event::End => {
                ensure!(self.closed == r.calls.len(), "unfinished tool call");
                self.state = State::Complete;
            }
            Event::Cancelled => self.state = State::Cancelled,
            Event::Error => self.state = State::Failed,
        }
        Ok(())
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        if self.state == State::Open {
            let _ = self.apply(Event::Cancelled);
        }
    }
}
