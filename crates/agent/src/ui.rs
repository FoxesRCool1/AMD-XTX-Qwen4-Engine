//! Crossterm adapter. The UI never owns a worker or performs inference.
use super::*;
use chat::Chat;
use crossterm::{
    cursor,
    event::{self, Event, EventStream, KeyCode as K, KeyEvent, KeyEventKind, KeyModifiers as M},
    execute, terminal,
};
use futures_util::StreamExt;
use std::{
    collections::VecDeque,
    io::{self, IsTerminal, Write},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

mod dashboard;
mod git;
mod input;
mod menu;
mod panels;
mod preferences;
mod render;
mod settings;
use render::Log;

#[derive(Default)]
pub struct Flags {
    pub tui: bool,
    pub plain: bool,
    pub ascii: bool,
    pub events: bool,
}
impl Flags {
    pub fn enabled(&self, json: bool) -> bool {
        self.tui && !self.plain && !json && io::stdin().is_terminal() && io::stdout().is_terminal()
    }
}
pub fn clean(s: &str) -> String {
    s.chars()
        .filter(|&c| {
            matches!(c, '\n' | '\t')
                || (!c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        })
        .collect()
}
struct Terminal;
impl Terminal {
    fn enter() -> Result<Self> {
        terminal::enable_raw_mode()?;
        let guard = Self;
        execute!(
            io::stdout(),
            terminal::EnterAlternateScreen,
            event::EnableBracketedPaste,
            cursor::Hide
        )?;
        Ok(guard)
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            cursor::Show,
            event::DisableBracketedPaste,
            terminal::LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

#[derive(Default)]
struct Ui {
    w: usize,
    h: usize,
    mono: bool,
    prefs: preferences::Preferences,
    answer: String,
    ascii: bool,
    draft: String,
    pos: usize,
    undo: VecDeque<(String, usize)>,
    history: VecDeque<String>,
    browsing: Option<(usize, String, usize)>,
    pending_review: Option<Value>,
    panel: String,
    items: Vec<(String, String)>,
    selected: usize,
    filter: String,
    queue: VecDeque<String>,
    running: bool,
    stop: bool,
    quit: bool,
    log: Log,
    notice: String,
    streamed: bool,
    main_stream: bool,
    side_stream: bool,
    live_input: Option<tokio::sync::mpsc::Sender<io::Result<String>>>,
    metrics: Value,
    context: Value,
    rev: i64,
    seq: u64,
    session: String,
    identity: String,
    drafts: std::collections::HashMap<String, String>,
    branch: String,
    path: String,
    git: String,
    config: Value,
    values: Option<control::Values>,
    tools: Vec<String>,
    last_mcp_error: Option<String>,
    number: String,
    engine_tab: Option<usize>,
    dashboard: Option<dashboard::View>,
    can_undo_settings: bool,
    role_budget: bool,
    trust: bool,
    readback: Value,
    decode_history: VecDeque<f64>,
    recent: VecDeque<String>,
    checks: bool,
    edits: bool,
    native: bool,
    dirty: bool,
    files: Vec<String>,
    generated: u64,
    roles: Value,
    private: PathBuf,
    started: Option<Instant>,
}
fn private_command(line: &str) -> bool {
    let mut fields = line.split_whitespace();
    fields.next() == Some("/mcp")
        && matches!(
            fields.next(),
            Some("call" | "allow" | "project" | "session")
        )
}
mod state;
#[cfg(test)]
mod tests;
struct Screen {
    ui: Ui,
    keys: EventStream,
    resize: tokio::signal::unix::Signal,
    frame: Instant,
    git: tokio::sync::watch::Receiver<String>,
}
impl Screen {
    async fn tick(&mut self) -> Result<()> {
        let ui = &mut self.ui;
        tokio::select! {
            e=self.keys.next()=>match e.context("terminal ended")??{
                Event::Resize(w,h)=>{ui.w=w as usize;ui.h=h as usize;ui.dirty=true;}
                Event::Paste(text)=>{if ui.panel.is_empty(){ui.insert(&clean(&text.replace("\r\n","\n").replace('\r',"\n")));}},
                Event::Key(k) if k.kind!=KeyEventKind::Release=>ui.key(k)?,
                _=>{}
            },
            Some(())=self.resize.recv()=>{let (w,h)=terminal::size()?;ui.w=w.into();ui.h=h.into();ui.dirty=true;}
            Ok(())=self.git.changed()=>{ui.git=self.git.borrow_and_update().clone();ui.dirty=true;}
            _=tokio::time::sleep_until(self.frame.into()),if ui.dirty=>{
                ui.update_dashboard();
                let frame=ui.render();
                let mut out=io::stdout().lock();
                out.write_all(frame.as_bytes())?;out.flush()?;
                ui.dirty=false;self.frame=Instant::now()+Duration::from_millis(17);
            }
            _=tokio::signal::ctrl_c()=>{ui.key(KeyEvent::new(K::Char('c'),M::CONTROL))?;}
        }
        Ok(())
    }
    async fn drive(&mut self, chat: &mut Chat, line: &str) -> Result<Value> {
        let cancel = chat.db.cancel.clone();
        let (feed, mut rx) = events::Feed::new(self.ui.rev);
        let (sender, mut input) = tokio::sync::mpsc::channel(32);
        let live = live::accepts(line);
        self.ui.live_input = live.then_some(sender);
        let op = events::FEED.scope(feed, async {
            if live {
                live::execute(chat, line, &mut input).await
            } else {
                chat.execute("chat", line, None, false).await
            }
        });
        tokio::pin!(op);
        loop {
            tokio::select! {
                Some(e)=rx.recv()=>self.ui.receive(e),
                result=&mut op=>{
                    while let Ok(e)=rx.try_recv(){self.ui.receive(e);}
                    return result
                },
                result=self.tick()=>{
                    result?;
                    if self.ui.stop {
                        if let Some(tx)=&self.ui.live_input {
                            let _=tx.try_send(Ok("/stop".into()));
                            self.ui.queue.clear();
                        }
                        fs::write(&cancel,"cancel")?;
                        self.ui.stop=false;
                        self.ui.notice="Stopping".into();
                        if line.starts_with("/btw ")||line.starts_with("/engine " )||line.starts_with("/compact")||(line.starts_with("/mcp ")&&!line.starts_with("/mcp call ")){bail!("cancelled")}
                    }
                }
            }
        }
    }
}
pub async fn run(chat: Chat, flags: Flags, session: &str) -> Result<()> {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        _ = terminate.recv() => Ok(()),
        result = session_loop(chat, flags, session) => result,
    }
}

async fn session_loop(mut chat: Chat, flags: Flags, session: &str) -> Result<()> {
    let prefs = preferences::Preferences::read()?;
    let _guard = Terminal::enter()?;
    let (w, h) = terminal::size()?;
    let mut ui = Ui {
        w: w.into(),
        h: h.into(),
        mono: std::env::var_os("NO_COLOR").is_some(),
        ascii: flags.ascii || prefs.ascii,
        prefs,
        session: session.to_string(),
        path: chat.root.display().to_string(),
        notice: "Ready · Ctrl+P actions".into(),
        ..Default::default()
    };
    ui.reload(&chat);
    ui.sync(&chat);
    let git = git::watch(chat.root.clone(), chat.opts.policy.trust);
    let mut screen = Screen {
        ui,
        keys: EventStream::new(),
        resize: tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change())?,
        frame: Instant::now(),
        git,
    };
    let ui = &mut screen.ui;
    ui.log
        .add("  ", "AMD Engine    F5 Engine    Ctrl+P actions    /help");
    ui.queue.push_back("/engine refresh".into());
    let mut retry = tokio::time::interval(Duration::from_secs(2));
    retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    while !screen.ui.quit {
        if screen.ui.pending_review.is_some() && screen.ui.panel.is_empty() {
            screen.ui.show_review();
        }
        if screen.ui.panel.starts_with("Queue")
            || screen.ui.pending_review.is_some()
            || screen.ui.panel == "Review change"
        {
            screen.tick().await?;
            continue;
        }
        let Some(line) = screen.ui.queue.pop_front() else {
            tokio::select! {
                result = screen.tick() => result?,
                _ = retry.tick(), if chat.engine.config.is_null() && matches!(chat.backend, Backend::Http(_)) => {
                    let refresh = chat.engine.refresh(&chat.backend);
                    tokio::pin!(refresh);
                    // Stay responsive while waiting for a late-starting server.
                    while screen.ui.queue.is_empty() && !screen.ui.quit {
                        tokio::select! {
                            _ = &mut refresh => break,
                            result = screen.tick() => result?,
                        }
                    }
                }
            }
            if screen.ui.config.is_null() && !chat.engine.config.is_null() {
                screen.ui.sync(&chat);
            }
            continue;
        };
        if line == "/quit" && !screen.ui.draft.is_empty() {
            screen.ui.notice = "Draft kept. Ctrl+U then Ctrl+D to exit".into();
            continue;
        }
        if line == "/quit" {
            break;
        }
        let ui = &mut screen.ui;
        ui.running = true;
        ui.seq = 0;
        ui.started = Some(Instant::now());
        ui.dirty = true;
        ui.notice = "Working · Esc stop".into();
        let initial = line == "/engine refresh";
        if line.starts_with("/swarm ")
            || line.starts_with("/swarm2 ")
            || (chat.opts.settings.swarm && !chat::command_line(&line))
        {
            ui.roles = Value::Null;
        }
        if !initial {
            ui.log.add(
                "> ",
                if private_command(&line) {
                    "/mcp [arguments hidden]"
                } else {
                    &line
                },
            );
        }
        let result = screen.drive(&mut chat, &line).await;
        screen.ui.live_input = None;
        if result.is_err() {
            chat.recover()?;
        }
        let ui = &mut screen.ui;
        if ui.seq == u64::MAX
            || matches!(
                line.split_whitespace().next(),
                Some("/restore" | "/switch" | "/clear")
            )
        {
            ui.reload(&chat);
        }
        ui.sync(&chat);
        if initial && result.is_ok() {
            ui.running = false;
            ui.notice = "Ready · Ctrl+P actions".into();
        } else {
            ui.finish(&line, result);
        }
    }
    Ok(())
}
